#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")"
export RUSTFLAGS="--remap-path-prefix=$HOME=/builder"
cargo build --locked --target wasm32-unknown-unknown --release --target-dir target
cp target/wasm32-unknown-unknown/release/pagesprout.wasm demo/
node test-web.mjs
