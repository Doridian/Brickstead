//! How the foes of the land go about it (docs/progression.md §1): each has a
//! weakness one can learn, and all are slower than somebody who runs.

use brickstead_common::fauna::STOMP;

use super::*;

/// How long (ticks) a bramble rattles before it rolls, how long it rolls at
/// most, and lies there dizzy after it.
const RATTLES: u64 = 22;
const ROLLS: u64 = 48;
const DIZZY: u64 = 2 * TICK_HZ as u64;
/// From how far off (units) it does that, and how fast.
const RUN_UP: (f64, f64) = (70.0, 420.0);
const ROLLING: f64 = 330.0;
/// It rolls on this far past where one stood.
const PAST: f64 = 150.0;
/// How long (ticks) a scarecrow has its rake up, and how near it comes.
const LIFTS: u64 = 26;
const ARMS: f64 = 62.0;
/// It's looked at by whoever's this near (units) and has it so far to the
/// middle of what they see (the cosine).
const LOOKED_AT: (f64, f64) = (1600.0, 0.6);
/// How long (ticks) a snowball and a boulder are to be seen coming.
const PACKS: u64 = 22;
const HEAVES: u64 = 45;
/// A colossus's foot: how far round it (units) it's felt, by whoever isn't
/// off the ground by more than that; and how long (ticks) it's stuck then.
const SHAKES: f64 = 190.0;
const HOPS: f64 = 22.0;
const STUCK: u64 = 100;

impl Fauna {
    /// Whether `i` is out of breath, or dizzy: it stays where it is, and
    /// that's when it's got at.
    pub(super) fn rests(&mut self, i: usize, now: Now) -> bool {
        let a = &mut self.animals[i];
        let spent = a.fight.as_ref().is_some_and(|f| now.tick < f.spent);
        if spent {
            halt(a);
            a.act = Act::Huddle;
        } else if a.act == Act::Huddle {
            a.act = Act::Idle;
        }
        spent
    }

    pub(super) fn is_spent(&mut self, i: usize, till: u64, now: Now) {
        let a = &mut self.animals[i];
        a.way.clear();
        halt(a);
        act(a, Act::Huddle, now, till - now.tick);
        if let Some(f) = &mut a.fight {
            f.spent = till;
        }
    }

    /// Round about like the bush it looks like; then it rattles, and rolls
    /// over where one stood.
    pub(super) fn bramble(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) {
            return;
        }
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let d = (w.feet - a.at).with_y(0.0);
        let far = d.length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        let look = Look::new(&self.map, a.at.y);
        let clear = level && far < 520.0 && way::straight(&look, &m, a.at, w.feet, 0.0);
        if clear {
            g.reaches(now);
        }
        let rolls = 1 + (a.grade() == 2) as usize;
        let turn = self.striking(g) < rolls;
        if turn && clear && (RUN_UP.0..RUN_UP.1).contains(&far) && self.is_ready(i, now) {
            self.wind_up(i, Blow::Roll { till: 0 }, w.feet, RATTLES, now);
            self.ready(i, now, (3.0, 4.5));
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        if far > 0.9 * RUN_UP.1 {
            go(a, w.feet, t.run);
            return;
        }
        let round = way::towards(-d) + a.side * 0.4 + 0.2 * a.rank as f64;
        let to = w.feet + way::ahead(round) * 0.7 * RUN_UP.1;
        if look.at(to).is_some_and(|s| m.holds(&s)) {
            go(a, to, 1.3 * t.walk);
        } else {
            a.side = -a.side;
            face(a, w.feet);
        }
    }

    /// It rolls, till it's hit somebody or has come to where it was going.
    pub(super) fn rolls(&mut self, i: usize, s: Strike, till: u64, now: Now) {
        let a = &mut self.animals[i];
        if till == 0 {
            let d = (s.at - a.at).with_y(0.0);
            a.way.clear();
            a.aim = Some(a.at + d.normalize_or(way::ahead(a.yaw)) * (d.length() + PAST));
            a.pace = ROLLING;
            act(a, Act::Charge, now, ROLLS + 6);
        } else {
            let (by, at, there) = (a.by(), a.at, a.aim.is_none());
            let mid = at + DVec3::Y * 15.0;
            let hit = self.hits(by, How::Roll, (mid, 34.0), 3, 260.0);
            if hit || there || now.tick >= till {
                self.is_spent(i, now.tick + DIZZY, now);
                return;
            }
        }
        let till = if till == 0 { now.tick + ROLLS } else { till };
        if let Some(f) = &mut self.animals[i].fight {
            f.strike = Some(Strike {
                blow: Blow::Roll { till },
                lands: now.tick + 2,
                at: s.at,
            });
        }
    }

