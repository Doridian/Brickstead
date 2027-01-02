#!/usr/bin/env python3
"""How long a dedicated server's ticks take under load, step by step.

usage: tools/load.py [-p PLAYERS] [-w WINDOWS] [-s SECS] [--how home] [--seed 2]
                     [--world DIR] [--rule NAME=VALUE ...] [--port 44331]

Starts the release build of the server on a world of its own (or a copy of
DIR, such as `town_world` makes: docs/development.md), has the `bots` example
play on it, and says for each stretch of SECS seconds how long each step took:
its mean, the 99th percentile and the longest, in milliseconds; and how busy
each kind of thread was. The first stretch has everybody joining in it.
`--how` is what bots do (see there).

Build both first:
  cargo build --release -p brickstead-server --bins --example bots
"""

import argparse
import os
import re
import shutil
import signal
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release"


def threads(pid):
    """CPU seconds so far by kind of thread; the one that ticks is the first."""
    sums = {}
    for task in Path(f"/proc/{pid}/task").iterdir():
        try:
            name = (task / "comm").read_text().strip()
            ran = int((task / "schedstat").read_text().split()[0]) / 1e9
        except OSError:
            continue
        name = "ticking" if task.name == str(pid) else re.sub(r"[-\d]+$", "", name)
        sums[name] = sums.get(name, 0) + ran
    return sums


def table(line):
    """One `ticks:` line of the log, as a table."""
    head, steps = line.split("; mean/99%/longest: ")
    print(head)
    rows = []
    for step in steps.split(", "):
        name, times = step.rsplit(" ", 1)
        rows.append((name, *map(float, times.split("/"))))
    print(f"  {'step':15}{'mean':>8}{'99%':>8}{'longest':>9}")
    for name, mean, most, longest in sorted(rows, key=lambda r: -r[1]):
        print(f"  {name:15}{mean:8.3f}{most:8.2f}{longest:9.2f}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("-p", "--players", type=int, default=40)
    ap.add_argument("-w", "--windows", type=int, default=3)
    ap.add_argument("-s", "--secs", type=int, default=20)
    ap.add_argument("--how", default="")
    ap.add_argument("--seed", default="2")
    ap.add_argument("--world")
    ap.add_argument("--rule", action="append", default=[])
    ap.add_argument("--port", type=int, default=44331)
    args = ap.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        world = Path(tmp) / "world"
        if args.world:
            shutil.copytree(args.world, world)
        else:
            world.mkdir()
        rules = "".join(f"{k} = {v}\n" for k, v in (r.split("=", 1) for r in args.rule))
        (world / "server.toml").write_text(
            f"port = {args.port}\nmax_players = {args.players}\nlan = false\n"
            f"accounts = false\n[rules]\n{rules}"
        )
        log = Path(tmp) / "log"
        env = {**os.environ, "BRICKSTEAD_TICK_TIMES": str(args.secs)}
        run = [TARGET / "brickstead-server", "--world", world, "--seed", args.seed]
        console = subprocess.PIPE  # (It stops when its console ends.)
        with log.open("w") as out:
            server = subprocess.Popen(run, stdin=console, stdout=out, stderr=out, env=env)
        bots = None
        try:
            time.sleep(2)
            secs = args.windows * args.secs + 3
            play = [TARGET / "examples/bots", f"https://localhost:{args.port}"]
            play += [str(args.players), str(secs)] + [args.how] * bool(args.how)
            bots = subprocess.Popen(play, stdout=subprocess.PIPE, text=True)
            before, since = threads(server.pid), time.time()
            for n in range(1, args.windows + 1):
                while (text := log.read_text()).count(" ticks: ") < n:
                    if server.poll() is not None or time.time() - since > 3 * args.secs:
                        raise SystemExit("the server doesn't tick:\n" + text[-3000:])
                    time.sleep(0.05)
                now, took = threads(server.pid), time.time() - since
                line = [s for s in text.splitlines() if " ticks: " in s][n - 1]
                print(f"\nstretch {n}: {args.players} players; ticks:", end=" ")
                table(line.split(" ticks: ")[1])
                busy = {k: (v - before.get(k, 0)) / took for k, v in now.items()}
                busy = sorted(busy.items(), key=lambda b: -b[1])
                print("  cores busy:", ", ".join(f"{k} {v:.2f}" for k, v in busy if v >= 0.005))
                before, since = now, time.time()
            print("\n" + bots.communicate()[0], end="")
            for s in log.read_text().splitlines():
                if re.search("WARN|ERROR|panicked", s):
                    print(s)
        finally:
            if bots and bots.poll() is None:
                bots.kill()
            server.send_signal(signal.SIGTERM)
            server.wait()


if __name__ == "__main__":
    main()
