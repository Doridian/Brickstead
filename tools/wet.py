#!/usr/bin/env python3
"""Look at water in many places at once: takes pictures of a list of them, at
several moments and from several sides, and puts them together in sheets.

usage: tools/wet.py OUT SCENES [--world DIR] [--only WORD,...] [--at 1,6]
           [--views front,back,low,under] [--jobs 3] [--size 640x400]
           [--each 4] [--frames N] [--then ACTIONS] [NAME=VALUE...]

SCENES has a place a line, "name x y z radius", or "name x y z radius seed" for
one of the land's own, or "... seed yaw pitch" to look from (x, y, z) that way
only. Those people might build come from
  BRICKSTEAD_DEMO=DIR cargo test --release -p brickstead-server wet_scenes -- --ignored
which makes DIR/wet (--world) and DIR/scenes.txt, and the land's from wet_places,
which makes DIR/places.txt. ACTIONS (as in docs/development.md, with {x}, {y}
and {z} for where the place is) are done after the first pictures. With --frames
there are N pictures right after each other instead of one, to look for flicker. GAME is the
program to run (default: the release build). NAME=VALUE go to it. Needs Nix, for
ImageMagick and Xvfb.
"""
import argparse
import concurrent.futures
import math
import os
import pathlib
import shutil
import subprocess
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
# How it's looked at: from which side and how steeply (degrees, as the camera
# has them), and from how far (radii).
VIEWS = {
    "front": (25, -38, 1.9),
    "back": (205, -38, 1.9),
    "side": (95, -25, 1.8),
    "low": (60, -10, 1.3),
    "close": (20, -30, 0.9),
    "top": (10, -80, 1.8),
    "under": (330, 32, 1.7),
}


def from_side(at, r, view):
    yaw, pitch, far = VIEWS[view]
    far = max(far * r, 50)
    a, b = math.radians(yaw), math.radians(pitch)
    way = (-math.sin(a) * math.cos(b), math.sin(b), -math.cos(a) * math.cos(b))
    return [*(p - w * far for p, w in zip(at, way)), yaw, pitch]


def read(path, only):
    for line in open(path):
        name, *rest = line.split()
        if line.startswith("#") or only and not any(w in name for w in only):
            continue
        yield name, [float(v) for v in rest]


def run(job, args, out):
    """One run of the game, through all the places of `job`."""
    n, seed, places = job
    actions, names = ["W=1500"], []
    last = 0.0
    for name, v in places:
        looks = {"as": v[:3] + v[5:7]} if len(v) >= 7 else {
            view: from_side(v[:3], v[3], view) for view in args.views
        }
        last = 0.0
        for at in args.at:
            for k, (view, cam) in enumerate(looks.items()):
                actions.append("GO=" + ";".join(f"{c:.1f}" for c in cam))
                wait = at - last if k == 0 else 0.25
                actions.append(f"W={max(wait, 0.25) * 1000:.0f}")
                last = max(at, last) + (0.25 if k else 0)
                shot = f"{name}.{view}.{at:g}"
                if args.frames > 1:
                    actions += [f"SHOTS={shot};{args.frames}", "W=60"]
                    names += [f"{shot}-{k}" for k in range(args.frames)]
                else:
                    actions += [f"SHOT={shot}", "W=60"]
                    names.append(shot)
            if args.then and at == args.at[0]:
                x, y, z = v[:3]
                actions.append(args.then.format(x=x, y=y, z=z))
    saves = pathlib.Path(tempfile.mkdtemp(prefix=f"wet{n}-", dir=out))
    env = dict(os.environ, BRICKSTEAD_SAVES=str(saves), BRICKSTEAD_NO_HUD="1",
               BRICKSTEAD_NO_GHOST="1", BRICKSTEAD_MUTE="1", MESA_VK_WSI_DEBUG="sw", BRICKSTEAD_HIDDEN=args.size,
               BRICKSTEAD_DAY="0.45", BRICKSTEAD_WEATHER="clear", BRICKSTEAD_FPS="60",
               BRICKSTEAD_SCREENSHOT=str(out / f"end{n}.png"),
               BRICKSTEAD_ACTIONS=",".join(actions))
    first = names and actions[1][3:].split(";")
    env["BRICKSTEAD_CAMERA"] = "@" + ",".join(first)
    if seed is None:
        shutil.copytree(args.world, saves / "wet")
        env["BRICKSTEAD_WORLD"] = "wet"
    else:
        env["BRICKSTEAD_SEED"] = str(seed)
    env.update(v.split("=", 1) for v in args.env)
    with open(out / f"run{n}.log", "w") as log:
        try:
            # (Each has a display of its own number, which others on the machine
            # won't have either, or the first to end takes it from the rest.)
            time.sleep(n % args.jobs)
            display = str(100 + os.getpid() % 5000 * 10 + n % args.jobs)
            shell = ["nix", "shell", "--inputs-from", str(ROOT), "nixpkgs#xvfb-run", "-c"]
            game = ["xvfb-run", "-n", display, "-a", "env", "-u", "WAYLAND_DISPLAY", str(args.game)]
            subprocess.run(shell + game, env=env, stdout=log, stderr=log,
                           timeout=60 + 25 * len(places) + 3 * len(names))
        except subprocess.TimeoutExpired:
            print(f"run {n} took too long; see {log.name}")
    shutil.rmtree(saves, ignore_errors=True)
    (out / f"end{n}.png").unlink(missing_ok=True)
    return names


