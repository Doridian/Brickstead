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
    "crates/client/src/app.rs": 3389,
    "crates/client/src/app.rs:frame": 677,
    "crates/client/src/app.rs:run": 232,
    "crates/client/src/app.rs:window_event": 272,
    "crates/client/src/clouds.rs:new": 210,
    "crates/client/src/lod.rs:hell_mesh": 202,
    "crates/client/src/lod.rs:mesh": 270,
    "crates/client/src/lod.rs:sky_mesh": 212,
    "crates/client/src/menu.rs": 1857,
    "crates/client/src/menu.rs:lay_out": 493,
    "crates/client/src/mesh.rs": 2174,
    "crates/client/src/mesh.rs:mesh_section_with": 307,
    "crates/client/src/mesh.rs:mesh_side": 221,
    "crates/client/src/mesh.rs:water_faces": 339,
    "crates/client/src/renderer.rs": 4456,
    "crates/client/src/renderer.rs:build": 768,
    "crates/client/src/renderer.rs:render": 1143,
    "crates/client/src/shaders/common.wgsl": 2242,
    "crates/client/src/shaders/common.wgsl:skin_at": 202,
    "crates/client/src/shaders/terrain.wgsl:water": 213,
    "crates/client/src/sound.rs": 1690,
    "crates/client/src/terrain.rs": 2870,
    "crates/client/src/terrain.rs:handle": 220,
    "crates/client/src/tools/picks.rs:climb_step": 278,
    "crates/client/src/water.rs:update": 246,
    "crates/common/src/pieces.rs": 2467,
    "crates/common/src/power.rs": 1804,
    "crates/server/src/fauna/mind.rs": 1850,
    "crates/server/src/fauna/mind.rs:beast": 241,
    "crates/server/src/fauna/mod.rs": 1967,
    "crates/server/src/fauna/tests.rs": 1878,
    "crates/server/src/lib.rs": 3285,
    "crates/server/src/lib.rs:handle": 259,
    "crates/server/src/physics.rs": 1807,
    "crates/server/src/tests.rs": 5770,
    "crates/server/src/tests.rs:vehicles": 314,
    "crates/worldgen/src/city/lots.rs": 1529,
    "crates/worldgen/src/lib.rs:generate": 252,
    "crates/worldgen/src/realms.rs": 3155,
    "crates/worldgen/src/realms.rs:draw": 209,
    "crates/worldgen/src/realms/hell.rs": 1567,
    "crates/worldgen/src/realms/hell.rs:rock_at": 356,
    "crates/worldgen/src/rivers.rs:new": 232,
    "crates/worldgen/src/roads.rs": 1797,
    "crates/worldgen/src/roads.rs:plan": 271,
    "crates/worldgen/src/tests.rs": 1524,
    "crates/worldgen/src/towns.rs": 1838,
    "crates/worldgen/src/towns.rs:harbour": 206,
    "crates/worldgen/src/underground.rs": 2425,
    "crates/worldgen/src/underground.rs:furnish": 219,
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
