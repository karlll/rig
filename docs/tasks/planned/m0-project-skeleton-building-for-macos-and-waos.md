---
id: "4c4bf1ee-6739-45e4-831a-edddaca043dd"
number: 1
title: "M0: project skeleton building for macOS and waos"
createdAt: "2026-12-05T23:39:37.829477Z"
updatedAt: "2026-12-05T23:39:37.829477Z"
assignees: []
categories:
- "m0"
- "platform"
priority: "high"
order: 1
---

## Overview

Create the crate so that one source builds natively and for waos, with the platform
boundary in place and a check that the waos binary imports only what waos allows.

## Context

Plan: `docs/plans/m0.md`, section T1. Depends on: none.

Design: "Crate and file layout", "The platform boundary". Decisions D1, D6 (`docs/architecture.md` § 6).

What exists already: Nothing exists yet: the repository holds only documentation. `docs/waos.md` §§ 2–5 gives the layout, the four configuration files and the import check this task builds on.

Repository root: `/Users/karl/Projects/rig`. Standard gates: `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, and (from T1 on) `cargo waos` followed by `scripts/check-waos-imports.sh`.

## Requirements

- `rust-toolchain.toml`, `.cargo/config.toml`, `Cargo.toml` as `docs/waos.md` § 3, package
  `rig`, edition 2024, release profile `panic = "abort"`, `opt-level = "s"`, `lto = true`.
  Shared deps: `serde` (derive), `serde_json`. Native: `ureq = "3"`, `libc`. waos:
  `waos = { git = "ssh://git@github.com/karlll/waos.git", tag = "v0.5.5" }`.
- `src/platform/mod.rs`: the `Platform` trait and `HttpLimits`, `Reply`, `RunLimits`,
  `RunOutput` exactly as in the plan's Design; the `cfg(target_os = "wasi")` switch exporting
  `Host`.
- `src/platform/native.rs` and `src/platform/waos_impl.rs`: `post` implemented as in the
  Design (native: `ureq` with `timeout_global` and a capped read; waos: request on a
  thread, `recv_timeout`). `run_shell` returns `io::ErrorKind::Unsupported` until T7.
- `src/lib.rs`, `src/main.rs`: `main` calls `waos::link_startup()` under `cfg`, and for
  now prints `rig: not implemented yet` and exits 2.
- `scripts/check-waos-imports.sh`: runs `wasm-tools print` on
  `target/wasm32-wasip1-threads/release/rig.wasm` and fails unless the import modules are
  exactly `env` (memory, shared), `wasi_snapshot_preview1`, `waos_v0` and optionally `wasi`.
- `.gitignore` with `/target`.
- Out of scope: any model call, tools, the loop.

## Acceptance Criteria

- [ ] `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` pass.
- [ ] `cargo waos` produces `target/wasm32-wasip1-threads/release/rig.wasm`.
- [ ] `scripts/check-waos-imports.sh` passes, and fails when given a module that imports something else (checked once by hand with a plain `wasm32-wasip1` build; noted in the card).
- [ ] A native test of `Host::post` against a local `std::net` listener: a 200 with a body over `max_body` comes back with `truncated = true` and `max_body` bytes; a listener that never answers gives `TimedOut` within `timeout + 1 s`.