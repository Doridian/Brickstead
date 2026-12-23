//! The air on the move: highs and lows carried along by the prevailing
//! wind, each born, deepening and dying away again, and the fronts that
//! trail from the lows.
//!
//! All of it drifts together ([`gone`]), so it's worked out in a frame that
//! drifts too: a lattice of cells in which each has a high, a low or
//! nothing, one after another. Seen from above with the wind going right,
//! a low turns the air round it anticlockwise. Its warm front reaches out
//! ahead of it, a broad shield of cloud before it; its cold front trails
//! behind to the right, a narrow line of towers, and catches up with the
//! other as the low ages. Between the two it's warm and moist, and behind
//! the cold front clear.

use std::cell::RefCell;
use std::f64::consts::TAU;

use super::{WIND, smoothstep};
use crate::noise::{fbm2, gradient2, hash2, mix};

/// How far (units) apart highs and lows are.
const APART: f64 = 230_000.0;
/// How long (seconds) one is there.
const LIFE: f64 = 3600.0;
/// The prevailing wind turns to one side and then the other: how hard it
/// blows across at most (units a second), and how long that takes.
const ACROSS: f64 = 150.0;
const TURN: f64 = 5400.0;
/// How much of the wind up where the clouds are there is by the ground.
const BY_GROUND: f64 = 0.45;
/// Out of 100 cells how many have a low, and a high.
const LOWS: u64 = 62;
const HIGHS: u64 = 30;
const SALT: u64 = 0x3ea7_4e00_0000_1000;

fn part(h: u64, k: u64) -> f64 {
    (mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15)) >> 11) as f64 / (1u64 << 53) as f64
}

/// The wind that carries the weather along at `secs` (units a second).
pub fn steering(seed: u64, secs: f64) -> (f64, f64) {
    let across = ACROSS * (TAU * (secs / TURN + part(seed ^ SALT, 1))).sin();
    let long = (WIND.0 * WIND.0 + WIND.1 * WIND.1).sqrt();
    (
        WIND.0 - across * WIND.1 / long,
        WIND.1 + across * WIND.0 / long,
    )
}

/// Which way that is (a unit long).
pub fn way(seed: u64, secs: f64) -> (f64, f64) {
    let (x, z) = steering(seed, secs);
    let long = (x * x + z * z).sqrt();
    (x / long, z / long)
}

/// How far that has carried it by `secs`.
pub fn gone(seed: u64, secs: f64) -> (f64, f64) {
    let across = -ACROSS * TURN / TAU * (TAU * (secs / TURN + part(seed ^ SALT, 1))).cos();
    let long = (WIND.0 * WIND.0 + WIND.1 * WIND.1).sqrt();
    (
        WIND.0 * secs - across * WIND.1 / long,
        WIND.1 * secs + across * WIND.0 / long,
    )
}

/// A high or a low, at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct System {
    /// Its middle, in the frame that drifts.
    pub x: f64,
    pub z: f64,
    /// How deep a low it is, 0 to 1; less than 0 for a high.
    pub deep: f64,
    /// How far out it reaches (units).
    pub reach: f64,
    /// How far through its life it is, 0 to 1.
    pub age: f64,
    /// The way it's going (a unit long).
    ahead: (f64, f64),
    /// All its own, from its hash.
    pub own: u64,
}

/// Angles from the way a low's going, clockwise as seen from above: of its
/// fronts `r` (of its reach) out.
impl System {
    fn cold(&self, r: f64) -> f64 {
        1.95 - 0.65 * self.age + 0.42 * r
    }

    fn warm(&self, r: f64) -> f64 {
        0.3 + 0.35 * self.age + 0.25 * r
    }

    /// Seconds since it was `age` through its life.
    pub fn since(&self, age: f64) -> f64 {
        (self.age - age) * LIFE
    }

