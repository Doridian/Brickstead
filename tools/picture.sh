#!/usr/bin/env bash
# A picture of the native game, drawn off screen (needs Nix, for Xvfb).
# usage: tools/picture.sh OUT.png [WIDTH HEIGHT] [NAME=VALUE...]
#   e.g. tools/picture.sh sea.png 1280 720 BRICKSTEAD_SEED=55 BRICKSTEAD_DAY=0.5
# GAME is the program to run (default: the release build). Its log goes to
# OUT.png.log.
set -euo pipefail
out=$(realpath -m "$1"); shift
size=(1280 720)
if [[ ${1:-} =~ ^[0-9]+$ ]]; then size=("$1" "$2"); shift 2; fi
root=$(cd "$(dirname "$0")/.." && pwd)
game=${GAME:-${CARGO_TARGET_DIR:-$root/target}/release/brickstead}
saves=$(mktemp -d); trap 'rm -rf "$saves"' EXIT
# The window takes the size of the screen, once it's there.
export PICTURE_SIZE="${size[*]}"
# shellcheck disable=SC2016
nix develop "$root" -c nix shell --inputs-from "$root" nixpkgs#xvfb-run nixpkgs#xdotool -c \
  env -u WAYLAND_DISPLAY MESA_VK_WSI_DEBUG=sw BRICKSTEAD_SAVES="$saves" \
  BRICKSTEAD_SCREENSHOT="$out" "$@" \
  xvfb-run -a -s "-screen 0 ${size[0]}x${size[1]}x24" bash -c '
    timeout 90 "$0" & game=$!
    sleep 1.2
    xdotool windowsize $(xdotool search --onlyvisible --name . | tail -1) $PICTURE_SIZE || true
    wait $game' "$game" >"$out.log" 2>&1 || true
grep -E -A14 'panicked|ERROR' "$out.log" | head -30 || true
[ -s "$out" ] || { echo "no picture; see $out.log"; exit 1; }
