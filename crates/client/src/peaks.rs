//! The caps of smooth cloud over mountain tops: where the land's peaks are
//! round the camera, found a little a frame from the land's natural height,
//! and which of them has a cap now. `caps` in `clouds.wgsl` draws them.

use std::collections::HashMap;

use glam::DVec3;
use superbrick_common::worldgen::{biome::natural_height, volcano};

/// Peaks are looked for one in each cell this wide (units).
const CELL: f64 = 4800.0;
/// Looks along each side of a cell.
const LOOKS: i32 = 8;
/// How far off (cells) they're looked for.
const REACH: i64 = 12;
/// Caps are gone this far off (units), and start to go here.
const FAR: f64 = 56_000.0;
const FADE: f64 = 44_000.0;
/// Only over what's at least this high: the very biggest mountains (about
/// one peak in thirty).
const HIGH: f64 = 3850.0;
/// Not by a higher one this near.
const APART: f64 = 6500.0;
/// Cells looked at in a frame.
const EACH_FRAME: usize = 2;
/// Most caps at once (as in `layers.wgsl`).
pub const MOST: usize = 16;

/// A cap: its middle (world units), half its width across the wind, half
/// its height, how thick it is (0 to 1), and a number to shape it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    pub at: DVec3,
    pub wide: f64,
    pub tall: f64,
    pub thick: f64,
    pub shape: f64,
}

/// Most volcanoes seen to smoke at once (as in `layers.wgsl`).
pub const PLUMES: usize = 6;

/// A volcano's smoke: the middle of its foot (world units), how wide it is
/// there, and how thick (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plume {
    pub at: DVec3,
    pub wide: f64,
    pub thick: f64,
}

/// The smoke over the volcanoes round `cam`, nearest first.
pub fn plumes(seed: u64, cam: DVec3) -> Vec<Plume> {
    let (x, z, r) = (cam.x as i64, cam.z as i64, FAR as i64);
    let mut out: Vec<(f64, Plume)> = volcano::near(seed, (x - r, x + r), (z - r, z + r), 0)
        .filter(|v| !v.underwater)
        .map(|v| {
            let at = DVec3::new(v.x as f64, v.lava as f64, v.z as f64);
            let far = (at.x - cam.x).hypot(at.z - cam.z);
            // Some smoke more than others.
            let much = 0.55 + 0.4 * (at.x * 0.0618034 + at.z * 0.0414214).rem_euclid(1.0);
            let plume = Plume {
                at,
                wide: v.pool() as f64,
                thick: much * ((FAR - far) / (FAR - FADE)).clamp(0.0, 1.0),
            };
            (far, plume)
        })
        .filter(|(_, p)| p.thick > 0.0)
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().take(PLUMES).map(|(_, p)| p).collect()
}

/// The peaks found so far, by cell; none where the land has none.
#[derive(Default)]
pub struct Peaks {
    seen: HashMap<(i64, i64), Option<DVec3>>,
    /// The cells round the middle one, nearest first.
    order: Vec<(i64, i64)>,
}

impl Peaks {
    /// Look at a few more cells round `cam`, and forget those left behind.
    fn look(&mut self, seed: u64, cam: DVec3) {
        if self.order.is_empty() {
            self.order = (-REACH..=REACH)
                .flat_map(|z| (-REACH..=REACH).map(move |x| (x, z)))
                .collect();
            self.order.sort_by_key(|(x, z)| x * x + z * z);
        }
        let (cx, cz) = ((cam.x / CELL).floor() as i64, (cam.z / CELL).floor() as i64);
        let new: Vec<_> = (self.order.iter())
            .map(|(x, z)| (cx + x, cz + z))
            .filter(|c| !self.seen.contains_key(c))
            .take(EACH_FRAME)
            .collect();
        if new.is_empty() {
            return;
        }
        for c in new {
            self.seen.insert(c, peak(seed, c));
        }
        self.seen
            .retain(|(x, z), _| (x - cx).abs().max((z - cz).abs()) <= REACH + 2);
    }

