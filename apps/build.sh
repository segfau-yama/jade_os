#!/bin/bash
# Build the component apps/<app> to <output> (default: build/<app>.wasm).
# Usage: build.sh <app> [output]
# Needs the rust target wasm32-unknown-unknown and wasm-tools (cargo install wasm-tools).
# Why not wasm32-wasip2: its std imports wasi:*@0.2 even when unused, which jade-runtime rejects.
set -euo pipefail

dir=$(cd "$(dirname "$0")" && pwd)
app=${1:?usage: build.sh <app> [output]}
out=${2:-$dir/../build/$app.wasm}
cargo build --release --manifest-path "$dir/$app/Cargo.toml" --target wasm32-unknown-unknown
mkdir -p "$(dirname "$out")"
wasm-tools component new "$dir/$app/target/wasm32-unknown-unknown/release/${app//-/_}.wasm" -o "$out"
