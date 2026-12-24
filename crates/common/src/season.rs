//! The year: how far along it is, and what that does to the leaves, the
//! cold and the sun, from the world's days alone. Nothing in the land
//! changes with it: it's drawn, and asked for, as it is.

use crate::sky::{MONTH, smoothstep};

/// Days in a season: a moon, so that one is as full in the next, and moving
/// the year on a season leaves the sky as it was.
pub const SEASON: f64 = MONTH;
pub const YEAR: f64 = 4.0 * SEASON;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Summer,
    Autumn,
    Winter,
    Spring,
}

impl Season {
    /// As they come: worlds start in summer.
    pub const ALL: [Self; 4] = [Self::Summer, Self::Autumn, Self::Winter, Self::Spring];

    pub fn name(self) -> &'static str {
        ["summer", "autumn", "winter", "spring"][self as usize]
    }

    pub fn by_name(name: &str) -> Option<Self> {
        match name {
            "fall" => Some(Self::Autumn),
            _ => Self::ALL.into_iter().find(|s| s.name() == name),
        }
    }

    /// The one it is after `days`.
    pub fn at(days: f64) -> Self {
        Self::ALL[(days / SEASON).rem_euclid(4.0) as usize % 4]
    }

    /// How many days on from `days` its middle is next, whole ones.
    pub fn after(self, days: f64) -> f64 {
        let middle = (self as usize as f64 + 0.5) * SEASON;
        (middle - days.floor()).rem_euclid(YEAR)
    }
}

/// What the time of year does, where the climate has seasons. All but the
/// last go from 0 to 1; all 0 is summer, and all there is where a world's
/// rules have no seasons.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Year {
    /// How cold it is.
    pub chill: f32,
    /// How far leaves have turned, how withered they are, and how much
    /// blossom there is.
    pub turned: f32,
    pub withered: f32,
    pub blossom: f32,
    /// How much higher (or lower) the sun goes than at the turn of the
    /// seasons: 1 at midsummer, -1 at midwinter.
    pub sun: f32,
}

/// The year after `days`; `on` is whether the world has seasons.
pub fn year(days: f64, on: bool) -> Year {
    if !on {
        return Year::default();
    }
    // In seasons, from the start of summer.
    let t = (days / SEASON).rem_euclid(4.0) as f32;
    let between = |a: f32, b: f32, c: f32, d: f32| smoothstep(a, b, t) * smoothstep(d, c, t);
    Year {
        chill: between(1.55, 2.3, 2.85, 3.3),
        turned: between(1.0, 1.55, 3.05, 3.4),
        withered: between(1.7, 2.15, 3.05, 3.4),
        blossom: between(3.2, 3.45, 3.6, 3.9),
        sun: ((t - 0.5) * std::f32::consts::FRAC_PI_2).cos(),
    }
}

/// How much colder midwinter is than summer, in climate (`worldgen`'s
/// temperature, about -1 to 1), where it's `temperature`: the hot lands know
/// no winter.
pub fn colder(year: &Year, temperature: f64) -> f64 {
    let t = ((0.17 - temperature) / 0.12).clamp(0.0, 1.0);
    0.34 * year.chill as f64 * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_starts_in_summer_and_goes_round_the_year() {
        let names = [1.0, 9.0, 17.0, 25.0, 33.0].map(|d| Season::at(d).name());
        assert_eq!(names, ["summer", "autumn", "winter", "spring", "summer"]);
        let start = year(0.0, true);
        assert!(start.chill == 0.0 && start.turned == 0.0 && start.blossom == 0.0);
        assert!(year(13.0, true).turned > 0.9 && year(13.0, true).chill < 0.2);
        let winter = year(20.0, true);
        assert!(winter.chill > 0.99 && winter.withered > 0.99 && winter.sun < -0.99);
        let spring = year(28.4, true);
        assert!(spring.blossom > 0.9 && spring.chill == 0.0 && spring.withered < 0.01);
        assert_eq!(year(20.0, false), Year::default());
    }

    #[test]
    fn nothing_jumps_from_one_day_to_the_next() {
        let all = |y: Year| [y.chill, y.turned, y.withered, y.blossom, y.sun];
        for k in 0..320 {
            let (a, b) = (
                all(year(k as f64 / 10.0, true)),
                all(year((k + 1) as f64 / 10.0, true)),
            );
            for (a, b) in a.into_iter().zip(b) {
                assert!(
                    (a - b).abs() < 0.09,
                    "{a} to {b} on day {}",
                    k as f64 / 10.0
                );
            }
        }
    }

    #[test]
    fn the_next_of_a_season_is_ahead_and_leaves_the_moon_alone() {
        for days in [0.35, 7.9, 20.0, 1000.6] {
            for s in Season::ALL {
                let on = s.after(days);
                assert!((0.0..YEAR).contains(&on) && on.fract() == 0.0);
                assert_eq!(Season::at(days + on), s);
            }
        }
    }

    #[test]
    fn the_hot_lands_know_no_winter() {
        let winter = year(20.0, true);
        assert_eq!(colder(&winter, 0.2), 0.0);
        assert!(colder(&winter, 0.0) > 0.3);
    }
}
