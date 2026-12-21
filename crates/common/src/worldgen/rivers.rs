//! Rivers: channels along the zero line of a warped noise field, as wide
//! as the climate is wet (they thin out and end where it's dry). Each
//! has a level, the smoothed land's height a few courses down in steps of
//! two courses, so a river runs in pools that step down (or up: it
//! follows the land, not a drainage map) at falls. The land is cut down to
//! a bed under the water, a plate-high shore beside it, and eased up into
//! the hills around; where the land is lower than the shore it's built up
//! to it. At the sea a river's level is the sea's. There are none right
//! round the origin, where players start. Where the land along a river
//! peaks, it runs away both ways from a spring welling up among stones;
//! where it dips, the two reaches meet and stand still.
//!
//! All of it is a function of the point, so any section can work out its
//! rivers alone.

use glam::DVec2;

use super::noise::{gradient2, mix};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, biome};

const RIVER_SALT: u64 = 0x51e7_0000_0000_0031;
const WARP_SALT: u64 = 0x51e7_0000_0000_0032;

/// How far apart rivers run, roughly (the field's wavelength), in units.
const SPACING: f64 = 2800.0;
/// The meanders: how far the field is pushed about, and over what.
const WARP: f64 = 320.0;
const WARP_SCALE: f64 = 900.0;
/// The steps a river's level takes.
const STEP: i64 = 2 * COURSE;
/// The grid the land's height is smoothed over for the level.
const GRID: f64 = 640.0;
/// The widest a river is (half its width), in units.
const MAX_WIDTH: f64 = 50.0;
/// The narrowest a river is before it ends.
const MIN_WIDTH: f64 = 12.0;

/// A point in or by a river.
#[derive(Clone, Copy, Debug)]
pub struct River {
    /// The water's level, in units (a multiple of a plate).
    pub level: i64,
    /// How far the point is from the river's middle, in units.
    pub off: f64,
    /// Half the river's width, in units: the water reaches this far.
    pub width: f64,
    /// Which way the water runs (unit length), and how fast in units a
    /// second.
    pub dir: DVec2,
    pub speed: f64,
    /// How near the spring the river rises from, if it rises here: 1 over
    /// it, 0 a little past its water.
    pub spring: f64,
    /// The highest the river stands near the point, up or down it: by a
    /// fall, its banks hold the upper pool's water in, not the lower's.
    pub bank: i64,
}

impl River {
    /// Whether the point is under the river's water.
    pub fn wet(&self) -> bool {
        self.off < self.width
    }

    /// How far out the valley goes from the middle.
    fn valley(&self) -> f64 {
        3.0 * self.width + 60.0
    }

    /// The land at the point, given what it would be without the river.
    pub fn shape(&self, land: i64) -> i64 {
        let level = self.level;
        let shore = self.bank + PLATE;
        if self.wet() {
            let depth = (0.5 * self.width).clamp(12.0, 30.0);
            let t = self.off / self.width;
            let bed = level - (depth * (1.0 - t * t)).round() as i64 - PLATE;
            return land.min(bed);
        }
        let t = ((self.off - self.width) / (self.valley() - self.width)).clamp(0.0, 1.0);
        if land > shore {
            // Eased up from the shore into the land around.
            let ease = t * t * (3.0 - 2.0 * t);
            shore + ((land - shore) as f64 * ease).round() as i64
        } else if self.bank > SEA_LEVEL && self.off < self.width + 2.0 * STUD as f64 {
            // A bank built up to hold the water in.
            shore
        } else {
            land
        }
    }
}

fn field(seed: u64, p: DVec2) -> f64 {
    let w = p / WARP_SCALE;
    let warped = p + WARP
        * DVec2::new(
            gradient2(mix(seed ^ WARP_SALT), w.x, w.y),
            gradient2(mix(seed ^ WARP_SALT ^ 1), w.x + 31.7, w.y - 12.3),
        );
    gradient2(
        mix(seed ^ RIVER_SALT),
        warped.x / SPACING,
        warped.y / SPACING,
    )
}

/// The land's height smoothed over the level grid, keeping the grid's
/// points it has looked up (a river looks at a few points close by).
struct Smooth {
    seed: u64,
    seen: Vec<((i64, i64), f64)>,
}

