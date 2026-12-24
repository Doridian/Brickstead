//! Going to see somebody who stands still: unicorns, that anyone in a hurry
//! only ever sees from afar, and fairies, who can't leave anyone alone that
//! doesn't chase them.
//!
//! As ever the group makes up its mind (`visits`) and each then does its part
//! (`visit`; fairies' is in `fairies.rs`).

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::mind::{act, face, go};
use super::way::{ahead, towards};
use super::{Fauna, Group, Mood, Now};

/// They've come over once whoever it is has moved this far (units).
const MOVED: f64 = 130.0;
/// How near (units) the first unicorn comes: an arm's length from its nose.
const NEAR: f64 = 88.0;
/// How well they know somebody by then: as if fed so often.
const KNOWN: u8 = 2;

/// How long (seconds) somebody has to have stood still, how far off they're
/// seen, and how long a visit is and how long until the next.
struct Curious {
    still: f64,
    sees: f64,
    stays: (f64, f64),
    rests: (f64, f64),
}

fn curious(species: Species) -> Option<Curious> {
    match species {
        Species::Unicorn => Some(Curious {
            still: 7.0,
            sees: 1500.0,
            stays: (45.0, 80.0),
            rests: (60.0, 120.0),
        }),
        Species::Fairy => Some(Curious {
            still: 2.5,
            sees: 1000.0,
            stays: (18.0, 35.0),
            rests: (25.0, 60.0),
        }),
        _ => None,
    }
}

impl Fauna {
    /// Whether group `g`, at `at`, is seeing somebody, or now goes to.
    pub(super) fn visits(&mut self, g: &mut Group, at: DVec3, now: Now) -> bool {
        let Some(how) = curious(g.species) else {
            return false;
        };
        if g.mood == Mood::Visit {
            let there = |w: &&super::Watcher| w.feet.distance(g.goal) < MOVED && w.speed < 220.0;
            if now.tick < g.until && self.watchers.iter().any(|w| there(&w)) {
                return true;
            }
            // Enough seen, or they've gone on.
            g.calm_until = now.tick + self.rng.secs(how.rests.0, how.rests.1);
            g.turn_to(Mood::Feed, at, now.tick + self.rng.secs(8.0, 16.0));
            return false;
        }
        if g.mood.lies() || g.treat.is_some() || g.alarm.is_some() || now.tick < g.calm_until {
            return false;
        }
        let who = (self.watchers.iter())
            .filter(|w| w.still > how.still)
            .filter(|w| (w.feet.y - at.y).abs() < 250.0)
            .map(|w| (w.feet, w.feet.distance(at)))
            .filter(|w| w.1 < how.sees)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((feet, far)) = who else {
            return false;
        };
        // (And the time to walk over, slowly and with stops.)
        let way = 2.5 * far / g.species.traits().walk;
        let until = now.tick + self.rng.secs(way + how.stays.0, way + how.stays.1);
        g.turn_to(Mood::Visit, feet, until);
        true
    }

    /// A unicorn's part in it: the first comes right up, a few steps at a
    /// time, bows, and puts out its nose; the others stay a little way
    /// behind, and foals behind them.
    pub(super) fn visit(&mut self, i: usize, g: &Group, now: Now) {
        let a = &self.animals[i];
        let (at, rank, id, young) = (a.at, a.rank as usize, a.id, a.young);
        let t = a.species.traits();
        let who = g.goal;
        let lead = self.before(g, 1).map_or(at, |p| p.at);
        // Round whoever it is, on the side the first has come from.
        let side = (lead - who).with_y(0.0).normalize_or(DVec3::X);
        let k = rank.div_ceil(2) as f64 * if rank.is_multiple_of(2) { 1.0 } else { -1.0 };
        let far = match rank {
            0 => NEAR,
            _ if young => NEAR + 130.0,
            _ => NEAR + 50.0 + 12.0 * rank as f64,
        };
        let own = who + ahead(towards(side) + 0.45 * k) * far;
        let off = (own - at).with_y(0.0).length();
        let near = at.distance(who) < NEAR + 25.0;
        if near && rank == 0 {
            // They all take the first one's word for it.
            let player = (self.watchers.iter())
                .find(|w| w.feet.distance(who) < MOVED)
                .map(|w| w.player);
            for m in &g.members {
                if let (Some(&k), Some(player)) = (self.slots.get(m), player) {
                    let a = &mut self.animals[k];
                    if a.trust.is_none_or(|t| t.0 != player || t.1 < KNOWN) {
                        a.trust = Some((player, KNOWN));
                    }
                }
            }
        }
        let a = &mut self.animals[i];
        if off > 22.0 && a.stuck < 20 {
            // Not all the way at once: it stops, and looks, and thinks better
            // of it, or doesn't.
            if (now.tick / 70 + id as u64).is_multiple_of(3) && !young {
                face(a, who);
                a.act = Act::Alert;
            } else {
                a.act = Act::Idle;
                go(a, own, if off > 500.0 { 1.0 } else { 0.7 } * t.walk);
            }
            return;
        }
        if now.tick < a.until {
            return;
        }
        face(a, who);
        let what = match self.rng.below(6) {
            0 if rank == 0 && near => Act::Bow,
            1 | 2 if rank == 0 && near => Act::Eat,
            3 | 4 => Act::Forage,
            _ => Act::Alert,
        };
        let long = match what {
            Act::Bow => (1.5, 2.2),
            Act::Eat => (1.5, 3.0),
            _ => (2.0, 5.0),
        };
        act(a, what, now, self.rng.secs(long.0, long.1));
    }
}
