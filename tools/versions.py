#!/usr/bin/env python3
"""Stops PROTOCOL and GEN_VERSION from being raised more than once between two
releases, or lowered: they tell a release from the one before, not one change
from another. Compares with the newest release there's a tag of, up to the
version in Cargo.toml."""
import re
import subprocess
import sys

VERSIONS = {
    "PROTOCOL": "crates/common/src/auth.rs",
    "GEN_VERSION": "crates/worldgen/src/lib.rs",
}


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def number(name, text, where):
    found = re.search(rf"^pub const {name}: u16 = (\d+);", text, re.M)
    if not found:
        sys.exit(f"no {name} in {where}: tell tools/versions.py where it went")
    return int(found[1])


def parts(version):
    return tuple(int(n) for n in version.split("."))


def wrong(name, last, now, tag):
    """What's wrong with `name` being `now`, if it was `last` in `tag`."""
    if now < last:
        return f"{name} is {now}, but {tag} has {last} already"
    if now > last + 1:
        return f"{name} is {now} and {tag} has {last}: once a release is enough, so make it {last + 1}"
    return None


def main():
    root = git("rev-parse", "--show-toplevel").strip()
    read = lambda path: open(f"{root}/{path}").read()
    ours = parts(re.search(r'^version = "([\d.]+)"', read("Cargo.toml"), re.M)[1])
    tags = [t for t in git("tag", "--list", "v*").split() if re.fullmatch(r"v\d+\.\d+\.\d+", t)]
    tags = [t for t in tags if parts(t[1:]) <= ours]
    if not tags:
        sys.exit("no release to compare with: git fetch --tags")
    tag = max(tags, key=lambda t: parts(t[1:]))
    bad = []
    for name, path in VERSIONS.items():
        last = number(name, git("show", f"{tag}:{path}"), f"{tag}:{path}")
        bad.append(wrong(name, last, number(name, read(path), path), tag))
    bad = [b for b in bad if b]
    print("\n".join(bad) or f"at most one up from {tag}")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
