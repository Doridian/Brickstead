//! Castles.

use superbrick_common::shape::TORCH;

use super::*;

/// A castle: towers with pointed roofs at the corners joined by walls with
/// battlements, a gate at the front (low z) and in every other wall a road
/// comes in at (`sides`: low z, high z, low x, high x), each with torches
/// and a path to the keep in the middle. In the snow it's a palace of
/// white with blue roofs.
pub(super) fn castle(b: &mut Build, t: &Town, sides: [bool; 4]) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let (stone, roof) = match t.biome {
        Biome::Snowy => (colour::WHITE, colour::MEDIUM_BLUE),
        _ => (
            colour::LIGHT_GREY,
            pick(h, 3, &[colour::RED, colour::DARK_BLUE, colour::MEDIUM_BLUE]),
        ),
    };
    let (x0, z0) = (t.x0, t.z0);
    let at = |i: i64, j: i64| (x0 + i * STUD, z0 + j * STUD);
    // Corner towers.
    for (i, j) in [(0, 0), (w - 10, 0), (0, w - 10), (w - 10, w - 10)] {
        let (x, z) = at(i, j);
        tower(b, (x, y, z), (10, 10), stone, roof, h);
    }
    // Walls between them, two studs thick and seven courses high, with
    // gateways and battlements on top. Each wall: its corner (in studs),
    // whether it runs along x, and which of its two studs across is the
    // outer (battlements; torches stand on the inner).
    let len = w - 20;
    let gate = (len - 6) / 2;
    let gated = [true, sides[1], sides[2], sides[3]];
    let walls = [
        ((10, 4), true, 0),
        ((10, w - 6), true, 1),
        ((4, 10), false, 0),
        ((w - 6, 10), false, 1),
    ];
    for (&((i, j), along_x, outer), &open) in walls.iter().zip(&gated) {
        let piece = |b: &mut Build, k: i64, n: i64, yy: i64| {
            let (x, z) = if along_x { at(i + k, j) } else { at(i, j + k) };
            let (dx, dz) = if along_x { (n, 2) } else { (2, n) };
            b.fill((x, yy, z), (dx, dz), false, stone);
        };
        for c in 0..7 {
            let yy = y + c * COURSE;
            if open && c < 5 {
                piece(b, 0, gate, yy);
                piece(b, gate + 6, len - gate - 6, yy);
            } else {
                piece(b, 0, len, yy);
            }
        }
        let top = y + 7 * COURSE;
        let (crest, inner) = if along_x {
            (j + outer, j + 1 - outer)
        } else {
            (i + outer, i + 1 - outer)
        };
        for k in (0..len).step_by(4) {
            let (x, z) = if along_x {
                at(i + k, crest)
            } else {
                at(crest, j + k)
            };
            b.put("brick_1x2", x, top, z, if along_x { 1 } else { 0 }, stone);
        }
        if open {
            // Torches on the wall either side of the gate.
            for dk in [gate - 1, gate + 6] {
                let (x, z) = if along_x {
                    at(i + dk, inner)
                } else {
                    at(inner, j + dk)
                };
                b.put(TORCH, x, top, z, 0, colour::FLAME);
            }
        }
    }
    // The keep, and paths to it from the gates.
    let (kx, kz) = at(w / 2 - 8, w / 2 - 8);
    tower(b, (kx, y, kz), (16, 14), stone, roof, h);
    let mut plan = Plan::new(w);
    let path = Some(colour::DARK_TAN);
    plan.paint(w / 2 - 3, 0, 6, w / 2 - 8, path);
    if gated[1] {
        plan.paint(w / 2 - 3, w / 2 + 8, 6, w / 2 - 8, path);
    }
    if gated[2] {
        plan.paint(0, w / 2 - 3, w / 2 - 8, 6, path);
    }
    if gated[3] {
        plan.paint(w / 2 + 8, w / 2 - 3, w / 2 - 8, 6, path);
    }
    plan.tile(b, t);
}
