#!/usr/bin/env bash
# Builds the example mods (mods/) and puts them in their packs (packs/), where
# they're checked in as built: who takes a pack needn't build anything, and the
# tests run what players get. Run it after changing a mod, or crates/mod.
set -euo pipefail
cd "$(dirname "$0")/../mods"
# (Nothing of whose computer it was goes into what's built.)
here=$(cd .. && pwd)
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS="-C link-arg=--import-memory \
  --remap-path-prefix=$here=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo \
  --remap-path-prefix=$(rustc --print sysroot)=rust"
cargo build --release
for m in king tower vault; do
  install -m 644 "target/wasm32-unknown-unknown/release/$m.wasm" "../packs/$m/$m.wasm"
done
ls -l ../packs/*/*.wasm
