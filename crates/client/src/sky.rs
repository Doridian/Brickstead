//! The sky through the day: where the sun is, how bright the world is lit
//! and what colour the sky (and fog) is, from the time of day.

use glam::Vec3;

/// Night sky, day sky and the glow near sunrise and sunset (linear RGB).
const NIGHT: Vec3 = Vec3::new(0.02, 0.03, 0.08);
const DAY: Vec3 = Vec3::new(0.4, 0.6, 0.9);
const DUSK: Vec3 = Vec3::new(0.9, 0.4, 0.15);
/// Ambient light at night, relative to day.
const NIGHT_LIGHT: f32 = 0.22;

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
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sky at `day`, a fraction of the day: 0 is midnight, 0.25 sunrise,
/// 0.5 noon and 0.75 sunset.
pub fn at(day: f64) -> Sky {
    let angle = ((day.rem_euclid(1.0) - 0.25) * std::f64::consts::TAU) as f32;
    // Rises in the east (+x), tilted south a little so noon isn't flat.
    let dir = Vec3::new(angle.cos(), angle.sin(), 0.35).normalize();
    let up = dir.y;
    let daylight = smoothstep(-0.2, 0.25, up);
    let glow = (-(up / 0.18).powi(2)).exp() * 0.6;
    let colour = NIGHT
        .lerp(DAY, daylight)
        .lerp(DUSK, glow * daylight.max(0.3));
    Sky {
        sun: dir * smoothstep(-0.05, 0.15, up),
        ambient: NIGHT_LIGHT + (1.0 - NIGHT_LIGHT) * daylight,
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
        assert!((night.ambient - NIGHT_LIGHT).abs() < 1e-6);
        assert!(night.colour.length() < 0.15);
        // Sunset glows: redder than blue.
        let dusk = at(0.75);
        assert!(dusk.colour.x > dusk.colour.z, "{:?}", dusk.colour);
        // A day later it's the same.
        assert_eq!(at(1.5), noon);
    }
}
