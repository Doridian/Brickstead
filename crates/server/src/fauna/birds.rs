//! Parrots, songbirds and crows: up and down between trees and the ground.
//! (Gulls and ducks have their own ways.)

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::mind::{act, go, halt};
use super::{Fauna, Group, Mode, Mood, Now};

impl Fauna {
    /// Parrots and songbirds: from tree to tree, or down on the ground.
    pub(super) fn bird(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (t, id, at) = (a.species.traits(), a.id, a.at);
        if a.mode == Mode::Air && a.aim.is_some() {
            return;
        }
        if a.mode == Mode::Air {
            let a = &mut self.animals[i];
            (a.mode, a.act) = (Mode::Foot, Act::Idle);
            // It sits where it's come down, which may be a treetop.
            a.spot = a.at;
            a.until = now.tick + self.rng.secs(0.5, 2.0);
            a.perched = self.map.at(at).is_some_and(|s| at.y > s.ground + 8.0);
            return;
        }
        let crow = a.species == Species::Crow;
        let up = |f: &Self, p: DVec3| {
            let over = |p: DVec3| f.map.at(p).is_some_and(|s| p.y > s.ground + 20.0);
            // (A post or a wall is ground of its own, with a drop beside it.)
            let round = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
            over(p) || (crow && round.iter().any(|d| over(p.with_y(p.y - 10.0) + 25.0 * d)))
        };
        let off = (g.goal - at).with_y(0.0).length();
        // (Whoever's come after the others sits where there was room.)
        let away = if a.after.distance_squared(g.goal) < 1.0 {
            off > 450.0
        } else {
            off > 130.0 || (g.goal.y - at.y).abs() > 30.0
        };
        if away && g.treat.is_none() {
            // Off after the others, each in its own moment.
            let wait = if g.alarm.is_some() { 6 } else { 45 };
            if self.animals[i].count == 0 {
                let a = &mut self.animals[i];
                a.count = 1;
                a.until = now.tick + (id as u64 * 7) % wait;
                a.act = Act::Alert;
                a.think_at = a.until.max(now.tick + 1);
                return;
            }
            if now.tick < self.animals[i].until {
                return;
            }
            let high = up(self, g.goal);
            let mut to = None;
            for _ in 0..8 {
                let p = g.goal + self.rng.way() * self.rng.range(8.0, 90.0);
                if let Some(s) = self.map.at(p) {
                    let y = if high { s.top } else { s.ground };
                    let room = !self.peeks.iter().any(|o| {
                        o.species == self.animals[i].species && o.at.distance(p.with_y(y)) < 11.0
                    });
                    if (y - g.goal.y).abs() < 28.0 && s.depth() <= 0.0 && room {
                        to = Some(p.with_y(y));
                        break;
                    }
                }
            }
            // One's a crowd on a lamp post: there's another near by.
            let taken = |p: DVec3| self.peeks.iter().any(|o| o.at.distance(p) < 11.0);
            if to.is_none() && self.animals[i].species == Species::Crow && taken(g.goal) {
                to = self.lookout(g.goal, (15.0, 420.0));
            }
            let to = to.unwrap_or(g.goal);
            let a = &mut self.animals[i];
            a.after = g.goal;
            (a.mode, a.act, a.count) = (Mode::Air, Act::Fly, 0);
            a.perched = false;
            a.way.clear();
            a.aim = Some(to);
            a.pace = if g.alarm.is_some() { t.run } else { t.walk };
            // Off with a jump.
            a.speed = 0.4 * a.pace;
            return;
        }
        self.animals[i].count = 0;
        let high = up(self, at);
        let a = &mut self.animals[i];
        // (Up in a tree the ground's no matter.)
        a.perched = high;
        if high {
            halt(a);
        }
        if now.tick < a.until || a.aim.is_some() {
            return;
        }
        if now.night() || g.mood == Mood::Sleep {
            act(a, Act::Sleep, now, self.rng.secs(5.0, 12.0));
        } else if g.mood == Mood::Shelter {
            let what = [Act::Huddle, Act::Huddle, Act::Shake][self.rng.below(3)];
            let long = if what == Act::Shake {
                (0.8, 1.2)
            } else {
                (4.0, 10.0)
            };
            act(a, what, now, self.rng.secs(long.0, long.1));
        } else if crow && self.rng.chance(if high { 0.25 } else { 0.06 }) {
            // Three caws.
            act(a, Act::Bark, now, 45);
        } else if high {
            let what = [Act::Idle, Act::Wash, Act::Alert, Act::Sit][self.rng.below(4)];
            a.course += self.rng.range(-0.8, 0.8);
            act(a, what, now, self.rng.secs(1.0, 4.0));
        } else if self.rng.chance(0.55) {
            // A hop or two.
            let far = if crow { (15.0, 55.0) } else { (8.0, 26.0) };
            let hop = self.rng.way() * self.rng.range(far.0, far.1);
            let to = if at.distance(g.goal) > 80.0 {
                at + (g.goal - at).normalize() * 20.0
            } else {
                at + hop
            };
            a.act = Act::Idle;
            go(a, to, if crow { 36.0 } else { 26.0 });
        } else {
            act(a, Act::Forage, now, self.rng.secs(0.6, 1.8));
        }
    }
}
