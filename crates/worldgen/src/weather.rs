//! The weather: what the air on the move over the world ([`air`]) brings to
//! each place, the same for every player at the same time, from the seed and
//! the weather's clock alone.
//!
//! Lows and highs a couple of kilometres across drift by with the wind, a
//! passing taking a quarter of an hour or so. A low's cold front is a wall
//! of towering cloud with squalls and storms under it, and clear cool air
//! behind; its warm front a veil that thickens over minutes to steady rain.
//! Wet climates make more of them and deserts hardly any: what would storm
//! there raises the sand instead ([`sand`]). On hot, moist afternoons
//! thunderstorms grow by themselves. Where it's cold the rain falls as snow
//! ([`snow`]), and a storm is a snowstorm. Now and then there's a tornado
//! under a storm, or a hurricane out on a warm ocean ([`whirl`]). The wind
//! ([`wind`]) follows from it all, and so does where air rises ([`lift`]).
//!
//! The server keeps the clock (`ServerMsg::Weather`) and can force one
//! kind of weather for a while (`/weather`).

use std::cell::RefCell;
use std::f64::consts::TAU;

use brickstead_common::protocol::{DAY_SECONDS, START_OF_DAY};
use brickstead_common::season::{self, Year};
use brickstead_common::weather::{Forced, Weather};
use glam::DVec3;

use crate::biome::climate;
use crate::noise::{fbm2, gradient2, mix, smoothstep};

pub mod air;
pub mod lift;
pub mod whirl;

/// How the weather looks at a place, 0 to 1 each but the wind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// How much of the sky is heaped cloud, how hard it rains, and how
    /// stormy it is (lightning).
    pub cover: f32,
    pub rain: f32,
    pub storm: f32,
    /// How high the heaps tower.
    pub tower: f32,
    /// How thick the high sheet of cloud is that comes before a warm front.
    pub veil: f32,
    /// How foggy it is: on still, damp mornings.
    pub fog: f32,
    /// The wind by the ground along x and z, units a second.
    pub wind: [f32; 2],
}

/// The wind the weather drifts with on the whole, in units per second; it
/// turns to either side of that over hours (`air::steering`).
pub const WIND: (f64, f64) = (260.0, 90.0);
/// The size of what fair weather's clouds come in, in units.
const PATCHES: &[(f64, f64)] = &[(90_000.0, 1.0), (32_000.0, 0.5), (12_000.0, 0.2)];
/// And of the depths' storms.
const FRONT: &[(f64, f64)] = &[(160_000.0, 1.0), (55_000.0, 0.45), (18_000.0, 0.15)];
/// Seconds over which patches turn into new ones.
const EVOLVE: f64 = 1500.0;
/// How far apart storms that grow by themselves are (units).
const HEAT: f64 = 46_000.0;
const SALT: u64 = 0x3ea7_4e00_0000_0000;

/// Where the weather's clock starts, in seconds: somewhere of the seed's
/// choosing.
pub fn clock_start(seed: u64) -> f64 {
    (mix(seed) % 100_000) as f64
}

/// How near it is to `hour` of the day, 0 to 1. (By the day as it runs by
/// itself: `/time` moves the sun, but mustn't make the weather jump.)
fn time_of_day(seed: u64, secs: f64, hour: f64) -> f64 {
    let day = START_OF_DAY + (secs - clock_start(seed)) / DAY_SECONDS;
    let near = 0.5 + 0.5 * (TAU * (day - hour)).cos();
    near * near
}

/// Noise that turns into another every `EVOLVE` seconds.
fn evolving(seed: u64, x: f64, z: f64, secs: f64, sizes: &[(f64, f64)]) -> f64 {
    let a = secs / EVOLVE;
    let k = a.floor();
    let f = smoothstep(0.0, 1.0, a - k);
    let field = |n: f64| fbm2(mix(seed ^ SALT ^ (n as i64 as u64)), x, z, sizes);
    field(k) * (1.0 - f) + field(k + 1.0) * f
}

/// How far into the hot dry lands a climate is, 0 to 1.
fn parched((t, m): (f64, f64)) -> f64 {
    smoothstep(0.12, 0.19, t) * smoothstep(0.02, -0.05, m)
}

