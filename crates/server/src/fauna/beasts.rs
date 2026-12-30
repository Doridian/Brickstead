//! What each does of those on four legs, as its group has it: run, look,
//! follow, feed. (`doings.rs` has what they do about their needs.)

use brickstead_common::fauna::{Act, Species};
use glam::DVec3;

use super::mind::{act, face, go, halt};
use super::way::ahead;
use super::{Fauna, Group, Mood, Now, Watcher, medium};

/// This many coyotes yap as a pack.
pub(super) const YAPPERS: usize = 3;

impl Fauna {
    /// Those on four legs.
    pub(super) fn beast(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        let a = &self.animals[i];
        let (at, rank, species, young, id) = (a.at, a.rank, a.species, a.young, a.id);
        let t = species.traits();
        if species == Rabbit && a.act == Act::Hide {
            return self.look_out(i, g, now);
        }
        // Danger: off, together.
        if let Some(alarm) = g.alarm {
            return self.flee(i, g, alarm, now);
        }
        if let Some((to, _)) = g.treat {
            let a = &mut self.animals[i];
            if at.distance(to) > 45.0 + 12.0 * rank as f64 {
                go(a, to, t.walk);
                a.act = Act::Idle;
            } else {
                face(a, to);
                a.act = Act::Forage;
            }
            return;
        }
        if matches!(self.animals[i].act, Act::Sleep | Act::Huddle) && !g.mood.lies() {
            // Up one after another, with a stretch, or shaken dry.
            if self.rng.chance(0.2) {
                let long = self.rng.secs(1.0, 1.6);
                let a = &mut self.animals[i];
                let what = if a.act == Act::Sleep {
                    Act::Bow
                } else {
                    Act::Shake
                };
                act(a, what, now, long);
            }
            return;
        }
        // What's begun is done.
        let a = &self.animals[i];
        let short = matches!(
            a.act,
            Act::Bow
                | Act::Shake
                | Act::Roll
                | Act::Swat
                | Act::Pounce
                | Act::Eat
                | Act::Spar
                | Act::Spin
                | Act::Hop
        );
        if short && now.tick < a.until {
            return;
        }
        let nearest = (self.watchers.iter())
            .map(|w| (w.feet, w.feet.distance(at), w.still))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if g.mood == Mood::Watch
            && let Some((from, d, _)) = nearest
        {
            return self.watch(i, g, (from, d), now);
        }
        // Someone who's stood still a good while is worth a closer look.
        if let Some((there, d, still)) = nearest
            && species.trusts_after(0).is_some()
            && !young
            && rank == 0
            && !g.mood.lies()
            && still > 6.0
            && (d < 1300.0 || self.animals[i].count >= 200)
            && now.tick > self.animals[i].fright.1 + 150
        {
            let off = (at - there).with_y(0.0).normalize_or(DVec3::X);
            let a = &mut self.animals[i];
            if d > 270.0 {
                go(a, there + off * 215.0, 0.8 * t.walk);
                a.act = Act::Idle;
            } else {
                face(a, there);
                a.act = Act::Sit;
            }
            return;
        }
        match g.mood {
            Mood::Travel => {
                if rank == 0 {
                    let far = (g.goal - at).with_y(0.0).length();
                    let a = &mut self.animals[i];
                    if far > 16.0 {
                        // Wait for stragglers.
                        let last = g.members.last().and_then(|m| self.slots.get(m));
                        let late = (last.and_then(|&k| self.peeks.get(k)))
                            .is_some_and(|p| p.at.distance(at) > 330.0);
                        go(a, g.goal, if late { 0.45 } else { 1.0 } * t.walk);
                        a.act = Act::Idle;
                    } else {
                        halt(a);
                        self.arrived(i, now);
                    }
                    return;
                }
                if species.hoofed() && !young {
                    // A herd goes loosely, all roughly the same way.
                    let own = g.goal + ahead(id as f64 * 2.4) * (30.0 + 16.0 * rank as f64);
                    let a = &mut self.animals[i];
                    a.act = Act::Idle;
                    if (own - at).with_y(0.0).length() > 18.0 {
                        go(a, own, t.walk * (0.85 + 0.05 * (id % 6) as f64));
                    } else {
                        halt(a);
                        a.act = Act::Forage;
                    }
                    return;
                }
                let far = self.trail(i, g);
                if self.animals[i].aim.is_none() && far.is_some() {
                    self.arrived(i, now);
                }
            }
            Mood::Howl if species == Coyote && g.members.len() >= YAPPERS => self.yap(i, g, now),
            Mood::Howl => {
                let a = &mut self.animals[i];
                halt(a);
                // The leader first, then one after another.
                let start = g.until.saturating_sub(200) + rank as u64 * 24;
                a.act = if now.tick >= start && now.tick < start + 130 {
                    Act::Howl
                } else {
                    Act::Sit
                };
            }
            Mood::Rest | Mood::Sleep | Mood::Shelter => self.lie_down(i, g, now),
            Mood::Drink => self.drink(i, g, now),
            Mood::Visit => self.visit(i, g, now),
            Mood::Hunt => self.hunt(i, g, now),
            // (A hind, or a bear, has better things to do.)
            Mood::Play if young || !matches!(species, Deer | Bear) => self.play(i, g, now),
            Mood::Play | Mood::Feed | Mood::Watch | Mood::Charge => self.feed(i, g, now),
        }
    }

