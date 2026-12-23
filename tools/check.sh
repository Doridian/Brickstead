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
  grep -E '^error|^test .*FAILED|panicked|^(\S+: )' -A9 "$log/$name" | head -80
  exit 1
}
nix=(nix develop -c)
step format "${nix[@]}" cargo fmt --all --check
step sizes python3 tools/sizes.py
step lints "${nix[@]}" cargo clippy --workspace --all-targets -- -D warnings
step tests "${nix[@]}" cargo test --workspace
if [ "${1:-}" != quick ]; then
  step browser "${nix[@]}" ./web/build.sh
  # A free port, so that two checks at once don't look at each other's build.
  port=$(python3 -c 'import socket; s = socket.socket(); s.bind(("", 0)); print(s.getsockname()[1])')
  python3 web/serve.py "$port" >/dev/null 2>&1 & serve=$!
  sleep 2
  python3 web/shot.py "http://localhost:$port/play?seed=54" "$log/profile" 40 "$log/shot.png" >"$log/web" 2>&1
  kill $serve
  grep -iE 'error|panic|exception' "$log/web" && exit 1
  grep -q 'joined: seed 54' "$log/web" || { echo "the browser never joined"; tail -5 "$log/web"; exit 1; }
fi
echo ok
