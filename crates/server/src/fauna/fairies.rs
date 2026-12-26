//! Fairies: a handful that live round some flowers. By day they flit from one
//! to the next and sit in them, and tease each other; from dusk on they dance
//! in a ring, up and up; they come and look at whoever stands still
//! (`visits.rs`); and after midnight they sleep, each in its flower.

use std::f64::consts::TAU;

use brickstead_common::fauna::{Act, Species};
use glam::DVec3;

use super::mind::act;
use super::way::{ahead, towards};
use super::{Animal, EYE, Fauna, Group, Mood, Now, TICK_HZ};

/// How wide (units) a ring of so many is.
fn ring(many: usize) -> f64 {
    26.0 + 6.0 * many as f64
}

/// Turns a second they go round in it, and how long (seconds) a figure of the
/// dance is: then they go round the other way.
const TURNS: f64 = 0.16;
const FIGURE: f64 = 9.0;

/// Fly to `to`.
fn flit(a: &mut Animal, to: DVec3, pace: f64) {
    (a.act, a.aim, a.pace) = (Act::Fly, Some(to), pace);
}

/// Stay in the air where it is, looking at `to`.
fn hover(a: &mut Animal, to: DVec3) {
    a.aim = None;
    a.course = towards(to - a.at);
}

impl Now {
    /// The hours of dusk, when fairies dance.
    fn dusk(&self) -> bool {
        self.day > 0.72 || self.day < 0.04
    }
}

impl Fauna {
    /// What a ring of them does next.
    pub(super) fn plan_fairies(&mut self, g: &mut Group, at: DVec3, now: Now) {
        let asleep = now.late(Species::Fairy);
        if asleep {
            // (Where they are, if they've dozed off already.)
            let goal = if g.mood == Mood::Sleep { g.goal } else { at };
            g.turn_to(Mood::Sleep, goal, now.tick + self.rng.secs(15.0, 30.0));
            return;
        }
        let dances = if now.dusk() { 0.55 } else { 0.2 };
        let from = if at.distance(g.home) > 1200.0 {
            g.home
        } else {
            at
        };
        let roll = self.rng.unit();
        if g.mood != Mood::Play && roll < dances {
            // Over a flower, for choice.
            let mid = self.flower(from, 260.0).unwrap_or(from);
            let ground = self.map.at(mid).map_or(mid.y, |s| s.ground);
            let long = FIGURE * (2 + self.rng.below(3)) as f64;
            let until = now.tick + (long * TICK_HZ as f64) as u64;
            g.turn_to(Mood::Play, mid.with_y(ground), until);
        } else if g.mood == Mood::Feed && roll < 0.8 {
            // On to some other flowers.
            if let Some(f) = self.flower(from, 900.0) {
                g.turn_to(Mood::Travel, f, now.tick + self.rng.secs(4.0, 8.0));
            }
        } else {
            g.turn_to(Mood::Feed, at, now.tick + self.rng.secs(14.0, 28.0));
        }
    }

    pub(super) fn fairy(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (at, id) = (a.at, a.id as u64);
        let t = a.species.traits();
        if now.tick < a.fright.1 && g.alarm.is_some() {
            // Up and off, every one its own way.
            let away = (at - a.fright.0).with_y(0.0).normalize_or(DVec3::X);
            let out = (away + 0.7 * ahead(id as f64 * 2.4)).normalize_or(away);
            let up = 40.0 + (id % 4) as f64 * 14.0;
            let to = at + out * 120.0;
            let floor = self.map.at(to).map_or(at.y - 30.0, |s| s.top);
            let (to, a) = (to.with_y(floor + up), &mut self.animals[i]);
            if at.distance(a.fright.0) < 420.0 {
                flit(a, to, t.run);
            } else {
                hover(a, a.fright.0);
                a.act = Act::Alert;
            }
            return;
        }
        match g.mood {
            Mood::Play => self.dance(i, g, now),
            Mood::Visit => self.look_over_somebody(i, g, now),
            Mood::Sleep => self.go_to_bed(i, g, now),
            _ => self.among_flowers(i, g, now),
        }
    }

    /// Round in a ring, over a flower; the last turn of it winds up into the
    /// air.
    fn dance(&mut self, i: usize, g: &Group, now: Now) {
        let a = &mut self.animals[i];
        if a.act == Act::Roll && now.tick < a.until {
            return;
        }
        let n = g.members.len().max(1);
        let secs = now.tick as f64 / TICK_HZ as f64;
        let left = g.until.saturating_sub(now.tick) as f64 / TICK_HZ as f64;
        let way = if ((left / FIGURE) as u64).is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let own = a.rank as f64 / n as f64 * TAU;
        // (A bit ahead of its place: it never quite gets there.)
        let turn = own + way * (secs * TURNS * TAU + 0.55);
        let last = (1.0 - left / (0.6 * FIGURE)).clamp(0.0, 1.0);
        let wide = ring(n) * (1.0 - 0.55 * last);
        let up = 30.0 + 7.0 * (secs * 2.1 + own * 2.0).sin() + 95.0 * last;
        let to = g.goal + ahead(turn) * wide + DVec3::Y * up;
        let far = to.distance(a.at);
        // Fast enough to keep its place, however wide the ring.
        let pace = if far > 90.0 {
            1.6 * 95.0
        } else {
            3.0 * TURNS * TAU * wide + far
        };
        flit(a, to, pace);
        if far < 40.0 && self.rng.chance(0.012) {
            // Head over heels, for the joy of it.
            let a = &mut self.animals[i];
            a.act = Act::Roll;
            a.until = now.tick + TICK_HZ as u64;
        }
    }

