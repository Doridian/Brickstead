//! The weather: a field over the world that drifts with the wind
//! and changes as it goes, the same for every player at the same time.
//! Fronts of cloud a kilometre or two across pass over in minutes; the
//! wettest parts of them rain, and the wettest of those storm. Wet
//! climates see more of it and deserts hardly any: what would storm there
//! raises the sand instead ([`sand`]). Where it's cold the
//! rain falls as snow ([`snow`]), and a storm is a snowstorm.
//!
//! The server keeps the clock (`ServerMsg::Weather`) and can force one
//! kind of weather everywhere for a while (`/weather`).

use crate::worldgen::biome::climate;
use crate::worldgen::noise::{fbm2, mix};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Weather {
    Clear,
    Cloudy,
    Rain,
    Storm,
    /// A storm of snow, whatever the climate.
    Snowstorm,
    /// Sand blowing, whatever the climate.
    Sandstorm,
    /// A storm of embers, down in the depths; fair above.
    Firestorm,
}

/// How the weather looks at a place: how much of the sky is cloud (0 to
/// 1), how hard it rains (0 to 1) and how stormy it is (lightning, 0 to
/// 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub cover: f32,
    pub rain: f32,
    pub storm: f32,
}

/// The wind, in units per second: fronts drift this way.
pub const WIND: (f64, f64) = (260.0, 90.0);
/// Fronts' size, in units.
const FRONT: &[(f64, f64)] = &[(160_000.0, 1.0), (55_000.0, 0.45), (18_000.0, 0.15)];
/// Seconds over which the field turns into a new one.
const EVOLVE: f64 = 1500.0;
const SALT: u64 = 0x3ea7_4e00_0000_0000;

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The fronts passing (x, z) at `secs`, whatever the climate.
fn front(seed: u64, x: f64, z: f64, secs: f64) -> f64 {
    let (x, z) = (x - WIND.0 * secs, z - WIND.1 * secs);
    let a = secs / EVOLVE;
    let k = a.floor();
    let f = smoothstep(0.0, 1.0, a - k);
    let field = |n: f64| fbm2(mix(seed ^ SALT ^ (n as i64 as u64)), x, z, FRONT);
    field(k) * (1.0 - f) + field(k + 1.0) * f
}

/// How far into the hot dry lands a climate is, 0 to 1.
fn parched((t, m): (f64, f64)) -> f64 {
    smoothstep(0.12, 0.19, t) * smoothstep(0.02, -0.05, m)
}

/// How wet the weather is at (x, z) at `secs` on the weather clock,
/// roughly -1 to 1.
pub fn wetness(seed: u64, x: f64, z: f64, secs: f64) -> f64 {
    let c = climate(seed, x, z);
    front(seed, x, z, secs) + 0.3 * c.1 - 0.45 * parched(c)
}

/// How hard sand blows at (x, z) at `secs` (0 to 1), unless the weather's
/// `forced`.
pub fn sand(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Weather>) -> f32 {
    if let Some(w) = forced {
        return (w == Weather::Sandstorm) as u8 as f32;
    }
    let dry = parched(climate(seed, x, z));
    if dry <= 0.0 {
        return 0.0;
    }
    (dry * smoothstep(0.28, 0.4, front(seed, x, z, secs))) as f32
}

/// The weather at (x, z) at `secs`, unless it's `forced`.
pub fn at(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Weather>) -> Look {
    if let Some(w) = forced {
        return w.look();
    }
    let w = wetness(seed, x, z, secs);
    Look {
        cover: (0.12 + 0.88 * smoothstep(-0.35, 0.4, w)) as f32,
        rain: smoothstep(0.22, 0.38, w) as f32,
        storm: smoothstep(0.41, 0.5, w) as f32,
    }
}

/// Below this height (units) it may rain; well above, it snows.
const SNOW_LINE: f64 = 1600.0;

/// How much of the rain falls as snow at `p`, unless the weather's
/// `forced`: in cold climates, and high up.
pub fn snow(seed: u64, p: glam::DVec3, forced: Option<Weather>) -> f32 {
    if forced == Some(Weather::Snowstorm) {
        return 1.0;
    }
    let (t, _) = climate(seed, p.x, p.z);
    let cold = smoothstep(-0.12, -0.3, t);
    let high = smoothstep(SNOW_LINE - 300.0, SNOW_LINE + 300.0, p.y);
    cold.max(high) as f32
}

