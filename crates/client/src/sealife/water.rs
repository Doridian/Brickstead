//! The water as what lives in it knows it: how much room there is, where
//! the bottom and the surface are, and what grows.

use brickstead_common::lattice::{UNITS_PER_STUD, WorldBox};
use brickstead_common::water::{Fluid, Q};
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::swell;
use glam::DVec3;

use crate::terrain::Terrain;

/// How far under the lowest the surface gets they keep (units).
const UNDER: f64 = 12.0;

pub trait Water {
    /// How far it is from `at` to the nearest that's in the way, `reach` at
    /// the most, and which way leads from it. None if there's no water at
    /// `at`.
    fn room(&self, at: DVec3, reach: f64) -> Option<(f64, DVec3)>;
    /// The bottom of the water at (x, z), and how high one can go there without
    /// showing above the waves, if there's some about as high as `y`.
    fn column(&self, x: f64, z: f64, y: f64) -> Option<(f64, f64)>;
    /// Whether nothing's in the way from one place to another.
    fn open(&self, from: DVec3, to: DVec3) -> bool;
    /// How high what's under `at` is, if that's within `far`.
    fn under(&self, at: DVec3, far: f64) -> Option<f64>;
    /// Places on boats' hulls within `reach` of `at`: some, not all.
    fn boats(&self, at: DVec3, reach: f64, found: &mut Vec<DVec3>);
}

/// How high the water's surface is at (x, z), if there's some by nature.
pub fn level(t: &Terrain, x: f64, z: f64) -> Option<f64> {
    let level = t.generated().water_level(x as i64, z as i64) as f64;
    (level > t.ground(x, z)).then_some(level)
}

/// The water at (x, z) nearest to `y`, up to `far` off: from where to where.
/// (It goes by what's there, not by what's generated, which can take a
/// millisecond to work out where nobody's been.)
fn waters(t: &Terrain, (x, z): (f64, f64), y: f64, (down, up): (f64, f64)) -> Option<(f64, f64)> {
    let (stud, q) = (UNITS_PER_STUD as f64, Q as f64);
    let spans = t.world().fluid_spans(
        (x / stud).floor() as i64,
        (z / stud).floor() as i64,
        ((y - down) * q).floor() as i64,
        ((y + up) * q).ceil() as i64,
    );
    let mut best: Option<(f64, f64)> = None;
    let mut last: Option<(i64, i64)> = None;
    for s in spans.iter().filter(|s| s.3 == Fluid::Water) {
        // (What a player let in and what was there are apart, but one water.)
        let whole = match last {
            Some((lo, hi)) if s.0 <= hi => (lo, s.1),
            _ => (s.0, s.1),
        };
        last = Some(whole);
        let (lo, hi) = (whole.0 as f64 / q, whole.1 as f64 / q);
        let off = |(lo, hi): (f64, f64)| (lo - y).max(y - hi).max(0.0);
        if best.is_none_or(|b| b.0 == lo || off((lo, hi)) < off(b)) {
            best = Some((lo, hi));
        }
    }
    best
}

/// How high one can go in water from `bottom` to `top`.
fn ceiling(t: &Terrain, bottom: f64, top: f64) -> f64 {
    let depth = top - bottom;
    let waves = (t.surface.as_ref())
        .filter(|_| top == SEA_LEVEL as f64)
        .map_or(0.0, |s| s.sea.part(swell::calm(depth)) * s.sea.most());
    top - UNDER.min(0.4 * depth) - waves
}

/// How far down the bottom's looked for.
const DEEP: f64 = 1900.0;

impl Water for Terrain {
    fn room(&self, at: DVec3, reach: f64) -> Option<(f64, DVec3)> {
        let waves = self.surface.as_ref().map_or(0.0, |s| s.sea.most());
        let up = reach + UNDER + waves + 1.0;
        let (_, top) =
            waters(self, (at.x, at.z), at.y, (1.0, up)).filter(|w| w.0 <= at.y && at.y <= w.1)?;
        // (Mostly the surface is too far up to matter.)
        let over = if top < at.y + up - 0.5 {
            self.column(at.x, at.z, at.y)?.1 - at.y
        } else {
            reach
        };
        let mut best = (over.min(reach), DVec3::NEG_Y);
        let mut near = |lo: DVec3, hi: DVec3| {
            let off = at - at.clamp(lo, hi);
            let far = off.length();
            if far < best.0 {
                // (Right inside of something, up is as good as any.)
                best = (far, off.normalize_or(DVec3::Y));
            }
        };
        let region = WorldBox {
            min: (at - reach).floor().as_i64vec3(),
            max: (at + reach).ceil().as_i64vec3(),
        };
        self.solid_boxes(region, |b| near(b.min.as_dvec3(), b.max.as_dvec3()));
        self.construct_boxes(at - reach, at + reach, |_, lo, hi| near(lo, hi));
        // Water may end without a wall: at a fall, or a room full of air.
        let far = best.0.clamp(5.0, 20.0);
        for way in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
            if best.0 > far * 0.5 && !self.world().wet_at(at + way * far) {
                best = (far * 0.5, -way);
            }
        }
        Some(best)
    }

    fn column(&self, x: f64, z: f64, y: f64) -> Option<(f64, f64)> {
        let (bottom, top) = waters(self, (x, z), y, (DEEP, DEEP))?;
        Some((bottom, ceiling(self, bottom, top)))
    }

    fn open(&self, from: DVec3, to: DVec3) -> bool {
        let way = to - from;
        let far = way.length();
        far < 1.0 || self.raycast_firm(from, way / far, far).is_none()
    }

    fn under(&self, at: DVec3, far: f64) -> Option<f64> {
        let (_, _, down) = self.raycast_firm(at, DVec3::NEG_Y, far)?;
        Some(at.y - down)
    }

    fn boats(&self, at: DVec3, reach: f64, found: &mut Vec<DVec3>) {
        self.construct_boxes(at - reach, at + reach, |_, lo, hi| {
            let p = at.clamp(lo, hi);
            if found.len() < 6 && found.iter().all(|f| f.distance(p) > 40.0) {
                found.push(p);
            }
        });
    }
}

/// The nearest to `at`, within `reach`, of the bricks of such `shapes`: where
/// its foot is.
pub fn growing(t: &Terrain, at: DVec3, reach: f64, shapes: &[&str]) -> Option<DVec3> {
    let reg = t.registry();
    let ids: Vec<_> = shapes.iter().map(|name| reg.by_name(name)).collect();
    let region = WorldBox {
        min: (at - DVec3::new(reach, 60.0, reach)).floor().as_i64vec3(),
        max: (at + DVec3::new(reach, 60.0, reach)).ceil().as_i64vec3(),
    };
    let mut best: Option<DVec3> = None;
    t.world().query(reg, region, |_, b| {
        if !ids.contains(&Some(b.kind.shape)) {
            return;
        }
        let foot = b.pos.as_dvec3();
        let far = |p: DVec3| p.distance_squared(at);
        if best.is_none_or(|b| far(foot) < far(b)) {
            best = Some(foot);
        }
    });
    best
}
