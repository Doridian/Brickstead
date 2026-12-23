//! Ducks: pairs, their broods in a line behind them, and how those come to
//! be and grow up.

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::mind::{act, face, go, halt};
use super::way::ahead;
use super::*;

/// How long (ticks) after being paired a duck has a brood, and how long
/// until that's grown.
const BROOD_AFTER: u64 = 90 * 30;
/// How many look about for another at a time.
const SUITORS: usize = 32;
const GROWN_AFTER: u64 = 12 * 60 * 30;

impl Fauna {
    /// Single ducks find each other, pairs have ducklings, and those grow
    /// up and go their own way.
    pub(super) fn pair_up(&mut self, now: Now) {
        if !now.tick.is_multiple_of(30) {
            return;
        }
        let ducks: Vec<u16> = (self.groups.iter())
            .filter(|(_, g)| g.species == Species::Duck)
            .map(|(&id, _)| id)
            .collect();
        // Ones on their own: their group, whether a drake, where.
        let single: Vec<(u16, u8, DVec3)> = (ducks.iter())
            .filter_map(|id| {
                let g = &self.groups[id];
                let [m] = g.members[..] else { return None };
                let a = &self.animals[*self.slots.get(&m)?];
                (!a.young && g.alarm.is_none()).then_some((*id, a.variant, a.at))
            })
            .collect();
        // (Only so many of them each time, if there's a crowd.)
        let first = (now.tick / 30) as usize * SUITORS % single.len().max(1);
        for (k, &(id, sex, at)) in single.iter().enumerate().skip(first).take(SUITORS) {
            let other = (single[k + 1..].iter())
                .filter(|o| o.1 != sex && o.2.distance(at) < 2500.0)
                .min_by_key(|o| o.2.distance(at) as i64);
            let Some(&(other, _, there)) = other else {
                continue;
            };
            if there.distance(at) > 45.0 {
                // Towards each other.
                for (g, to) in [(id, there), (other, at)] {
                    let g = self.groups.get_mut(&g).expect("listed");
                    (g.goal, g.mood, g.until) = (to, Mood::Travel, now.tick + 90);
                }
                continue;
            }
            let (hen, drake) = if sex == 0 { (id, other) } else { (other, id) };
            let him = self.groups.remove(&drake).expect("listed").members;
            let g = self.groups.get_mut(&hen).expect("listed");
            g.members.extend(him);
            (g.since, g.until) = (now.tick, 0);
            self.rank();
            // (The rest next time: the list's out of date.)
            return;
        }
        for id in ducks {
            let Some(g) = self.groups.get(&id) else {
                continue;
            };
            let of = |m: &u16| self.slots.get(m).map(|&i| &self.animals[i]);
            let grown = (g.members.iter())
                .filter_map(of)
                .find(|a| a.young && now.tick > a.born + GROWN_AFTER)
                .map(|a| (a.id, a.at));
            if let Some((who, at)) = grown {
                let i = self.slots[&who];
                let sex = self.rng.below(2) as u8;
                let a = &mut self.animals[i];
                self.changes += 1;
                (a.young, a.variant, a.rev) = (false, sex, self.changes);
                let own = self.new_group(now, Species::Duck, at);
                let g = self.groups.get_mut(&id).expect("listed");
                g.members.retain(|&m| m != who);
                // The next brood can come in its time.
                g.since = now.tick;
                let own = self.groups.get_mut(&own).expect("new");
                own.members.push(who);
                self.rank();
                return;
            }
            let pair = g.members.len() == 2 && g.members.iter().filter_map(of).all(|a| !a.young);
            if pair
                && now.tick > g.since + BROOD_AFTER
                && !now.night()
                && g.alarm.is_none()
                && let Some(hen) = of(&g.members[0]).map(|a| a.at)
                && self.animals.len() < self.limits.total * 3 / 4
                && self.room(hen, 5)
            {
                let g = self.groups.get_mut(&id).expect("listed");
                g.since = now.tick;
                for k in 0..3 + self.rng.below(3) {
                    let at = hen + self.rng.way() * 0.1 * k as f64;
                    self.add(now, Species::Duck, 0, true, at, id);
                }
                return;
            }
        }
    }

