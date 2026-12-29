//! How much room there is in the water, by the map animals go by.

use glam::DVec3;

use crate::fauna::way::Look;

/// How far under the surface they keep (units).
const UNDER: f64 = 14.0;
/// How far out it's looked for what's in the way.
const OUT: [f64; 9] = [18.0, 36.0, 60.0, 90.0, 130.0, 180.0, 240.0, 310.0, 400.0];

/// The water at (x, z): how high its bottom is, and how high one can go in it
/// without showing.
pub fn column(look: &Look, at: DVec3) -> Option<(f64, f64)> {
    let s = look.at(at)?;
    let top = s.water?.min(s.roof);
    let depth = top - s.ground;
    (depth > 0.0).then(|| (s.ground, top - UNDER.min(0.4 * depth)))
}

/// How far it's clear round somewhere, and how far down and up.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub clear: f64,
    pub down: f64,
    pub up: f64,
}

/// The room round `at`, no further off than `far`, for one that takes `body`.
/// None if it's no place to be at all.
pub fn round(look: &Look, at: DVec3, body: f64, far: f64) -> Option<Room> {
    let (mut floor, mut top) = column(look, at)?;
    if at.y < floor || at.y > top {
        return None;
    }
    let mut clear = far;
    const D: f64 = std::f64::consts::FRAC_1_SQRT_2;
    let ways = [
        (1.0, 0.0),
        (D, D),
        (0.0, 1.0),
        (-D, D),
        (-1.0, 0.0),
        (-D, -D),
        (0.0, -1.0),
        (D, -D),
    ];
    for (x, z) in ways {
        let mut free = 0.0;
        for r in OUT {
            if free >= clear {
                break;
            }
            let c = column(look, at + DVec3::new(x, 0.0, z) * r);
            let Some((lo, hi)) = c.filter(|c| c.0 + body <= at.y && c.1 >= at.y) else {
                clear = free;
                break;
            };
            (floor, top) = (floor.max(lo), top.min(hi));
            free = r;
        }
    }
    Some(Room {
        // (What's in the way may be a bit nearer than where it was looked.)
        clear: (0.85 * clear).max(4.0),
        down: (at.y - floor - body).max(0.0),
        up: top - at.y,
    })
}

/// Whether nothing's in the way from one place to another, for one that takes
/// `body`.
pub fn open(look: &Look, from: DVec3, to: DVec3, body: f64) -> bool {
    let n = (from.distance(to) / 25.0).ceil().max(1.0);
    (0..=n as u32).all(|k| {
        let p = from.lerp(to, k as f64 / n);
        column(look, p).is_some_and(|(lo, hi)| p.y >= lo + body && p.y <= hi)
    })
}