/// How hard sand blows at (x, z) at `secs` (0 to 1), unless the weather's
/// `forced`: on fronts, and in the gales round a low.
pub fn sand(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Forced>) -> f32 {
    if let Some(f) = forced
        && !f.kind.is_local()
    {
        return (f.kind == Weather::Sandstorm) as u8 as f32;
    }
    let dry = parched(climate(seed, x, z));
    if dry <= 0.0 {
        return 0.0;
    }
    let (gx, gz) = air::gone(seed, secs);
    let air = air::at(seed, x - gx, z - gz, secs);
    let blows = smoothstep(0.3, 0.6, air.towers).max(0.9 * smoothstep(0.45, 0.8, air.core));
    (dry * blows) as f32
}

/// The weather at (x, z) at `secs`, unless it's `forced`.
pub fn at(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Forced>) -> Look {
    if let Some(f) = forced
        && !f.kind.is_local()
    {
        return Look::forced(f.kind);
    }
    let mut look = drifting(seed, x, z, secs);
    if let Some(h) = whirl::hurricane(seed, x, z, secs, forced) {
        let b = h.at(x, z);
        let all = Look {
            cover: (0.1 + 0.9 * b.cloud) as f32,
            rain: b.rain as f32,
            storm: smoothstep(0.35, 0.9, b.rain) as f32,
            tower: (0.25 + 0.75 * b.rain) as f32,
            veil: (0.8 * b.cloud) as f32,
            fog: 0.0,
            wind: [b.wind.0 as f32, b.wind.1 as f32],
        };
        look = look.towards(all, b.within as f32);
    }
    let twisters = whirl::twisters(seed, x, z, secs, forced);
    let cell = whirl::cell_at(&twisters, x, z) as f32;
    if cell > 0.0 {
        // The storm a tornado hangs from: black, but it rains beside it, not
        // here, so it's seen.
        let all = Look {
            cover: 1.0,
            rain: 0.06,
            storm: 1.0,
            tower: 1.0,
            ..look
        };
        look = look.towards(all, cell);
    }
    look
}

/// How warm, how damp and how near the open sea the land (or sea) is that the
/// air at (x, z) goes over: the climate, but smoothly from one point to the
/// next this far on. Clouds don't come apart in seconds at a wood's edge.
fn below(seed: u64, x: f64, z: f64) -> [f64; 3] {
    const STEP: f64 = 22_000.0;
    const KEPT: usize = 256;
    type Point = ((u64, i64, i64), [f64; 3]);
    // (It's the dearest part, never changes, and is asked for all the time.)
    thread_local! {
        static LAST: RefCell<[Option<Point>; KEPT]> = const { RefCell::new([None; KEPT]) };
    }
    let point = |cx: i64, cz: i64| {
        let key = (seed, cx, cz);
        let i = (cx & 15 | (cz & 15) << 4) as usize;
        LAST.with_borrow_mut(|last| match last[i] {
            Some((k, v)) if k == key => v,
            _ => {
                let (x, z) = (cx as f64 * STEP, cz as f64 * STEP);
                let (warmth, damp) = climate(seed, x, z);
                let v = [warmth, damp, crate::biome::vastness(seed, x, z)];
                last[i] = Some((key, v));
                v
            }
        })
    };
    let (cx, cz) = ((x / STEP).floor(), (z / STEP).floor());
    let fx = smoothstep(0.0, 1.0, x / STEP - cx);
    let fz = smoothstep(0.0, 1.0, z / STEP - cz);
    let (cx, cz) = (cx as i64, cz as i64);
    let row = |cz: i64| {
        let (a, b) = (point(cx, cz), point(cx + 1, cz));
        std::array::from_fn::<f64, 3, _>(|i| a[i] + (b[i] - a[i]) * fx)
    };
    let (a, b) = (row(cz), row(cz + 1));
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * fz)
}