def main():
    p = argparse.ArgumentParser(usage=__doc__)
    p.add_argument("out", type=pathlib.Path)
    p.add_argument("scenes")
    p.add_argument("--world")
    p.add_argument("--only", type=lambda s: s.split(","), default=[])
    p.add_argument("--at", type=lambda s: [float(v) for v in s.split(",")], default=[1, 6])
    p.add_argument("--views", type=lambda s: s.split(","), default=["front", "low"])
    p.add_argument("--frames", type=int, default=1, help="so many right after each other")
    p.add_argument("--jobs", type=int, default=3)
    p.add_argument("--size", default="640x400")
    p.add_argument("--each", type=int, default=4, help="places a sheet")
    p.add_argument("--then")
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    p.add_argument("--game", default=os.environ.get("GAME", target / "release/brickstead"))
    p.add_argument("env", nargs="*")
    args = p.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    places = list(read(args.scenes, args.only))
    groups = {}
    for name, v in places:
        groups.setdefault(int(v[4]) if len(v) > 4 and not args.world else None, []).append((name, v))
    jobs = []
    for seed, of in groups.items():
        n = args.jobs if seed is None else -(-len(of) // 12)
        jobs += [(len(jobs) + i, seed, of[i::n]) for i in range(n) if of[i::n]]
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        shots = [s for names in pool.map(lambda j: run(j, args, out), jobs) for s in names]
    missing = [s for s in shots if not (out / f"{s}.png").exists()]
    if missing:
        print(f"{len(missing)} of {len(shots)} are missing, such as {missing[:4]}")
    # A row a place.
    sheets = []
    for k in range(0, len(places), args.each):
        names = {n for n, _ in places[k:k + args.each]}
        have = [s for s in shots if s.split(".")[0] in names and s not in missing]
        have.sort(key=lambda s: [n for n, _ in places].index(s.split(".")[0]))
        if have:
            sheets.append((out / f"sheet-{k // args.each:02}.jpg", have))
    script = "\n".join(
        " ".join(["montage", "-label", "'%t'", *(f"'{s}.png'" for s in have), "-tile",
                  f"{len(args.at) * len(args.views) * args.frames}x" if "as" not in have[0] else "4x",
                  "-geometry", "+3+3", "-quality", "88", f"'{sheet}'"])
        for sheet, have in sheets)
    subprocess.run(["nix", "shell", "--inputs-from", str(ROOT), "nixpkgs#imagemagick", "-c",
                    "bash", "-c", script], cwd=out, check=True)
    for sheet, _ in sheets:
        print(sheet)


if __name__ == "__main__":
    main()
