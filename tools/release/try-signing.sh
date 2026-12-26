#!/usr/bin/env bash
# Put the last release's files where tools/release/build.sh leaves a new one's,
# so signing can be tried without building: for .forgejo/workflows/signing.yml.
#   nix develop .#finish -c tools/release/try-signing.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
out=target/release-files web=target/release-work/web
rm -rf "$out" "$web"; mkdir -p "$out" "$web"
api=https://git.foxden.network/api/v1/repos/FoxDen/Brickstead/releases/latest
release=$(curl -fsS "$api")
get() { # ENDING FILE
  curl -fsSL -o "$2" "$(jq -er --arg ending "$1" \
    '[.assets[] | select(.name | endswith($ending))][0].browser_download_url' <<<"$release")"
}
get .exe "$out/Brickstead.exe"
get .AppImage "$out/Brickstead-x86_64.AppImage"
echo '<!DOCTYPE html><title>Trying to sign</title>' > "$web/index.html"