impl Smooth {
    fn at(&mut self, p: DVec2) -> f64 {
        let g = p / GRID;
        let (x0, z0) = (g.x.floor(), g.y.floor());
        let (fx, fz) = (g.x - x0, g.y - z0);
        let (i0, j0) = (x0 as i64, z0 as i64);
        let mut at = |i: i64, j: i64| {
            let k = (i0 + i, j0 + j);
            if let Some(&(_, h)) = self.seen.iter().find(|s| s.0 == k) {
                return h;
            }
            let h = biome::land_height(self.seed, k.0 as f64 * GRID, k.1 as f64 * GRID);
            self.seen.push((k, h));
            h
        };
        let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
        (a * (1.0 - fx) + b * fx) * (1.0 - fz) + (c * (1.0 - fx) + d * fx) * fz
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The river at (x, z), if it's in one or in its valley.
pub fn at(seed: u64, x: f64, z: f64) -> Option<River> {
    let p = DVec2::new(x, z);
    let f = field(seed, p);
    // Far from any zero line (the field's slope is about 1 / SPACING).
    if f.abs() > 0.12 {
        return None;
    }
    const H: f64 = 4.0;
    let grad = DVec2::new(
        field(seed, p + DVec2::new(H, 0.0)) - field(seed, p - DVec2::new(H, 0.0)),
        field(seed, p + DVec2::new(0.0, H)) - field(seed, p - DVec2::new(0.0, H)),
    ) / (2.0 * H);
    let slope = grad.length();
    if slope < 1e-9 {
        return None;
    }
    let off = f.abs() / slope;
    let wet = biome::climate(seed, x, z).1;
    // Thinning out where it's dry, and round where players start (they
    // start on dry land).
    let width = MAX_WIDTH * smoothstep(-0.55, 0.15, wet) * smoothstep(250.0, 700.0, p.length());
    if width < MIN_WIDTH || off > 3.0 * width + 60.0 {
        return None;
    }
    let mut smooth = Smooth {
        seed,
        seen: Vec::with_capacity(8),
    };
    let level_of = |land: f64| {
        (((land - (3 * COURSE) as f64 - SEA_LEVEL as f64) / STEP as f64).floor() as i64 * STEP
            + SEA_LEVEL)
            .max(SEA_LEVEL)
    };
    // The level across the river is its middle's, so the water stands
    // level from bank to bank.
    let mid = p - grad / slope * (f / slope);
    let level = level_of(smooth.at(mid));
    // Along the zero line, downhill on the smoothed land.
    let mut dir = DVec2::new(-grad.y, grad.x) / slope;
    let mut fall_at =
        |q: DVec2, d: DVec2| smooth.at(q + d * FALL_SPAN) - smooth.at(q - d * FALL_SPAN);
    let fall = fall_at(p, dir);
    if fall > 0.0 {
        dir = -dir;
    }
    // Where the land along it peaks (upstream) or dips (downstream) close
    // by, the water slows to a stand. A peak is a spring.
    let mut crest = |d: DVec2| -> Option<f64> {
        // Going `d` from p, the first place it stops falling, if near.
        if fall_at(p + d * NEAR, dir) <= 0.0 {
            return None;
        }
        let (mut lo, mut hi) = (0.0, NEAR);
        for _ in 0..6 {
            let mid = 0.5 * (lo + hi);
            if fall_at(p + d * mid, dir) > 0.0 {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Some(0.5 * (lo + hi))
    };
    let upstream = crest(-dir);
    let still = upstream.unwrap_or(NEAR).min(crest(dir).unwrap_or(NEAR));
    // Pools close by up and down it (a little further than the valley is
    // wide, so a fall's banks reach round it).
    let look = width + 2.0 * STUD as f64 + FALL_SPAN;
    // At a spring the land along it peaks: look there too; and close by,
    // where a step in the level crosses the river's edge.
    let bank = [
        look,
        -look,
        -upstream.unwrap_or(look),
        2.0 * STUD as f64,
        -2.0 * STUD as f64,
    ]
    .into_iter()
    .map(|t| level_of(smooth.at(mid + dir * t)))
    .fold(level, i64::max);

    let speed =
        (30.0 + 1500.0 * fall.abs() / (2.0 * FALL_SPAN)).min(120.0) * smoothstep(0.0, NEAR, still);
    let spring = upstream.map_or(0.0, |t| {
        1.0 - smoothstep(0.3 * width, width + 30.0, t.hypot(off))
    });
    Some(River {
        level,
        off,
        width,
        dir,
        speed,
        spring,
        bank,
    })
}

/// How far either side of a point the land's fall along a river is
/// measured over.
const FALL_SPAN: f64 = 40.0;
/// How far up or down a river a spring or a meeting slows it.
const NEAR: f64 = 120.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rivers_run_in_channels_with_banks() {
        // Find stretches of river in a patch of land and check its shape.
        let seed = 1;
        let mut wet = 0;
        let mut checked = 0;
        for j in 0..200 {
            for i in 0..200 {
                let (x, z) = (i as f64 * 37.0, j as f64 * 41.0 - 3000.0);
                let Some(r) = at(seed, x, z) else { continue };
                assert_eq!(r.level.rem_euclid(PLATE), 0);
                assert!(r.level >= SEA_LEVEL);
                assert!((r.dir.length() - 1.0).abs() < 1e-6);
                assert!((0.0..=120.0).contains(&r.speed) && (0.0..=1.0).contains(&r.spring));
                if r.wet() {
                    wet += 1;
                    assert!(r.shape(r.level + 100) < r.level, "bed under the water");
                } else if r.level > SEA_LEVEL && r.off < r.width + 15.0 {
                    assert!(r.shape(r.level - 50) > r.level, "banks hold it");
                }
                checked += 1;
            }
        }
        assert!(wet > 20, "some river in {checked} points by one: {wet}");
    }
}
