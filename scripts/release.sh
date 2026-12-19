#!/bin/sh
# Cut a rig release: version, changelog, commit, tag v<version>, and the files of its GitHub
# release. docs/releasing.md describes it.
#
#   scripts/release.sh <X.Y.Z[-rc.N]> [--push]  check, set the version, build, commit, tag
#   scripts/release.sh --check [<tag>]          Cargo.toml, Cargo.lock and the changelog agree
#                                               (and match <tag>)
#
# Without --push nothing leaves this machine. With it, main and the tag are pushed and the
# GitHub release is created. The files are left in target/dist/v<version>/.
set -eu

root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$root"

repo=https://github.com/karlll/rig
changelog=docs/CHANGELOG.md
sites="Cargo.toml Cargo.lock $changelog"
mac=aarch64-apple-darwin
waos=wasm32-wasip1-threads
version_re='^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$'

die() {
    echo "release: $*" >&2
    exit 1
}

toml_version() {
    awk '/^\[/ { s = ($0 == "[package]") }
         s && /^version *=/ { gsub(/^[^"]*"|".*/, ""); print; exit }' Cargo.toml
}

lock_version() {
    awk '/^name = / { s = ($0 == "name = \"rig\"") }
         s && /^version = / { gsub(/^[^"]*"|".*/, ""); print; exit }' Cargo.lock
}

# Exit status 0 if version $1 is greater than $2. A release is greater than its rcs.
version_gt() {
    awk -v a="$1" -v b="$2" 'BEGIN {
        na = split(a, x, /[.-]+(rc\.)?/); nb = split(b, y, /[.-]+(rc\.)?/)
        if (na < 4) x[4] = 1e9
        if (nb < 4) y[4] = 1e9
        for (i = 1; i <= 4; i++) if (x[i] + 0 != y[i] + 0) exit !(x[i] + 0 > y[i] + 0)
        exit 1 }'
}

# The body of the changelog section "## [$1]", without blank lines at its start and end.
section() {
    awk -v head="## [$1]" '
        /^## \[/ || /^\[[^]]*\]: / { on = (index($0, head) == 1); next }
        on && (n || NF) { line[++n] = $0; if (NF) last = n }
        END { for (i = 1; i <= last; i++) print line[i] }' "$changelog"
}

# Unreleased becomes the section of $1, dated today, with its link. $2 is the previous tag,
# empty for the first release.
release_changelog() {
    if [ -n "$2" ]; then
        link="$repo/compare/$2...v$1"
    else
        link="$repo/releases/tag/v$1"
    fi
    awk -v v="$1" -v today="$(date +%Y-%m-%d)" -v repo="$repo" -v link="$link" '
        $0 == "## [Unreleased]" { print; print ""; print "## [" v "] - " today; next }
        /^\[Unreleased\]: / { print "[Unreleased]: " repo "/compare/v" v "...HEAD"
                              print "[" v "]: " link; next }
        { print }' "$changelog" >"$changelog.tmp"
    mv "$changelog.tmp" "$changelog"
}

set_version() {
    awk -v v="$1" '/^\[/ { s = ($0 == "[package]") }
         s && /^version *=/ { $0 = "version = \"" v "\""; s = 0 } { print }' \
        Cargo.toml >Cargo.toml.tmp
    mv Cargo.toml.tmp Cargo.toml
    awk -v v="$1" '/^name = / { s = ($0 == "name = \"rig\"") }
         s && /^version = / { $0 = "version = \"" v "\""; s = 0 } { print }' \
        Cargo.lock >Cargo.lock.tmp
    mv Cargo.lock.tmp Cargo.lock
}

check_versions() {
    v=$(toml_version)
    [ -n "$v" ] || die "no version in [package] of Cargo.toml"
    [ "$(lock_version)" = "$v" ] ||
        die "Cargo.lock has rig $(lock_version), Cargo.toml has $v"
}

check() { # [tag]
    check_versions
    grep -Eq "^## \[$(echo "$v" | sed 's/\./\\./g')\] - [0-9]{4}-[0-9]{2}-[0-9]{2}\$" "$changelog" ||
        die "$changelog has no section \"## [$v] - <date>\""
    [ $# -eq 0 ] || [ "$1" = "v$v" ] || die "tag $1 does not match version $v"
    echo "release: Cargo.toml, Cargo.lock and $changelog are at $v"
}

# No path from this machine's home directory may be left in a published binary.
check_paths() {
    if LC_ALL=C grep -aqF "$HOME/" "$1"; then
        die "$1 contains paths under $HOME"
    fi
}

if [ "${1:-}" = --check ]; then
    shift
    [ $# -le 1 ] || die "usage: scripts/release.sh --check [<tag>]"
    check "$@"
    exit 0
fi

[ $# -ge 1 ] || die "usage: scripts/release.sh <X.Y.Z[-rc.N]> [--push] | --check [<tag>]"
new=$1
push=0
case $# in
    1) ;;
    2) [ "$2" = --push ] || die "unknown option '$2'"; push=1 ;;
    *) die "too many arguments" ;;
esac
printf '%s\n' "$new" | grep -Eq "$version_re" || die "'$new' is not X.Y.Z or X.Y.Z-rc.N"
tag=v$new

[ "$(uname -sm)" = "Darwin arm64" ] || die "the macOS binary is built on an arm64 Mac"
command -v wasm-tools >/dev/null || die "wasm-tools not found (brew install wasm-tools)"
if [ $push = 1 ]; then
    gh auth status >/dev/null 2>&1 || die "gh is not logged in (gh auth login)"
fi
[ "$(git symbolic-ref --short HEAD 2>/dev/null)" = main ] || die "not on main"
[ -z "$(git status --porcelain)" ] || die "the working tree has changes; commit or stash them"
git fetch --quiet origin main --tags
[ -z "$(git rev-list HEAD..origin/main)" ] || die "main is behind origin/main; pull first"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    die "tag $tag already exists"
fi
check_versions
old=$v
version_gt "$new" "$old" || die "$new is not greater than the current version $old"
section Unreleased | grep -q '^- ' ||
    die "$changelog: nothing under [Unreleased]; describe the release first"
previous=
if git rev-parse -q --verify "refs/tags/v$old" >/dev/null; then
    previous=v$old
fi

# From here on a failure puts the version files back the way they were.
trap 'echo "release: failed; restoring the version files" >&2
      rm -f Cargo.toml.tmp Cargo.lock.tmp "$changelog.tmp"
      git checkout --quiet HEAD -- $sites' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

echo "release: $old -> $new"
set_version "$new"
release_changelog "$new" "$previous"
check

# The gates (CLAUDE.md). The release builds are the published ones: --config adds to the flags
# of .cargo/config.toml, where RUSTFLAGS would replace them.
mkdir -p target/dist
scripts/third-party-notices.py target/dist/THIRD-PARTY-NOTICES.txt
remap="rustflags = [\"--remap-path-prefix=$HOME=/build\"]"
cargo fmt --check
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo waos-clippy
cargo build --release --locked --target $mac --config "target.$mac.$remap"
cargo waos --locked --config "target.$waos.$remap"
mac_bin=target/$mac/release/rig
waos_bin=target/$waos/release/rig.wasm
scripts/check-waos-imports.sh "$waos_bin"
scripts/check-waos-size.sh "$waos_bin"
check_paths "$mac_bin"
check_paths "$waos_bin"
[ "$("$mac_bin" --version)" = "rig $new" ] || die "$mac_bin --version is not 'rig $new'"

dist=target/dist/$tag
name=rig-$tag-macos-arm64
rm -rf "$dist"
mkdir -p "$dist/$name"
mv target/dist/THIRD-PARTY-NOTICES.txt "$dist/"
cp "$mac_bin" README.md LICENSE "$dist/THIRD-PARTY-NOTICES.txt" "$dist/$name/"
COPYFILE_DISABLE=1 tar -czf "$dist/$name.tar.gz" -C "$dist" "$name"
rm -r "${dist:?}/$name"
cp "$waos_bin" "$dist/rig.wasm"
(cd "$dist" && shasum -a 256 "$name.tar.gz" rig.wasm THIRD-PARTY-NOTICES.txt >SHA256SUMS)
section "$new" >"$dist/notes.md"

[ -z "$(git status --porcelain | grep -v -e ' Cargo\.toml$' -e ' Cargo\.lock$' -e " $changelog\$")" ] ||
    die "the gates changed other files: $(git status --porcelain)"
git add $sites
git commit --quiet -m "Release $tag"
trap - EXIT INT TERM
git tag -a "$tag" -m "rig $new"
echo "release: committed and tagged $tag ($(git rev-parse --short HEAD)); files in $dist/"

prerelease=
case $new in *-rc.*) prerelease=--prerelease ;; esac
show_publish() {
    echo "  gh release create $tag --verify-tag --title 'rig $new' --notes-file $dist/notes.md $prerelease \\"
    echo "    $dist/$name.tar.gz $dist/rig.wasm $dist/THIRD-PARTY-NOTICES.txt $dist/SHA256SUMS"
}

if [ $push = 0 ]; then
    echo "release: nothing pushed. To publish:"
    echo "  git push --atomic origin main $tag"
    show_publish
    exit 0
fi
git push --atomic origin main "$tag"
if ! gh release create "$tag" --verify-tag --title "rig $new" --notes-file "$dist/notes.md" \
    $prerelease "$dist/$name.tar.gz" "$dist/rig.wasm" \
    "$dist/THIRD-PARTY-NOTICES.txt" "$dist/SHA256SUMS"; then
    echo "release: $tag is pushed, but its GitHub release failed. Try again with:" >&2
    show_publish >&2
    exit 1
fi
echo "release: published $repo/releases/tag/$tag"
echo "release: to announce it: herald publish --version $new --notes '…'"
