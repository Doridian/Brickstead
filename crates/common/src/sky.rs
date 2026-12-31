//! The sky through the day: where the sun is, how bright the world is lit
//! and what colour the sky (and fog) is, from the time of day.

use glam::Vec3;

/// Night sky, day sky and the glow near sunrise and sunset (linear RGB).
const NIGHT: Vec3 = Vec3::new(0.02, 0.03, 0.08);
const DAY: Vec3 = Vec3::new(0.4, 0.6, 0.9);
const DUSK: Vec3 = Vec3::new(0.9, 0.4, 0.15);
/// Days from one full moon to the next: the first night's is full.
pub const MONTH: f64 = 8.0;
/// How much of red, green and blue sunlight the air scatters out of its
/// way, straight down: low, it comes through many times as much.
const SCATTERED: Vec3 = Vec3::new(0.045, 0.11, 0.26);
/// Ambient light at night, relative to day: with no moon, and what a full one
/// high up adds.
const NIGHT_LIGHT: f32 = 0.07;
const MOONLIGHT: f32 = 0.13;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Towards the sun, scaled by how strongly it shines (0 below the
    /// horizon).
    pub sun: Vec3,
    /// Ambient light level, 1 at day.
    pub ambient: f32,
    pub colour: Vec3,
    /// Towards the sun, unscaled: below the horizon at night.
    pub dir: Vec3,
    /// How far the sky has turned, in radians: 0 at sunrise.
    pub angle: f32,
    /// Sunlight's colour: white at noon, red as it comes in low.
    pub light: Vec3,
    /// How much of the low sun's colours there are in the sky, 0 to 1:
    /// most just after sunset.
    pub dusk: f32,
    /// Towards the moon, which goes round slower than the sun and so is lit
    /// from another side each night.
    pub moon: Vec3,
    /// How much light it gives, of what a full one high up does.
    pub moonlight: f32,
}

/// From 0 at `e0` to 1 at `e1`, gently at both ends.
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The colour of sunlight from a sun `up` (sine of its height).
fn sunlight(up: f32) -> Vec3 {
    let through = |up: f32| {
        let air = 1.0 / (up.max(0.0) + 0.09);
        (-SCATTERED * air).exp()
    };
    let c = through(up) / through(1.0);
    // The eye takes it for a little whiter than it is.
    (c / c.max_element()).lerp(Vec3::ONE, 0.05)
}

/// How much light the moon at `moon` gives with the sun at `sun` (which way they
/// are), of what a full one high up does. A half moon gives a ninth of a full
/// one's (Krisciunas and Schaefer 1991); to an eye used to the dark that's not
/// so much less, so it's the root of it.
fn moonlight(moon: Vec3, sun: Vec3) -> f32 {
    let from_full = (-moon.dot(sun)).clamp(-1.0, 1.0).acos().to_degrees();
    let dimmer = 0.026 * from_full + 4e-9 * from_full.powi(4);
    10f32.powf(-0.2 * dimmer) * smoothstep(-0.05, 0.4, moon.y)
}

/// How far (of the sky's height) the sun goes higher at midsummer, and lower
/// at midwinter: days are then some two hours longer or shorter.
const TILT: f32 = 0.24;

/// The sky at `day`, counted in days: whole ones are midnights, 0.25 past
/// one sunrise, 0.5 noon and 0.75 sunset.
pub fn at(day: f64) -> Sky {
    in_season(day, 0.0)
}

