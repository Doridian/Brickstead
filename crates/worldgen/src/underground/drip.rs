//! Dripstone: what hangs from the ceilings of some caves and stands on their
//! floors, more of it where they're wet or tall, here and there grown
//! together into a column.
//!
//! It's planned for the ground under a cave cell's square, whichever cell's
//! caves run through that, so no two cells put any in the same place.

use brickstead_common::shape::STALACTITES;

use super::*;
use crate::noise::hash3;

const SALT: u64 = 0xd419_0000_0000_0035;
/// Spots are tried this far apart, room for the widest and a stud between.
const APART: i64 = 3 * STUD;
/// How many in a hundred spots may have some at the most.
const MOST: u64 = 30;
/// The least one can get by under, and over.
const HEADROOM: i64 = 44;

/// An open stretch of a stud column: from its floor to its ceiling, and
/// whether there's water in it.
struct Gap {
    lo: i64,
    hi: i64,
    wet: bool,
}

/// The dripstone in the ground of cave cell (cx, cz).
pub(super) fn pieces(wg: &WorldGen, cx: i64, cz: i64) -> Arc<Vec<Piece>> {
    static KEPT: Kept<Arc<Vec<Piece>>> = Kept::new(2048);
    KEPT.get((wg.seed, cx, cz), || Arc::new(plan(wg, cx, cz)))
}

/// How much of it there is round (x, z): none in most places (under 0).
fn much(wg: &WorldGen, x: i64, z: i64) -> f64 {
    gradient2(wg.seed ^ SALT, x as f64 / 1900.0, z as f64 / 1900.0) - 0.12
}

