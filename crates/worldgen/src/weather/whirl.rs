//! What turns: tornadoes and hurricanes. Both are rare, and both come from
//! the seed and the weather's clock alone, as all weather does.
//!
//! A tornado hangs from the strongest storms on a low's cold front, goes
//! along with them, and is on the ground for a few minutes. Before it comes
//! down there's an [`Twister::omen`] of it. A hurricane is a low of its own
//! over a warm ocean, slow and huge, with a calm eye; over land it dies.

use std::f64::consts::TAU;

use brickstead_common::weather::{Forced, Weather};
use glam::DVec3;

use super::{WIND, air, smoothstep};
use crate::biome;
use crate::noise::{hash2, mix};

const SALT: u64 = 0x3ea7_4e00_0000_2000;
/// Nearer than this to the world's origin, where players start, there's
/// none of it, and past that all.
const HOME: (f64, f64) = (25_000.0, 45_000.0);

fn part(h: u64, k: u64) -> f64 {
    (mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 11) as f64 / (1u64 << 53) as f64
}

fn away_from_home(x: f64, z: f64) -> f64 {
    smoothstep(HOME.0, HOME.1, (x * x + z * z).sqrt())
}

/// How far (units) from it a tornado's wind is felt.
pub const TWISTER_REACH: f64 = 9000.0;
/// How far its storm goes, and how far off there's an omen of it.
const CELL: f64 = 44_000.0;
const OMEN: f64 = 60_000.0;
/// Seconds it's on the ground, that it takes to come down and to go up
/// again, and that there's an omen before it does.
const DOWN: f64 = 240.0;
const COMES: f64 = 35.0;
const WARNS: f64 = 100.0;
/// Out of 100 lows how many have one.
const TWISTERS: u64 = 40;
/// How fast (units a second) the air goes round it at most, and up in it.
const SPIN: f64 = 2300.0;
const DRAW: f64 = 1300.0;
/// How high it goes: into the clouds.
pub const TOP: f64 = 5600.0;

/// A tornado, or one that's about to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Twister {
    /// Its foot.
    pub x: f64,
    pub z: f64,
    /// How far down it has come, 0 to 1 (on the ground), and how much of an
    /// omen there is of it by it.
    pub down: f64,
    pub omen: f64,
    /// How wide (units) the air that goes round fastest is at its foot.
    pub wide: f64,
    /// Which way its top leans, and how far (units).
    pub lean: (f64, f64),
}

/// How far down a tornado is `t` seconds after it starts to come.
fn down(t: f64) -> f64 {
    smoothstep(0.0, COMES, t) * (1.0 - smoothstep(DOWN - COMES, DOWN, t))
}

/// How much of an omen there is by then.
fn omen(t: f64) -> f64 {
    smoothstep(-WARNS, -WARNS + 40.0, t) * (1.0 - smoothstep(DOWN - COMES, DOWN + 30.0, t))
}

impl Twister {
    fn new(own: u64, t: f64, (x, z): (f64, f64)) -> Self {
        // It wanders to and fro under its storm.
        let sway = |k: u64, slow: f64| (TAU * (t / slow + part(own, k))).sin();
        Self {
            x: x + 1500.0 * sway(1, 97.0) + 350.0 * sway(2, 23.0),
            z: z + 1500.0 * sway(3, 113.0) + 350.0 * sway(4, 29.0),
            down: down(t),
            omen: omen(t),
            wide: 340.0 + 380.0 * part(own, 5).powi(2),
            lean: (600.0 * sway(6, 71.0), 600.0 * sway(7, 83.0)),
        }
    }

    /// Where its middle is at height `y`.
    pub fn middle(&self, y: f64) -> (f64, f64) {
        let u = (y / TOP).clamp(0.0, 1.0);
        (self.x + self.lean.0 * u * u, self.z + self.lean.1 * u * u)
    }

    /// How the air goes at `p` for it (units a second).
    pub fn wind(&self, p: DVec3) -> DVec3 {
        let (mx, mz) = self.middle(p.y);
        let (dx, dz) = (p.x - mx, p.z - mz);
        let r = (dx * dx + dz * dz).sqrt();
        let fades = 1.0 - smoothstep(0.35 * TWISTER_REACH, TWISTER_REACH, r);
        let high = 1.0 - smoothstep(TOP, TOP + 1800.0, p.y);
        let much = self.down * fades * high;
        if much <= 0.0 {
            return DVec3::ZERO;
        }
        // Wider the higher.
        let k = r / (self.wide * (1.0 + (p.y / 2500.0).max(0.0)));
        let round = SPIN * 2.0 * k / (1.0 + k * k);
        // In along the ground, and up in the middle.
        let low = 1.0 - smoothstep(200.0, 1600.0, p.y);
        let (ox, oz) = (dx / r.max(1.0), dz / r.max(1.0));
        let inward = 0.45 * round * low;
        let up = DRAW / (1.0 + 0.4 * k * k).powi(2);
        much * DVec3::new(round * oz - inward * ox, up, -round * ox - inward * oz)
    }
}