    /// A pack of coyotes yapping all together: the first of them howls, and
    /// the others yip in between, each in its own time.
    fn yap(&mut self, i: usize, g: &Group, now: Now) {
        let a = &mut self.animals[i];
        halt(a);
        let t = g.until.saturating_sub(now.tick);
        let howls = (t / 130) as usize % g.members.len() == a.rank as usize;
        let every = 50 + 11 * (a.id as u64 % 4);
        a.act = if howls {
            Act::Howl
        } else if (t + 17 * a.id as u64) % every < 34 {
            Act::Bark
        } else {
            Act::Sit
        };
    }

    /// In its hole: out again once it's been quiet.
    fn look_out(&mut self, i: usize, g: &Group, now: Now) {
        let at = self.animals[i].at;
        let shy = self.animals[i].species.traits().shy;
        let near = |w: &Watcher| w.feet.distance(at) < 0.8 * shy;
        let bad = g.alarm.is_some() || self.watchers.iter().any(near);
        let long = self.rng.secs(1.0, 4.0);
        let a = &mut self.animals[i];
        if now.tick >= a.until {
            let what = if bad { Act::Hide } else { Act::Alert };
            act(a, what, now, long);
        }
    }

    /// Off, away from what's frightened group `g`: from, to and until when.
    fn flee(&mut self, i: usize, g: &Group, alarm: (DVec3, DVec3, u64), now: Now) {
        use Species::*;
        let (from, to, until) = alarm;
        let a = &self.animals[i];
        let (at, rank, species, young, id) = (a.at, a.rank, a.species, a.young, a.id);
        let t = species.traits();
        match species {
            // Not it. It's got its spines.
            Hedgehog => {
                let a = &mut self.animals[i];
                halt(a);
                a.act = Act::Curl;
                return;
            }
            Skunk if young => {
                self.trail(i, g);
                return;
            }
            Skunk => return self.skunk(i, from, now),
            Rabbit => return self.bolt(i, to, until, now),
            _ => {}
        }
        let near = from.distance(at);
        // Each its own place in the group, so they don't all run to one.
        let own = to + ahead(id as f64 * 2.4) * (12.0 + 14.0 * rank as f64).min(70.0);
        let to = if self.map.at(own).is_some_and(|s| medium(species).holds(&s)) {
            own
        } else {
            to
        };
        // Not right past whoever it is, though, where they've come in
        // among them.
        let (foe, there) = ((from - at).with_y(0.0), (to - at).with_y(0.0));
        let past = near < 300.0 && foe.normalize_or_zero().dot(there.normalize_or_zero()) > 0.3;
        let to = if past {
            let side = foe.normalize_or_zero().cross(DVec3::Y);
            let side = side * side.dot(there).signum();
            at + (side - foe.normalize_or_zero()) * 120.0
        } else {
            to
        };
        let a = &mut self.animals[i];
        // Big ones go, but don't run unless they must.
        let pace = match species {
            Bear if near > 160.0 => 1.7 * t.walk,
            // (Lions don't run from anyone.)
            Lion | Tiger if near > 220.0 => 1.7 * t.walk,
            Wolf | Coyote if near > 380.0 => 1.7 * t.walk,
            _ => t.run * if young { 0.92 } else { 1.0 },
        };
        if to.distance(at) > 30.0 && near < 1900.0 {
            a.act = if pace > 2.0 * t.walk {
                Act::Flee
            } else {
                Act::Idle
            };
            go(a, to, pace);
        } else {
            face(a, from);
            a.act = Act::Alert;
        }
    }