    /// Round somebody's head, from a little way off: a look from here, a look
    /// from there, and a curtsy.
    fn look_over_somebody(&mut self, i: usize, g: &Group, now: Now) {
        let who = g.goal;
        let eye = (self.watchers.iter())
            .find(|w| w.feet.distance(who) < 200.0)
            .map_or(EYE, |w| w.posture.eye());
        let face = who + DVec3::Y * eye;
        let a = &self.animals[i];
        // (One after another: the last to come aren't so sure.)
        if g.until.saturating_sub(now.tick) > 30 * 17 && now.tick < g.since + a.rank as u64 * 25 {
            return self.among_flowers(i, g, now);
        }
        if a.aim.is_some() {
            return;
        }
        if now.tick < a.until {
            hover(&mut self.animals[i], face);
            return;
        }
        let arrived = a.act == Act::Fly && a.at.distance(face) < 130.0;
        if arrived {
            let what = if self.rng.chance(0.3) {
                Act::Bow
            } else {
                Act::Alert
            };
            let long = self.rng.secs(1.0, 3.2);
            let a = &mut self.animals[i];
            hover(a, face);
            act(a, what, now, long);
            return;
        }
        let turn = towards((a.at - face).with_y(0.0)) + self.rng.range(-1.5, 1.5);
        let far = self.rng.range(48.0, 85.0);
        let to = face + ahead(turn) * far + DVec3::Y * self.rng.range(-14.0, 18.0);
        let pace = self.rng.range(80.0, 130.0);
        flit(&mut self.animals[i], to, pace);
    }

    /// Down into a flower near by, and there till morning.
    fn go_to_bed(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        if a.act == Act::Sleep || a.aim.is_some() {
            return;
        }
        if a.act == Act::Sit {
            if now.tick >= a.until {
                self.animals[i].act = Act::Sleep;
            }
            return;
        }
        if a.act == Act::Fly && a.at.distance(a.spot) < 5.0 && a.count == 1 {
            let long = self.rng.secs(2.0, 7.0);
            let a = &mut self.animals[i];
            a.count = 0;
            act(a, Act::Sit, now, long);
            return;
        }
        self.go_to_flower(i, g.goal, 420.0, 70.0);
    }

    /// Off to a flower near `from` that nobody's in.
    fn go_to_flower(&mut self, i: usize, from: DVec3, far: f64, pace: f64) {
        let free = (0..5).find_map(|_| {
            let f = self.flower(from, far)?;
            (self.peeks.near(Species::Fairy, f, 14.0).next().is_none()).then_some(f)
        });
        let a = &mut self.animals[i];
        a.spot = free.map_or(from, |f| f + DVec3::Y);
        a.count = 1;
        flit(a, a.spot, pace);
    }

    /// From flower to flower; one now and then after another.
    fn among_flowers(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let at = a.at;
        let t = a.species.traits();
        let busy = matches!(a.act, Act::Sit | Act::Alert | Act::Bow | Act::Roll);
        if busy && now.tick < a.until {
            return;
        }
        if a.aim.is_some() {
            // Never quite straight.
            let spot = a.spot;
            let sway = self.rng.way() * 10.0 + DVec3::Y * self.rng.range(0.0, 14.0);
            let near = at.distance(spot) < 45.0;
            let a = &mut self.animals[i];
            a.aim = Some(if near { spot } else { spot + sway });
            return;
        }
        if a.act == Act::Fly && a.count == 1 && at.distance(a.spot) < 5.0 {
            let long = self.rng.secs(3.0, 9.0);
            let a = &mut self.animals[i];
            a.count = 0;
            act(a, Act::Sit, now, long);
            return;
        }
        // Tag: right up to the one before it, that then flies off.
        let other = self.before(g, a.rank).filter(|o| o.at.distance(at) < 300.0);
        if let Some(o) = other
            && self.rng.chance(0.3)
        {
            let pace = 1.5 * t.walk;
            let a = &mut self.animals[i];
            (a.spot, a.count) = (o.at + DVec3::Y * 14.0, 0);
            flit(a, a.spot, pace);
            return;
        }
        let from = if at.distance(g.goal) > 420.0 {
            g.goal
        } else {
            at
        };
        let pace = t.walk * self.rng.range(0.7, 1.3);
        self.go_to_flower(i, from, 320.0, pace);
    }
}
