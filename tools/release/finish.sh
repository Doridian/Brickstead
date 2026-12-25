#!/usr/bin/env bash
# Finish what tools/release/build.sh built: sign it, say on the website what's
# newest, and put it all in target/release-files, with release.json, which
# tells flake.nix what they are.
#   nix develop .#finish -c tools/release/finish.sh
# In the release workflow it's signed through Azure (azure.sh). Elsewhere it
# isn't, and then the game takes no such update, unless SUPERBRICK_SIGN_WITH is
# a private key's file, for a game built to trust that (SUPERBRICK_UPDATE_KEY).
# The files are to be at URL (or else in the version's release):
#   tools/release/finish.sh [URL]
set -euo pipefail
cd "$(dirname "$0")/../.."
source tools/release/azure.sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
url="${1:-https://git.foxden.network/FoxDen/SuperBrick/releases/download/v$version}"
out="$PWD/target/release-files" work="$PWD/target/release-work"
# The same files make the same archive.
pack() { tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$1" -cJf "$2" .; }

sign_update() {
  if [ -n "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" ]; then
    azure_sign_update
  elif [ -n "${SUPERBRICK_SIGN_WITH:-}" ]; then
    # (OpenSSL has r and s in a form of its own.)
    openssl dgst -sha256 -sign "$SUPERBRICK_SIGN_WITH" | openssl asn1parse -inform DER |
      sed -n 's/.*INTEGER *://p' | while read -r n; do printf '%064s' "$n" | tr ' ' 0; done
  fi
}

# Whether a game takes the release $1 with the signature $2.
is_ours() {
  local at key keys
  at=$(mktemp -d)
  printf 'superbrick release\n%s' "$1" > "$at/text"
  printf 'asn1=SEQUENCE:s\n[s]\nr=INTEGER:0x%s\ns=INTEGER:0x%s\n' "${2:0:64}" "${2:64}" |
    openssl asn1parse -genconf /dev/stdin -noout -out "$at/signature"
  keys=${SUPERBRICK_UPDATE_KEY:-$(grep -oE '"04[0-9a-f]{128}"' crates/client/src/update/release.rs | tr -d '"')}
  for key in $keys; do
    # (What comes before a P-256 point in a public key's file.)
    printf %s "3059301306072a8648ce3d020106082a8648ce3d030107034200$key" | xxd -r -p > "$at/key"
    if openssl dgst -sha256 -verify "$at/key" -keyform DER -signature "$at/signature" "$at/text" >/dev/null 2>&1; then
      rm -r "$at"
      return
    fi
  done
  rm -r "$at"
  return 1
}

if [ -n "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" ]; then
  echo "== signing for Windows"
  azure_sign_windows "$out/SuperBrick.exe"
fi

echo "== what's newest"
file() {
  jq -n --arg url "$url/$1" --arg sha256 "$(sha256sum "$out/$1" | cut -d' ' -f1)" \
    --argjson size "$(stat -c %s "$out/$1")" '{url: $url, size: $size, sha256: $sha256}'
}
release=$(jq -cn --arg version "$version" --argjson windows "$(file SuperBrick.exe)" \
  --argjson linux "$(file SuperBrick-x86_64.AppImage)" \
  '{version: $version, files: {windows: $windows, linux: $linux}}')
signature=$(printf 'superbrick release\n%s' "$release" | sign_update)
if [ -n "$signature" ]; then
  [[ "$signature" =~ ^[0-9a-fA-F]{128}$ ]] || { echo "that's no signature: $signature" >&2; exit 1; }
  is_ours "$release" "${signature,,}" || {
    echo "no key in crates/client/src/update/release.rs made that: no game would take it" >&2
    exit 1
  }
  jq -n --arg release "$release" --arg signature "${signature,,}" \
    '{release: $release, signature: $signature}' > "$work/web/update.json"
else
  echo "(not signed: no update.json)"
fi

echo "== website"
# Beside each file, for the server to send instead.
find "$work/web" -type f ! -name '*.webp' ! -name '*.ogg' ! -name '*.br' -size +1k \
  -exec brotli --best --keep --force {} +
pack "$work/web" "$out/superbrick-web-$version.tar.xz"

(cd "$out" && rm -f release.json && sha256sum -- *) | jq -Rn --arg url "$url" \
  '{url: $url, files: [inputs | split("  ") | {(.[1]): .[0]}] | add}' > "$work/release.json"
mv "$work/release.json" "$out/"
ls -l "$out"
