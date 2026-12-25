//! How each kind of foe goes about it, once it's after somebody.

use super::*;

/// How much (seconds of mining) goes at a blow of a wrecker's, and where an
/// ember bursts, or a boulder comes down.
pub(super) const SMASHES: f32 = 8.0;
pub(super) const CRUSHES: f32 = 4.0;
pub const BURNS: f32 = 1.0;
/// So many hounds of a pack go for somebody at once; the others go round.
const AT_ONCE: usize = 2;
/// How far (units) hounds leap, and how far off they go round.
const LEAPS: (f64, f64) = (60.0, 165.0);
const ROUNDS: f64 = 270.0;
/// Whoever's so far up (units) from where it stands is out of its reach.
pub(super) const HIGH_UP: f64 = 45.0;
/// Those that throw get their breath after so many, for so long (ticks), and
/// come down to do it: that's when they're got at.
const THROWS: u8 = 3;
const BREATH: u64 = 4 * TICK_HZ as u64;
/// How far off (units) they throw from.
fn range(kind: BoltKind) -> f64 {
    match kind {
        BoltKind::Snowball => 650.0,
        BoltKind::Boulder => 1100.0,
        _ => 950.0,
    }
}
/// A witch is elsewhere when somebody comes this near (units), so often.
const TOO_NEAR: f64 = 240.0;
const BLINKS: (f64, f64) = (6.0, 9.0);

/// How long (ticks) they show what's coming.
const CROUCHES: u64 = 18;
const KINDLES: u64 = 24;
const CASTS: u64 = 33;
const RAISES: u64 = (superbrick_common::fauna::SMASH * TICK_HZ as f64) as u64;

