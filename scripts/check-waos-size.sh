#!/bin/sh
# Check that the waos build stays within its size budget (D24, docs/waos.md § 5):
# at most 512 KiB (524 288 bytes).
# Usage: scripts/check-waos-size.sh [module.wasm]
set -eu

wasm="${1:-target/wasm32-wasip1-threads/release/rig.wasm}"
limit=524288

if [ ! -f "$wasm" ]; then
    echo "check-waos-size: $wasm not found (run cargo waos first)" >&2
    exit 2
fi

size=$(wc -c <"$wasm" | tr -d ' ')

if [ "$size" -gt "$limit" ]; then
    echo "check-waos-size: $wasm is $size bytes, over the limit of $limit (512 KiB, D24)" >&2
    exit 1
fi
echo "check-waos-size: ok ($size of $limit bytes, $((limit - size)) left)"
