#!/usr/bin/env bash
# Package what a master server runs, for .forgejo/workflows/package.yml:
#   nix develop .#package -c tools/package.sh ORIGIN VERSION
# makes target/superbrick-master-VERSION.tar.xz with the server
# (bin/superbrick-master, static, so it runs on any x86-64 Linux) and the
# browser build (game/, for --game), which uses the master server at ORIGIN.
set -euo pipefail
cd "$(dirname "$0")/.."
origin="$1" version="$2"
name="superbrick-master-$version" target=x86_64-unknown-linux-musl

rustup target add "$target"
cargo build --release --locked -p superbrick-master --target "$target"
SUPERBRICK_MASTER="$origin" web/build.sh

out="target/package/$name"
rm -rf "$out"
mkdir -p "$out/bin" "$out/game"
cp "${CARGO_TARGET_DIR:-target}/$target/release/superbrick-master" "$out/bin/"
strip "$out/bin/superbrick-master"
cp -r web/index.html web/main.js web/worker.js web/pkg "$out/game/"
# Beside each file, for the server to send instead.
find "$out/game" -type f -size +1k -exec brotli --best --keep {} +
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 \
  -C target/package -cJf "target/$name.tar.xz" "$name"
ls -l "target/$name.tar.xz"