/// The tornadoes near (x, z), nearest first.
pub fn twisters(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Forced>) -> Vec<Twister> {
    if let Some(f) = forced {
        // It comes down a little way off whoever asked, and past them.
        if f.kind != Weather::Tornado {
            return Vec::new();
        }
        let t = secs - f.since - 25.0;
        let (sx, sz) = air::steering(seed, f.since);
        let way = 0.4 * (t - 0.5 * DOWN);
        let at = (f.x + way * sx - 11.0 * sz, f.z + way * sz + 11.0 * sx);
        let own = f.since.to_bits();
        let one = Twister::new(own, t, at);
        return (one.omen > 0.0).then_some(one).into_iter().collect();
    }
    let (gx, gz) = air::gone(seed, secs);
    let mut all: Vec<(f64, Twister)> = air::near(seed, x - gx, z - gz, secs)
        .iter()
        .flatten()
        .filter_map(|low| {
            let own = mix(low.own ^ SALT);
            if own % 100 >= TWISTERS || low.deep < 0.6 {
                return None;
            }
            let t = low.since(0.35 + 0.25 * part(own, 8));
            if !(-WARNS..DOWN + 30.0).contains(&t) {
                return None;
            }
            // Just ahead of the front, where its storms draw the warm air
            // in, sliding out along it.
            let r = low.reach * (0.32 + 0.14 * part(own, 9)) + 25.0 * t;
            let (fx, fz) = low.on_front(r, 1500.0);
            let mut one = Twister::new(own, t, (fx + gx, fz + gz));
            // Not where it's cold or dry, nor where players start.
            let (warm, wet) = biome::climate(seed, one.x, one.z);
            let may = away_from_home(one.x, one.z)
                * smoothstep(-0.12, 0.0, warm)
                * (1.0 - super::parched((warm, wet)));
            one.down *= may;
            one.omen *= may;
            let far = ((one.x - x).powi(2) + (one.z - z).powi(2)).sqrt();
            (one.omen > 0.0).then_some((far, one))
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|a| a.1).collect()
}

/// Hurricanes come one at a time to cells this wide (units), and last this
/// long (seconds), in so many of a hundred.
const SEAS: f64 = 1_000_000.0;
const LASTS: f64 = 6000.0;
const CHANCE: u64 = 45;
/// How fast one goes (units a second), and how far it reaches.
const GOES: f64 = 90.0;
const REACH: f64 = 150_000.0;

/// A hurricane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hurricane {
    /// The middle of its eye.
    pub x: f64,
    pub z: f64,
    /// How strong it is, 0 to 1.
    pub strong: f64,
    /// How wide its eye is (half, units).
    pub eye: f64,
    /// How far its bands have turned.
    turned: f64,
}

/// What a hurricane does in one place, 0 to 1 each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bands {
    /// How much of the sky's its own there, and how much of that's cloud
    /// and rain.
    pub within: f64,
    pub cloud: f64,
    pub rain: f64,
    /// The wind by the ground, units a second.
    pub wind: (f64, f64),
}

impl Hurricane {
    pub fn in_eye(&self, x: f64, z: f64) -> bool {
        (x - self.x).powi(2) + (z - self.z).powi(2) < (0.8 * self.eye).powi(2)
    }

