//! Ripples on the water: rings that spread from wherever something
//! disturbs it (wading, swimming, a splash, a brick going in or coming
//! out, a vehicle crossing). Client-side scenery only: the renderer draws
//! the newest few into the surface's waves. And wakes and splashes: a
//! patch of simulated waves round the camera (`waves.rs`), stirred as the
//! server says boats and falling things stir it, and by our own splashes.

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

/// What to draw of the wave patch: its corner (world x and z) and its
/// cells, if they changed (`Patch::texels`).
pub type WaveDraw<'a> = ((f64, f64), Option<&'a [[f32; 4]]>);

/// The patch of wakes and splashes round the camera, run at the server's
/// tick rate.
pub struct Wakes {
    patch: Option<superbrick_common::waves::Patch>,
    /// Seconds of waves not run yet.
    behind: f64,
    /// What to draw, per cell (`Patch::texels`), and whether it changed
    /// since it was last taken.
    texels: Vec<[f32; 4]>,
    changed: bool,
}

impl Default for Wakes {
    fn default() -> Self {
        Self {
            patch: None,
            behind: 0.0,
            texels: Vec::new(),
            changed: false,
        }
    }
}

/// Seconds a step of the waves (the server's tick).
const WAVE_STEP: f64 = 1.0 / superbrick_server::TICK_HZ as f64;

impl Wakes {
    /// Keep up with the camera at `at` in `terrain`, `dt` seconds on: take
    /// in `pushes` and run the waves on.
    pub fn update(
        &mut self,
        terrain: &Terrain,
        at: DVec3,
        dt: f64,
        pushes: &[superbrick_common::waves::Push],
    ) {
        let patch = self
            .patch
            .get_or_insert_with(|| superbrick_common::waves::Patch::new(at.x, at.y, at.z));
        patch.strength = superbrick_common::waves::strength(superbrick_common::swell::roughness(
            terrain.seed(),
            at.x,
            at.z,
        ));
        for p in pushes {
            patch.push(p.x as i64, p.z as i64, p.height());
        }
        self.behind = (self.behind + dt).min(4.0 * WAVE_STEP);
        while self.behind >= WAVE_STEP {
            self.behind -= WAVE_STEP;
            patch.follow(terrain.world(), at.x, at.y, at.z);
            if !patch.still() {
                patch.step(WAVE_STEP);
                self.changed = true;
            }
        }
        if self.changed {
            patch.texels(&mut self.texels);
        }
    }

    /// A splash at `at`, `strength` 0 to 1.
    pub fn splash(&mut self, at: DVec3, strength: f32) {
        if let Some(p) = &mut self.patch {
            p.splash(at.x, at.z, 40.0, 6.0 * strength as f64);
        }
    }

    /// The patch's corner (world units, x and z), and what to draw if it
    /// changed since the last call.
    pub fn take(&mut self) -> Option<WaveDraw<'_>> {
        let p = self.patch.as_ref()?;
        let changed = std::mem::take(&mut self.changed);
        Some((p.corner(), changed.then_some(&self.texels[..])))
    }

    /// Forget the patch (leaving the world).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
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
