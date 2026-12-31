//! Eyes that take a while to get used to the light: a cave's black for a
//! moment to somebody who comes in from the sun, and daylight dazzles who comes
//! out.
//!
//! It goes by the light there is about the eye, not by the picture, or white
//! walls would darken it and black ones brighten it. Once used to it, it's as
//! bright as it would be without: how dark a night is is up to `sky.rs`.

/// Seconds it takes to go most of the way, to more light and to less.
const TO_LIGHT: f32 = 1.2;
const TO_DARK: f32 = 3.5;
/// The least light an eye tells from none.
const LEAST: f32 = 0.04;
/// How much of a change shows, and the bounds that's kept in.
const SHOWS: f32 = 0.25;
const BOUNDS: (f32, f32) = (0.6, 1.5);

#[derive(Default)]
pub struct Eyes {
    /// What they're used to, as a power of two.
    used: Option<f32>,
}

impl Eyes {
    /// How many times as bright all looks in this much `light` (1 is full
    /// daylight), `dt` seconds after the last time.
    pub fn see(&mut self, light: f32, dt: f32) -> f32 {
        let light = light.max(LEAST).log2();
        let was = self.used.unwrap_or(light);
        let over = if light > was { TO_LIGHT } else { TO_DARK };
        let used = light + (was - light) * (-dt.max(0.0) / over).exp();
        self.used = Some(used);
        ((light - used) * SHOWS).exp2().clamp(BOUNDS.0, BOUNDS.1)
    }

    /// Used to wherever they are next, at once.
    pub fn forget(&mut self) {
        self.used = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eyes_get_used_to_the_dark_and_faster_to_the_light() {
        let mut eyes = Eyes::default();
        assert_eq!(eyes.see(1.0, 0.0), 1.0);
        let steady = |eyes: &mut Eyes, light: f32| {
            let first = eyes.see(light, 0.016);
            let mut n = 0;
            while (eyes.see(light, 0.1) - 1.0).abs() > 0.05 {
                n += 1;
                assert!(n < 1000);
            }
            (first, n)
        };
        let (dark, long) = steady(&mut eyes, 0.02);
        let (light, short) = steady(&mut eyes, 1.0);
        assert!(dark < 0.7 && light > 1.4, "{dark} {light}");
        assert!(short < long && long < 150, "{short} {long}");
        // Somewhere else altogether there's nothing to get used to.
        eyes.forget();
        assert_eq!(eyes.see(0.02, 0.016), 1.0);
    }
}
