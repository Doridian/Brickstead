#!/usr/bin/env bash
# Put the website (the front page, and the game at /play) in the new folder
# DIR, once web/build.sh has built the game: web/pack.sh DIR
set -euo pipefail
mkdir -p "$1"
to=$(cd "$1" && pwd)
cd "$(dirname "$0")"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -1)
url="https://git.foxden.network/FoxDen/SuperBrick/releases/download/v$version"
cp -r home.css home.js icon.svg main.js pkg play.html shots worker.js "$to/"
sed "s|@VERSION@|$version|g; s|@URL@|$url|g" index.html > "$to/index.html"
