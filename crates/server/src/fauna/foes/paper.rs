//! Papercuts, of the papered rooms and the hotel: a sheet of wallpaper in
//! the shape of somebody, which doesn't mind lamps. It comes edge on, so
//! there's only a thin line to see, unfolds before one, and cuts. It's slower
//! than somebody who walks: it gets those who stand about. And it keeps away
//! from fire. (The client turns it edge on, by what it's doing.)

use brickstead_common::protocol::HandLight;

use super::*;

/// How long (ticks) it takes to unfold, and to fold up again after a cut:
/// then it's easily hit.
const UNFOLDS: u64 = 27;
pub(super) const FOLDS: u64 = 40;
/// How near (units) it comes for that.
const ARMS: f64 = 64.0;
/// And how near to somebody with a torch in hand, or by a fire.
const WARY: f64 = 260.0;

impl Fauna {
    /// Slowly and without a stop up to them, unless they've fire.
    pub(super) fn papercut(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) {
            return;
        }
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let d = (a.at - w.feet).with_y(0.0);
        let far = d.length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        if level && far < 400.0 {
            g.reaches(now);
        }
        let burns = w.light == HandLight::Torch || (far < 2.0 * WARY && self.by_fire(w.feet));
        if burns && far < WARY {
            // Back, and if it can't, it waits.
            let back = w.feet + d.normalize_or(DVec3::X) * (WARY + 40.0);
            let look = Look::new(&self.map, a.at.y);
            let free = far < 0.85 * WARY && way::straight(&look, &m, a.at, back, 0.0);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            if free {
                go(a, back, t.run);
            } else {
                face(a, w.feet);
            }
            return;
        }
        if level && far < ARMS && self.in_sight(Species::Papercut, self.animals[i].at, w) {
            if self.is_ready(i, now) {
                self.wind_up(i, Blow::Rake, w.feet, UNFOLDS, now);
                self.ready(i, now, (3.0, 4.0));
            } else {
                face(&mut self.animals[i], w.feet);
            }
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Stalk;
        go(a, w.feet, t.run);
    }
}
