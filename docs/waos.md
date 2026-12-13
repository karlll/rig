# Writing a Rust program that builds for macOS and for waos

*For agents working in a repository outside waos. Based on the agent-harness spike of 2026-12-02 (waos v0.5.5): one crate, one HTTP call, built natively and for waos, checked both ways.*

Copy this file into the other repository (for example as `docs/waos.md`, linked from its `CLAUDE.md` or `AGENTS.md`). The repository then builds one program for two targets:

- **macOS (native):** `cargo build`, `cargo run`, `cargo test`.
- **waos:** `cargo waos`, which produces a `.wasm` file that waos runs as a program.

## 1. What waos runs

waos is an operating system in the browser. A waos program is a WebAssembly module for the Rust target `wasm32-wasip1-threads`, and the loader checks it:

| The module may import | From |
|---|---|
| `env.memory`, a **shared** memory | The target does this by itself. Without it (`wasm32-wasip1`, no `-threads`), waos refuses the program with `ENOEXEC` |
| `wasi_snapshot_preview1.*` | Rust `std`. waos implements all of WASI preview 1: files, args, env, clocks, random, stdio, `poll_oneoff` |
| `wasi.thread-spawn` | `std::thread`, which works in waos |
| `waos_v0.*` | The `waos` crate: processes, pipes, the terminal, signals, windows, the network, downloads |

An import from any other module is refused. So the waos build may use plain `std` and the `waos` crate, and nothing that needs another host. A `waos_v0` call that the running waos does not know returns `ENOSYS` instead of failing to load.

**Not available through `std` on this target, and what to use instead:**

