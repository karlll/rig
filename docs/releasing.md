# Releasing rig

`scripts/release.sh` cuts a release on an arm64 Mac. It needs `wasm-tools`, `python3`, SSH access to the
waos repository, and for `--push` a logged-in `gh`.

```sh
scripts/release.sh 0.4.0            # check, build, commit, tag; nothing leaves the machine
scripts/release.sh 0.4.0 --push     # and push, and create the GitHub release
scripts/release.sh --check [v0.4.0] # only: do the version files (and the tag) agree?
```

The version in `Cargo.toml` is the source of truth; `rig --version` prints it. Before 1.0.0
the minor version follows the milestone. `--check` fails until the first release, since the
changelog has no section for 0.1.0.

## What the script does

1. **Refuses** unless the version is `X.Y.Z` or `X.Y.Z-rc.N` and greater than the current one,
   the branch is `main` and not behind `origin/main`, the tree is clean, the tag is new, and
   the changelog has an entry under `[Unreleased]`.
2. **Sets the version** in `Cargo.toml` and `Cargo.lock`, and turns `[Unreleased]` in
   [`CHANGELOG.md`](CHANGELOG.md) into the version's section, dated today.
3. **Runs every gate** in `CLAUDE.md`. The release builds have the home directory replaced by
   `/build` in their paths, and the script checks that none is left. If anything fails, the
   version files are put back.
4. **Writes the files** to `target/dist/v<version>/`: `rig-v<version>-macos-arm64.tar.gz`
   (rig, README, LICENSE, the notices), `rig.wasm`, `THIRD-PARTY-NOTICES.txt`, `SHA256SUMS`,
   and `notes.md`, the changelog section.
5. **Commits** `Release v<version>` and makes the annotated tag.
6. **With `--push`**, pushes `main` (with any other unpushed commits) and the tag together,
   and creates the GitHub release; an `-rc` version is marked as a prerelease. Without it, the
   script prints the commands that do the same.

To undo a release that has not been pushed: `git tag -d v<version>` and
`git reset --keep HEAD~1`. If only the GitHub release failed, the script prints the command to
run again.

## Third-party notices

`scripts/third-party-notices.py` writes `THIRD-PARTY-NOTICES.txt` from what is compiled into
the two binaries: the linked crates' own licence files, the Rust toolchain's notices for the
standard library, and the texts in `scripts/notices/`. It stops the release when a crate has no
licence text; look the crate up, and add its text if its licence allows publishing.

`scripts/notices/` is kept by hand, for what the toolchain ships without a licence text:
wasi-libc with libunwind, and some crates of the standard library. The texts were copied on
2026-12-19 from wasi-libc commit `2e6fb9d8ee0c`, the `rust-src` component of Rust 1.99.0 and
the published crates. Compare them again when the toolchain changes.

## Not part of it

- **Signing.** The macOS binary is not signed with a developer certificate or notarised, so
  macOS blocks it when it was downloaded with a browser (`README.md`, Installing).
- **Announcing.** `herald publish` is run by hand, once the release page is up.
