#!/usr/bin/env bash
# All that has to pass before a push. Says only what's wrong, then "ok".
# usage: tools/check.sh [quick]   (quick: without the browser)
set -uo pipefail
cd "$(dirname "$0")/.."
log=$(mktemp -d); trap 'rm -rf "$log"' EXIT
step() { # name command...
  local name=$1; shift
  "$@" >"$log/$name" 2>&1 && return
  echo "== $name"
  grep -E '^error|^test .*FAILED|panicked|^(\S+: )|^(PROTOCOL|GEN_VERSION) |^no ' -A9 "$log/$name" | head -80
  exit 1
}
nix=(nix develop -c)
step format "${nix[@]}" cargo fmt --all --check
step sizes python3 tools/sizes.py
step versions python3 tools/versions.py
step sounds python3 tools/sounds.py --check
step lints "${nix[@]}" cargo clippy --workspace --all-targets -- -D warnings
# (They're a workspace of their own, for another kind of machine.)
step mods "${nix[@]}" bash -c 'cd mods && cargo fmt --check && cargo clippy --release -- -D warnings'
step advisories "${nix[@]}" cargo deny check advisories
step tests "${nix[@]}" cargo test --workspace
if [ "${1:-}" != quick ]; then
  step browser "${nix[@]}" ./web/build.sh
  # A free port, so that two checks at once don't look at each other's build.
  port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("", 0)); print(s.getsockname()[1])')
  python3 web/serve.py "$port" >/dev/null 2>&1 & serve=$!
  sleep 2
  # One with all shaders; and one that draws as little as it can and sets a
  # vehicle down, for the server in the browser to have a job.
  acts='mode=creative&light=1&actions=READY=1,W,ACT=place,W'
  SIZE=500,300 UNTIL="Buggy is done" python3 web/shot.py "http://localhost:$port/play?seed=54&$acts" "$log/profile2" 240 "$log/shot2.png" >"$log/built" 2>&1 & built=$!
  python3 web/shot.py "http://localhost:$port/play?seed=54" "$log/profile" 40 "$log/shot.png" >"$log/web" 2>&1
  wait $built
  kill $serve
  grep -hiE 'error|panic|exception' "$log/web" "$log/built" && exit 1
  grep -q 'joined: seed 54' "$log/web" || { echo "the browser never joined"; tail -5 "$log/web"; exit 1; }
  grep -q 'Buggy is done' "$log/built" || { echo "nothing was built in the browser"; tail -5 "$log/built"; exit 1; }
fi
echo ok
