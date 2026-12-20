#!/usr/bin/env bash
# Build the browser client into web/pkg. Serve web/ with any static server,
# e.g. `python3 -m http.server -d web`. Needs a WebGPU-capable browser.
set -euo pipefail
cd "$(dirname "$0")/.."

profile="${1:-release}"
cargo build -p superbrick-client --lib --target wasm32-unknown-unknown --profile "$profile"

dir="$profile"
[[ "$profile" == "dev" ]] && dir="debug"
wasm-bindgen --target web --no-typescript --out-dir web/pkg \
  "target/wasm32-unknown-unknown/$dir/superbrick_client.wasm"