    /// Whether somebody's looking at `a`.
    pub(super) fn looked_at(&self, a: &Animal) -> bool {
        self.watchers.iter().any(|w| {
            let d = a.at - w.feet;
            let far = d.length();
            far < LOOKED_AT.0
                && (d.with_y(0.0).normalize_or_zero()).dot(way::ahead(w.yaw)) > LOOKED_AT.1
                && self.in_sight(a.species, a.at, w)
        })
    }

    /// It stands there as scarecrows do.
    pub(super) fn stands_still(&mut self, i: usize, now: Now) {
        let a = &mut self.animals[i];
        a.way.clear();
        halt(a);
        (a.speed, a.act) = (0.0, Act::Idle);
        a.think_at = now.tick + 2;
    }

    /// Up to them behind their backs, and down with its rake: which comes to
    /// nothing if they've turned round (`comes_down`).
    pub(super) fn scarecrow(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        let a = &self.animals[i];
        let far = (w.feet - a.at).with_y(0.0).length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        if level && far < 400.0 {
            g.reaches(now);
        }
        if level && far < ARMS {
            if self.is_ready(i, now) {
                self.wind_up(i, Blow::Rake, w.feet, LIFTS, now);
                self.ready(i, now, (1.8, 2.6));
            } else {
                face(&mut self.animals[i], w.feet);
            }
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Stalk;
        go(a, w.feet, a.species.traits().run);
    }

    /// Three snowballs from a little way off, and then it has to roll new
    /// ones.
    pub(super) fn snowman(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) || self.throws(i, g, w, (BoltKind::Snowball, PACKS), now) {
            return;
        }
        self.keeps_off(i, w, (260.0, 560.0));
    }

    /// Not nearer to them than that, nor further.
    fn keeps_off(&mut self, i: usize, w: &Watcher, (near, far): (f64, f64)) {
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let d = (a.at - w.feet).with_y(0.0);
        let off = d.length();
        let to = if off > far {
            Some(w.feet)
        } else if off < near {
            let back = w.feet + d.normalize_or(DVec3::X) * (near + 120.0);
            let look = Look::new(&self.map, a.at.y);
            look.at(back).is_some_and(|s| m.holds(&s)).then_some(back)
        } else {
            None
        };
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        match to {
            Some(to) => go(a, to, t.run),
            None => {
                halt(a);
                face(a, w.feet);
            }
        }
    }

    /// Boulders from afar, its foot near by; and after either it sits there
    /// with what it lives by laid open (`Fight::takes`).
    pub(super) fn colossus(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) {
            return;
        }
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let far = (w.feet - a.at).with_y(0.0).length();
        if far < 125.0 && (w.feet.y - a.at.y).abs() < 2.0 * ways::HIGH_UP {
            if self.is_ready(i, now) {
                g.reaches(now);
                let at = a.at;
                self.wind_up(i, Blow::Stomp, at, (STOMP * TICK_HZ as f64) as u64, now);
                self.ready(i, now, (4.5, 6.0));
            } else {
                face(&mut self.animals[i], w.feet);
            }
            return;
        }
        if far > 320.0 && self.throws(i, g, w, (BoltKind::Boulder, HEAVES), now) {
            return;
        }
        let look = Look::new(&self.map, w.feet.y);
        let there = look.at(w.feet).is_some_and(|s| m.holds(&s));
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        if there || far > 300.0 {
            go(a, w.feet, if far > 260.0 { t.run } else { t.walk });
        } else {
            halt(a);
            face(a, w.feet);
        }
    }

    /// The ground shakes all round it, and it's stuck for a while.
    pub(super) fn stomps(&mut self, i: usize, now: Now) {
        let a = &self.animals[i];
        let (by, at) = (a.by(), a.at);
        let far = SHAKES * grown(by.1);
        for w in self.watchers.iter().filter(|w| w.prey) {
            let d = w.feet - at;
            let off = (self.map.at(w.feet)).map_or(0.0, |s| w.feet.y - s.ground);
            // (Whoever's in the air as it comes down doesn't feel it.)
            if d.with_y(0.0).length() > far || d.y.abs() > 120.0 || off > HOPS {
                continue;
            }
            let push = d.with_y(0.0).normalize_or(DVec3::X) * 380.0 + DVec3::Y * 190.0;
            self.foes.deeds.push(Deed::Hurt {
                client: w.client,
                by: by.0,
                halves: harder(6, by.1),
                push,
            });
        }
        let blow = Told::new(How::Stomp, On::Bricks, at, DVec3::NEG_Y);
        self.falls(blow, by.2, 0.0);
        self.is_spent(i, now.tick + STUCK, now);
    }
}