fn plan(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Piece> {
    let (x0, z0) = (cx * CAVE, cz * CAVE);
    let mut out = Vec::new();
    // (What water and height add is less than this.)
    let corners = [
        (0, 0),
        (1, 0),
        (0, 1),
        (1, 1),
        (2, 1),
        (1, 2),
        (2, 2),
        (0, 2),
        (2, 0),
    ];
    let any = |&(i, j): &(i64, i64)| much(wg, x0 + i * CAVE / 2, z0 + j * CAVE / 2) > -0.3;
    if !corners.iter().any(any) {
        return out;
    }
    let carver = Carver::new(wg, (x0, x0 + CAVE), (z0, z0 + CAVE));
    if carver.is_empty() {
        return out;
    }
    for z in (z0..=z0 + CAVE - APART).step_by(APART as usize) {
        for x in (x0..=x0 + CAVE - APART).step_by(APART as usize) {
            if hash2(wg.seed ^ SALT, x, z) % 100 >= MOST {
                continue;
            }
            for gap in gaps(&carver, x, z) {
                spot(&carver, (x, z), &gap, &mut out);
            }
        }
    }
    out
}

/// The caves up and down the column at (x, z), but for halls with crystals
/// or lava in them, and none by anything dug or built.
fn gaps(carver: &Carver, x: i64, z: i64) -> Vec<Gap> {
    let mid = |v: i64| (v + STUD / 2) as f64;
    let mut open: Vec<(i64, i64)> = Vec::new();
    let mut level = i64::MIN;
    for h in carver.hollows.iter() {
        let round = |v: i64| (v - STUD, v + 3 * STUD);
        if h.is_room() && h.overlaps(round(x), round(z)) {
            return Vec::new();
        }
        let Some((lo, hi)) = h.column(mid(x), mid(z)) else {
            continue;
        };
        if h.may_tint() || h.roofless {
            return Vec::new();
        }
        level = level.max(h.level().unwrap_or(i64::MIN));
        open.push((
            (lo.max(h.lo.y) as i64).div_euclid(PLATE) * PLATE,
            hi.min(h.hi.y) as i64,
        ));
    }
    open.sort_unstable();
    let surface = carver.surface(x, z);
    let mut out: Vec<Gap> = Vec::new();
    let mut y = i64::MIN;
    for (lo, hi) in open {
        y = y.max(lo);
        while y < hi {
            if carver.open_under(x, y, z, surface) {
                match out.last_mut() {
                    Some(g) if g.hi == y => g.hi += PLATE,
                    _ => out.push(Gap {
                        lo: y,
                        hi: y + PLATE,
                        wet: y < level,
                    }),
                }
            }
            y += PLATE;
        }
    }
    out
}

/// What there is at (x, z) in `gap`, if any.
fn spot(carver: &Carver, (x, z): (i64, i64), gap: &Gap, out: &mut Vec<Piece>) {
    let wg = carver.wg;
    let tall = gap.hi - gap.lo;
    let much =
        much(wg, x, z) + if gap.wet { 0.16 } else { 0.0 } + if tall > 180 { 0.12 } else { 0.0 };
    let h = hash3(wg.seed ^ SALT, x, gap.lo, z);
    // (Of the spots tried, which are the most there can be.)
    if (range(h, 0, 0, 100) as f64) >= 260.0 * much {
        return;
    }
    let old = gradient2(wg.seed ^ SALT ^ 1, x as f64 / 2300.0, z as f64 / 2300.0);
    let colour = if old > 0.0 {
        colour::TAN
    } else {
        colour::LIGHT_GREY
    };
    let mut put = |name: &str, y: i64, held: Option<i64>| {
        let shape = wg.structures.get(name);
        let size = wg.structures.size(shape, Orientation::IDENTITY);
        let p = I64Vec3::new(x, y, z);
        // What it stands on or hangs from is solid all over.
        let (w, d) = (size.x as i64 / STUD, size.z as i64 / STUD);
        let solid =
            |y: i64| (0..w * d).all(|k| carver.solid(x + k % w * STUD, y, z + k / w * STUD));
        let fits = held.is_none_or(solid) && carver.fits(p, size, false);
        if fits {
            out.push((p, shape, Orientation::IDENTITY, colour));
        }
        fits
    };
    if (HEADROOM..150).contains(&tall) && chance(h, 1, 16) {
        // Grown together.
        let had = put("round_plate_2x2", gap.lo, Some(gap.lo - PLATE))
            && put("round_plate_2x2", gap.hi - PLATE, Some(gap.hi));
        let mut y = gap.lo + PLATE;
        let top = gap.hi - PLATE;
        while had && y < top {
            let brick = y + COURSE <= top;
            let name = if brick {
                "round_brick_1x1"
            } else {
                "round_plate_1x1"
            };
            put(name, y, None);
            y += if brick { COURSE } else { PLATE };
        }
        return;
    }
    let big = tall > 190 && chance(h, 2, 40);
    let long = if big { 5 * COURSE } else { 2 * COURSE };
    if tall - long < HEADROOM {
        return;
    }
    let hangs = chance(h, 3, 72) && put(STALACTITES[big as usize], gap.hi - long, Some(gap.hi));
    // One under it, where it has dripped long.
    if chance(h, 4, if hangs { 35 } else { 100 }) && (!hangs || tall > 2 * long + PLATE) {
        let name = if big {
            "stalagmite_2x2"
        } else {
            "stalagmite_1x1"
        };
        put(name, gap.lo, Some(gap.lo - PLATE));
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::connect::unsupported;
    use brickstead_common::shape::ShapeRegistry;

    use super::*;
    use crate::tests::build_around;

    /// Only some caves have it, and there it hangs, stands and grows
    /// together, none of it loose or in the way of anything else.
    #[test]
    fn dripstone_holds_on_in_some_caves() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(0x5eed, &reg);
        let (mut some, mut caves, mut most) = (0, 0, (0, (0, 0)));
        let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
        for cz in -12..12 {
            for cx in -12..12 {
                let square = |c: i64| (c * CAVE, (c + 1) * CAVE);
                caves += !hollows(&wg, square(cx), square(cz)).is_empty() as usize;
                let all = pieces(&wg, cx, cz);
                some += (all.len() > 3) as usize;
                most = most.max((all.len(), (cx, cz)));
                for p in all.iter() {
                    *kinds.entry(reg.get(p.1).unwrap().name.clone()).or_default() += 1;
                }
            }
        }
        eprintln!("{some} of {caves} squares with caves; most {most:?}; {kinds:?}");
        assert!(some * 10 > caves && some * 2 < caves);
        let of = |name: &str| kinds.get(name).copied().unwrap_or(0);
        for name in STALACTITES
            .into_iter()
            .chain(["stalagmite_1x1", "round_plate_2x2"])
        {
            assert!(of(name) > 5, "{name}");
        }
        let (cx, cz) = most.1;
        let (world, bottom) = build_around(&reg, &wg, cx * CAVE + CAVE / 2, cz * CAVE + CAVE / 2);
        let built: Vec<_> = (world.sections())
            .flat_map(|(pos, s)| s.iter().map(move |(_, b)| (pos.origin(), b)))
            .filter(|(_, b)| {
                let name = &reg.get(b.kind.shape).unwrap().name;
                name.starts_with("stala") || name.starts_with("round_")
            })
            .map(|(at, b)| brickstead_common::world::Brick {
                kind: b.kind,
                pos: at + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            })
            .filter(|b| b.pos.y > bottom + 700)
            .collect();
        assert!(built.len() > 10, "{}", built.len());
        let loose = unsupported(&reg, &world, &built);
        assert!(loose.is_empty(), "{:?}", loose.first());
    }
}
