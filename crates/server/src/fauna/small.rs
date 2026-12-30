//! What the small ones do: squirrels, bees, butterflies and moths.

use brickstead_common::fauna::{Act, Species};
use glam::DVec3;

use super::mind::{act, go};
use super::way::{ahead, towards, wrapped};
use super::{Animal, Fauna, Group, Mode, Mood, Now};

impl Fauna {
    pub(super) fn squirrel(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Squirrel.traits();
        let at = self.animals[i].at;
        let scared = now.tick < self.animals[i].fright.1 && g.treat.is_none();
        let watcher = (self.watchers.iter())
            .map(|w| (w.feet, w.feet.distance(at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if self.animals[i].mode == Mode::Trunk {
            let bare = self.trunk(at).map_or(30.0, |t| t.1);
            let a = &mut self.animals[i];
            let foot = a.spot.y;
            // Round the far side from whoever's there.
            let hidden = watcher.filter(|w| w.1 < 900.0).map(|w| {
                let from = towards(a.trunk.0.with_y(0.0) - w.0.with_y(0.0));
                a.trunk.1 + wrapped(from - a.trunk.1)
            });
            if scared || watcher.is_some_and(|w| w.1 < 1.2 * t.shy) {
                let up = foot + (bare - 9.0).clamp(14.0, 90.0);
                a.aim = Some(DVec3::new(hidden.unwrap_or(a.trunk.1), up, 0.0));
                (a.pace, a.act) = (0.8 * t.run, Act::Climb);
                a.until = now.tick + self.rng.secs(2.0, 6.0);
            } else if g.mood.lies() {
                // Under the leaves; to sleep, in among them, in its nest.
                let nests = g.mood == Mood::Sleep;
                let under = foot + (bare - 9.0).clamp(14.0, 90.0);
                let up = if nests { under + 22.0 } else { under };
                if a.aim.is_none() && a.at.y > up - 2.0 && nests {
                    a.act = Act::Hide;
                } else {
                    a.aim = Some(DVec3::new(a.trunk.1, up, 0.0));
                    (a.pace, a.act) = (t.walk, Act::Climb);
                }
                // Not all out again at once.
                a.until = now.tick + self.rng.secs(0.0, 5.0);
            } else if now.tick >= a.until {
                if a.at.y <= foot + 2.0 {
                    // Down.
                    (a.mode, a.act) = (Mode::Foot, Act::Idle);
                    a.at = a.at.with_y(foot) - ahead(a.yaw) * 4.0;
                    a.aim = None;
                } else {
                    let round = a.trunk.1 + self.rng.range(-1.5, 1.5);
                    a.aim = Some(DVec3::new(round, foot, 0.0));
                    (a.pace, a.act) = (t.walk, Act::Climb);
                }
            }
            return;
        }
        let climb = |a: &mut Animal, foot: DVec3, map: &super::Map| {
            // At the trunk already?
            let out = (a.at - foot).with_y(0.0);
            let turn = towards(out);
            // How thick it is there.
            let way = ahead(turn);
            let thick = (4..30)
                .map(|r| r as f64)
                .find(|r| {
                    let s = map.at(foot + way * *r);
                    s.is_some_and(|s| s.ground < foot.y + 20.0)
                })
                .unwrap_or(10.0);
            if out.length() < thick + 16.0 {
                a.mode = Mode::Trunk;
                a.trunk = (foot.with_y(thick + 0.5), turn);
                a.spot = foot;
                a.act = Act::Climb;
                a.at.y = a.at.y.max(foot.y + 3.0);
                a.aim = Some(DVec3::new(turn, foot.y + 20.0, 0.0));
                a.on_trunk();
                return true;
            }
            false
        };
        let resting = g.mood.lies();
        if scared || resting || (self.animals[i].count >= 5 && g.treat.is_none()) {
            let Some((foot, _)) = self.trunk(at) else {
                let a = &mut self.animals[i];
                let away = (at - a.fright.0).with_y(0.0).normalize_or(DVec3::X);
                go(a, at + away * 200.0, t.run);
                return;
            };
            let a = &mut self.animals[i];
            if climb(a, foot, &self.map) {
                a.pace = if scared { t.run } else { t.walk };
                a.count = 0;
                a.until = now.tick + self.rng.secs(4.0, 9.0);
            } else {
                a.act = Act::Idle;
                go(a, foot, if scared { t.run } else { 1.2 * t.walk });
                // (Its foot's no place to stand: near is near enough.)
                a.stuck = 0;
            }
            return;
        }
        if let Some((to, _)) = g.treat
            && at.distance(to) > 45.0
        {
            go(&mut self.animals[i], to, t.walk);
            return;
        }
        // One runs after another now and then.
        if self.animals[i].rank > 0
            && let Some(o) = self.before(g, self.animals[i].rank)
            && o.mode == Mode::Foot
            && o.speed > 40.0
            && o.at.distance(at) < 120.0
        {
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            go(a, o.at, 0.8 * t.run);
            return;
        }
        let a = &mut self.animals[i];
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        a.count += 1;
        match self.rng.below(5) {
            0 | 1 => {
                // In spurts, never far from a tree.
                let near = (25.0, 170.0);
                let from = if at.distance(g.home) > 300.0 {
                    g.home
                } else {
                    at
                };
                let to = self.somewhere(Species::Squirrel, from, None, near, |_| true);
                let a = &mut self.animals[i];
                a.act = Act::Idle;
                if let Some(p) = to {
                    let pace = t.walk * self.rng.range(0.9, 1.8);
                    go(a, p, pace);
                }
            }
            2 => act(a, Act::Forage, now, self.rng.secs(1.0, 2.5)),
            3 => act(a, Act::Sit, now, self.rng.secs(1.5, 4.0)),
            _ => act(a, Act::Alert, now, self.rng.secs(0.8, 2.0)),
        }
    }

    pub(super) fn bee(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        let (at, home) = (a.at, g.home);
        let hidden = a.act == Act::Hide;
        let bad = now.night() || self.wet(home);
        let lands = a.at.distance(home) < 6.0;
        if hidden && bad {
            let a = &mut self.animals[i];
            a.until = now.tick + self.rng.secs(4.0, 9.0);
            return;
        }
        if lands && !hidden {
            // In, to leave what it's brought.
            let a = &mut self.animals[i];
            act(a, Act::Hide, now, self.rng.secs(3.0, 7.0));
            a.count = 0;
            return;
        }
        let laden = a.count >= 4;
        let next = if laden || bad {
            None
        } else {
            let from = if hidden { home } else { at };
            self.flower(from, if hidden { 900.0 } else { 260.0 })
                .or_else(|| self.flower(home, 900.0))
        };
        let t = Species::Bee.traits();
        let a = &mut self.animals[i];
        if !hidden && at.distance(a.spot) < 8.0 && a.act != Act::Forage && a.count > 0 {
            act(a, Act::Forage, now, self.rng.secs(1.5, 4.0));
            return;
        }
        a.act = Act::Fly;
        a.count += 1;
        match next {
            Some(f) => {
                a.spot = f + DVec3::Y * 2.5;
                a.aim = Some(a.spot);
            }
            None => (a.aim, a.count) = (Some(home), 0),
        }
        a.pace = t.walk * self.rng.range(0.8, 1.2);
    }

    pub(super) fn butterfly(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let t = a.species.traits();
        let at = a.at;
        let bad = now.night() != a.species.nocturnal() || self.wet(at);
        let scared = now.tick < a.fright.1;
        if a.act == Act::Sit && !scared && (now.tick < a.until || bad) {
            return;
        }
        // Two that meet dance up and up round each other.
        let other = (g.members.iter())
            .filter_map(|m| self.peeks.get(*self.slots.get(m)?))
            .find(|p| p.id != a.id && p.at.distance(at) < 45.0 && p.speed > 5.0);
        if a.count >= 100 || (other.is_some() && !bad && a.act == Act::Fly && self.rng.chance(0.05))
        {
            let a = &mut self.animals[i];
            a.count = if a.count < 100 { 100 } else { a.count + 1 };
            if let Some(o) = other.filter(|_| a.count < 124) {
                let turn = now.tick as f64 * 0.16 + (a.id % 2) as f64 * std::f64::consts::PI;
                a.aim = Some(o.at + ahead(turn) * 13.0 + DVec3::Y * 9.0);
                a.pace = 1.5 * t.walk;
                return;
            }
            a.count = 0;
        }
        if self.animals[i].aim.is_some() && !scared {
            // Never straight.
            let a = &mut self.animals[i];
            a.yaw += self.rng.range(-0.9, 0.9);
            if at.distance(a.spot) > 30.0 {
                a.aim = Some(a.spot + self.rng.way() * 14.0 + DVec3::Y * self.rng.range(0.0, 22.0));
            } else {
                a.aim = Some(a.spot);
            }
            return;
        }
        if !scared && self.animals[i].act == Act::Fly && at.distance(self.animals[i].spot) < 6.0 {
            let a = &mut self.animals[i];
            act(a, Act::Sit, now, self.rng.secs(2.5, 8.0));
            a.aim = None;
            return;
        }
        let from = if at.distance(g.home) > 600.0 {
            g.home
        } else {
            at
        };
        let to = self.flower(from, 420.0);
        let a = &mut self.animals[i];
        a.act = Act::Fly;
        a.pace = if scared { t.run } else { t.walk };
        a.spot = match to {
            Some(f) => f + DVec3::Y,
            None => a.at + self.rng.way() * 60.0,
        };
        a.aim = Some(a.spot + DVec3::Y * 12.0);
    }
}
