#!/usr/bin/env bash
# Build all that a release has, on x86-64 Linux, for .forgejo/workflows/release.yml:
#   nix develop .#release -c tools/release/build.sh [MASTER]
# leaves in target/release-files the browser build, the game for Windows, macOS
# and Linux, the servers, and release.json, which tells flake.nix what they are.
# The game uses the master server at MASTER.
set -euo pipefail
cd "$(dirname "$0")/../.."
here=tools/release
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
url="https://git.foxden.network/FoxDen/SuperBrick/releases/download/v$version"
export SUPERBRICK_MASTER="${1:-https://bricks.doridian.net}" SUPERBRICK_RELEASE="$version"
export CARGO_PROFILE_RELEASE_STRIP=symbols
target="${CARGO_TARGET_DIR:-$PWD/target}"
out="$PWD/target/release-files" work="$PWD/target/release-work"
rm -rf "$out" "$work"
mkdir -p "$out" "$work"

rustup target add x86_64-pc-windows-gnu {aarch64,x86_64}-apple-darwin \
  x86_64-unknown-linux-{gnu,musl}
fill() { sed "s|@VERSION@|$version|g; s|@URL@|$url|g" "$1"; }
# The same files make the same archive.
pack() { tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$1" -cJf "$2" .; }

icon() { rsvg-convert -w "$1" -h "$1" web/icon.svg -o "$work/icon-$1.png"; }
for size in 16 32 48 128 256 512; do icon "$size"; done

echo "== browser"
web/build.sh
mkdir "$work/web"
cp -r web/{index.html,icon.svg,main.js,worker.js,pkg} "$work/web/"
fill $here/download.html > "$work/web/download.html"
# Beside each file, for the server to send instead.
find "$work/web" -type f -size +1k -exec brotli --best --keep {} +
pack "$work/web" "$out/superbrick-web-$version.tar.xz"

echo "== servers"
for name in superbrick-server superbrick-master; do
  cargo zigbuild --release --locked -p "$name" --target x86_64-unknown-linux-musl
  mkdir -p "$work/$name/bin"
  cp "$target/x86_64-unknown-linux-musl/release/$name" "$work/$name/bin/"
  pack "$work/$name" "$out/$name-$version-x86_64-linux.tar.xz"
done

echo "== Linux"
# Runs with glibc 2.31 and later. ALSA and udev, linked from Nix, want a later
# one, but it's the player's own that are used.
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-Wl,--allow-shlib-undefined" \
  cargo zigbuild --release --locked -p superbrick-client --bin superbrick \
  --target x86_64-unknown-linux-gnu.2.31
app="$work/AppDir"
mkdir "$app"
cp "$target/x86_64-unknown-linux-gnu/release/superbrick" "$app/AppRun"
cp "$work/icon-256.png" "$app/superbrick.png"
ln -s superbrick.png "$app/.DirIcon"
cp $here/superbrick.desktop "$app/"
mksquashfs "$app" "$work/app.squashfs" -root-owned -noappend -comp zstd -quiet
image="$out/SuperBrick-$version-x86_64.AppImage"
cat "$APPIMAGE_RUNTIME" "$work/app.squashfs" > "$image"
chmod +x "$image"

echo "== Windows"
icotool -c -o "$work/icon.ico" "$work"/icon-{16,32,48,256}.png
echo "1 ICON \"$work/icon.ico\"" | x86_64-w64-mingw32-windres -O coff -o "$work/icon.o"
CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
CFLAGS_x86_64_pc_windows_gnu="-I$MINGW_PTHREADS/include" \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=$MINGW_PTHREADS/lib -C link-arg=$work/icon.o" \
  cargo build --release --locked -p superbrick-client --bin superbrick \
  --target x86_64-pc-windows-gnu
cp "$target/x86_64-pc-windows-gnu/release/superbrick.exe" "$out/SuperBrick-$version.exe"

echo "== macOS"
export SDKROOT="$MACOS_SDK" MACOSX_DEPLOYMENT_TARGET=11.0
for arch in aarch64 x86_64; do
  to="--target=${arch/aarch64/arm64}-apple-macos11"
  up="CARGO_TARGET_${arch^^}_APPLE_DARWIN"
  env "CC_${arch}_apple_darwin=$CLANG" "AR_${arch}_apple_darwin=llvm-ar" \
    "CFLAGS_${arch}_apple_darwin=$to -isysroot $SDKROOT" "${up}_LINKER=$CLANG" \
    "${up}_RUSTFLAGS=-C link-arg=$to -C link-arg=-isysroot -C link-arg=$SDKROOT -C link-arg=-fuse-ld=lld" \
    cargo build --release --locked -p superbrick-client --bin superbrick \
    --target "$arch-apple-darwin"
done
app="$work/SuperBrick.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
llvm-lipo -create -output "$app/Contents/MacOS/superbrick" \
  "$target"/{aarch64,x86_64}-apple-darwin/release/superbrick
png2icns "$app/Contents/Resources/superbrick.icns" "$work"/icon-{16,32,48,128,256,512}.png
fill $here/Info.plist > "$app/Contents/Info.plist"
# By nobody in particular, but Apple's processors run nothing unsigned.
rcodesign sign "$app"
(cd "$work" && zip -qr -X "$out/SuperBrick-$version-macos.zip" SuperBrick.app)

(cd "$out" && sha256sum -- *) | jq -Rn --arg url "$url" \
  '{url: $url, files: [inputs | split("  ") | {(.[1]): .[0]}] | add}' > "$work/release.json"
mv "$work/release.json" "$out/"
ls -l "$out"