    /// What it does with somebody `d` units off, at `from`, to keep an eye
    /// on.
    fn watch(&mut self, i: usize, g: &Group, (from, d): (DVec3, f64), now: Now) {
        use Species::*;
        let lead = self.before(g, 1);
        let a = &mut self.animals[i];
        let (rank, species, young) = (a.rank, a.species, a.young);
        let t = species.traits();
        match species {
            Bear if young => {
                // Behind its mother.
                if let Some(m) = lead {
                    let to = m.at + (m.at - from).with_y(0.0).normalize_or(DVec3::X) * 40.0;
                    go(a, to, 1.5 * t.walk);
                    a.act = Act::Idle;
                }
            }
            Bear => {
                face(a, from);
                // Up for a better look; then, if they're no further
                // off, a warning.
                a.act = if d > 1.35 * t.shy {
                    Act::Rear
                } else {
                    Act::Warn
                };
            }
            Rabbit => {
                // Not a hair moves, but for the first of them, who
                // thumps a foot for the others to hear.
                face(a, from);
                if now.tick >= a.until {
                    let thump = rank == 0 && a.act != Act::Stamp;
                    let what = if thump { Act::Stamp } else { Act::Alert };
                    act(a, what, now, if thump { 20 } else { 50 });
                }
            }
            Wolf | Coyote | Lion | Tiger if rank < 2 && !young && d < 1.25 * t.shy => {
                face(a, from);
                a.act = Act::Warn;
            }
            Fox if g.members.len() == 1 && d > t.shy => {
                face(a, from);
                // Down, and a bark every couple of seconds.
                a.act = match g.until.saturating_sub(now.tick) % 66 {
                    20..42 => Act::Bark,
                    _ => Act::Sit,
                };
            }
            _ => {
                face(a, from);
                a.act = Act::Alert;
            }
        }
    }

    /// What each does when they've got to where they were going.
    fn arrived(&mut self, i: usize, now: Now) {
        let a = &mut self.animals[i];
        if now.tick >= a.until {
            let what = if self.rng.chance(0.5) {
                Act::Alert
            } else {
                Act::Forage
            };
            act(a, what, now, self.rng.secs(1.0, 3.0));
        }
    }

    /// Pottering about for food, each its own way.
    fn feed(&mut self, i: usize, g: &Group, now: Now) {
        use Species::*;
        let a = &self.animals[i];
        let (at, rank, species, young) = (a.at, a.rank, a.species, a.young);
        let t = species.traits();
        // Cubs and kits play whenever they can, and are hungry in between.
        if young && !species.hoofed() && (now.tick / 500 + a.group as u64).is_multiple_of(2) {
            let first = self.peers(&g.members).find(|p| !p.young);
            if first.is_some_and(|p| p.at.distance(at) > 150.0) {
                self.trail(i, g);
            } else {
                self.play(i, g, now);
            }
            return;
        }
        let a = &self.animals[i];
        if a.act == Act::Pounce && now.tick >= a.until {
            // Got it? Hard to say.
            let a = &mut self.animals[i];
            halt(a);
            act(a, Act::Forage, now, self.rng.secs(1.5, 3.0));
            return;
        }
        if now.tick < a.until || (a.aim.is_some() && a.act != Act::Pounce) {
            // The one whose turn it is keeps its head up.
            return;
        }
        if species.hoofed() {
            let turn = (now.tick / 180) as usize % g.members.len().max(1);
            if turn == rank as usize && !young {
                let a = &mut self.animals[i];
                halt(a);
                a.course += self.rng.range(-0.9, 0.9);
                act(a, Act::Alert, now, 60);
                return;
            }
            if young && self.rng.chance(0.3) {
                act(&mut self.animals[i], Act::Sit, now, self.rng.secs(4.0, 9.0));
                return;
            }
        }
        if species == Fox && !young {
            let a = &mut self.animals[i];
            match a.count {
                // Listens, jumps, digs.
                1 => {
                    act(a, Act::Alert, now, self.rng.secs(1.0, 2.0));
                    a.count = 2;
                    return;
                }
                2 => {
                    let on = at + ahead(a.yaw) * 45.0;
                    if self
                        .map
                        .at(on)
                        .is_some_and(|s| (s.ground - at.y).abs() < 8.0)
                    {
                        a.aim = Some(on);
                        a.pace = 95.0;
                        act(a, Act::Pounce, now, 17);
                    }
                    a.count = 0;
                    return;
                }
                _ => a.count = self.rng.chance(0.45) as u8,
            }
        }
        if self.rng.chance(if species.hoofed() { 0.35 } else { 0.5 }) {
            let r = if species.hoofed() { 130.0 } else { 90.0 };
            let from = if at.distance(g.goal) > 2.0 * r {
                g.goal
            } else {
                at
            };
            let to = self.somewhere(species, from, None, (20.0, r), |_| true);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            if let Some(p) = to {
                go(a, p, 0.7 * t.walk);
            }
            return;
        }
        let a = &mut self.animals[i];
        halt(a);
        let what = match species {
            Cat => [Act::Sit, Act::Wash, Act::Alert, Act::Forage][self.rng.below(4)],
            // (They don't graze.)
            s if s.big_cat() => {
                [Act::Sit, Act::Wash, Act::Alert, Act::Alert, Act::Forage][self.rng.below(5)]
            }
            Raccoon => [Act::Forage, Act::Forage, Act::Sit][self.rng.below(3)],
            Rabbit => {
                [Act::Forage, Act::Forage, Act::Forage, Act::Wash, Act::Alert][self.rng.below(5)]
            }
            _ => Act::Forage,
        };
        act(a, what, now, self.rng.secs(2.0, 6.0));
    }
}
