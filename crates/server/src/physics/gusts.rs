//! What moving air does to bodies. Only to loose ones: nothing that's built
//! or placed in the world is a body, so no wind ever touches that.

use glam::DVec3;

use super::units::{from_r, to_r};
use super::{BodyId, Physics};

/// How soon (times a second) a body on the ground, and one that flies, go
/// the way of the air.
const DRAGS: f64 = 0.6;
const CARRIES: f64 = 0.45;
/// The most a gale speeds anything up, along and upwards (units a second,
/// each second): enough to slide what stands loose about, but under what
/// it weighs (`GRAVITY`), so it's never thrown into the air. And how fast it
/// gets it to go.
const ALONG: f64 = 850.0;
const UP: f64 = 420.0;
const FASTEST: f64 = 650.0;

impl Physics {
    /// Whether its propellers hold it up.
    pub fn flies(&self, h: BodyId) -> bool {
        let weight = self.weight(h);
        (self.loose(h).driver.as_ref()).is_some_and(|d| d.drive.flies(weight))
    }

    /// Have `air` (units a second) blow on a body for a tick of `dt`
    /// seconds.
    pub fn blow(&mut self, h: BodyId, air: DVec3, dt: f64) {
        let flies = self.flies(h);
        let b = self.body_mut(h);
        if !b.is_dynamic() {
            return;
        }
        let v = from_r(b.linvel());
        let push = if flies {
            // (It keeps its own speed, and is carried with the air.)
            CARRIES * air
        } else {
            let to = air.with_y(0.0).clamp_length_max(FASTEST);
            DRAGS * (to - v.with_y(0.0)) * (air.length() / FASTEST).min(2.0)
        };
        let up = if flies { push.y } else { 0.3 * air.y };
        let push = push.with_y(0.0).clamp_length_max(ALONG) + DVec3::Y * up.clamp(-UP, UP);
        b.set_linvel(to_r(v + push * dt), true);
    }
}