    /// The caps there are round `cam` at `secs` on the weather's clock,
    /// nearest first. They come and go over minutes.
    pub fn caps(&mut self, seed: u64, cam: DVec3, secs: f64) -> Vec<Cap> {
        self.look(seed, cam);
        let flat = |a: DVec3, b: DVec3| (a.x - b.x).hypot(a.z - b.z);
        let peaks: Vec<DVec3> = self.seen.values().flatten().copied().collect();
        let mut caps: Vec<(f64, Cap)> = (peaks.iter())
            .filter(|p| flat(**p, cam) < FAR)
            .filter(|p| !(peaks.iter()).any(|q| (q.y, q.x) > (p.y, p.x) && flat(**p, *q) < APART))
            .filter_map(|p| {
                let shape = (p.x * 0.0618034 + p.z * 0.0414214).rem_euclid(1.0);
                // One in three has one at any time.
                let turn = secs / 420.0 + shape * std::f64::consts::TAU;
                let now = ((turn.sin() - 0.4) * 2.5).clamp(0.0, 1.0);
                let far = ((FAR - flat(*p, cam)) / (FAR - FADE)).clamp(0.0, 1.0);
                let high = ((p.y - HIGH) / 60.0).clamp(0.0, 1.0);
                let thick = now * far * high;
                let wide = 1500.0 + 0.55 * p.y + 700.0 * shape;
                let tall = 0.3 * wide;
                let cap = Cap {
                    at: *p + DVec3::Y * (0.62 * tall),
                    wide,
                    tall,
                    thick,
                    shape,
                };
                (thick > 0.0).then_some((flat(*p, cam), cap))
            })
            .collect();
        caps.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The first left out fades in as it comes to be let in.
        if let Some(out) = caps.get(MOST).map(|c| c.0) {
            for (far, cap) in &mut caps[..MOST] {
                cap.thick *= ((out - *far) / 3000.0).clamp(0.0, 1.0);
            }
        }
        caps.into_iter().take(MOST).map(|(_, c)| c).collect()
    }
}

/// The peak in cell `c`: its highest look, climbed from there to the top,
/// if it's high and the land doesn't rise on out of the cell.
fn peak(seed: u64, c: (i64, i64)) -> Option<DVec3> {
    let step = CELL / LOOKS as f64;
    let at = |x: f64, z: f64| DVec3::new(x, natural_height(seed, x, z), z);
    let (x0, z0) = (c.0 as f64 * CELL, c.1 as f64 * CELL);
    let mut best = (0..LOOKS * LOOKS)
        .map(|i| {
            let (i, j) = ((i % LOOKS) as f64 + 0.5, (i / LOOKS) as f64 + 0.5);
            at(x0 + i * step, z0 + j * step)
        })
        .max_by(|a, b| a.y.total_cmp(&b.y))?;
    // Not worth climbing.
    if best.y < HIGH - 700.0 {
        return None;
    }
    let mut stride = step * 0.5;
    for _ in 0..9 {
        let round = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
            .map(|(x, z)| at(best.x + x * stride, best.z + z * stride));
        match round.into_iter().max_by(|a, b| a.y.total_cmp(&b.y)) {
            Some(up) if up.y > best.y => best = up,
            _ => stride *= 0.5,
        }
    }
    let inside = |v: f64, v0: f64| (v0..v0 + CELL).contains(&v);
    (best.y > HIGH && inside(best.x, x0) && inside(best.z, z0)).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Caps stand over the land's tops, nowhere lower than the land round
    /// them, and no more of them than the shader takes.
    #[test]
    fn caps_stand_over_peaks() {
        let cam = DVec3::new(-111_600.0, 2182.0, -82_500.0);
        let mut peaks = Peaks::default();
        let mut caps = Vec::new();
        for _ in 0..700 {
            caps = peaks.caps(55, cam, 100.0);
        }
        // (They come and go.)
        for k in 0..20 {
            if caps.is_empty() {
                caps = peaks.caps(55, cam, 130.0 * k as f64);
            }
        }
        assert!(!caps.is_empty() && caps.len() <= MOST, "{}", caps.len());
        for c in &caps {
            let here = natural_height(55, c.at.x, c.at.z);
            assert!(c.at.y > here && here > HIGH, "{c:?} over {here}");
            for (x, z) in [(400.0, 0.0), (-400.0, 0.0), (0.0, 400.0), (0.0, -400.0)] {
                let by = natural_height(55, c.at.x + x, c.at.z + z);
                assert!(by < here + 60.0, "{c:?}: {by} by {here}");
            }
            assert!((0.0..=1.0).contains(&c.thick));
        }
        // They stay as they are while the camera does.
        assert_eq!(caps, peaks.caps(55, cam, 100.0));
    }
}
