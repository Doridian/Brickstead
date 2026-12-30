//! What wheels have to hold on to (§5.5): how well each kind of ground does,
//! dry and wet, and how far they sink into it.
//!
//! The server drives by it, and the client has them throw up what fits.

use crate::colour::*;
use crate::section::BrickFlags;
use crate::world::Brick;

/// Seconds the ground takes to get wet in heavy rain, and to dry.
const SOAK: f64 = 14.0;
const DRY: f64 = 90.0;

/// How wet the ground is (0 to 1) `dt` seconds on, with it raining so hard (0
/// to 1), if it was `wet`; or if that's not known, to begin with.
pub fn soaked(wet: Option<f64>, rain: f64, dt: f64) -> f64 {
    let wet = wet.unwrap_or(rain.min(1.0 / SOAK) * SOAK);
    (wet + dt * (rain / SOAK - (1.0 - rain) / DRY)).clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ground {
    /// Rock, roads, and whatever is built.
    #[default]
    Firm,
    Grass,
    Earth,
    Sand,
    Snow,
}

/// How it is for a wheel somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footing {
    /// How hard it holds, of what a dry road does.
    pub grip: f32,
    /// How much of its way it loses by sinking in, 0 to 1.
    pub sinks: f32,
}

impl Default for Footing {
    fn default() -> Self {
        Ground::Firm.footing(0.0)
    }
}

impl Footing {
    fn towards(self, o: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t.clamp(0.0, 1.0);
        Self {
            grip: mix(self.grip, o.grip),
            sinks: mix(self.sinks, o.sinks),
        }
    }

    /// The same with so much fresh snow on it (0 to 1).
    pub fn snowed_on(self, snow: f32) -> Self {
        let on = Ground::Snow.footing(0.0);
        let on = Self {
            grip: on.grip.min(self.grip),
            sinks: on.sinks.max(self.sinks) * 0.5,
        };
        self.towards(on, snow)
    }
}

impl Ground {
    /// What `b` is to drive on. Only what the land has gives: a floor of the
    /// same colour is a floor.
    pub fn of(b: &Brick) -> Self {
        if !b.flags.contains(BrickFlags::NATURAL) {
            return Self::Firm;
        }
        match b.kind.colour {
            TURF | TURF_DARK | TURF_PALE | TURF_DRY => Self::Grass,
            SOIL | SCORCHED | ASH => Self::Earth,
            SAND | RED_SAND => Self::Sand,
            SNOW => Self::Snow,
            _ => Self::Firm,
        }
    }

    /// How it holds when it's `wet` (0 to 1). Grass gets slippery and earth
    /// turns to mud; sand packs, and is better for it.
    pub fn footing(self, wet: f32) -> Footing {
        let of = |grip, sinks| Footing { grip, sinks };
        let (dry, soaked) = match self {
            Self::Firm => (of(1.0, 0.0), of(0.7, 0.0)),
            Self::Grass => (of(0.9, 0.0), of(0.5, 0.1)),
            Self::Earth => (of(0.85, 0.05), of(0.4, 0.4)),
            Self::Sand => (of(0.6, 0.25), of(0.75, 0.1)),
            Self::Snow => (of(0.35, 0.2), of(0.3, 0.3)),
        };
        dry.towards(soaked, wet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ground_soaks_in_rain_and_dries_slowly_after() {
        let mut wet = soaked(None, 0.0, 0.0);
        assert_eq!(wet, 0.0);
        (0..20).for_each(|_| wet = soaked(Some(wet), 1.0, 1.0));
        assert_eq!(wet, 1.0);
        (0..45).for_each(|_| wet = soaked(Some(wet), 0.0, 1.0));
        assert!((wet - 0.5).abs() < 0.01, "{wet}");
        assert_eq!(soaked(None, 1.0, 0.0), 1.0, "it has rained for a while");
    }

    #[test]
    fn mud_is_worse_than_dry_earth_and_wet_sand_better_than_dry() {
        let [earth, sand] = [Ground::Earth, Ground::Sand].map(|g| [0.0, 1.0].map(|w| g.footing(w)));
        assert!(earth[1].grip < earth[0].grip && earth[1].sinks > earth[0].sinks);
        assert!(sand[1].grip > sand[0].grip && sand[1].sinks < sand[0].sinks);
    }
}
