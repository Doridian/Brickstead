//! What shows inside a building of the depths once its walls are down: the
//! frame it was hung on, the stairs up it, and what's burning there.

use super::*;

/// What's put into a building, in the world, and the boxes to be cleared of
/// all else for it.
pub struct Gut {
    pub pieces: Vec<Piece>,
    pub clear: Vec<(I64Vec3, I64Vec3)>,
}

/// Columns are this many studs apart.
const BAY: i64 = 7;
/// A flight's steps, each two studs deep and a course high, and how wide.
const STEPS: i64 = 6;
const WIDE: i64 = 2;

/// All that's in what's built on `lot`, that burns if `burning`.
pub fn gut(wg: &WorldGen, lot: &Lot, burning: bool) -> Gut {
    let mut b = Build::new(&wg.structures);
    let mut clear = Vec::new();
    let mut chest = chance(lot.hash, 300, 12);
    for body in lot.bodies() {
        let Make::Storeys(n) = body.make else {
            continue;
        };
        for s in 0..n {
            let h = rnd(lot.hash, (310 + s + body.up) as u64);
            let up = body.up + s * STOREY;
            // (Every other flight by the back wall, the last of them outside
            // what may stand further in on the roof.)
            let back = body.d - 1 - WIDE - (n - 1 - s) % 2 * WIDE;
            let climbs = body.w >= 2 * STEPS + 6 && body.d >= 12;
            if climbs {
                let at = I64Vec3::new(body.x + 1, up, body.z + back);
                flight(&mut b, lot.y, at);
                // Where it starts, and its way through the floor over it.
                if up == 0 {
                    clear.push(on(lot, (at.x, at.z), (4, WIDE), (0, PLATE)));
                }
                let through = (up + 6 * COURSE, up + STOREY);
                clear.push(on(lot, (at.x + 2, at.z), (2 * STEPS, WIDE), through));
            }
            for j in (3..body.d - 2 * WIDE - 3).step_by(BAY as usize) {
                for i in (3..body.w - 3).step_by(BAY as usize) {
                    let (x, z) = (body.x + i, body.z + j);
                    if up == 0 {
                        clear.push(on(lot, (x, z), (1, 1), (0, PLATE)));
                    }
                    for k in 0..6 {
                        let c = if rnd(h, (i * 64 + j * 8 + k) as u64).is_multiple_of(7) {
                            colour::RUST
                        } else {
                            colour::RUST_DARK
                        };
                        let y = lot.y + up + k * COURSE;
                        b.put("round_brick_1x1", x * STUD, y, z * STUD, 0, c);
                    }
                }
            }
            if s == 0 {
                continue;
            }
            let spot = |k: u64| {
                let x = range(h, k, 1, body.w - 3) / BAY * BAY + 4;
                let z = range(h, k + 1, 1, body.d - 2 * WIDE - 3) / BAY * BAY + 4;
                let inside = x + 5 < body.w && z + 3 + 2 * WIDE < body.d;
                inside.then_some(((body.x + x) * STUD, (body.z + z) * STUD))
            };
            let y = lot.y + up;
            if chest && let Some((x, z)) = spot(20) {
                crate::features::treasure(&mut b, x, y, z);
                chest = false;
            } else if burning && chance(h, 1, 40) {
                for k in 0..3 {
                    if let Some((x, z)) = spot(30 + 2 * k)
                        && !b.out.iter().any(|p| (p.0.x, p.0.y, p.0.z) == (x, y, z))
                    {
                        fire(&mut b, (x, y, z), rnd(h, 40 + k));
                    }
                }
            }
        }
    }
    turn(&mut b, lot);
    Gut {
        pieces: b.out,
        clear,
    }
}

/// Embers two studs across, with flames on them.
pub fn fire(b: &mut Build, (x, y, z): (i64, i64, i64), h: u64) {
    b.put("plate_2x2", x, y, z, 0, colour::MAGMA);
    for k in 0..4 {
        if chance(h, k as u64, 60) {
            let (x, z) = (x + k % 2 * STUD, z + k / 2 * STUD);
            b.put("cone_1x1", x, y + PLATE, z, 0, colour::FLAME);
        }
    }
}

/// Steps up along x from `at` (studs, and units over `ground`): each lies
/// half on the one before.
fn flight(b: &mut Build, ground: i64, at: I64Vec3) {
    for k in 0..STEPS {
        let (x, y) = ((at.x + 2 * k) * STUD, ground + at.y + k * COURSE);
        b.put("brick_2x4", x, y, at.z * STUD, 1, colour::DARK_GREY);
    }
}

/// A box on a lot, in the world.
fn on(lot: &Lot, at: (i64, i64), size: (i64, i64), up: (i64, i64)) -> (I64Vec3, I64Vec3) {
    let r = lot.placed(at, size);
    (
        I64Vec3::new(r.x * STUD, lot.y + up.0, r.z * STUD),
        I64Vec3::new((r.x + r.w) * STUD, lot.y + up.1, (r.z + r.d) * STUD),
    )
}
