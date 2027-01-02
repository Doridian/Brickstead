//! The bath duck of the pools: as large as a bath, of rubber, and always with
//! its face to one. It lives in deep water and never leaves it, and doesn't
//! mind lamps. Whoever's in there with it, or right at the edge, it dives for:
//! it tips over, comes under them with only the top of its head out, bubbles
//! rise where it'll be, and up it comes. Then it's dizzy for a while. With its
//! water let out it only lies there.

use super::*;

/// How deep (units) the water is at least that it's in.
pub(in super::super) const DEEP: f64 = 20.0;
/// How far (units) it goes down: its eyes stay out.
pub(in super::super) const DIVES: f64 = 22.0;
/// How long (ticks) it tips over first, how long it's under at most till it
/// gives up, and how long there are bubbles before it comes up.
const TIPS: u64 = 24;
const UNDER: u64 = 90;
const BUBBLES: u64 = 33;
/// How long (ticks) it leaps, and is dizzy.
const LEAPS: u64 = 14;
const DIZZY: u64 = 80;
/// How far round where it comes up (units) one's hit.
const REACH: f64 = 42.0;
/// It dives for whoever's this near (units), and comes under them so fast.
const NEAR: f64 = 420.0;
const CHASES: f64 = 165.0;
/// It comes no nearer than this (units) to be looked at.
const STARES: f64 = 150.0;

/// What it's about, once it's under.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Dive {
    /// Head down, its tail up.
    Tips,
    /// On its way under somebody, till then (a tick).
    Under(u64),
    /// Right under where it comes up.
    Bubbles,
}

impl Fauna {
    /// The place nearest to `w` on the way from there to `from` where the
    /// water's deep enough for it, and how far from them that is.
    fn nearest_water(&self, from: DVec3, w: &Watcher) -> Option<(DVec3, f64)> {
        let m = medium(Species::BathDuck);
        let look = Look::new(&self.map, from.y);
        let d = (from - w.feet).with_y(0.0);
        let n = (d.length() / 8.0).ceil().max(1.0);
        (0..=n as u32).find_map(|k| {
            let p = w.feet + d * (k as f64 / n);
            look.at(p)
                .filter(|s| m.holds(s))
                .map(|_| (p, (p - w.feet).with_y(0.0).length()))
        })
    }

    /// Up and down, looking at them, till they're where it gets at them.
    pub(super) fn bath_duck(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.rests(i, now) {
            return;
        }
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let Some((p, off)) = self.nearest_water(a.at, w) else {
            return;
        };
        let far = (p - a.at).with_y(0.0).length();
        // (Not from the floor over it, or under it.)
        let reaches = off < REACH - 8.0 && (w.feet.y - a.at.y).abs() < 110.0;
        if reaches && far < 1.5 * NEAR {
            g.reaches(now);
        }
        let look = Look::new(&self.map, a.at.y);
        if reaches && far < NEAR && self.is_ready(i, now) && way::straight(&look, &m, a.at, p, 0.0)
        {
            self.wind_up(i, Blow::Dive(Dive::Tips), p, TIPS, now);
            self.ready(i, now, (5.0, 8.0));
            return;
        }
        let a = &mut self.animals[i];
        a.act = Act::Idle;
        if far > STARES {
            go(a, p, if reaches { t.run } else { t.walk });
        } else {
            face(a, w.feet);
        }
    }

    /// Whether `i` lies on the dry floor: then that's all it does.
    pub(super) fn is_stranded(&mut self, i: usize, now: Now) -> bool {
        let m = medium(Species::BathDuck);
        let a = &mut self.animals[i];
        let dry = self.map.at(a.at).is_some_and(|s| !m.holds(&s));
        if dry {
            a.way.clear();
            halt(a);
            a.act = Act::Huddle;
            a.think_at = now.tick + 10;
            if let Some(f) = &mut a.fight {
                f.strike = None;
            }
        }
        dry
    }

    /// The next step of its dive.
    pub(super) fn dives(&mut self, i: usize, s: Strike, at: Dive, now: Now) {
        if self.is_stranded(i, now) {
            return;
        }
        let a = &self.animals[i];
        let (from, by) = (a.at, a.by());
        let till = match at {
            Dive::Tips => now.tick + UNDER,
            Dive::Under(till) => till,
            Dive::Bubbles => {
                let mid = from + DVec3::Y * (DIVES + 4.0);
                self.hits(by, How::Bite, (mid, REACH), 4, 330.0);
                let a = &mut self.animals[i];
                act(a, Act::Pounce, now, LEAPS);
                a.think_at = now.tick + LEAPS;
                if let Some(f) = &mut a.fight {
                    f.spent = now.tick + DIZZY;
                }
                return;
            }
        };
        let after = self.groups.get(&a.group).and_then(|g| g.after);
        let whom = |w: &&Watcher| w.prey && after.is_some_and(|q| q.client == w.client);
        let whom = self.watchers.iter().find(whom);
        let to = whom.and_then(|w| self.nearest_water(from, w));
        let to = to.filter(|t| t.1 < REACH).map(|t| t.0);
        let a = &mut self.animals[i];
        let (Some(to), true) = (to, now.tick < till) else {
            // They're out of the water, or too quick: up again, for nothing.
            halt(a);
            act(a, Act::Idle, now, 0);
            return;
        };
        let (next, lands) = if (to - from).with_y(0.0).length() < 14.0 {
            a.way.clear();
            halt(a);
            (Dive::Bubbles, now.tick + BUBBLES)
        } else {
            go(a, to, CHASES);
            (Dive::Under(till), now.tick + 2)
        };
        act(a, Act::Hide, now, UNDER);
        if let Some(f) = &mut a.fight {
            f.strike = Some(Strike {
                blow: Blow::Dive(next),
                lands,
                at: s.at,
            });
        }
    }
}
