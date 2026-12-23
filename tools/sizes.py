#!/usr/bin/env python3
"""Stops files and functions from growing past what one can hold in mind.

LATER lists those that were too long when this was made: they may only get
shorter, and leave the list when they're short enough."""
import re
import subprocess
import sys

FILE, FUNCTION = 1500, 200
LATER = {  # path or "path:function": lines
    "crates/client/src/animals/mod.rs": 1757,
    "crates/client/src/animals/mod.rs:hold_beast": 352,
    "crates/client/src/animals/models.rs": 2695,
    "crates/client/src/animals/models.rs:big_cat": 271,
    "crates/client/src/water.rs:update": 246,
    "crates/server/src/fauna/mind.rs": 1850,
    "crates/server/src/fauna/mind.rs:beast": 241,
    "crates/server/src/fauna/mod.rs": 1967,
    "crates/server/src/fauna/tests.rs": 1878,
    "crates/server/src/lib.rs": 3285,
    "crates/server/src/lib.rs:handle": 259,
    "crates/server/src/physics.rs": 1807,
    "crates/server/src/tests.rs": 5770,
    "crates/server/src/tests.rs:vehicles": 314,
}

files = subprocess.run(
    ["git", "ls-files", "-co", "--exclude-standard", "*.rs", "*.wgsl"],
    capture_output=True, text=True, check=True).stdout.split()
found = {}
for path in files:
    try:
        lines = open(path).read().split("\n")
    except FileNotFoundError:
        continue
    if len(lines) > FILE:
        found[path] = len(lines)
    start = re.compile(r"^(\s*)(?:pub(?:\([\w ]+\))? )?(?:const |async |unsafe )*fn (\w+)")
    for i, line in enumerate(lines):
        if not (m := start.match(line)):
            continue
        end = next((k for k in range(i, len(lines)) if lines[k] == m[1] + "}"), i)
        if end - i > FUNCTION:
            found[f"{path}:{m[2]}"] = end - i
if "--list" in sys.argv:
    print("\n".join(f'    "{k}": {v},' for k, v in sorted(found.items())))
    sys.exit()
bad = [f"{k}: {v} lines, over {LATER.get(k, FUNCTION if ':' in k else FILE)}"
       for k, v in sorted(found.items()) if v > LATER.get(k, 0)]
bad += [f"{k}: short enough; take it off LATER" for k in LATER if k not in found]
print("\n".join(bad))
sys.exit(bool(bad))