    pub(super) fn duck(&mut self, i: usize, g: &Group, now: Now) {
        let t = Species::Duck.traits();
        let a = &self.animals[i];
        let (at, rank, young, id) = (a.at, a.rank, a.young, a.id);
        if a.mode == Mode::Air {
            // In the air it stays till it's down.
            if a.aim.is_none() {
                let a = &mut self.animals[i];
                a.mode = Mode::Foot;
                a.act = Act::Idle;
            }
            return;
        }
        let family = (g.members.iter())
            .filter_map(|m| self.slots.get(m))
            .any(|&k| self.animals[k].young);
        if let Some((from, to, _)) = g.alarm {
            let near = from.distance(at) < 170.0;
            let far = to.distance(at);
            let a = &mut self.animals[i];
            if !family && near && far > 200.0 {
                // Off over the water. (Not from little ones.)
                (a.mode, a.act) = (Mode::Air, Act::Fly);
                a.way.clear();
                a.aim = Some(to + self.rng.way() * 25.0);
                if self
                    .map
                    .at(a.aim.expect("set"))
                    .is_none_or(|s| s.depth() < 7.0)
                {
                    a.aim = Some(to);
                }
                a.pace = 300.0;
                return;
            }
            if rank == 0 {
                a.act = Act::Idle;
                go(a, to, if family { 0.8 } else { 1.0 } * t.run);
            } else {
                self.trail(i, g);
                let a = &mut self.animals[i];
                a.pace = a.pace.max(0.7 * t.run);
            }
            return;
        }
        if let Some((to, _)) = g.treat {
            let a = &mut self.animals[i];
            if (to - at).with_y(0.0).length() > 30.0 + 7.0 * rank as f64 {
                (a.act, a.until) = (Act::Idle, 0);
                go(a, to, 1.6 * t.walk);
            } else if now.tick >= a.until {
                face(a, to);
                act(a, Act::Forage, now, self.rng.secs(1.0, 3.0));
            }
            return;
        }
        let far = (g.goal - at).with_y(0.0).length();
        // The brood goes wherever its mother does; he keeps by her side.
        let mother = self
            .before(g, if rank > 1 { rank } else { 1 })
            .filter(|_| rank > 0);
        if let Some(m) = mother {
            let to = (m.at - at).with_y(0.0).length();
            let still = m.speed < 5.0;
            if young || !family {
                let near = if young { 14.0 } else { 26.0 };
                if !(still && to < near) {
                    if young {
                        self.trail(i, g);
                    } else {
                        let side = m.at + ahead(m.yaw - 2.2) * 15.0;
                        let pace = m.speed + 1.2 * (to - 12.0).max(0.0);
                        go(&mut self.animals[i], side, pace.clamp(12.0, t.run));
                    }
                    self.animals[i].act = Act::Idle;
                    return;
                }
            } else if to > 45.0 || !still {
                // A father brings up the side.
                let hen = self.before(g, 1).unwrap_or(m);
                let side = hen.at + ahead(hen.yaw - 1.9) * 20.0;
                let pace = hen.speed + 1.2 * (side - at).length();
                go(&mut self.animals[i], side, pace.clamp(12.0, t.run));
                self.animals[i].act = Act::Idle;
                return;
            }
            halt(&mut self.animals[i]);
        } else if g.mood == Mood::Travel || (g.mood == Mood::Rest && far > 14.0) {
            let a = &mut self.animals[i];
            if far > 10.0 {
                // Not so fast that the little ones can't keep up.
                go(a, g.goal, t.walk);
                a.act = Act::Idle;
                return;
            }
            halt(a);
        }
        let a = &mut self.animals[i];
        if now.tick < a.until {
            return;
        }
        let what = match g.mood {
            Mood::Rest if now.night() => Act::Sleep,
            Mood::Rest => [Act::Sit, Act::Wash, Act::Sit][self.rng.below(3)],
            _ if !a.afloat => [Act::Forage, Act::Idle, Act::Wash][self.rng.below(3)],
            _ if g.mood == Mood::Feed && self.rng.chance(0.6) => Act::Dabble,
            _ => [Act::Idle, Act::Wash][self.rng.below(2)],
        };
        // Not all at once.
        let long = self.rng.secs(1.5, 4.0) + id as u64 % 9;
        act(a, what, now, long);
    }
}