/// The same at a time of year when the sun's as high as `high`
/// (`season::Year::sun`): it rises earlier in summer than in winter.
pub fn in_season(day: f64, high: f32) -> Sky {
    let angle = ((day.rem_euclid(1.0) - 0.25) * std::f64::consts::TAU) as f32;
    // Rises in the east (+x), tilted south a little so noon isn't flat.
    let dir = Vec3::new(angle.cos(), angle.sin() + TILT * high, 0.35).normalize();
    let up = dir.y;
    let daylight = smoothstep(-0.2, 0.25, up);
    let glow = (-(up / 0.18).powi(2)).exp() * 0.6;
    let colour = NIGHT
        .lerp(DAY, daylight)
        .lerp(DUSK, glow * daylight.max(0.3));
    // How far round it's fallen behind the sun: half way when it's full.
    let behind = (((day / MONTH).rem_euclid(1.0) + 0.5) * std::f64::consts::TAU) as f32;
    let moon = Vec3::new(
        (angle - behind).cos(),
        (angle - behind).sin(),
        0.35 * behind.cos(),
    );
    let moon = moon.normalize();
    let moonlight = moonlight(moon, dir);
    let night = NIGHT_LIGHT + MOONLIGHT * moonlight;
    Sky {
        light: sunlight(up),
        dusk: smoothstep(-0.34, -0.06, up) * smoothstep(0.34, 0.04, up),
        moon,
        moonlight,
        sun: dir * smoothstep(-0.05, 0.15, up),
        ambient: night + (1.0 - night) * daylight,
        colour,
        dir,
        angle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_is_bright_and_midnight_dark() {
        let noon = at(0.5);
        assert!(noon.sun.y > 0.8 && noon.ambient > 0.99);
        assert!((noon.colour - DAY).length() < 0.05);
        let night = at(0.0);
        assert_eq!(night.sun, Vec3::ZERO);
        assert!(night.ambient < 0.25);
        assert!(night.colour.length() < 0.15);
        // Sunset glows: redder than blue.
        let dusk = at(0.75);
        assert!(dusk.colour.x > dusk.colour.z, "{:?}", dusk.colour);
        // A day later it's the same, but for the moon.
        assert!((at(1.5).colour - noon.colour).length() < 1e-5);
        assert!((at(1.5).sun - noon.sun).length() < 1e-5);
    }

    #[test]
    fn summer_days_are_longer_than_winters() {
        let long = |high: f32| {
            let up = |k: &i32| in_season(*k as f64 / 1440.0, high).dir.y > 0.0;
            (0..1440).filter(up).count() as f32 / 60.0
        };
        let [winter, spring, summer] = [-1.0, 0.0, 1.0].map(long);
        assert!((spring - 12.0).abs() < 0.1, "{spring} hours");
        assert!((1.5..2.5).contains(&(summer - spring)), "{summer} hours");
        assert!((1.5..2.5).contains(&(spring - winter)), "{winter} hours");
    }

    #[test]
    fn low_sunlight_is_red() {
        assert!(at(0.5).light.min_element() > 0.9);
        let low = at(0.74).light;
        assert!(low.x > 1.3 * low.y && low.y > low.z, "{low:?}");
        assert_eq!(at(0.5).dusk, 0.0);
        assert_eq!(at(0.0).dusk, 0.0);
        assert!(at(0.75).dusk > 0.9 && at(0.776).dusk > 0.5);
    }

    #[test]
    fn nights_are_as_dark_as_the_moon_is_small() {
        let [full, half, new] = [0.0, 2.0, 4.0].map(|day| at(day).ambient);
        assert!((full - NIGHT_LIGHT - MOONLIGHT).abs() < 0.01, "{full}");
        assert!((new - NIGHT_LIGHT).abs() < 0.01, "{new}");
        assert!(new < half && half < full, "{half}");
        // Once a half moon's set, it's as dark as without one.
        let least = (0..100).map(|k| at(1.8 + k as f64 * 0.004).ambient);
        assert!((least.fold(1.0, f32::min) - NIGHT_LIGHT).abs() < 0.01);
    }

    #[test]
    fn the_moon_wanes_and_waxes() {
        // How much of its face is lit, each midnight.
        let lit = |day: f64| {
            let s = at(day);
            0.5 - 0.5 * s.dir.dot(s.moon)
        };
        assert!(lit(0.0) > 0.99, "{}", lit(0.0));
        assert!((lit(2.0) - 0.5).abs() < 0.1, "{}", lit(2.0));
        assert!(lit(4.0) < 0.01, "{}", lit(4.0));
        assert!((lit(6.0) - 0.5).abs() < 0.1, "{}", lit(6.0));
        assert!(lit(8.0) > 0.99);
    }
}