| `std` feature | In waos |
|---|---|
| Sockets, `std::net`, any HTTP client crate | `waos::net` (HTTP over the browser's `fetch`, and WebSockets) |
| `std::process::Command` | `waos::Command` |
| Signals | `waos::signal` |

**The file system through `std`, as checked in rig's M1 (2026-12-09):** `std::env::current_dir`
works; `fs::rename` replaces an existing file; symlinks exist (`ln -s` in the shell,
`fs::symlink_metadata` and `fs::read_link` from Rust). Permission bits are not enforced:
`ls -l` shows every file `r-x` and every directory `dr-xr-xr-x`, and they are still
writable. A model reading `ls -l` may take them for read-only.

## 2. Project layout

Put everything that is plain `std` in a shared core, and the few non-WASI operations behind one trait with one implementation per target. Only the waos implementation depends on the `waos` crate.

```
Cargo.toml
rust-toolchain.toml
.cargo/config.toml
src/
  main.rs            # arguments, then calls the core
  core.rs            # pure std: logic, data formats, parsing; unit-tested natively
  platform/
    mod.rs           # trait Platform + the cfg switch
    native.rs        # macOS: ureq, std::process, …
    waos_impl.rs     # waos: waos::net, waos::Command, …
```

```rust
// src/platform/mod.rs
use std::io;

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Every operation that WASI preview 1 lacks goes here, and nowhere else.
pub trait Platform {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<Reply>;
}

#[cfg(not(target_os = "wasi"))]
mod native;
#[cfg(not(target_os = "wasi"))]
pub use native::Native as Host;

#[cfg(target_os = "wasi")]
mod waos_impl;
#[cfg(target_os = "wasi")]
pub use waos_impl::Waos as Host;
```

Choose with `cfg(target_os = "wasi")`. Don't use a Cargo feature for this: the target already says which build it is, and a feature can be forgotten.

## 3. The four configuration files

**`rust-toolchain.toml`**: the same toolchain as waos, with the wasm target installed:

```toml
[toolchain]
channel = "1.99.0"
targets = ["wasm32-wasip1-threads"]
```

**`Cargo.toml`**: shared dependencies, and one table per target:

```toml
[package]
name = "myapp"
version = "0.1.0"
edition = "2024"

[dependencies]                                        # both targets: pure Rust only
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[target.'cfg(not(target_os = "wasi"))'.dependencies]  # macOS only
ureq = "3"

[target.'cfg(target_os = "wasi")'.dependencies]       # waos only
waos = { git = "ssh://git@github.com/karlll/waos.git", tag = "v0.5.5" }

[profile.release]
panic = "abort"
opt-level = "s"
lto = true
```

**`.cargo/config.toml`**:

```toml
# No [build] target: a plain `cargo build` / `cargo run` / `cargo test` is macOS.

[target.wasm32-wasip1-threads]
# Let the binary's memory grow to 4 GiB, so that waos's own limit (1 GiB) is the only one.
rustflags = ["-C", "link-arg=--max-memory=4294967296"]

[alias]
waos = "build --release --target wasm32-wasip1-threads"

[net]
git-fetch-with-cli = true   # the waos repository is private: let git use your SSH agent
```

**The `waos` dependency.** The repository is private, so use one of these:

- **A git dependency over SSH, pinned to a release tag:** `git = "ssh://git@github.com/karlll/waos.git", tag = "vX.Y.Z"`. It needs `git-fetch-with-cli` (above) and an SSH key with access.
- **A path dependency** while working on both repositories side by side: `waos = { path = "../waos/waos" }`.

The `waos` crate has no stability promise of its own: it changes with waos. Pin a tag and upgrade on purpose. The ABI under it is append-only, so an older binary keeps working on a newer waos.

## 4. Rules for the code

1. **The core is plain `std`.** No sockets, no `std::process`, no async runtime (tokio and the like do not build for this target). Pure-Rust crates such as `serde` and `serde_json` are fine.
2. **Native-only crates go in the `cfg(not(target_os = "wasi"))` table**: HTTP clients, TLS, anything that opens sockets or spawns processes. Any one of them in `[dependencies]` breaks the waos build.
3. **The waos implementation stays thin.** It can only be tested in waos, so keep the logic in the core.
4. **Call `waos::link_startup()` in the waos build** (in `waos_impl.rs`, or at the top of `main` under `cfg`). Otherwise the program starts in `/` instead of the shell's working directory. It costs nothing.
   **A program that catches a signal must not call `std::thread::sleep`** on a thread that can
   take it: wasi-libc reports the interrupted sleep as `ENOTSUP`, and `std` panics on anything
   but `EINTR` (waos card #110). Use `waos::poll::poll(&mut [], Some(d))`, which returns early
   with `EINTR`. A handler runs only when a thread returns from a system call, so wait in short
   naps and not on a channel or a lock. rig's `platform::pause` and `wait_for` do both.
5. **The network from waos is the browser's `fetch`:**
   - CORS applies. A server that does not allow the page's origin fails the same way as one that is down: `ECONNREFUSED`, which `std` shows as `ConnectionRefused`.
   - For the Anthropic API, send `anthropic-dangerous-direct-browser-access: true`. It is harmless from the native build, so send it from both.
6. **The file system:** `/tmp` lives in memory and is gone after a reload; `/home` persists in the browser. Use absolute paths, or paths given as arguments. `HOME` is `/home`, so what a program keeps under `$HOME` survives a reload: rig's sessions live in `/home/.local/state/rig/sessions/` (D27).
7. **Environment variables work.** The waos shell has no `VAR=value command` yet (waos task #104), so set them with `export VAR=value` first.

The spike's HTTP call, as an example of the two implementations:

```rust
// src/platform/native.rs
use std::io;
use super::{Platform, Reply};

pub struct Native;

impl Platform for Native {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<Reply> {
        let mut req = ureq::post(url).config().http_status_as_error(false).build();
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut resp = req.send(body).map_err(io::Error::other)?;
        let status = resp.status().as_u16();
        let body = resp.body_mut().read_to_vec().map_err(io::Error::other)?;
        Ok(Reply { status, body })
    }
}
```

```rust
// src/platform/waos_impl.rs
use std::io::{self, Read};
use waos::net::HttpRequest;
use super::{Platform, Reply};

pub struct Waos;

impl Platform for Waos {
    fn post(&self, url: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<Reply> {
        waos::link_startup();
        let mut req = HttpRequest::new("POST", url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let mut resp = req.body(body.to_vec()).send()?;
        let mut out = Vec::new();
        resp.read_to_end(&mut out)?;
        Ok(Reply { status: resp.status, body: out })
    }
}
```

## 5. Build and check

```sh
cargo test                 # the core, natively
cargo run -- <args>        # the macOS build
cargo waos                 # target/wasm32-wasip1-threads/release/<name>.wasm
```

**Check the waos binary's imports** (needs `wasm-tools`: `brew install wasm-tools`):

```sh
wasm-tools print target/wasm32-wasip1-threads/release/myapp.wasm | grep '(import' | sed 's/(func.*//' | sort -u
```

- **Expected:** `env.memory` marked `shared`, and only the modules `wasi_snapshot_preview1`, `waos_v0` and (with threads) `wasi`.
- **Anything else** means a dependency pulled in something waos will refuse.

In rig, both checks are scripts and part of the standard gates:

```sh
scripts/check-waos-imports.sh   # the check above
scripts/check-waos-size.sh      # rig.wasm at most 512 KiB (524 288 bytes, D24)
```

Each takes the module as an optional argument (default
`target/wasm32-wasip1-threads/release/rig.wasm`) and exits 1 when the check fails, 2 when
the file is missing. The size check prints the size and what is left of the budget.

**Don't use wasmtime to run the waos build.** It refuses `waos_v0` imports. Native on macOS plus the real program in waos is the pair to test.

## 6. Running it in waos

1. Open waos (the dev server `cd host && npm run dev` in the waos repository → http://localhost:5173/, or the hosted site).
2. Drop the `.wasm` file on the page, or use **Upload files…** in the gear menu at the right of the status line. It lands in `/home/uploads/`.
3. Install it under a command name. `~/.local/bin` (`/home/.local/bin`) is first on `PATH` and survives reloads:
   ```sh
   mkdir -p /home/.local/bin
   mv /home/uploads/myapp.wasm /home/.local/bin/myapp
   ```
4. Run `myapp <args>`.
5. To get a file back out, run `download FILE`: the page offers it with a Save button.

## 7. Checklist

- [ ] `rust-toolchain.toml` names the waos toolchain and `wasm32-wasip1-threads`.
- [ ] `.cargo/config.toml` has the `--max-memory` rustflags, the `waos` alias and no default target.
- [ ] Native-only crates are under `cfg(not(target_os = "wasi"))`, and `waos` under `cfg(target_os = "wasi")`.
- [ ] Everything outside WASI preview 1 goes through the platform trait.
- [ ] The waos build calls `waos::link_startup()`.
- [ ] `cargo test` and `cargo waos` both pass, the import check shows only the allowed modules, and the size check passes.
- [ ] Network calls tolerate CORS: the server allows the page's origin, or the request sends the header it needs.
