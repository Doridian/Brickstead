//! The swell: long waves the wind raises on open water, the same for the
//! server (what floats rides them) and every client (the surface is drawn
//! moving with them), worked out from where and when alone.
//!
//! A few travelling waves at deep-water speeds, all running roughly the
//! way the weather's wind blows, as high as the weather there is rough
//! (times a roughness of the waters, 1 everywhere for now: rougher seas
//! can come later). They die down where the water is shallow and next to
//! anything standing in it, by a factor worked out on a grid of `CELL`
//! units: each grid corner takes the least of the four cells round it,
//! each cell the least of its stud columns (by how deep the water is
//! there, nothing where it's not water), and a point in between is
//! interpolated from its cell's corners. So wherever the surface is cut
//! into quads along that grid, the quads agree where they meet.

use glam::DVec3;

use crate::weather::{Look, WIND};

/// Units per second² (the player's 11 m/s²).
pub const GRAVITY: f64 = 1100.0;
/// The calm-down grid, in units (4 studs).
pub const CELL: i64 = 40;
/// Water this deep (units) or more has the whole swell.
pub const FULL_DEPTH: f64 = 80.0;
/// Waves: angle off the wind (radians), length (units), share of the
/// first's height.
const WAVES: [(f64, f64, f64); 4] = [
    (0.0, 1700.0, 1.0),
    (0.45, 1100.0, 0.55),
    (-0.5, 780.0, 0.4),
    (0.9, 560.0, 0.25),
];
pub const COUNT: usize = WAVES.len();

/// The swell at one place and weather: each wave's wave vector (radians
/// per unit along x and z), angular speed and height (units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sea {
    pub k: [(f64, f64); COUNT],
    pub omega: [f64; COUNT],
    pub amp: [f64; COUNT],
}

/// How high (units) the first wave is in weather `look`, on waters of
/// `roughness`: gentle, from a few units in fair weather to about ten in
/// a storm.
pub fn strength(look: Look, roughness: f64) -> f64 {
    let l = |v: f32| v.clamp(0.0, 1.0) as f64;
    (2.5 + 2.5 * l(look.cover) + 3.0 * l(look.rain) + 3.0 * l(look.storm)) * roughness
}

/// How rough the waters at (x, z) are: 1 everywhere, for now.
pub fn roughness(_seed: u64, _x: f64, _z: f64) -> f64 {
    1.0
}

impl Sea {
    /// The swell with its first wave `strength` units high.
    pub fn new(strength: f64) -> Self {
        let wind = WIND.1.atan2(WIND.0);
        let mut sea = Sea {
            k: [(0.0, 0.0); COUNT],
            omega: [0.0; COUNT],
            amp: [0.0; COUNT],
        };
        for (i, &(turn, length, share)) in WAVES.iter().enumerate() {
            let kl = std::f64::consts::TAU / length;
            let a = wind + turn;
            sea.k[i] = (kl * a.cos(), kl * a.sin());
            sea.omega[i] = (GRAVITY * kl).sqrt();
            sea.amp[i] = strength * share;
        }
        sea
    }

    /// The swell at (x, z) at `secs` on the weather clock, in weather
    /// `look` (seed for the waters' roughness).
    pub fn at(seed: u64, x: f64, z: f64, look: Look) -> Self {
        Self::new(strength(look, roughness(seed, x, z)))
    }

    /// Each wave's phase at (x, z) at `secs`, wrapped to a turn.
    pub fn phases(&self, x: f64, z: f64, secs: f64) -> [f64; COUNT] {
        std::array::from_fn(|i| {
            (self.k[i].0 * x + self.k[i].1 * z - self.omega[i] * secs)
                .rem_euclid(std::f64::consts::TAU)
        })
    }

    /// How far (units) the open surface is raised at (x, z) at `secs`.
    pub fn height(&self, x: f64, z: f64, secs: f64) -> f64 {
        let ph = self.phases(x, z, secs);
        (0..COUNT).map(|i| self.amp[i] * ph[i].cos()).sum()
    }

    /// How much of the swell the sea has where its `share` is that (0 at
    /// a shore, 1 out in deep water): at the water's edge never more than
    /// a `SURGE`, so in a storm it isn't lifted off the beach.
    pub fn part(&self, share: f64) -> f64 {
        let edge = (SURGE / self.most().max(0.1)).min(1.0);
        edge + (1.0 - edge) * share
    }

    /// The highest the swell can raise the surface.
    pub fn most(&self) -> f64 {
        self.amp.iter().sum()
    }

    /// The swell as the sea at (x, z) really has it, as it's drawn
    /// (`surge` in common.wgsl): made more of when it's calm, and none
    /// where the sea freezes over.
    pub fn felt(seed: u64, x: f64, z: f64, look: Look) -> Self {
        use crate::worldgen::biome;
        if biome::biome(seed, x, z).frozen() {
            return Self::new(0.0);
        }
        let mut sea = Self::at(seed, x, z, look);
        let more = (SURGE / sea.most().max(0.1)).max(1.0);
        for a in &mut sea.amp {
            *a *= more;
        }
        sea
    }

    /// How the water moves (units a second), `depth` units under its
    /// surface: round and round, along with a crest and back under a
    /// trough, less the deeper.
    pub fn motion(&self, x: f64, z: f64, secs: f64, depth: f64) -> DVec3 {
        let ph = self.phases(x, z, secs);
        let mut v = DVec3::ZERO;
        for (i, ph) in ph.into_iter().enumerate() {
            let (kx, kz) = self.k[i];
            let kl = (kx * kx + kz * kz).sqrt();
            let fast = self.amp[i] * self.omega[i] * (-kl * depth.max(0.0)).exp();
            v += fast * DVec3::new(ph.cos() * kx / kl, ph.sin(), ph.cos() * kz / kl);
        }
        v
    }
}

