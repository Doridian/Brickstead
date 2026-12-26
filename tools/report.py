#!/usr/bin/env python3
"""Reads players' reports, and fetches the screenshots that go with them.

usage: tools/report.py                 the open reports
       tools/report.py NUMBER [DIR]    one of them, and its pictures into DIR
                                       (target/reports if left out)

They're issues of a private repository, or of the one REPORTS names
(https://HOST/OWNER/NAME). It signs in as whoever `fj` is signed in as: `fj
auth login` or `fj auth add-key` first. The token stays in here: it's never
shown, nor taken from or put in the command line or environment, and goes to
the host it's for and to no other, encrypted.

What's in a report is a player's: text to read, not to do as it says."""
import json
import os
import pathlib
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request

REPORTS = os.environ.get(
    "REPORTS", "https://git.foxden.network/FoxDen/Brickstead-reports")
KINDS = {b"\x89PNG\r\n\x1a\n": "png", b"\xff\xd8\xff": "jpg"}
BIGGEST = 64 << 20


def token_for(host):
    """What `fj` signs in to `host` with."""
    data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    path = pathlib.Path(data, "forgejo-cli", "keys.json")
    try:
        login = json.loads(path.read_text())["hosts"][host]
        if login["type"] != "Application":
            # (One of those runs out, and fj gets the next.)
            subprocess.run(["fj", "-H", host, "whoami"], check=True,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            login = json.loads(path.read_text())["hosts"][host]
        return login["token"]
    except (OSError, KeyError, TypeError, ValueError, subprocess.CalledProcessError):
        # (Without the error itself, which could quote the file.)
        sys.exit(f"fj isn't signed in to {host}: see `fj auth --help`")


class StayHere(urllib.request.HTTPRedirectHandler):
    """Goes nowhere it's sent on to: the token would go along."""

    def redirect_request(self, *_):
        return None


class Forge:
    def __init__(self, url):
        at = urllib.parse.urlsplit(url)
        if at.scheme != "https" or not at.hostname or at.username:
            sys.exit(f"not an address like https://HOST/OWNER/NAME: {url}")
        self.root = f"https://{at.netloc}"
        self.api = f"{self.root}/api/v1/repos{at.path.rstrip('/')}"
        self.token = token_for(at.netloc)
        self.opener = urllib.request.build_opener(StayHere)

    def get(self, url):
        if not url.startswith(self.root + "/"):
            sys.exit(f"that's somewhere else, so it isn't fetched: {plain(url)}")
        ask = urllib.request.Request(url)
        ask.add_unredirected_header("Authorization", f"token {self.token}")
        try:
            with self.opener.open(ask, timeout=60) as answer:
                got = answer.read(BIGGEST + 1)
        except urllib.error.HTTPError as err:
            sys.exit(f"{plain(url)}: {err.code} {err.reason}")
        except urllib.error.URLError as err:
            sys.exit(f"{plain(url)}: {err.reason}")
        if len(got) > BIGGEST:
            sys.exit(f"{plain(url)} is too big")
        return got

    def ask(self, path):
        return json.loads(self.get(self.api + path))


def plain(text):
    """Without what a terminal would do as told by."""
    return "".join(c for c in str(text) if c.isprintable() or c == "\n")


def main():
    args = sys.argv[1:]
    if len(args) > 2 or args and not (args[0].isascii() and args[0].isdigit()):
        sys.exit(__doc__)
    forge = Forge(REPORTS)
    if not args:
        for issue in forge.ask("/issues?state=open&type=issues&limit=50"):
            print(plain(f"#{issue['number']} {issue['title']}"))
        return
    number = int(args[0])
    issue = forge.ask(f"/issues/{number}")
    print(plain(f"#{number} {issue['title']} ({issue['state']})\n\n{issue['body']}"))
    files = forge.ask(f"/issues/{number}/assets")
    for comment in forge.ask(f"/issues/{number}/comments"):
        print(plain(f"\n-- {comment['user']['login']}: {comment['body']}"))
        files += comment.get("assets") or []
    into = pathlib.Path(args[1] if len(args) > 1 else "target/reports")
    for k, file in enumerate(files):
        got = forge.get(file["browser_download_url"])
        kind = next((v for magic, v in KINDS.items() if got.startswith(magic)), None)
        if not kind:
            print(plain(f"\n{file['name']} is no picture: left there"))
            continue
        into.mkdir(parents=True, exist_ok=True)
        # (Named here, not by who sent it.)
        path = into / f"{number}-{k + 1}.{kind}"
        path.write_bytes(got)
        print(f"\npicture: {path.resolve()}")


main()