/// The weather at (x, z) but for what turns.
fn drifting(seed: u64, x: f64, z: f64, secs: f64) -> Look {
    // How much there is to rain is from the climate, and from open sea.
    let [warmth, damp, sea] = below(seed, x, z);
    // (Clouds don't stop at a desert's edge as the sand does.)
    let dry = smoothstep(0.02, 0.26, warmth) * smoothstep(0.12, -0.16, damp);
    let moist = (0.8 + 1.1 * damp + 0.2 * sea - 1.0 * dry).clamp(0.0, 1.1);
    let (gx, gz) = air::gone(seed, secs);
    let (qx, qz) = (x - gx, z - gz);
    let air = air::at(seed, qx, qz, secs);

    // Fair weather's clouds come and go in patches: fewer in a high, and in
    // the dry cold air behind a cold front.
    let patch = evolving(seed, qx, qz, secs, PATCHES);
    let fair = 0.12 + patch + 0.35 * damp - 0.5 * dry - 0.5 * air.high - 0.7 * air.behind
        + 0.22 * air.warm
        + 0.1 * sea;
    let fair = 0.1 + 0.64 * smoothstep(-0.36, 0.36, fair);

    // In warm moist air storms grow by themselves, most in the afternoon.
    let hot = smoothstep(-0.02, 0.2, warmth) * moist;
    let ripe = 0.16 * hot + 0.2 * air.warm * hot + 0.14 * time_of_day(seed, secs, 0.63) * hot
        - 0.35 * air.behind
        - 0.4 * air.high;
    let grown = evolving(seed ^ 0x57, qx, qz, 1.3 * secs, &[(HEAT, 1.0)]) + ripe;
    let grown = smoothstep(0.33, 0.56, grown) * smoothstep(0.35, 0.7, moist);

    let squall = air.squall * smoothstep(0.05, 0.75, moist);
    let shield = air.shield * (0.3 + 0.7 * smoothstep(0.1, 0.7, moist));
    let core = air.core * smoothstep(0.1, 0.8, moist);
    // (Even over dry land a front has its cloud.)
    let towers = air.towers * (0.55 + 0.45 * smoothstep(0.1, 0.6, moist));
    let steady = 0.75 * smoothstep(0.35, 0.85, shield).max(smoothstep(0.35, 0.85, core));
    // Showers now and then, where it's cloudy enough.
    let showers = 0.55
        * smoothstep(0.5, 0.7, fair)
        * smoothstep(
            0.02,
            0.3,
            gradient2(mix(seed ^ SALT ^ 9), qx / 21_000.0, qz / 21_000.0),
        )
        * smoothstep(0.4, 0.9, moist);
    let rain = (smoothstep(0.2, 0.55, squall))
        .max(steady)
        .max(showers)
        .max(smoothstep(0.35, 0.8, grown));
    let storm = smoothstep(0.42, 0.75, squall).max(smoothstep(0.6, 0.95, grown));
    let cover = fair
        .max(smoothstep(0.1, 0.6, towers))
        .max(0.12 + 0.86 * smoothstep(0.2, 0.7, shield))
        .max(smoothstep(0.1, 0.6, core))
        .max(smoothstep(0.05, 0.5, grown))
        // (It doesn't rain out of the blue.)
        .max(smoothstep(-0.2, 0.45, rain) * smoothstep(0.0, 0.1, rain));
    let tower = (0.45 * fair)
        .max(smoothstep(0.1, 0.8, towers))
        .max(0.35 * shield)
        .max(0.5 * core)
        .max(smoothstep(0.0, 0.7, grown));
    let calm = air.high * (1.0 - smoothstep(0.3, 0.6, rain));
    let fog = calm
        * smoothstep(0.6, 0.95, moist)
        * smoothstep(0.45, 0.85, time_of_day(seed, secs, 0.27))
        * smoothstep(-0.25, 0.25, patch);
    // Over open water nothing slows it.
    let rough = 1.0 + 0.3 * sea;
    Look {
        cover: cover as f32,
        rain: rain as f32,
        storm: storm as f32,
        tower: tower as f32,
        veil: (air.veil * smoothstep(0.0, 0.5, moist)) as f32,
        fog: fog as f32,
        wind: [(rough * air.wind.0) as f32, (rough * air.wind.1) as f32],
    }
}

/// What the weather at `p` is like, in words.
pub fn told(seed: u64, p: DVec3, secs: f64, year: &Year, forced: Option<Forced>) -> String {
    let look = at(seed, p.x, p.z, secs, forced);
    let kind = look.kind(
        snow(seed, p, year, forced),
        sand(seed, p.x, p.z, secs, forced),
    );
    let twisters = whirl::twisters(seed, p.x, p.z, secs, forced);
    if whirl::omen_at(&twisters, p.x, p.z) > 0.1 {
        return match twisters.iter().any(|t| t.down > 0.0) {
            true => "there's a tornado about: keep away from it!".into(),
            false => "the sky's turning green: there may be a tornado".into(),
        };
    }
    let hurricane = whirl::hurricane(seed, p.x, p.z, secs, forced);
    match hurricane.filter(|h| h.strong > 0.3) {
        Some(h) if h.in_eye(p.x, p.z) => "this is the eye of a hurricane".into(),
        Some(h) if h.at(p.x, p.z).within > 0.3 => "the weather here is hurricane".into(),
        _ => format!("the weather here is {}", kind.name()),
    }
}

