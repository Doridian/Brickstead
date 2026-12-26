#!/usr/bin/env bash
# Put the website (the front page, what's new, and the game at /play) in the new folder
# DIR, once web/build.sh has built the game: web/pack.sh DIR
#
# What the game loads goes in folders named after what's in them, which
# browsers and the hub's `--cdn` keep for good: game/HASH, and
# sounds/HASH, which few versions change.
set -euo pipefail
mkdir -p "$1"
to=$(cd "$1" && pwd)
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1)
url="https://git.foxden.network/FoxDen/Brickstead/releases/download/v$version"
# What's in the files of the folder $1, and what they're called.
hash() {
  (cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum) |
    sha256sum | cut -c1-16
}
cp -r home.css home.js icon.svg shots "$to/"
mkdir -p "$to/new" "$to/game" "$to/sounds"
cp -r main.js worker.js pkg "$to/new/"
game="game/$(hash "$to/new")"
mv "$to/new" "$to/$game"
sounds="sounds/$(hash ../crates/client/sounds)"
cp -r ../crates/client/sounds "$to/$sounds"
sed "s|\"/sounds/\"|\"/$sounds/\"|; s|\"/\"|\"/$game/\"|; s|\"/pkg/|\"/$game/pkg/|; s|\"/main.js\"|\"/$game/main.js\"|" \
  play.html > "$to/play.html"
sed "s|@VERSION@|$version|g; s|@URL@|$url|g" index.html > "$to/index.html"
./changelog.sh > "$to/changelog.html"
