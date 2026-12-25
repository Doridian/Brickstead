#!/usr/bin/env bash
# Sign the last release's .exe and a few words, and throw both away: for
# .forgejo/workflows/signing.yml.
set -euo pipefail
# shellcheck source=tools/release/azure.sh
source "$(dirname "$0")/azure.sh"
try=$(mktemp -d); trap 'rm -rf "$try"' EXIT
api=https://git.foxden.network/api/v1/repos/FoxDen/SuperBrick/releases/latest
curl -fsSL -o "$try/game.exe" "$(curl -fsS "$api" |
  jq -er '[.assets[] | select(.name | endswith(".exe"))][0].browser_download_url')"
azure_sign_windows "$try/game.exe"
osslsigncode verify -in "$try/game.exe" 2>&1 | grep -E 'Subject:|Timestamp time|Issuer *:' | sort -u
signature=$(printf 'superbrick try\n' | azure_sign_update)
[[ "$signature" =~ ^[0-9a-f]{128}$ ]] || { echo "that's no signature: $signature" >&2; exit 1; }
echo "Both keys sign."