/// The depths' own weather at (x, z) at `secs`: how hard a storm of embers
/// blows, and how much ash falls (0 to 1 each), unless the weather's
/// `forced`.
pub fn depths(seed: u64, x: f64, z: f64, secs: f64, forced: Option<Weather>) -> (f32, f32) {
    if let Some(w) = forced {
        return ((w == Weather::Firestorm) as u8 as f32, 0.0);
    }
    // (Its fronts are smaller than those above.)
    let front = |salt| front(seed ^ salt, 3.0 * x, 3.0 * z, secs);
    let fire = smoothstep(0.2, 0.36, front(0xf1e5));
    let ash = smoothstep(-0.05, 0.25, front(0xa54)) * (1.0 - fire);
    (fire as f32, ash as f32)
}

impl Weather {
    pub const ALL: [Weather; 7] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Snowstorm,
        Self::Sandstorm,
        Self::Firestorm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Snowstorm => "snowstorm",
            Self::Sandstorm => "sandstorm",
            Self::Firestorm => "firestorm",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }

    /// How it looks when forced.
    pub fn look(self) -> Look {
        let (cover, rain, storm) = match self {
            Self::Clear | Self::Firestorm => (0.15, 0.0, 0.0),
            Self::Cloudy => (0.7, 0.0, 0.0),
            Self::Sandstorm => (0.4, 0.0, 0.0),
            Self::Rain => (0.92, 0.7, 0.0),
            Self::Storm | Self::Snowstorm => (1.0, 1.0, 1.0),
        };
        Look { cover, rain, storm }
    }

    /// What the weather looks like as a kind, where `snow` of the rain
    /// falls as snow and `sand` is how hard sand blows.
    pub fn of(look: Look, snow: f32, sand: f32) -> Self {
        if sand > 0.4 {
            Self::Sandstorm
        } else if look.storm > 0.5 && snow > 0.5 {
            Self::Snowstorm
        } else if look.storm > 0.5 {
            Self::Storm
        } else if look.rain > 0.2 {
            Self::Rain
        } else if look.cover > 0.55 {
            Self::Cloudy
        } else {
            Self::Clear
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over a stretch of world and time, the weather is mostly fair but
    /// all of it comes, and it differs from place to place.
    #[test]
    fn weather_varies_over_place_and_time() {
        let mut count = std::collections::HashMap::new();
        let mut n = 0;
        for i in 0..60 {
            for j in 0..60 {
                let (x, z) = (i as f64 * 37_000.0, j as f64 * 41_000.0);
                for t in [0.0, 900.0, 4000.0] {
                    *count
                        .entry(Weather::of(
                            at(7, x, z, t, None),
                            0.0,
                            sand(7, x, z, t, None),
                        ))
                        .or_insert(0) += 1;
                    n += 1;
                }
            }
        }
        let share = |w| *count.get(&w).unwrap_or(&0) as f64 / n as f64;
        assert!(
            share(Weather::Clear) + share(Weather::Cloudy) > 0.6,
            "{count:?}"
        );
        assert!(share(Weather::Clear) > 0.2, "{count:?}");
        assert!(share(Weather::Rain) > 0.06, "{count:?}");
        assert!(share(Weather::Storm) > 0.015, "{count:?}");
        assert!(share(Weather::Sandstorm) > 0.004, "{count:?}");
        // The depths have both of theirs, and quiet.
        let deep: Vec<_> = (0..3600)
            .map(|i| {
                depths(
                    7,
                    (i % 60) as f64 * 9000.0,
                    (i / 60) as f64 * 9000.0,
                    50.0,
                    None,
                )
            })
            .collect();
        let part = |f: &dyn Fn(&(f32, f32)) -> bool| {
            deep.iter().filter(|d| f(d)).count() as f64 / deep.len() as f64
        };
        assert!((0.05..0.35).contains(&part(&|d| d.0 > 0.5)));
        assert!((0.1..0.6).contains(&part(&|d| d.1 > 0.5)));
        // A place's weather changes, slowly: a minute later it's nearly
        // the same.
        let a = wetness(7, 1000.0, 2000.0, 100.0);
        let b = wetness(7, 1000.0, 2000.0, 160.0);
        assert!((a - b).abs() < 0.1, "{a} {b}");
        assert_eq!(
            at(7, 0.0, 0.0, 5.0, Some(Weather::Storm)),
            Weather::Storm.look()
        );
        for w in Weather::ALL {
            assert_eq!(Weather::by_name(w.name()), Some(w));
            let (fire, ash) = depths(7, 0.0, 0.0, 0.0, Some(w));
            assert_eq!((fire > 0.5, ash), (w == Weather::Firestorm, 0.0));
            if w == Weather::Firestorm {
                continue;
            }
            let snow = snow(7, glam::DVec3::ZERO, Some(w));
            let sand = sand(7, 0.0, 0.0, 0.0, Some(w));
            assert_eq!(Weather::of(w.look(), snow, sand), w);
        }
    }
}