    /// Where on its cold front is, `r` (units) out and `before` it by that.
    pub fn on_front(&self, r: f64, before: f64) -> (f64, f64) {
        let turn = self.cold(r / self.reach) - before / r;
        let (sin, cos) = turn.sin_cos();
        let (ax, az) = self.ahead;
        (
            self.x + r * (cos * ax - sin * az),
            self.z + r * (cos * az + sin * ax),
        )
    }
}

fn system(seed: u64, cx: i64, cz: i64, secs: f64) -> Option<System> {
    let cell = hash2(seed ^ SALT, cx, cz);
    let t = secs / LIFE + part(cell, 0);
    let turn = t.floor();
    let age = t - turn;
    let own = mix(cell ^ (turn as i64 as u64).wrapping_mul(0xd6e8_feb8_6659_fd93));
    let there = smoothstep(0.0, 0.25, age) * (1.0 - smoothstep(0.75, 1.0, age));
    let deep = match own % 100 {
        k if k < LOWS => (0.55 + 0.45 * part(own, 1)) * there,
        k if k < LOWS + HIGHS => -(0.5 + 0.5 * part(own, 1)) * there,
        _ => return None,
    };
    // (Drawn towards the pole as they age: to the left of their way.)
    let long = (WIND.0 * WIND.0 + WIND.1 * WIND.1).sqrt();
    let tilt = 0.5 * (part(own, 2) - 0.5);
    let (ax, az) = (WIND.0 / long, WIND.1 / long);
    let ahead = (ax - tilt * az, az + tilt * ax);
    let long = (ahead.0 * ahead.0 + ahead.1 * ahead.1).sqrt();
    let ahead = (ahead.0 / long, ahead.1 / long);
    let left = 0.16 * (age - 0.5);
    let place = |c: i64, k: u64| c as f64 + 0.25 + 0.5 * part(own, k);
    Some(System {
        x: (place(cx, 3) + left * ahead.1) * APART,
        z: (place(cz, 4) - left * ahead.0) * APART,
        deep,
        reach: 155_000.0 + 60_000.0 * part(own, 5),
        age,
        ahead,
        own,
    })
}

/// The highs and lows that reach (x, z) (in the frame that drifts), or may.
pub type Near = [Option<System>; 9];

pub fn near(seed: u64, x: f64, z: f64, secs: f64) -> Near {
    // (Many places are asked about at one time, near each other.)
    type Last = ((u64, i64, i64, u64), Near);
    thread_local! {
        static LAST: RefCell<Option<Last>> = const { RefCell::new(None) };
    }
    let (cx, cz) = ((x / APART).floor() as i64, (z / APART).floor() as i64);
    let key = (seed, cx, cz, secs.to_bits());
    LAST.with_borrow_mut(|last| match last {
        Some((k, near)) if *k == key => *near,
        _ => {
            let near = std::array::from_fn(|i| {
                let (dx, dz) = (i as i64 % 3 - 1, i as i64 / 3 - 1);
                system(seed, cx + dx, cz + dz, secs)
            });
            *last = Some((key, near));
            near
        }
    })
}

/// What the highs, lows and fronts make of the air in one place. 0 to 1
/// each, but for the wind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    /// On a cold front: its rain, and the cloud over and round that.
    pub squall: f64,
    pub towers: f64,
    /// Behind it, in the cold air.
    pub behind: f64,
    /// Ahead of a warm front: high cloud, thickening, and then rain.
    pub veil: f64,
    pub shield: f64,
    /// Between the two, in the warm air.
    pub warm: f64,
    /// By the middle of a low.
    pub core: f64,
    /// In a high.
    pub high: f64,
    /// The wind by the ground, units a second.
    pub wind: (f64, f64),
}

