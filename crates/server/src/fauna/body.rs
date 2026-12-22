//! How an animal's body fits where it stands: its nose, flanks, rump and
//! tail out of walls, and its back along the slope under it.
//!
//! This looks at the map some twenty times, so it's done only for those that
//! move, turn or take up another pose, once or twice each tick.

use glam::DVec3;
use superbrick_common::fauna::Body;

use super::way::{Look, Medium, ahead};

/// Along a body it's looked at this often (units): less than a stud, so that
/// nothing's missed.
const EVERY: f64 = 6.5;
/// And it keeps this far (units) off things: a corner may be between two
/// looks.
const OFF: f64 = 1.5;
/// Across a slope its flank may be this much deeper than it is underfoot, or
/// it couldn't go along a hillside at all.
const ACROSS: f64 = 6.0;
/// The steepest a back goes with a slope (its rise over its run).
const STEEP: f64 = 0.9;

#[derive(Clone, Copy, Debug, Default)]
pub struct Fit {
    /// How many places of it are in something. 0: it fits.
    pub jam: u32,
    /// How high its middle is, and how far (radians) its nose is up.
    pub y: f64,
    pub lean: f64,
    /// Where it'd have to go to be out of what it's in.
    pub away: DVec3,
}

impl Fit {
    /// Before it's been looked at.
    pub fn unknown() -> Self {
        Self {
            y: f64::MIN,
            ..Self::default()
        }
    }
}

/// How high the ground is under its front feet and its hind ones, `legs`
/// before and behind it, if that's a step or two off; and under itself.
fn feet(look: &Look, legs: f64, m: &Medium, at: DVec3, yaw: f64) -> Option<(f64, f64, f64)> {
    let Medium::Land { up, down, .. } = *m else {
        return None;
    };
    let here = look.at(at)?.ground;
    let foot = |s: f64| {
        let mut was = here;
        for s in [0.5 * s, s] {
            let g = look.at(at + ahead(yaw) * s).map_or(here, |g| g.ground);
            if g - was > up || was - g > down {
                return here;
            }
            was = g;
        }
        was
    };
    Some((foot(legs), foot(-legs), here))
}

/// Only how it lies along the slope, for those whose body doesn't matter.
pub fn slope(look: &Look, legs: f64, m: &Medium, at: DVec3, yaw: f64) -> Option<Fit> {
    let (front, back, here) = feet(look, legs, m, at, yaw)?;
    let slope = ((front - back) / (2.0 * legs)).clamp(-STEEP, STEEP);
    Some(Fit {
        y: (0.5 * (front + back)).clamp(here - 8.0, here + 8.0),
        lean: slope.atan(),
        ..Fit::default()
    })
}

/// How `body` is at `at`, facing `yaw`. None: there's no ground known there.
pub fn fit(look: &Look, body: &Body, m: &Medium, at: DVec3, yaw: f64) -> Option<Fit> {
    let Medium::Land { up, tall, .. } = *m else {
        return None;
    };
    let dir = ahead(yaw);
    let right = DVec3::new(-dir.z, 0.0, dir.x);
    let (front, back, here) = feet(look, body.legs, m, at, yaw)?;
    let ground = |s: f64| look.at(at + dir * s).map_or(here, |g| g.ground);
    let y = (0.5 * (front + back)).clamp(here - 8.0, here + 8.0);
    let give = body.give();
    let mut out = Fit {
        y,
        ..Fit::default()
    };
    // Along its back: what it could walk up is a slope, and it holds itself
    // to clear that; anything higher is a wall.
    let (mut least, mut most) = (-STEEP, STEEP);
    for (end, was, toward) in [(body.nose, front, 1.0), (body.rump, back, -1.0)] {
        let n = ((end - body.legs) / EVERY).ceil().max(1.0);
        let mut was = was;
        for k in 1..=n as u32 {
            let s = body.legs + (end - body.legs) * k as f64 / n;
            let g = ground(s * toward);
            if g - was > up {
                if g > y + give {
                    out.jam += 1;
                    out.away -= dir * toward;
                }
                break;
            }
            was = g;
            let rise = (g - give - y) / s;
            if toward > 0.0 {
                least = least.max(rise);
            } else {
                most = most.min(-rise);
            }
        }
    }
    // Something narrow just before its nose.
    let tip = at + dir * body.nose;
    for side in [-0.5, 0.5] {
        let g = look.at(tip + right * (side * body.brow));
        if g.is_some_and(|g| g.ground > y + body.nose * least.max(0.0) + give + up) {
            out.jam += 1;
            out.away -= dir;
        }
    }
    let slope = (front - back) / (2.0 * body.legs);
    let slope = slope.min(most).max(least).clamp(-STEEP, STEEP);
    out.lean = slope.atan();
    // Its tail's thin, and gives way to a slope.
    let mut s = body.rump + EVERY;
    while s < body.tail + 0.5 * EVERY {
        if ground(-s.min(body.tail)) > y - slope * s + 2.0 * give {
            out.jam += 1;
            out.away += dir;
        }
        s += EVERY;
    }
    // Both flanks.
    let n = ((body.nose + body.rump) / EVERY).ceil();
    for k in 0..=n as u32 {
        let s = -body.rump + (body.nose + body.rump) * k as f64 / n;
        let wide = if s > 1.3 * body.legs {
            body.brow + OFF
        } else {
            body.half + OFF
        };
        let own = y + slope * s;
        for side in [-1.0, 1.0] {
            let Some(g) = look.at(at + dir * s + right * (side * wide)) else {
                continue;
            };
            let over = own + give + ACROSS;
            let under = g.roof < own + 0.8 * tall && g.top > over;
            if g.ground > over || under {
                out.jam += 1;
                out.away -= right * side;
            }
        }
    }
    Some(out)
}

/// Half the way it needs to walk along.
pub fn width(body: &Body) -> f64 {
    body.half.max(body.brow) + OFF
}

/// Whether there's room at `at` to stand facing any way at all, or nearly.
pub fn roomy(look: &Look, body: &Body, at: DVec3) -> bool {
    let Some(here) = look.at(at) else {
        return false;
    };
    let over = here.ground + 2.0 * body.give();
    (0..16).all(|k| {
        let far = if k % 2 == 0 { 0.95 } else { 0.5 };
        let p = at + ahead(k as f64 * 0.393) * far * body.nose;
        look.at(p).is_none_or(|s| s.ground <= over)
    })
}

/// Whether there's something on both sides of it, too near for it to turn
/// round.
pub fn hemmed(look: &Look, body: &Body, at: DVec3, yaw: f64) -> bool {
    let Some(here) = look.at(at) else {
        return false;
    };
    let over = here.ground + 2.0 * body.give();
    let right = ahead(yaw - std::f64::consts::FRAC_PI_2);
    [-1.0, 1.0].into_iter().all(|side| {
        (1..=4).any(|k| {
            let p = at + right * (side * 0.25 * k as f64 * body.nose);
            look.at(p).is_some_and(|s| s.ground > over)
        })
    })
}
