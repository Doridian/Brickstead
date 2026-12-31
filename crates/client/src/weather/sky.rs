//! What the weather, and the realms, make of the sky and the wind.

use brickstead_worldgen::noise::smoothstep;
use brickstead_worldgen::realms;
use glam::Vec3;

use super::{Grit, View};
use crate::sky::Sky;

/// How strongly a full moon high up shines, of the sun, and how much less
/// light there is from all round for it: `Sky::ambient` has the moon's in it,
/// as all of that counts for animals and panels. What faces the sky is as
/// bright by the two as it would be without.
const MOON: f32 = 0.16;
const FROM_ROUND: f32 = 0.10;

/// With the sun gone it's the moon that shines from one side, and casts
/// shadows.
fn moonlit(mut sky: Sky) -> Sky {
    let gone = smoothstep(0.05, 0.2, -sky.dir.y as f64) as f32;
    if gone > 0.0 && sky.moon.y > 0.0 {
        sky.sun = sky.moon * (MOON * sky.moonlight * gone);
        sky.ambient -= FROM_ROUND * sky.moonlight * gone;
    }
    sky
}

/// The sky as the weather leaves it: overcast greys it and dims the sun,
/// rain hazes the distance, and lightning lights everything for a moment.
/// Returns the sky and how much thicker the fog is.
pub fn sky(sky: Sky, view: &View) -> (Sky, f32) {
    let mut sky = moonlit(sky);
    let [cover, rain, _, _] = view.here;
    let overcast = smoothstep(0.45, 1.0, cover as f64) as f32;
    let overcast = overcast.max(0.8 * view.veil * view.veil);
    let grey = Vec3::splat(sky.colour.dot(Vec3::new(0.3, 0.5, 0.2)));
    sky.colour = sky.colour.lerp(grey * 0.85, overcast * 0.8);
    sky.sun *= 1.0 - 0.8 * overcast;
    sky.ambient *= 1.0 - 0.25 * overcast;
    // The low sun's colours are over the clouds, and shine through gaps.
    sky.dusk *= 1.0 - 0.9 * overcast * overcast;
    sky.light = sky.light.lerp(Vec3::ONE, 0.7 * overcast * overcast);
    // Under a storm that may have a tornado the sky goes dark and green.
    sky.colour = (sky.colour).lerp(sky.colour * Vec3::new(0.42, 0.62, 0.42), view.omen);
    sky.ambient *= 1.0 - 0.2 * view.omen;
    // In a snowstorm all there is to see is snow.
    // (Or sand.)
    let white = match view.grit {
        Grit::Sand => Vec3::new(0.60, 0.37, 0.17),
        _ => Vec3::new(0.72, 0.76, 0.82),
    } * sky.ambient.powi(2);
    sky.colour = sky.colour.lerp(white, 0.85 * view.blizzard);
    sky.sun *= 1.0 - view.blizzard;
    sky.dusk *= 1.0 - 0.8 * view.blizzard;
    let f = view.lightning.light;
    sky.colour += Vec3::new(0.55, 0.6, 0.8) * f * 0.6;
    sky.ambient += f * 0.8;
    (sky, 1.0 + 3.0 * rain + 9.0 * view.murk)
}

/// How hard the wind blows in `view`, 0 to 1; in gusts.
pub fn wind(view: &View) -> f32 {
    let [x, z] = view.wind;
    let blows = 0.05 + 0.85 * ((x * x + z * z).sqrt() / 720.0).min(1.0);
    let blows = blows.max(0.8 * view.blizzard);
    let t = view.secs as f32;
    let gust = 0.5 + 0.25 * (0.61 * t).sin() + 0.25 * (0.23 * t + 1.7 * (0.11 * t).sin()).sin();
    (blows * (0.55 + 0.8 * gust)).clamp(0.0, 1.0)
}

/// The depths' `sky` in a storm of embers: all aglow, and flickering.
pub fn firelight(mut sky: Sky, view: &View) -> Sky {
    if view.grit != Grit::Ember {
        return sky;
    }
    let t = view.secs as f32;
    // (And it flares up as gusts fan it.)
    let flicker =
        0.8 + 0.7 * view.gust + 0.10 * (t * 2.3).sin() * (t * 3.7).cos() + 0.05 * (t * 9.1).sin();
    let glow = Vec3::new(0.36, 0.065, 0.010) * flicker;
    sky.colour = sky.colour.lerp(glow, 0.9 * view.blizzard);
    sky.ambient *= 1.0 + 0.25 * view.blizzard * flicker;
    sky
}

