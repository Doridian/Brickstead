//! What's in a castle's towers and its keep.

use super::furnish::*;
use super::look::Look;
use super::tower::{Stairs, Tower};
use super::*;

/// Furnish tower `t`.
pub fn furnish(b: &mut Works, t: &Tower, look: &Look, h: u64) {
    if t.keep {
        return keep(b, t, look, rnd(h, 80));
    }
    let (x, z) = (t.at.0 + t.size.0 / 2, t.at.1 + t.size.1 / 2);
    for f in 0..t.lifts.len() {
        let h = rnd(t.h, 10 + f as u64);
        let y = t.floor_at(f) * COURSE + if f == 0 { PLATE } else { 0 };
        // In the eye of the stairs, if one still gets by.
        let (at, size) = match h % 6 {
            4 => ((x - 2, z), (4, 1)),
            _ => ((x - 1, z - 1), (2, 2)),
        };
        match h % 6 {
            _ if !t.leaves_way(f, at, size) => {}
            0 | 1 => barrel(b, (x - 1, y, z - 1), h),
            2 => crates(b, (x - 1, y, z - 1), h),
            3 => _ = table(b, (x - 1, y, z - 1), 2, h),
            4 => rack(b, (x - 2, y, z), look),
            _ if t.stairs.is_none() => _ = bed(b, (x - 1, y, z - 3), true, look.banner),
            _ => {}
        }
        if f + 1 == t.lifts.len() && chance(h, 1, 25) {
            coins(b, (x - 2, y, z - 2), (4, 4), h);
        }
        wall_lights(b, t, f, 1);
    }
}

/// A few torches on the walls of a floor, on the sides that have room.
fn wall_lights(b: &mut Works, t: &Tower, f: usize, most: usize) {
    let inside = t.inside();
    let y = t.floor_at(f) * COURSE + 4 * COURSE;
    let (w, d) = t.size;
    let mut n = 0;
    for side in [2, 3, 1, 0] {
        let (dx, dz) = mask::SIDES[side];
        let long = if dx == 0 { w } else { d };
        let spot = (0..long / 2 - 2).find_map(|off| {
            let a = long / 2 + off;
            let from = |i: i64| match side {
                0 => (a, i),
                1 => (a, d - 1 - i),
                2 => (i, a),
                _ => (w - 1 - i, a),
            };
            let i = (0..w.max(d) / 2).find(|&i| {
                let (x, z) = from(i);
                inside.has(t.at.0 + x, t.at.1 + z)
            })?;
            let (x, z) = from(i);
            let (x, z) = (t.at.0 + x, t.at.1 + z);
            // (On stone, not on a pane or over a doorway.)
            let solid = !b.free((x + dx, z + dz), (y, y + COURSE));
            (solid && b.free((x, z), (y - 2 * COURSE, y + 2 * COURSE))).then_some((x, z))
        });
        if let Some((x, z)) = spot {
            sconce(b, (x, y, z), side);
            n += 1;
        }
        if n == most {
            return;
        }
    }
}

/// The keep: stores below, the lord's hall over them, rooms to sleep and
/// read in, and at the top what it's all there to guard.
fn keep(b: &mut Works, t: &Tower, look: &Look, h: u64) {
    let ((x, z), (w, d)) = (t.at, t.size);
    let e = t.thick;
    // Where the stairs start.
    let to = match &t.stairs {
        Some(Stairs::Flights((_, z))) => *z,
        _ => z + d - e,
    };
    let (x0, x1, z0) = (x + e, x + w - e, z + e);
    let inset = if t.form == Form::Square { 0 } else { 4 };
    let (left, right) = (x0 + inset, x1 - inset);
    let last = t.lifts.len() - 1;
    for f in 0..t.lifts.len() {
        let y = t.floor_at(f) * COURSE + if f == 0 { PLATE } else { 0 };
        // The way from the door to the stairs, and along them.
        b.keep((x0, y, to - 2), (x1 - x0, tower::HEAD * COURSE, 2));
        if f == 0 {
            b.keep((x + w / 2 - 1, y, z0), (2, tower::HEAD * COURSE, to - z0));
        }
        wall_lights(b, t, f, 4);
        let hf = rnd(h, f as u64);
        if f == last {
            // Gold, in chests along the wall.
            chest(b, (left, y, z0 + 2));
            chest(b, (right - 4, y, z0 + 2));
            if w >= 24 {
                chest(b, (x + w / 2 - 2, y, z0 + 2));
            }
            coins(b, (left, y, z0 + 3), (right - left, 3), hf);
            rack(b, (left, y, to - 4), look);
            continue;
        }
        match f {
            0 => {
                for (k, i) in (left..right - 1).step_by(2).enumerate() {
                    let hk = rnd(hf, k as u64);
                    for (n, j) in [z0, to - 5].into_iter().enumerate() {
                        match (hk >> (8 * n)) % 4 {
                            0 | 1 => barrel(b, (i, y, j), hk),
                            2 => crates(b, (i, y, j), hk),
                            _ => {}
                        }
                    }
                }
            }
            1 => {
                throne(b, (left, y, to - 6), look);
                let long = (right - left - 8).clamp(4, 10);
                if table(b, (right - long - 1, y, z0 + 3), long, hf) {
                    bench(b, (right - long - 1, y, z0 + 2), long);
                    bench(b, (right - long - 1, y, z0 + 5), long);
                }
                hearth(b, (left, y, z0));
            }
            2 => {
                bed(b, (left, y, z0), true, look.banner);
                bed(b, (left + 2, y, z0), true, look.banner);
                shelves(b, (right - 5, y, z0), hf);
                table(b, (right - 5, y, z0 + 3), 4, hf);
                hearth(b, (x + w / 2 - 2, y, z0));
            }
            _ => {
                for i in (left..right - 4).step_by(5) {
                    shelves(b, (i, y, z0), rnd(hf, i as u64));
                }
                table(b, (x + w / 2 - 3, y, z0 + 4), 6, hf);
            }
        }
    }
}
