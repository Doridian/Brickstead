#!/usr/bin/env bash
# Build the browser client into web/pkg. Serve web/ with `web/serve.py`, or
# any server that sends the headers it does. Needs a WebGPU-capable browser.
#
# Its threads share memory, for which the standard library has to be built
# anew, and only nightly Rust does that. (All else is built with stable.)
set -euo pipefail
cd "$(dirname "$0")/.."

cargo=(cargo)
# (Nix, without rustup, has stable's do it: flake.nix.)
if command -v rustup >/dev/null; then
  nightly=nightly-2026-12-21
  cargo=(cargo "+$nightly")
  rustup toolchain list | grep -q "^$nightly" ||
    rustup toolchain install "$nightly" --profile minimal \
      --component rust-src --target wasm32-unknown-unknown
fi

profile="${1:-release}"
# Shared memory of up to 4 GB, and what a thread needs to set itself up.
# (Without simd128: with it, meshing takes 5% longer and nothing is quicker.)
flags=(-C target-feature=+atomics,+bulk-memory)
for arg in --shared-memory --import-memory --max-memory=4294967296 \
  --export=__wasm_init_tls --export=__tls_size --export=__tls_align \
  --export=__tls_base --export=__heap_base; do
  flags+=(-C "link-arg=$arg")
done
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="${flags[*]}" \
  "${cargo[@]}" build -p brickstead-client --lib \
  --target wasm32-unknown-unknown --target-dir target/web \
  -Z build-std=std,panic_abort --profile "$profile"

dir="$profile"
[[ "$profile" == "dev" ]] && dir="debug"
rm -rf web/pkg
wasm-bindgen --target web --no-typescript --out-dir web/pkg \
  "target/web/wasm32-unknown-unknown/$dir/brickstead_client.wasm"
if [[ "$profile" != "dev" ]] && command -v wasm-opt >/dev/null; then
  # A quarter smaller, so quicker to get and to compile.
  wasm="web/pkg/brickstead_client_bg.wasm"
  # (With what Rust uses, not all there is: browsers don't have all yet.)
  uses=(threads bulk-memory bulk-memory-opt mutable-globals sign-ext
    nontrapping-float-to-int reference-types multivalue)
  wasm-opt -O2 "${uses[@]/#/--enable-}" -o "$wasm.new" "$wasm"
  mv "$wasm.new" "$wasm"
fi