impl Fauna {
    /// Nobody to go for: up and down, together.
    pub(super) fn wanders(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        if now.tick < a.until {
            return;
        }
        let t = a.species.traits();
        if a.mode == Mode::Air {
            let own = way::ahead(a.id as f64 * 2.4) * 30.0 * a.rank as f64;
            let sway = (now.tick as f64 / 40.0 + a.id as f64).sin() * 14.0;
            let to = self.aloft(a, g.goal + own, 70.0 + sway);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            match to {
                Some(to) if to.distance(a.at) > 25.0 => go(a, to, t.walk),
                _ => halt(a),
            }
            return;
        }
        if a.rank > 0 && self.trail(i, g).is_some() {
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        if a.at.distance(g.goal) > 60.0 {
            go(a, g.goal, t.walk);
        } else {
            halt(a);
        }
    }

    pub(super) fn ready(&mut self, i: usize, now: Now, (lo, hi): (f64, f64)) {
        let next = now.tick + self.rng.secs(lo, hi);
        if let Some(f) = &mut self.animals[i].fight {
            f.ready = next;
        }
    }

    pub(super) fn is_ready(&self, i: usize, now: Now) -> bool {
        let f = self.animals[i].fight.as_ref();
        f.is_some_and(|f| now.tick >= f.ready)
    }

    /// How many of `g` are at it right now.
    pub(super) fn striking(&self, g: &Group) -> usize {
        let busy = |id: &&u16| {
            let one = self.slots.get(id).map(|&k| &self.animals[k]);
            one.is_some_and(|o| o.fight.as_ref().is_some_and(|f| f.strike.is_some()))
        };
        g.members.iter().filter(busy).count()
    }

    /// In a ring round them, till there's room to go in; then a leap at where
    /// they were when it crouched.
    pub(super) fn hound(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        let a = &self.animals[i];
        let m = medium(a.species);
        let t = a.species.traits();
        let d = (w.feet - a.at).with_y(0.0);
        let far = d.length();
        let level = (w.feet.y - a.at.y).abs() < HIGH_UP;
        let turn = self.striking(g) < AT_ONCE;
        let look = Look::new(&self.map, a.at.y);
        let clear = level && far < 500.0 && way::straight(&look, &m, a.at, w.feet, 0.0);
        if clear {
            g.reaches(now);
        }
        let goes_in = turn && level && self.is_ready(i, now);
        if goes_in && clear && (LEAPS.0..LEAPS.1).contains(&far) {
            self.wind_up(i, Blow::Leap, w.feet, CROUCHES, now);
            self.ready(i, now, (2.2, 3.8));
            return;
        }
        // Where on the ring: on from where it is, each a bit apart.
        let a = &mut self.animals[i];
        let round = way::towards(-d) + a.side * 0.5 + 0.15 * a.rank as f64;
        let ring = if goes_in { 0.7 * LEAPS.1 } else { ROUNDS };
        if far > 1.8 * ROUNDS {
            a.act = Act::Idle;
            go(a, w.feet, t.run);
            return;
        }
        let to = w.feet + way::ahead(round) * ring;
        if goes_in && far > LEAPS.1 {
            a.act = Act::Stalk;
            go(a, w.feet, 0.8 * t.run);
        } else if look.at(to).is_some_and(|s| m.holds(&s)) {
            a.act = Act::Stalk;
            go(
                a,
                to,
                if far < 0.6 * ROUNDS {
                    t.run
                } else {
                    1.7 * t.walk
                },
            );
        } else {
            // (No going round this side.)
            a.side = -a.side;
            face(a, w.feet);
            a.act = Act::Warn;
        }
    }

    /// Where to throw from: about `off` units from them, on its own side.
    fn stands_off(&mut self, i: usize, w: &Watcher, off: f64, up: f64) -> Option<DVec3> {
        let a = &self.animals[i];
        let from = way::towards((a.at - w.feet).with_y(0.0));
        let own = a.side * 0.35;
        [own, -own, 2.5 * own, -2.5 * own, 5.0 * own]
            .into_iter()
            .find_map(|turn| self.aloft(a, w.feet + way::ahead(from + turn) * off, up))
    }

    /// Those that throw: whether `i` has done all it can for now, having
    /// thrown something, or getting its breath down by the ground.
    pub(super) fn throws(
        &mut self,
        i: usize,
        g: &mut Group,
        w: &Watcher,
        (kind, ticks): (BoltKind, u64),
        now: Now,
    ) -> bool {
        let a = &self.animals[i];
        let Some(f) = &a.fight else { return true };
        if now.tick < f.spent {
            let low = self.aloft(a, a.at, 0.0);
            let a = &mut self.animals[i];
            a.act = Act::Huddle;
            match low {
                Some(p) if p.distance(a.at) > 12.0 => go(a, p, 80.0),
                _ => halt(a),
            }
            return true;
        }
        if a.act == Act::Huddle {
            self.animals[i].act = Act::Idle;
        }
        let a = &self.animals[i];
        if !self.is_ready(i, now)
            || a.at.distance(w.feet) > range(kind)
            || !self.in_sight(a.species, a.at, w)
        {
            return false;
        }
        g.reaches(now);
        self.wind_up(i, Blow::Throw(kind), w.feet, ticks, now);
        self.ready(i, now, (2.4, 3.6));
        if let Some(f) = &mut self.animals[i].fight {
            f.thrown += 1;
            if f.thrown >= THROWS {
                (f.thrown, f.spent) = (0, now.tick + ticks + BREATH);
            }
        }
        true
    }

    /// Embers from the air, in turn, and then it's burnt low for a while.
    pub(super) fn cinder(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.throws(i, g, w, (BoltKind::Ember, KINDLES), now) {
            return;
        }
        let to = self.stands_off(i, w, 430.0, 85.0);
        let a = &mut self.animals[i];
        let pace = a.species.traits().run;
        a.act = Act::Idle;
        match to {
            Some(to) => go(a, to, pace),
            None => face(a, w.feet),
        }
    }

    /// Stars from well off; and gone, when somebody's got to it, unless it's
    /// out of breath.
    pub(super) fn witch(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        let a = &self.animals[i];
        let tired = a.fight.as_ref().is_some_and(|f| now.tick < f.spent);
        let near = a.at.distance(w.feet) < TOO_NEAR;
        if near && !tired && now.tick >= a.spent && self.blink(i, w, now) {
            return;
        }
        if self.throws(i, g, w, (BoltKind::Star, CASTS), now) {
            return;
        }
        let to = self.stands_off(i, w, 620.0, 110.0);
        let a = &mut self.animals[i];
        let pace = a.species.traits().run;
        a.act = Act::Idle;
        match to {
            Some(to) => go(a, to, pace),
            None => face(a, w.feet),
        }
    }

    /// Here, and then there: on another side of them, where there's ground
    /// under it. Whether there was such a place.
    fn blink(&mut self, i: usize, w: &Watcher, now: Now) -> bool {
        let from = self.animals[i].at;
        for _ in 0..8 {
            let p = w.feet + self.rng.way() * self.rng.range(520.0, 760.0);
            let Some(to) = self.aloft(&self.animals[i], p, 110.0) else {
                continue;
            };
            if to.distance(from) < 420.0 || (to.y - from.y).abs() > 500.0 {
                continue;
            }
            let again = now.tick + self.rng.secs(BLINKS.0, BLINKS.1);
            let a = &mut self.animals[i];
            a.at = to;
            face(a, w.feet);
            a.yaw = a.course;
            (a.spent, a.act) = (again, Act::Idle);
            if let Some(f) = &mut a.fight {
                f.going = DVec3::ZERO;
                f.ready = f.ready.max(now.tick + 20);
            }
            return true;
        }
        false
    }

    /// Slowly up to them, and down with both arms. What's in the way it does
    /// that to, where it may.
    pub(super) fn wrecker(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        let a = &self.animals[i];
        let m = medium(a.species);
        let t = a.species.traits();
        let d = (w.feet - a.at).with_y(0.0);
        let far = d.length();
        let ready = self.is_ready(i, now);
        if far < 105.0 && (w.feet.y - a.at.y).abs() < HIGH_UP {
            if ready {
                g.reaches(now);
                let at = a.at + d.clamp_length_max(65.0);
                self.wind_up(i, Blow::Smash { wall: None }, at, RAISES, now);
                self.ready(i, now, (2.4, 3.2));
            } else {
                face(&mut self.animals[i], w.feet);
            }
            return;
        }
        let futile = a.fight.as_ref().is_some_and(|f| now.tick < f.futile);
        let wall = if self.foes.breaks && !futile {
            self.wall_before(a, w.feet)
        } else {
            None
        };
        if let Some((wall, off)) = wall {
            if off > 62.0 {
                let a = &mut self.animals[i];
                a.act = Act::Idle;
                go(a, wall, t.run);
            } else if ready {
                g.reaches(now);
                let at = wall.with_y(a.at.y + 45.0);
                self.wind_up(i, Blow::Smash { wall: Some(at) }, at, RAISES, now);
                self.ready(i, now, (1.6, 2.2));
                self.foes.deeds.push(Deed::Aims { at });
            } else {
                face(&mut self.animals[i], wall);
            }
            return;
        }
        let look = Look::new(&self.map, a.at.y);
        let there = look.at(w.feet).is_some_and(|s| m.holds(&s));
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        // (Right under them it looks up and growls.)
        if (there && far > 40.0) || far > 300.0 {
            go(a, w.feet, if far > 260.0 { t.run } else { t.walk });
        } else {
            face(a, w.feet);
            a.act = Act::Warn;
        }
    }

    /// The first wall straight between `a` and `to`, if it's near: where, and
    /// how far off. (A drop, or lava, is none.)
    fn wall_before(&self, a: &Animal, to: DVec3) -> Option<(DVec3, f64)> {
        let look = Look::new(&self.map, a.at.y);
        let t = a.species.traits();
        let d = (to - a.at).with_y(0.0);
        let way = d.normalize_or_zero();
        let mut was = look.at(a.at)?.ground;
        let mut off = 10.0;
        while off < d.length().min(260.0) {
            let p = a.at + way * off;
            let s = look.at(p)?;
            if s.ground - was > t.up as f64 || s.roof - s.ground < t.tall {
                return Some((p, off));
            }
            (was, off) = (s.ground, off + 10.0);
        }
        None
    }
}
