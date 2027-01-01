//! Where the air rises, and sinks: what a glider stays up on. Over
//! volcanoes, the more the angrier they are; before and under storm clouds
//! as they grow; on the side of a hill the wind blows on; in thermals over
//! warm ground by day; and in the depths over the lava. Round about it sinks
//! a little, to make up for that.

use std::f64::consts::TAU;

use brickstead_common::weather::Forced;
use glam::DVec3;

use super::{Look, air, smoothstep};
use crate::noise::{hash2, mix};
use crate::{SEA_LEVEL, biome, realms, volcano};

/// Thermals are one to a cell this wide (units), if any, and last so long
/// (seconds). They reach up to the clouds.
const CELL: f64 = 7000.0;
const LASTS: f64 = 420.0;
const TOP: f64 = 5200.0;
/// Out of 100 cells how many have one at a time.
const CHANCE: u64 = 45;
/// How fast the air goes up in the middle of the best (units a second).
const RISES: f64 = 190.0;
const SALT: u64 = 0x3ea7_4e00_0000_3000;

fn part(h: u64, k: u64) -> f64 {
    (mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 11) as f64 / (1u64 << 53) as f64
}

/// When and in what weather it's asked: the world's seed, seconds on the
/// weather's clock, the weather forced, the time of day (0 to 1 from
/// midnight), and the weather there.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub seed: u64,
    pub secs: f64,
    pub forced: Option<Forced>,
    pub hour: f64,
    pub look: Look,
}

/// A column of warm air going up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thermal {
    /// Its middle at the ground, and how high that is.
    pub x: f64,
    pub z: f64,
    pub ground: f64,
    /// How wide it is (half, units), and how fast it goes up there.
    pub wide: f64,
    pub rises: f64,
    /// How far it leans with the wind for each unit up.
    lean: (f64, f64),
}

impl Thermal {
    /// Where its middle is at height `y`.
    pub fn middle(&self, y: f64) -> (f64, f64) {
        let up = (y - self.ground).max(0.0);
        (self.x + self.lean.0 * up, self.z + self.lean.1 * up)
    }

    /// How fast the air goes up for it at `p`: down a little round it.
    fn at(&self, p: DVec3) -> f64 {
        let (x, z) = self.middle(p.y);
        let k2 = ((p.x - x).powi(2) + (p.z - z).powi(2)) / (self.wide * self.wide);
        if k2 > 9.0 {
            return 0.0;
        }
        let up = p.y - self.ground;
        let high = smoothstep(-20.0, 350.0, up) * (1.0 - smoothstep(0.75 * TOP, TOP, p.y));
        // (Smooth to nothing three widths out.)
        let edge = (1.0 - k2 / 9.0).powi(2);
        self.rises * high * edge * (1.35 / (1.0 + k2 * k2) - 0.35 / (1.0 + 0.2 * k2))
    }
}

impl Now {
    /// The thermal of cell (cx, cz), if it has one.
    fn thermal(&self, cx: i64, cz: i64) -> Option<Thermal> {
        let sun = smoothstep(0.3, 0.42, self.hour) * (1.0 - smoothstep(0.68, 0.8, self.hour));
        let clear = 1.0 - smoothstep(0.55, 0.95, self.look.cover as f64);
        let much = sun * clear * (1.0 - self.look.rain as f64);
        if much <= 0.0 {
            return None;
        }
        let cell = hash2(self.seed ^ SALT, cx, cz);
        let t = self.secs / LASTS + part(cell, 0);
        let turn = t.floor();
        let own = mix(cell ^ (turn as i64 as u64).wrapping_mul(0xd6e8_feb8_6659_fd93));
        if own % 100 >= CHANCE {
            return None;
        }
        let there = smoothstep(0.0, 0.2, t - turn) * (1.0 - smoothstep(0.8, 1.0, t - turn));
        let place = |c: i64, k: u64| (c as f64 + 0.2 + 0.6 * part(own, k)) * CELL;
        let (x, z) = (place(cx, 1), place(cz, 2));
        // Over land, and more of it the warmer that is; not over snow.
        let warm = smoothstep(-0.25, 0.15, biome::temperature(self.seed, x, z));
        if warm <= 0.0 {
            return None;
        }
        let ground = biome::natural_height(self.seed, x, z);
        if ground < SEA_LEVEL as f64 {
            return None;
        }
        // (They'd be blown flat in a gale.)
        let [wx, wz] = self.look.wind.map(|v| v as f64);
        let calm = 1.0 - smoothstep(300.0, 700.0, self.look.blows() as f64);
        Some(Thermal {
            x,
            z,
            ground,
            wide: 480.0 + 420.0 * part(own, 3),
            rises: RISES * (0.55 + 0.45 * part(own, 4)) * warm * there * much * calm,
            lean: (wx / 1100.0, wz / 1100.0),
        })
    }

