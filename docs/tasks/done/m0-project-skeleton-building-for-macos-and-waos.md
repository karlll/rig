---
id: "4c4bf1ee-6739-45e4-831a-edddaca043dd"
number: 1
title: "M0: project skeleton building for macOS and waos"
createdAt: "2026-12-05T23:39:37.829477Z"
updatedAt: "2026-12-06T16:08:23.082441Z"
assignees:
- "Claude Code"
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

- [x] `cargo build`, `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` pass.
- [x] `cargo waos` produces `target/wasm32-wasip1-threads/release/rig.wasm`.
- [x] `scripts/check-waos-imports.sh` passes, and fails when given a module that imports something else (checked once by hand with a plain `wasm32-wasip1` build; noted in the card).
- [x] A native test of `Host::post` against a local `std::net` listener: a 200 with a body over `max_body` comes back with `truncated = true` and `max_body` bytes; a listener that never answers gives `TimedOut` within `timeout + 1 s`.

## Implementation notes

- Files: `rust-toolchain.toml`, `.cargo/config.toml`, `Cargo.toml`, `Cargo.lock`, `.gitignore`, `src/lib.rs`, `src/main.rs`, `src/platform/{mod,native,waos_impl}.rs`, `scripts/check-waos-imports.sh`, `tests/platform_native.rs`.
- `platform::read_capped` (shared by both `post`s) reads `max_body + 1` bytes, so a body of exactly `max_body` is not marked truncated. Native `post` maps `ureq::Error::Timeout` to `io::ErrorKind::TimedOut`.
- Tests: `read_capped_keeps_exactly_max` (unit); `post_truncates_a_body_over_max_body` (10 000 bytes, cap 1 000, also reads `retry-after`), `post_keeps_a_body_of_exactly_max_body_and_any_status` (503 is a `Reply`, not an error), `post_times_out_when_the_server_never_answers` (0.5 s timeout → `TimedOut` in ~0.5 s).
- Import check by hand, 2026-12-06: `rig.wasm` (53 928 bytes) → ok, modules `env waos_v0 wasi_snapshot_preview1` (no `wasi` yet: nothing on the path from `main` spawns a thread). A plain `wasm32-wasip1` build → exit 1, "env must import exactly one shared memory". A hand-made module importing `foo.bar` → exit 1, "forbidden import module: foo".
- Also lint the waos target: `cargo clippy --release --target wasm32-wasip1-threads -- -D warnings` (the native clippy never compiles `waos_impl.rs`). It passes.
- waos `post` (thread + `recv_timeout`) builds and lints but can only run in waos: first exercised in T10's hand check.
- ureq 3's default TLS (rustls with aws-lc-rs) compiles `aws-lc-sys`, which needs cmake and a C compiler: native build only.
- Fetching the waos git dependency needs an SSH key GitHub accepts for `karlll` (here: the 1Password "Github" key).