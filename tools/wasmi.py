#!/usr/bin/env python3
"""Asks GitHub whether wasmi, which runs the code in packs, has a newer release
than the one we use, or a known fault in it, and fails if so: it's what keeps a
stranger's code in its box. Its makers write up faults there and not in the
RustSec database, so `cargo deny` doesn't hear of them.

usage: tools/wasmi.py            about the one in Cargo.lock
       tools/wasmi.py VERSION    as if that were the one

It needs the internet, so it isn't part of tools/check.sh: have it run daily."""
import json
import pathlib
import re
import sys
import urllib.request

FROM = "https://api.github.com/repos/wasmi-labs/wasmi/"
LOCK = pathlib.Path(__file__).parent.parent / "Cargo.lock"


def ask(what):
    request = urllib.request.Request(FROM + what, headers={
        "Accept": "application/vnd.github+json", "User-Agent": "dependency-check"})
    with urllib.request.urlopen(request, timeout=30) as answer:
        return json.load(answer)


def parts(version):
    """What versions are compared by. (Those before a release come before it, and
    which of them is older doesn't matter here.)"""
    found = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)(-.+)?(\+.+)?", version.strip())
    if not found:
        raise ValueError(f"{version!r} isn't a version")
    return (*(int(n) for n in found.groups()[:3]), 0 if found[4] else 1)


def is_in(version, ranges):
    """Whether `version` is in any of `ranges`: as `>= 1.0.0, < 1.0.3`, with
    `and` or `,` between, and maybe more of them after that."""
    ours, within, upper = parts(version), True, False
    for bound in re.split(r",|\|\||\band\b", ranges):
        found = re.fullmatch(r"\s*(<=|>=|<|>|=)\s*(\S+)\s*", bound)
        if not found:
            raise ValueError(f"{ranges!r} can't be read")
        how, than = found[1], parts(found[2])
        if upper and how not in ("<", "<="):
            # (The next one begins.)
            if within:
                return True
            within = True
        upper = how in ("<", "<=", "=")
        within = within and {"<": ours < than, "<=": ours <= than, ">": ours > than,
                             ">=": ours >= than, "=": ours == than}[how]
    return within


def main():
    lock = re.findall(r'name = "(wasmi\w*)"\nversion = "(.+)"', LOCK.read_text())
    have = {name: sys.argv[1] if len(sys.argv) > 1 else version for name, version in lock}
    if "wasmi" not in have:
        sys.exit("there's no wasmi in Cargo.lock: if another engine runs mods, ask about that here")
    wrong = []
    newest = ask("releases/latest")["tag_name"]
    if parts(have["wasmi"]) < parts(newest):
        wrong.append(f"wasmi {newest.lstrip('v')} is out")
    for a in ask("security-advisories?state=published&per_page=100"):
        for v in a["vulnerabilities"]:
            name = v["package"]["name"]
            if name not in have or a.get("withdrawn_at"):
                continue
            try:
                hit = is_in(have[name], v["vulnerable_version_range"])
            except ValueError as why:
                # (Better looked at once too often.)
                hit = f"({why})"
            if hit:
                wrong.append(f"{name} {have[name]} has a {a['severity']} fault: {a['summary']} "
                             f"{a['html_url']}, mended in {v['patched_versions']} "
                             f"{hit if hit is not True else ''}".rstrip())
    if wrong:
        sys.exit(f"we use wasmi {have['wasmi']}:\n" + "\n".join(wrong))
    print(f"wasmi {have['wasmi']} is the newest, and has no known faults")


if __name__ == "__main__":
    main()