/// The air at (x, z) in the frame that drifts.
pub fn at(seed: u64, x: f64, z: f64, secs: f64) -> Air {
    let steer = steering(seed, secs);
    let mut air = Air {
        wind: (BY_GROUND * steer.0, BY_GROUND * steer.1),
        ..Air::default()
    };
    // Fronts aren't drawn with a ruler: they bulge, and their storms stand
    // in clumps.
    let mut bulge = None;
    for s in near(seed, x, z, secs).iter().flatten() {
        let (dx, dz) = (x - s.x, z - s.z);
        let r2 = dx * dx + dz * dz;
        if r2 >= s.reach * s.reach {
            continue;
        }
        let r = r2.sqrt();
        let out = r / s.reach;
        let within = 1.0 - smoothstep(0.62, 1.0, out);
        if s.deep < 0.0 {
            air.high = air.high.max(-s.deep * within);
            // Slowly round the other way.
            let fast = 110.0 * -s.deep * within * (2.0 * out).min(1.0) / r.max(1.0);
            air.wind.0 -= fast * dz;
            air.wind.1 += fast * dx;
            continue;
        }
        let (ax, az) = s.ahead;
        let turn = (dz * ax - dx * az).atan2(dx * ax + dz * az);
        let (wobble, clumps) = *bulge.get_or_insert_with(|| {
            let salt = mix(seed ^ SALT ^ 2);
            (
                fbm2(salt, x, z, &[(42_000.0, 9000.0), (15_000.0, 3500.0)]),
                gradient2(salt ^ 1, x / 17_000.0, z / 17_000.0),
            )
        });
        // How far ahead of each front this is, along the circle round the
        // low.
        let cold = r * (s.cold(out) - turn) + wobble;
        let warm = r * (s.warm(out) - turn) + wobble;
        let on = s.deep.min(0.8) / 0.8 * within;
        let from_middle = smoothstep(9000.0, 32_000.0, r);

        // (Nothing may be left where the angle goes round from one side to
        // the other.)
        let apart = 1.0 - smoothstep(2.5, 3.0, turn);
        let line = (1.0 + 1.1 * clumps).clamp(0.35, 1.3) * on * from_middle * apart;
        let rain = smoothstep(-20_000.0, -9000.0, cold) * (1.0 - smoothstep(0.0, 4500.0, cold));
        let cloud =
            smoothstep(-38_000.0, -21_000.0, cold) * (1.0 - smoothstep(4500.0, 12_000.0, cold));
        air.squall = air.squall.max((line * rain).min(1.0));
        air.towers = air
            .towers
            .max((1.25 * line.max(0.6 * on * from_middle * apart) * cloud).min(1.0));

        let in_warm = smoothstep(0.0, 14_000.0, cold) * smoothstep(9000.0, -9000.0, warm);
        air.warm = air.warm.max(on * from_middle * in_warm);
        let after = smoothstep(-26_000.0, -44_000.0, cold) * apart;
        air.behind = air.behind.max(on * from_middle * after);

        let before = from_middle * smoothstep(-7000.0, 9000.0, warm) * smoothstep(-2.7, -1.5, turn);
        air.veil = (air.veil).max(on * before * (1.0 - smoothstep(60_000.0, 115_000.0, warm)));
        air.shield = (air.shield).max(on * before * (1.0 - smoothstep(26_000.0, 62_000.0, warm)));
        air.core = air.core.max(on * (1.0 - smoothstep(14_000.0, 46_000.0, r)));

        // Round it and in towards it, hardest some way out.
        let k = r / 42_000.0;
        let fast = 560.0 * s.deep * within * 2.0 * k / (1.0 + k * k) / r.max(1.0);
        air.wind.0 += fast * (0.93 * dz - 0.37 * dx);
        air.wind.1 += fast * (-0.93 * dx - 0.37 * dz);
        // Gusts run out ahead of a cold front, square to it.
        let gust = 420.0
            * line
            * smoothstep(-14_000.0, -2000.0, cold)
            * (1.0 - smoothstep(3000.0, 9000.0, cold));
        air.wind.0 += gust * (dz / r.max(1.0));
        air.wind.1 -= gust * (dx / r.max(1.0));
    }
    air
}
