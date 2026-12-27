# Releasing

1. Raise `version` in `Cargo.toml`.
2. In `CHANGELOG.md`, give "Next" that version and the date: `## 0.2.6 (2026-12-24)`. The website's `/changelog` and the release's notes are made of it (`web/changelog.sh`).
3. Get that onto `main`, and start the Release workflow there.

The workflow builds the browser game, the game for Windows, macOS and Linux (an AppImage) and the servers, all on Linux. It signs them, and tags the version `v...` with the files in the tag's release.

The tag has one commit more than `main`: `release.json`, with the files' hashes. From it the flake at that tag takes the servers and the browser game instead of building them.

To build a release by hand, unsigned:

```sh
nix develop .#release -c tools/release/build.sh
nix develop .#finish -c tools/release/finish.sh
```

## Signing

What signs is in Azure; [tech-design.md](tech-design.md) §7.5, "Signing", says how and why. Nothing secret is kept in this repository's settings.

It's set up once, by whoever owns the subscription, with the Artifact Signing account and certificate profile that are there:

```sh
nix shell nixpkgs#azure-cli -c tools/release/azure-setup.sh GROUP ACCOUNT PROFILE [SPARE]
```

Then the workflow "Try signing" says whether it works.

## Updates

The downloaded game for Windows and Linux updates itself from the hub it's built for (`/update.json` on its website). To try that out, build with `BRICKSTEAD_RELEASE`, `BRICKSTEAD_HUB` and `BRICKSTEAD_UPDATE_KEY` (a P-256 point in hex) set, and sign with that key's file in `BRICKSTEAD_SIGN_WITH`.

## Where it runs

bricks.doridian.net runs from FoxDen/core, which takes a release of this repository as a flake input: `brickstead-hub`, with `brickstead-web` as its `--game`, and `brickstead-server` for bricks1.doridian.net. That server's name leads to a private address on the hub's network, so the hub needs `--own-server bricks1.doridian.net:4433` to list it.