/// At the least, how high (units) the sea surges at its highest, however
/// calm (`SURGE` in common.wgsl too).
pub const SURGE: f64 = 7.0;
/// The swell is never higher than this (units).
pub const HIGHEST: f64 = 30.0;

/// How much of the swell water `depth` units deep has.
pub fn calm(depth: f64) -> f64 {
    let t = (depth / FULL_DEPTH).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A grid corner's share of the swell: the least of the four cells
/// round it (cells by their corner / `CELL`).
pub fn corner(mut cell: impl FnMut(i64, i64) -> f64, gx: i64, gz: i64) -> f64 {
    cell(gx - 1, gz - 1)
        .min(cell(gx, gz - 1))
        .min(cell(gx - 1, gz))
        .min(cell(gx, gz))
}

/// The share of the swell at (x, z), interpolated from its cell's corners
/// (corners by grid index).
pub fn share_at(mut corner: impl FnMut(i64, i64) -> f64, x: f64, z: f64) -> f64 {
    let c = CELL as f64;
    let (gx, gz) = ((x / c).floor(), (z / c).floor());
    let (fx, fz) = (x / c - gx, z / c - gz);
    let (gx, gz) = (gx as i64, gz as i64);
    let a = corner(gx, gz) * (1.0 - fx) + corner(gx + 1, gz) * fx;
    let b = corner(gx, gz + 1) * (1.0 - fx) + corner(gx + 1, gz + 1) * fx;
    a * (1.0 - fz) + b * fz
}

/// A cell's share of the swell from how deep (units, under the surface)
/// each of its stud columns is wet, `None` where one isn't water at the
/// surface: the least of them.
pub fn cell_share(depths: impl IntoIterator<Item = Option<f64>>) -> f64 {
    depths
        .into_iter()
        .map(|d| d.map_or(0.0, calm))
        .fold(1.0, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The swell is gentle, runs the wind's way at deep-water speed, and
    /// changes smoothly.
    #[test]
    fn the_swell_is_gentle_and_travels_with_the_wind() {
        let calm_sea = Sea::new(strength(Weather::Clear.look(), 1.0));
        let storm = Sea::new(strength(Weather::Storm.look(), 1.0));
        assert!(
            calm_sea.most() > 3.0 && calm_sea.most() < 10.0,
            "{}",
            calm_sea.most()
        );
        assert!(
            storm.most() > 15.0 && storm.most() < 30.0,
            "{}",
            storm.most()
        );
        // The first wave's crest moves along the wind at sqrt(g / k).
        let (kx, kz) = storm.k[0];
        let kl = (kx * kx + kz * kz).sqrt();
        let speed = storm.omega[0] / kl;
        assert!((speed - (GRAVITY / kl).sqrt()).abs() < 1e-9);
        assert!(kx * WIND.0 + kz * WIND.1 > 0.0, "with the wind");
        // Steps of a stud change the height by a little.
        let mut most_step: f64 = 0.0;
        for i in 0..1000 {
            let x = i as f64 * 10.0;
            most_step =
                most_step.max((storm.height(x + 10.0, 0.0, 5.0) - storm.height(x, 0.0, 5.0)).abs());
        }
        assert!(most_step < 2.0, "{most_step}");
    }

    use crate::weather::Weather;

    /// The water moves as its surface does: up as fast as it rises, and
    /// forward on a crest.
    #[test]
    fn the_water_moves_with_its_waves() {
        let sea = Sea::new(strength(Weather::Storm.look(), 1.0));
        for i in 0..200 {
            let (x, z, t) = (i as f64 * 37.0, i as f64 * -13.0, i as f64 * 0.21);
            let rising = (sea.height(x, z, t + 1e-4) - sea.height(x, z, t - 1e-4)) / 2e-4;
            let v = sea.motion(x, z, t, 0.0);
            assert!((v.y - rising).abs() < 1e-3, "{} {rising}", v.y);
            assert!(sea.motion(x, z, t, 500.0).length() < 0.5 * v.length().max(1.0) + 6.0);
        }
        // In a storm the water's edge moves no more than on a calm day.
        assert!((sea.part(0.0) * sea.most() - SURGE).abs() < 1e-9);
        assert_eq!(sea.part(1.0), 1.0);
        let crest = Sea {
            amp: [10.0, 0.0, 0.0, 0.0],
            ..sea
        }
        .motion(0.0, 0.0, 0.0, 0.0);
        assert!(crest.x * WIND.0 + crest.z * WIND.1 > 0.0, "{crest}");
        assert!(sea.most() < HIGHEST);
    }

    /// Shallow or blocked cells calm the corners round them, and points in
    /// a cell blend its corners, agreeing along shared edges.
    #[test]
    fn the_swell_calms_near_shores() {
        assert_eq!(cell_share([Some(500.0); 16]), 1.0);
        assert_eq!(cell_share([Some(500.0), None]), 0.0);
        assert!(cell_share([Some(20.0)]) < 0.2);
        // Land in cell (0, 0): its corners calm, the next ring not.
        let cell = |cx: i64, cz: i64| if (cx, cz) == (0, 0) { 0.0 } else { 1.0 };
        assert_eq!(corner(cell, 1, 1), 0.0);
        assert_eq!(corner(cell, 2, 2), 1.0);
        let c = |gx, gz| corner(cell, gx, gz);
        assert_eq!(share_at(c, 40.0, 40.0), 0.0);
        assert!((share_at(c, 60.0, 40.0) - 0.5).abs() < 1e-9);
        assert!((share_at(c, 60.0, 60.0) - 0.75).abs() < 1e-9);
        assert_eq!(share_at(c, 80.0, 80.0), 1.0);
    }
}
