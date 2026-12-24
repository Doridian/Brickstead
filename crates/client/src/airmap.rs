//! A map of the weather round the camera, for the clouds to be drawn by:
//! what's overhead is what falls, and a front is seen from far off.
//!
//! It drifts with the air (`air::gone`), as the clouds do, so its points
//! stay over the same clouds. A new one is worked out a few rows a frame
//! and takes the old one's place each second; what has changed in between
//! is little.

use std::sync::Arc;

use glam::DVec3;
use superbrick_common::weather::Forced;
use superbrick_worldgen::weather::{self, air};

/// Points along each side, and units between them. (`AIR_SIDE` and
/// `AIR_STEP` in `clouds.wgsl`.)
pub const SIDE: usize = 64;
pub const STEP: f64 = 4000.0;
/// Seconds a new map takes.
const TAKES: f64 = 1.0;
/// How far (points) the camera may get from the middle before there has to
/// be a new one at once: only ever by being somewhere else all of a sudden.
const ASTRAY: i64 = 8;

/// A whole map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    /// Its first point (in steps), in the frame that drifts.
    from: (i64, i64),
    /// Cloud cover, rain, how high it towers and the high veil, 0 to 255
    /// each, row by row in z.
    pub cells: Vec<[u8; 4]>,
    /// How stormy it is, with lightning, 0 to 255.
    storms: Vec<u8>,
}

/// The rows of the next one done so far.
struct Next {
    map: Map,
    /// Rows due by now.
    due: f64,
}

pub struct AirMap {
    seed: u64,
    now: Option<Arc<Map>>,
    next: Option<Next>,
    /// Whatever was forced, when that was worked out.
    forced: Option<Forced>,
    /// What time of year it is.
    pub year: superbrick_common::season::Year,
    gone: (f64, f64),
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl AirMap {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            now: None,
            next: None,
            forced: None,
            year: Default::default(),
            gone: (0.0, 0.0),
        }
    }

    fn row(&self, map: &mut Map, secs: f64) {
        let j = (map.cells.len() / SIDE) as i64;
        for i in 0..SIDE as i64 {
            let x = (map.from.0 + i) as f64 * STEP + self.gone.0;
            let z = (map.from.1 + j) as f64 * STEP + self.gone.1;
            let look = weather::at(self.seed, x, z, secs, self.forced);
            map.cells
                .push([look.cover, look.rain, look.tower, look.veil].map(byte));
            // (Snowstorms have no lightning.)
            let snow = match look.storm > 0.0 {
                true => weather::snow(self.seed, DVec3::new(x, 0.0, z), &self.year, self.forced),
                false => 0.0,
            };
            map.storms.push(byte(look.storm * (1.0 - snow)));
        }
    }

    /// `dt` seconds on, at `secs` on the weather's clock with the camera at
    /// `cam`.
    pub fn step(&mut self, dt: f64, cam: DVec3, secs: f64, forced: Option<Forced>) -> Arc<Map> {
        self.gone = air::gone(self.seed, secs);
        let first = |v: f64, gone: f64| ((v - gone) / STEP).round() as i64 - SIDE as i64 / 2;
        let from = (first(cam.x, self.gone.0), first(cam.z, self.gone.1));
        let astray =
            |m: &Arc<Map>| (m.from.0 - from.0).abs().max((m.from.1 - from.1).abs()) > ASTRAY;
        let all = self.now.as_ref().is_none_or(astray) || forced != self.forced;
        self.forced = forced;
        if all {
            self.next = None;
        }
        let mut next = self.next.take().unwrap_or_else(|| Next {
            map: Map {
                from,
                cells: Vec::with_capacity(SIDE * SIDE),
                storms: Vec::with_capacity(SIDE * SIDE),
            },
            due: 0.0,
        });
        next.due += SIDE as f64 * dt / TAKES;
        let due = if all { SIDE } else { next.due as usize };
        while next.map.cells.len() < due.min(SIDE) * SIDE {
            self.row(&mut next.map, secs);
        }
        if next.map.cells.len() == SIDE * SIDE {
            let map = Arc::new(next.map);
            // (The same one again needn't be uploaded again.)
            if self.now.as_deref() != Some(&*map) {
                self.now = Some(map);
            }
        } else {
            self.next = Some(next);
        }
        self.now.clone().unwrap_or_default()
    }

    /// How stormy (with lightning) it is at (x, z), 0 to 1.
    pub fn storm_at(&self, x: f64, z: f64) -> f32 {
        let Some(map) = &self.now else {
            return 0.0;
        };
        let i = ((x - self.gone.0) / STEP).round() as i64 - map.from.0;
        let j = ((z - self.gone.1) / STEP).round() as i64 - map.from.1;
        let on = 0..SIDE as i64;
        if !on.contains(&i) || !on.contains(&j) {
            return 0.0;
        }
        map.storms[j as usize * SIDE + i as usize] as f32 / 255.0
    }

    /// How stormy it is where it's worst round about.
    pub fn stormiest(&self) -> f32 {
        let most = |m: &Arc<Map>| m.storms.iter().copied().max().unwrap_or(0);
        self.now.as_ref().map_or(0, most) as f32 / 255.0
    }

    /// How far (units) the camera at `cam` is from the map's first point.
    pub fn off(&self, cam: DVec3) -> [f32; 2] {
        let from = self.now.as_ref().map_or((0, 0), |m| m.from);
        [
            (cam.x - self.gone.0 - from.0 as f64 * STEP) as f32,
            (cam.z - self.gone.1 - from.1 as f64 * STEP) as f32,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moving about, and as time goes by, the weather over a place is never
    /// all of a sudden another; and it's what falls there.
    #[test]
    fn the_map_goes_on_smoothly() {
        let mut air = AirMap::new(55);
        let over = |air: &AirMap, map: &Map, cam: DVec3| {
            let [x, z] = air.off(cam).map(|v| v as f64 / STEP);
            let (i, j) = (x as usize, z as usize);
            let (fx, fz) = (x.fract(), z.fract());
            let at = |i: usize, j: usize| map.cells[j * SIDE + i].map(|v| v as f64 / 255.0);
            std::array::from_fn::<f64, 4, _>(|k| {
                (at(i, j)[k] * (1.0 - fx) + at(i + 1, j)[k] * fx) * (1.0 - fz)
                    + (at(i, j + 1)[k] * (1.0 - fx) + at(i + 1, j + 1)[k] * fx) * fz
            })
        };
        let mut was: Option<[f64; 4]> = None;
        let mut off = 0.0;
        let mut n = 0.0;
        for i in 0..30 * 600 {
            let secs = 50_000.0 + i as f64 / 30.0;
            let cam = DVec3::new(20_000.0 + 25.0 * i as f64, 200.0, 60_000.0);
            let map = air.step(1.0 / 30.0, cam, secs, None);
            let is = over(&air, &map, cam);
            if let Some(was) = was {
                for k in 0..4 {
                    assert!((is[k] - was[k]).abs() < 0.08, "at {secs}: {was:?} {is:?}");
                }
            }
            was = Some(is);
            let look = weather::at(55, cam.x, cam.z, secs, None);
            off += (is[0] - look.cover as f64).abs() + (is[1] - look.rain as f64).abs();
            n += 2.0;
        }
        assert!(off / n < 0.05, "{} off what's there", off / n);
    }
}