    pub fn at(&self, x: f64, z: f64) -> Bands {
        let (dx, dz) = (x - self.x, z - self.z);
        let r = (dx * dx + dz * dz).sqrt();
        if r >= REACH {
            return Bands::default();
        }
        let s = self.strong;
        let k = r / self.eye;
        // The wall round its eye, and arms winding out from that.
        let wall = smoothstep(0.7, 1.25, k) * (1.0 - smoothstep(2.6, 4.2, k));
        let turn = dz.atan2(dx);
        // (Whole turns of the angle, so it closes on itself.)
        let arm = (2.0 * turn - 5.2 * k.max(0.3).ln() + self.turned).sin();
        let arms = smoothstep(-0.35, 0.55, arm) * smoothstep(1.8, 3.0, k);
        let fades = 1.0 - smoothstep(0.5 * REACH, REACH, r);
        let eye = smoothstep(0.55, 1.1, k);
        let round = 2.0 * (k / 1.7) / (1.0 + (k / 1.7) * (k / 1.7));
        let fast = s * fades * 1900.0 * round.powf(1.0 + (k < 1.7) as u8 as f64);
        let (ox, oz) = (dx / r.max(1.0), dz / r.max(1.0));
        Bands {
            within: s * (1.0 - smoothstep(0.55 * REACH, 0.95 * REACH, r)),
            cloud: eye * wall.max(0.7 + 0.3 * arms) * fades,
            rain: wall.max(arms * fades),
            wind: (
                fast * (0.92 * oz - 0.38 * ox * eye),
                fast * (-0.92 * ox - 0.38 * oz * eye),
            ),
        }
    }
}

/// The hurricane that reaches (x, z), if one does.
pub fn hurricane(
    seed: u64,
    x: f64,
    z: f64,
    secs: f64,
    forced: Option<Forced>,
) -> Option<Hurricane> {
    let near =
        |h: &Hurricane| (h.x - x).powi(2) + (h.z - z).powi(2) < REACH * REACH && h.strong > 0.0;
    if let Some(f) = forced {
        if f.kind != Weather::Hurricane {
            return None;
        }
        // Its eye comes over whoever asked in four minutes.
        let t = secs - f.since;
        let (sx, sz) = air::steering(seed, f.since);
        let way = 1.2 * (t - 240.0);
        return Some(Hurricane {
            x: f.x + way * sx,
            z: f.z + way * sz,
            strong: 1.0,
            eye: 11_000.0,
            turned: -0.004 * t,
        })
        .filter(near);
    }
    let (cx, cz) = ((x / SEAS).floor() as i64, (z / SEAS).floor() as i64);
    (0..9).find_map(|i| {
        let (cx, cz) = (cx + i % 3 - 1, cz + i / 3 - 1);
        let cell = hash2(seed ^ SALT, cx, cz);
        let t = secs / LASTS + part(cell, 0);
        let turn = t.floor();
        let own = mix(cell ^ (turn as i64 as u64).wrapping_mul(0xd6e8_feb8_6659_fd93));
        if own % 100 >= CHANCE {
            return None;
        }
        let age = t - turn;
        let went = (age - 0.5) * LASTS * GOES;
        let long = (WIND.0 * WIND.0 + WIND.1 * WIND.1).sqrt();
        // (Bending off to the left as it goes.)
        let bend = 0.6 * (age - 0.5);
        let place = |c: i64, k: u64| (c as f64 + 0.35 + 0.3 * part(own, k)) * SEAS;
        let mut one = Hurricane {
            x: place(cx, 1) + went * (WIND.0 + bend * WIND.1) / long,
            z: place(cz, 2) + went * (WIND.1 - bend * WIND.0) / long,
            strong: smoothstep(0.0, 0.3, age) * (1.0 - smoothstep(0.8, 1.0, age)),
            eye: 9000.0 + 5000.0 * part(own, 3),
            turned: -0.004 * secs,
        };
        if !near(&one) {
            return None;
        }
        // What feeds it is warm open sea.
        let sea = biome::vastness(seed, one.x, one.z);
        let (warm, _) = biome::climate(seed, one.x, one.z);
        one.strong *= smoothstep(0.1, 0.8, sea) * smoothstep(-0.1, 0.06, warm);
        (one.strong > 0.0).then_some(one)
    })
}

/// How much of an omen of a tornado there is at (x, z), 0 to 1, by the
/// `twisters` near.
pub fn omen_at(twisters: &[Twister], x: f64, z: f64) -> f64 {
    let one = |t: &Twister| {
        let far = ((t.x - x).powi(2) + (t.z - z).powi(2)).sqrt();
        t.omen * (1.0 - smoothstep(0.35 * OMEN, OMEN, far))
    };
    twisters.iter().map(one).fold(0.0, f64::max)
}

/// How much of the sky at (x, z) is the storm's that a tornado hangs from.
pub fn cell_at(twisters: &[Twister], x: f64, z: f64) -> f64 {
    let one = |t: &Twister| {
        let far = ((t.x - x).powi(2) + (t.z - z).powi(2)).sqrt();
        t.omen * (1.0 - smoothstep(0.45 * CELL, CELL, far))
    };
    twisters.iter().map(one).fold(0.0, f64::max)
}
