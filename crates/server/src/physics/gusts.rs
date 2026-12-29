//! What moving air does to bodies. Only to loose ones: nothing that's built
//! or placed in the world is a body, so no wind ever touches that.

use glam::DVec3;

use super::units::{UNITS_PER_METRE, from_r, gv, rv, to_r};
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
/// How hard air that goes a metre a second faster pushes at a square metre
/// (newtons, as weights here go): by it a tornado lifts what weighs up to 1.5
/// kg for each square metre it covers (a harbour's boats: 0.4). And the most
/// it speeds anything up (metres a second, each second), and turns it.
const SWEEPS: f64 = 0.04;
const HARDEST: f64 = 45.0;
const TUMBLES: f64 = 0.04;
/// Less than this doesn't stir what's at rest: it wouldn't slide.
const STIRS: f64 = 5.0;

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

    /// Have a tornado's `air` (units a second) sweep a body along and up for
    /// a tick of `dt` seconds, the more so the less it weighs for its size,
    /// and `hold` it (units a second, each second) if it's swept along at
    /// all. Whether that moves it.
    pub fn whirl(&mut self, h: BodyId, air: DVec3, hold: DVec3, dt: f64) -> bool {
        let bounds = self.bounds(h);
        let size = (bounds.max - bounds.min).as_dvec3() / UNITS_PER_METRE;
        let asleep = self.asleep(h);
        let b = self.body_mut(h);
        if !b.is_dynamic() {
            return false;
        }
        let per_mass = SWEEPS / f64::from(b.mass()).max(1e-3);
        let v = from_r(b.linvel());
        let rel = (air - v) / UNITS_PER_METRE;
        let along = rel.with_y(0.0);
        let side = size.x.max(size.z) * size.y;
        // (Never past how fast the air goes.)
        let most = |speed: f64| HARDEST.min(0.5 * speed / dt);
        let fast = along.length();
        let push = along.normalize_or_zero() * (per_mass * side * fast * fast).min(most(fast));
        let rises = rel.y.max(0.0);
        let up = (per_mass * size.x * size.z * rises * rises).min(most(rises));
        if asleep && push.length() + up < STIRS {
            return false;
        }
        // (What's heavy isn't held better than it's blown along.)
        let hold = (hold / UNITS_PER_METRE).clamp_length_max(HARDEST.min(2.0 * up));
        let push = push + hold + DVec3::Y * up;
        b.set_linvel(to_r(v + push * UNITS_PER_METRE * dt), true);
        let turn = gv(b.angvel()) + (TUMBLES * dt * DVec3::Y.cross(push)).as_vec3();
        b.set_angvel(rv(turn), true);
        true
    }
}
