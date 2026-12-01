#!/bin/bash
# Build the hello component to <output> (default: build/hello.wasm).
# Needs the rust target wasm32-unknown-unknown and wasm-tools (cargo install wasm-tools).
# Why not wasm32-wasip2: its std imports wasi:*@0.2 even when unused, which jade-runtime rejects.
set -euo pipefail

dir=$(cd "$(dirname "$0")" && pwd)
out=${1:-$dir/../../build/hello.wasm}
cargo build --release --manifest-path "$dir/Cargo.toml" --target wasm32-unknown-unknown
mkdir -p "$(dirname "$out")"
wasm-tools component new "$dir/target/wasm32-unknown-unknown/release/hello.wasm" -o "$out"
