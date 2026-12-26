//! What the shaders are told of the time of year (`parts/seasons.wgsl`): how
//! far on it is, and how warm the land round about is, as the hot lands and
//! the snow have no autumn. Leaves, turf and snow follow from that where
//! they're drawn, so no mesh changes with the year.

use brickstead_common::season::Year;
use brickstead_worldgen::biome;

/// Cells of the grid along a side, and units between its points: finer than
/// the climate changes, and as far as land is made out.
const SIDE: usize = 8;
const STEP: f64 = 4000.0;

pub struct Climes {
    pub year: Year,
    seed: Option<u64>,
    /// The grid's first point, in steps, and the temperature at each.
    from: (i64, i64),
    warmth: [[f32; 4]; SIDE * SIDE / 4],
}

/// As in the shaders' globals.
pub struct Told {
    /// Chill, turned, withered, blossom.
    pub year: [f32; 4],
    /// The grid's first point from the camera, units between points, and 1
    /// if there's a grid.
    pub grid: [f32; 4],
    pub warmth: [[f32; 4]; SIDE * SIDE / 4],
}

impl Default for Climes {
    fn default() -> Self {
        Self {
            year: Year::default(),
            seed: None,
            from: (0, 0),
            warmth: [[0.0; 4]; SIDE * SIDE / 4],
        }
    }
}

impl Climes {
    /// It's `year` in the world of `seed`, and the camera's at `cam`.
    pub fn set(&mut self, seed: u64, year: Year, cam: glam::DVec3) {
        self.year = year;
        let first = |v: f64| (v / STEP).round() as i64 - SIDE as i64 / 2;
        let from = (first(cam.x), first(cam.z));
        // (A step's leeway, or it'd be made over and over on a line.)
        let near = |a: i64, b: i64| (a - b).abs() <= 1;
        if self.seed == Some(seed) && near(from.0, self.from.0) && near(from.1, self.from.1) {
            return;
        }
        (self.seed, self.from) = (Some(seed), from);
        for k in 0..SIDE * SIDE {
            let at = |from: i64, k: usize| (from + k as i64) as f64 * STEP;
            let (x, z) = (at(from.0, k % SIDE), at(from.1, k / SIDE));
            self.warmth[k / 4][k % 4] = biome::temperature(seed, x, z) as f32;
        }
    }

    pub fn told(&self, cam: glam::DVec3) -> Told {
        let y = &self.year;
        Told {
            year: [y.chill, y.turned, y.withered, y.blossom],
            grid: [
                (self.from.0 as f64 * STEP - cam.x) as f32,
                (self.from.1 as f64 * STEP - cam.z) as f32,
                STEP as f32,
                self.seed.is_some() as u8 as f32,
            ],
            warmth: self.warmth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn the_grid_stays_put_in_the_world_as_one_goes() {
        let mut c = Climes::default();
        let at = |c: &Climes, cam: DVec3| c.told(cam).grid[0] as f64 + cam.x;
        c.set(1, Year::default(), DVec3::ZERO);
        let was = at(&c, DVec3::ZERO);
        for x in 0..8 {
            let cam = DVec3::X * 700.0 * x as f64;
            c.set(1, Year::default(), cam);
            assert!((at(&c, cam) - was).abs() < 0.01);
        }
        let far = DVec3::X * 20_000.0;
        c.set(1, Year::default(), far);
        let [x, _, step, _] = c.told(far).grid;
        assert!(x < -2.0 * step && x + 7.0 * step > 2.0 * step, "round us");
    }
}
