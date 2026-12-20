//! Ripples on the water: rings that spread from wherever something
//! disturbs it (wading, swimming, a splash, a brick going in or coming
//! out, a vehicle crossing). Client-side scenery only: the renderer draws
//! the newest few into the surface's waves.

use glam::DVec3;

use crate::physics::{self, Aabb};
use crate::renderer::MAX_RIPPLES;
use crate::terrain::Terrain;

/// How long a ripple lasts, in seconds.
const LIFE: f64 = 4.0;

#[derive(Default)]
pub struct Ripples {
    /// Where (units), when it started (seconds) and how strong (0 to 1).
    list: Vec<(DVec3, f64, f32)>,
}

impl Ripples {
    pub fn add(&mut self, at: DVec3, now: f64, strength: f32) {
        self.list.push((at, now, strength.clamp(0.0, 1.0)));
        if self.list.len() > MAX_RIPPLES {
            self.list.remove(0);
        }
    }

    /// Add a ripple at `at` if there's water within `reach` units of it.
    pub fn disturb(&mut self, terrain: &Terrain, at: DVec3, reach: f64, now: f64, strength: f32) {
        let b = Aabb {
            min: at - DVec3::splat(reach),
            max: at + DVec3::splat(reach),
        };
        if physics::wet(terrain, b) {
            self.add(at, now, strength);
        }
    }

    /// The live ripples, newest first: where, age (seconds), strength.
    pub fn live(&mut self, now: f64) -> Vec<(DVec3, f32, f32)> {
        self.list.retain(|r| now - r.1 < LIFE);
        self.list
            .iter()
            .rev()
            .map(|&(at, born, strength)| (at, (now - born) as f32, strength))
            .collect()
    }
}

/// Whether the point `p` is under water.
pub fn under(terrain: &Terrain, p: DVec3) -> bool {
    physics::wet(
        terrain,
        Aabb {
            min: p - DVec3::splat(0.5),
            max: p + DVec3::splat(0.5),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ripples_age_and_keep_the_newest() {
        let mut r = Ripples::default();
        for i in 0..MAX_RIPPLES + 4 {
            r.add(DVec3::X * i as f64, 0.0, 1.0);
        }
        let live = r.live(1.0);
        assert_eq!(live.len(), MAX_RIPPLES);
        assert_eq!(live[0].0.x, (MAX_RIPPLES + 3) as f64, "newest first");
        assert_eq!(live[0].1, 1.0);
        assert!(r.live(LIFE + 1.0).is_empty());
    }
}