    /// The thermals round (x, z).
    pub fn thermals(&self, x: f64, z: f64) -> impl Iterator<Item = Thermal> + '_ {
        let (cx, cz) = ((x / CELL).floor() as i64, (z / CELL).floor() as i64);
        (0..9)
            .filter_map(move |i| self.thermal(cx + i % 3 - 1, cz + i / 3 - 1))
            .filter(|t| t.rises > 5.0)
    }

    /// How fast the air goes up at `p` (units a second), but for a tornado's.
    pub fn at(&self, p: DVec3) -> f64 {
        let deep = realms::depth(p.y).1 as f64;
        if deep > 0.0 {
            return deep * self.over_lava(p);
        }
        let here = realms::weather(p.y) as f64;
        if here <= 0.0 {
            return 0.0;
        }
        let warm: f64 = self.thermals(p.x, p.z).map(|t| t.at(p)).sum();
        here * (warm + self.over_volcanoes(p) + self.by_clouds(p) + self.up_slopes(p))
    }

    fn over_volcanoes(&self, p: DVec3) -> f64 {
        let (x, z, r) = (p.x as i64, p.z as i64, 9000);
        let (wx, wz) = air::way(self.seed, self.secs);
        volcano::near(self.seed, (x - r, x + r), (z - r, z + r), 0)
            .filter(|v| !v.underwater)
            .map(|v| {
                let fury = crate::eruption::fury(&v, self.secs, self.forced) as f64;
                let up = p.y - v.lava as f64;
                let tall = volcano::plume_tall(fury);
                let off = volcano::plume_off(up.max(0.0), tall);
                let (dx, dz) = (p.x - v.x as f64 - off * wx, p.z - v.z as f64 - off * wz);
                let wide = v.pool() as f64 * 1.5 + 250.0 + 0.16 * up.max(0.0);
                let k2 = (dx * dx + dz * dz) / (wide * wide);
                if k2 > 9.0 {
                    return 0.0;
                }
                let high =
                    smoothstep(-200.0, 0.0, up) * (1.0 - smoothstep(0.45 * tall, 0.9 * tall, up));
                let edge = (1.0 - k2 / 9.0).powi(2);
                (170.0 + 420.0 * fury) * high * edge / (1.0 + k2 * k2)
            })
            .sum()
    }

    /// Under clouds that grow it goes up, and down with the rain.
    fn by_clouds(&self, p: DVec3) -> f64 {
        let under = smoothstep(400.0, 2500.0, p.y) * (1.0 - smoothstep(5200.0, 9000.0, p.y));
        let l = self.look;
        let grows = smoothstep(0.55, 0.95, l.tower as f64) * (1.0 - l.rain as f64);
        under * (260.0 * grows - 90.0 * l.rain as f64 * l.tower as f64)
    }

    /// Where the wind blows on a slope, it goes up it, and down the far side.
    fn up_slopes(&self, p: DVec3) -> f64 {
        let [wx, wz] = self.look.wind.map(|v| v as f64);
        let blows = (wx * wx + wz * wz).sqrt();
        if blows < 20.0 || p.y > 9000.0 {
            return 0.0;
        }
        const STEP: f64 = 300.0;
        let ground = |s: f64| {
            let (x, z) = (p.x + s * wx / blows, p.z + s * wz / blows);
            biome::natural_height(self.seed, x, z).max(SEA_LEVEL as f64)
        };
        let (before, after) = (ground(-STEP), ground(STEP));
        let rise = (after - before) / (2.0 * STEP);
        let over = (p.y - 0.5 * (before + after)).max(0.0);
        (1.2 * blows.min(500.0) * rise.clamp(-0.35, 0.9)) * (1.0 - smoothstep(300.0, 2600.0, over))
    }

    /// Hot air off the depths' sea of lava, in patches that come and go.
    fn over_lava(&self, p: DVec3) -> f64 {
        let up = p.y - realms::LAVA_LEVEL as f64;
        let near = smoothstep(-10.0, 120.0, up) * (1.0 - smoothstep(1500.0, 3600.0, up));
        let wave = (TAU * (p.x / 3100.0 + self.secs / 300.0)).sin()
            * (TAU * (p.z / 2700.0 - self.secs / 410.0)).cos();
        near * (95.0 + 80.0 * wave)
    }
}
