#!/usr/bin/env python3
"""Write the licence notices of everything compiled into rig's published binaries.

Usage: scripts/third-party-notices.py [OUTPUT]    (default: stdout)

Covers both targets: the crates linked into them, from cargo; Rust's standard library, from
the toolchain's own notices and scripts/notices/; and wasi-libc with libunwind, from
scripts/notices/. Fails when a crate has no licence text. Identical texts are written once. Used by scripts/release.sh.
"""

import html
import json
import os
import re
import subprocess
import sys

TARGETS = {"aarch64-apple-darwin": "macOS", "wasm32-wasip1-threads": "waos"}
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
# rig's own author's crates, which carry no licence file: rig's LICENSE holds for them.
OWN_SOURCE = "git+ssh://git@github.com/karlll/waos.git"
# Crates of the standard library published without a licence file: the texts, from the
# toolchain, of the licence they state (Apache-2.0 WITH LLVM-exception).
STD_WITHOUT_FILE = {"wasip1": ("Apache-2.0.txt", "LLVM-exception.txt")}

# Parts of the standard library that its own notice covers.
STD_IN_TREE = {"alloc", "core", "panic_abort", "panic_unwind", "proc_macro", "profiler_builtins",
               "rustc_std_workspace_alloc", "rustc_std_workspace_core",
               "rustc_std_workspace_std", "std", "std_detect", "sysroot", "test", "unwind"}


def run(*args):
    return subprocess.run(args, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def linked_crates():
    """(name, version) -> the builds it is linked into."""
    crates = {}
    for target, label in TARGETS.items():
        tree = run("cargo", "tree", "--locked", "-e", "normal,no-proc-macro",
                   "--target", target, "--prefix", "none", "-f", "{p}")
        for line in tree.splitlines():
            if line.strip():
                name, version = line.split()[:2]
                crates.setdefault((name, version.lstrip("v")), set()).add(label)
    return crates


def licence_files(directory):
    found = []
    for base, dirs, files in os.walk(directory):
        dirs.sort()
        found += [os.path.join(base, f) for f in sorted(files) if LICENCE_FILE.match(f)]
    return found


def crate_entries():
    crates = linked_crates()
    entries = []
    for p in json.loads(run("cargo", "metadata", "--locked", "--format-version", "1"))["packages"]:
        labels = crates.pop((p["name"], p["version"]), None)
        if labels is None or p["name"] == "rig":
            continue
        directory = os.path.dirname(p["manifest_path"])
        texts = [(os.path.relpath(f, directory), read(f)) for f in licence_files(directory)]
        if (p["source"] or "").startswith(OWN_SOURCE):
            texts.insert(0, ("LICENSE of rig", read(os.path.join(ROOT, "LICENSE"))))
        if not texts:
            sys.exit(f"third-party-notices: {p['name']} {p['version']} has no licence file")
        about = [f"Licence: {p['license'] or 'see below'}", f"In: {', '.join(sorted(labels))}"]
        if p["repository"]:
            about.append(f"Source: {p['repository']}")
        entries.append((f"{p['name']} {p['version']}", about, texts))
    if crates:
        sys.exit(f"third-party-notices: not in cargo metadata: {sorted(crates)}")
    return entries


def plain(fragment):
    text = html.unescape(re.sub(r"<[^>]*>", "", fragment))
    return re.sub(r"\n\s*\n+", "\n\n", "\n".join(l.strip() for l in text.splitlines())).strip()


def std_entries():
    """The standard library, and those of its dependencies that the toolchain ships for the
    targets. Its notices also list crates that are only used to build or test it."""
    sysroot = run("rustc", "--print", "sysroot").strip()
    shipped = set()
    for target in TARGETS:
        for f in os.listdir(os.path.join(sysroot, "lib/rustlib", target, "lib")):
            m = re.match(r"lib(.+)-[0-9a-f]+\.rlib$", f)
            if m:
                shipped.add(m.group(1))
    path = os.path.join(sysroot, "share/doc/rust/COPYRIGHT-library.html")
    if not os.path.exists(path):
        sys.exit(f"third-party-notices: {path} not found (rustup component add rust-docs)")
    page = read(path)
    in_tree, separator, rest = page.partition('<h2 id="out-of-tree-dependencies">')
    start = in_tree.find('<h2 id="short-version">')
    if not separator or start < 0:
        sys.exit(f"third-party-notices: {path} has a new layout")
    licences = os.path.join(sysroot, "share/doc/rust/licenses")
    texts = [("COPYRIGHT-library", plain(in_tree[start:]))]
    texts += [(f, read(os.path.join(licences, f)))
              for f in ("Apache-2.0.txt", "MIT.txt", "Unicode-3.0.txt")]
    entries = [("Rust standard library", [run("rustc", "--version").strip()], texts)]
    found = set()
    for part in rest.split("<h3>")[1:]:
        title = plain(part.partition("</h3>")[0]).split()[-1]
        name, version = re.match(r"(.+?)-(\d.*)$", title).groups()
        if name.replace("-", "_") not in shipped:
            continue
        found.add(name.replace("-", "_"))
        texts = [(plain(n), html.unescape(t).strip("\n")) for n, t in re.findall(
            r"<summary>(.*?)</summary>\s*<pre>(.*?)</pre>", part, re.S)]
        if not texts:
            texts = [(f, read(os.path.join(licences, f))) for f in STD_WITHOUT_FILE.get(name, ())]
        licence = re.search(r"<b>License:</b>(.*?)</p>", part, re.S)
        if not texts or not licence:
            sys.exit(f"third-party-notices: no licence text for the standard library's {title}")
        entries.append((f"{name} {version} (standard library)",
                        [f"Licence: {plain(licence.group(1))}"], texts))
    # The toolchain's notices leave some shipped crates out: their texts are kept by hand.
    for name in sorted(shipped - found - STD_IN_TREE):
        kept = os.path.join(ROOT, "scripts/notices", f"{name}.txt")
        if not os.path.exists(kept):
            sys.exit(f"third-party-notices: no licence text for the standard library's {name}")
        entries.append((f"{name} (standard library)", [], [("notices", read(kept))]))
    return entries


def main():
    entries = crate_entries() + std_entries()
    entries.append(("wasi-libc and LLVM libunwind", ["In: waos (from the Rust toolchain)"],
                    [("notices", read(os.path.join(ROOT, "scripts/notices/wasi-libc.txt")))]))
    out = ["Third-party notices for rig", "",
           "rig's published binaries contain the software below, under the licences given. A",
           "text that was already printed is referred to by its number.", ""]
    numbers = {}
    for title, about, texts in entries:
        out += ["=" * 80, title, *about, "=" * 80, ""]
        for name, text in texts:
            key = " ".join(text.split())
            if key in numbers:
                out += [f"{name}: text [{numbers[key]}] above", ""]
                continue
            numbers[key] = len(numbers) + 1
            out += [f"{name}: text [{numbers[key]}]", "", text.strip("\n"), ""]
    data = "\n".join(out)
    if len(sys.argv) > 1:
        with open(sys.argv[1], "w", encoding="utf-8") as f:
            f.write(data)
        print(f"third-party-notices: {len(entries)} entries, {len(numbers)} texts")
    else:
        sys.stdout.write(data)


main()