/// How the air moves at `p` (units a second): the wind, and a tornado's
/// where there's one near. (What rises besides is in [`lift`].)
pub fn wind(seed: u64, p: DVec3, secs: f64, forced: Option<Forced>) -> DVec3 {
    let [x, z] = at(seed, p.x, p.z, secs, forced).wind;
    let (x, z) = (x as f64, z as f64);
    // (Harder up where the clouds are.)
    let high = 1.0 + 0.8 * smoothstep(300.0, 5000.0, p.y);
    whirl::twisters(seed, p.x, p.z, secs, forced)
        .iter()
        .fold(high * DVec3::new(x, 0.0, z), |all, t| all + t.wind(p))
}

/// Below this height (units) it may rain; well above, it snows.
const SNOW_LINE: f64 = 1600.0;

/// How much of the rain falls as snow at `p`, unless the weather's
/// `forced`: in cold climates, high up, and in winter (`year`).
pub fn snow(seed: u64, p: DVec3, year: &Year, forced: Option<Forced>) -> f32 {
    if forced.is_some_and(|f| f.kind == Weather::Snowstorm) {
        return 1.0;
    }
    let (t, _) = climate(seed, p.x, p.z);
    let less = season::colder(year, t);
    let cold = smoothstep(-0.12, -0.3, t - less);
    // (In winter it comes down the mountains.)
    let line = SNOW_LINE * (1.0 - less);
    let high = smoothstep(line - 300.0, line + 300.0, p.y);
    cold.max(high) as f32
}

/// The depths' own weather at (x, z) at `secs`: how hard a storm of embers
/// blows, and how much ash falls (0 to 1 each), unless the weather's
/// `forced`.
pub fn depths(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Forced>) -> (f32, f32) {
    if let Some(f) = forced {
        return ((f.kind == Weather::Firestorm) as u8 as f32, 0.0);
    }
    // (Its fronts are smaller than those above.)
    let front = |salt: u64| {
        let (x, z) = (3.0 * x - WIND.0 * secs, 3.0 * z - WIND.1 * secs);
        evolving(seed ^ salt, x, z, secs, FRONT)
    };
    let fire = smoothstep(0.2, 0.36, front(0xf1e5));
    let ash = smoothstep(-0.05, 0.25, front(0xa54)) * (1.0 - fire);
    (fire as f32, ash as f32)
}

impl Look {
    /// How it looks when forced.
    pub fn forced(weather: Weather) -> Look {
        let (cover, rain, storm, tower, blows) = match weather {
            Weather::Clear | Weather::Firestorm | Weather::Eruption => (0.15, 0.0, 0.0, 0.1, 0.45),
            Weather::Cloudy => (0.7, 0.0, 0.0, 0.4, 0.5),
            Weather::Sandstorm => (0.4, 0.0, 0.0, 0.2, 2.0),
            Weather::Rain => (0.92, 0.7, 0.0, 0.5, 0.7),
            Weather::Storm | Weather::Snowstorm | Weather::Tornado | Weather::Hurricane => {
                (1.0, 1.0, 1.0, 1.0, 2.2)
            }
        };
        Look {
            cover,
            rain,
            storm,
            tower,
            wind: [blows * WIND.0 as f32, blows * WIND.1 as f32],
            ..Look::default()
        }
    }

    /// How hard the wind blows by the ground, units a second.
    pub fn blows(&self) -> f32 {
        let [x, z] = self.wind;
        (x * x + z * z).sqrt()
    }

    /// What the weather looks like as a kind, where `snow` of the rain
    /// falls as snow and `sand` is how hard sand blows.
    pub fn kind(self, snow: f32, sand: f32) -> Weather {
        if sand > 0.4 {
            Weather::Sandstorm
        } else if self.storm > 0.5 && snow > 0.5 {
            Weather::Snowstorm
        } else if self.storm > 0.5 {
            Weather::Storm
        } else if self.rain > 0.2 {
            Weather::Rain
        } else if self.cover > 0.55 {
            Weather::Cloudy
        } else {
            Weather::Clear
        }
    }
}

impl Look {
    /// Part way (`t`, 0 to 1) from this look to `to`.
    pub fn towards(self, to: Look, t: f32) -> Look {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Look {
            cover: m(self.cover, to.cover),
            rain: m(self.rain, to.rain),
            storm: m(self.storm, to.storm),
            tower: m(self.tower, to.tower),
            veil: m(self.veil, to.veil),
            fog: m(self.fog, to.fog),
            wind: [m(self.wind[0], to.wind[0]), m(self.wind[1], to.wind[1])],
        }
    }
}

#[cfg(test)]
mod tests;
