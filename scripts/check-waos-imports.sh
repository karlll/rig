#!/bin/sh
# Check that the waos build imports only what the waos loader allows (docs/waos.md § 5):
# env.memory (shared), wasi_snapshot_preview1, waos_v0 and optionally wasi.
# Usage: scripts/check-waos-imports.sh [module.wasm]
set -eu

wasm="${1:-target/wasm32-wasip1-threads/release/rig.wasm}"

if ! command -v wasm-tools >/dev/null 2>&1; then
    echo "check-waos-imports: wasm-tools not found (brew install wasm-tools)" >&2
    exit 2
fi
if [ ! -f "$wasm" ]; then
    echo "check-waos-imports: $wasm not found (run cargo waos first)" >&2
    exit 2
fi

imports=$(wasm-tools print "$wasm" | grep '^ *(import ' || true)
fail=0

# Every import module must be on the list.
modules=$(printf '%s\n' "$imports" | sed -n 's/^ *(import "\([^"]*\)".*/\1/p' | sort -u)
for m in $modules; do
    case "$m" in
        env | wasi_snapshot_preview1 | waos_v0 | wasi) ;;
        *)
            echo "check-waos-imports: forbidden import module: $m" >&2
            fail=1
            ;;
    esac
done

# From env, only a shared memory named `memory`.
env_imports=$(printf '%s\n' "$imports" | grep '(import "env" ' || true)
if [ "$(printf '%s\n' "$env_imports" | grep -c .)" -ne 1 ] ||
    ! printf '%s\n' "$env_imports" | grep -q '(import "env" "memory" (memory .* shared'; then
    echo "check-waos-imports: env must import exactly one shared memory, found:" >&2
    if [ -n "$env_imports" ]; then
        printf '%s\n' "$env_imports" | sed 's/^ */  /' >&2
    else
        echo "  (none: a plain wasm32-wasip1 build? waos needs wasm32-wasip1-threads)" >&2
    fi
    fail=1
fi

if [ "$fail" -ne 0 ]; then
    exit 1
fi
echo "check-waos-imports: ok ($(echo $modules))"