/// The haze of the sky islands' realm, and of the depths.
const SPACE_HAZE: Vec3 = Vec3::new(0.15, 0.10, 0.30);
const SMOKE: Vec3 = Vec3::new(0.20, 0.03, 0.01);
/// What's at the end of a tunnel in the deep, and the haze near a chimney.
const DARK: Vec3 = Vec3::new(0.008, 0.008, 0.011);
const WARM_HAZE: Vec3 = Vec3::new(0.11, 0.022, 0.006);

/// The world's own blue, that of all that's far down in its air when seen
/// from space.
const WORLD_BLUE: Vec3 = Vec3::new(0.12, 0.24, 0.52);

/// How bright it is under the depths' roof.
const UNDER_ROOF: f32 = 1.9;

/// The sky at height `y`, on into the realms: over the clouds it's
/// always bright enough to see by, however late; down in the depths
/// there's no sun, only the glow of what burns, and thick smoke. In the
/// rock over them it's dark, and hazy where it's `warm` (0 to 1) by a
/// chimney.
pub fn realm_sky(mut sky: Sky, fog: f32, y: f64, warm: f32) -> (Sky, f32) {
    let (above, below) = realms::depth(y);
    let buried = realms::buried(y);
    let ease = |from: f32, to: f32, k: f32| from + (to - from) * k;
    let rock = DARK.lerp(WARM_HAZE, warm);
    sky.colour = (sky.colour.lerp(SPACE_HAZE, above))
        .lerp(rock, buried)
        .lerp(SMOKE, below);
    let fog = fog + 5.0 * warm * buried * (1.0 - below);
    // (Under the roof only what's round it lights anything.)
    let roofed = 1.0 - smoothstep(realms::ROOF_TOP, realms::ROOF_TOP + 900.0, y) as f32;
    let deep = ease(0.75, UNDER_ROOF, roofed);
    sky.ambient = ease(ease(sky.ambient, sky.ambient.max(0.7), above), deep, below);
    sky.sun *= 1.0 - buried;
    sky.dusk *= (1.0 - above) * (1.0 - buried);
    sky.light = sky.light.lerp(Vec3::ONE, above);
    let fog = ease(ease(fog, 0.6 * fog, above), 4.0, below);
    let fog = fog + 3.5 * realms::veil(y);
    // Out in space there's no air: a hard sun, and hardly any light but its.
    let out = realms::space::out(y);
    let day = smoothstep(-0.28, 0.3, sky.dir.y as f64) as f32;
    sky.colour = sky.colour.lerp(WORLD_BLUE * (0.03 + 0.97 * day), out);
    sky.ambient = ease(sky.ambient, 0.5 - 0.2 * day, out);
    sky.sun *= 1.0 + 0.3 * out;
    (sky, fog * (1.0 - out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_moon_takes_over_from_the_sun() {
        // (The first night's is full.)
        let night = moonlit(crate::sky::at(1.0));
        assert!(night.sun.normalize().dot(night.moon) > 0.999);
        let without = moonlit(crate::sky::at(5.0));
        assert!(without.sun.length() < 0.01 * night.sun.length().max(0.1));
        // What faces up is as bright as the moon's share all round would make
        // it (`lit_surface`: 1.2 of what's all round, and 0.85 of what shines).
        let up = |s: Sky| 1.2 * s.ambient + 0.85 * s.sun.y;
        let was = 1.2 * crate::sky::at(1.0).ambient;
        assert!((up(night) - was).abs() < 0.1 * was, "{} {was}", up(night));
        // Never both, nor a jump from the one to the other.
        let mut last = moonlit(crate::sky::at(0.7)).sun;
        for k in 0..1000 {
            let sun = moonlit(crate::sky::at(0.7 + k as f64 * 0.0006)).sun;
            assert!((sun - last).length() < 0.04, "at {k}");
            last = sun;
        }
    }
}
