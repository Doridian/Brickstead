//! What some of the sea do to people: jellyfish and stingrays sting whoever
//! touches them, and a shark goes for somebody now and then, where the rules
//! have anything do that.

use brickstead_common::fauna::band::sea::Kind;
use glam::DVec3;

use super::{Hunt, LOOKS, Lot, Nearby, room};
use crate::fauna::way::Look;
use crate::fauna::{Fauna, Now, Watcher};

/// How far off (units) a shark notices somebody in the water, and how much
/// further it follows them.
const NOTICES: f64 = 520.0;
const FOLLOWS: f64 = 900.0;
/// How likely it's to go for them, each look (five a second): it circles for
/// a few seconds first.
const GOES: f64 = 0.05;
/// How near its middle has to be to somebody's to bite, and what that costs
/// (half hearts).
const BITES: f64 = 46.0;
const BITE: u8 = 5;
/// How long (ticks) nobody's stung again.
const APART: u64 = 45;

/// Somebody's been stung, or bitten.
#[derive(Clone, Copy, Debug)]
pub struct Sting {
    pub client: u32,
    pub halves: u8,
    /// How that sends them off (units a second).
    pub push: DVec3,
}

/// Whether somebody's in the water, as far as a shark cares.
fn swims(look: &Look, w: &Watcher) -> bool {
    let chest = w.feet + DVec3::Y * 25.0;
    room::column(look, chest).is_some_and(|(lo, hi)| chest.y > lo && chest.y < hi + 16.0)
}

/// How far `p`, and what hangs down so far from it, is from somebody's body,
/// from their feet to their head.
fn off(w: &Watcher, p: DVec3, hangs: f64) -> f64 {
    let body = |y: f64| y.clamp(w.feet.y + 6.0, w.feet.y + 48.0);
    let p = p.with_y(body(p.y).clamp(p.y - hangs, p.y));
    p.distance(w.feet.with_y(body(p.y)))
}

impl Fauna {
    pub(super) fn bands_harm(&mut self, people: &Nearby, now: Now) {
        self.strays_join(now);
        let mut stung = Vec::new();
        for (&id, lot) in &mut self.bands.all {
            if !(now.tick + id as u64).is_multiple_of(LOOKS / 2) {
                continue;
            }
            let halves = lot.kind.stings();
            let shark = lot.kind == Kind::Shark;
            if halves == 0 && !shark {
                continue;
            }
            let t = now.tick as f64;
            for k in people.of(lot.at(now.tick)) {
                let w = &self.watchers[k];
                if halves == 0 || now.tick < w.hit_at + APART {
                    continue;
                }
                let touches = 0.55 * lot.kind.half() + 9.0;
                // (Most of what stings is under its bell.)
                let hangs = if lot.kind == Kind::Jelly { 24.0 } else { 0.0 };
                let by = (lot.band.members())
                    .filter_map(|m| lot.band.place(m, t))
                    .find(|p| off(w, *p, hangs) < touches);
                if let Some(p) = by {
                    let push = (w.feet - p).with_y(0.0).normalize_or(DVec3::X) * 150.0;
                    stung.push((k, halves, push));
                }
            }
            if shark {
                let look = Look::new(&self.map, lot.goal.y);
                let all = people.of(lot.at(now.tick)).map(|k| (k, &self.watchers[k]));
                let goes = self.rng.chance(0.5 * GOES);
                let long = self.rng.secs(8.0, 18.0);
                if let Some(k) = lot.hunts(&look, all, now, goes, long) {
                    let at = lot.at(now.tick);
                    let push = (self.watchers[k].feet - at).with_y(0.0);
                    stung.push((k, BITE, push.normalize_or(DVec3::X) * 240.0));
                }
            }
        }
        for (k, halves, push) in stung {
            let w = &mut self.watchers[k];
            if now.tick >= w.hit_at + APART {
                w.hit_at = now.tick;
                let client = w.client;
                self.bands.stings.push(Sting {
                    client,
                    halves,
                    push,
                });
            }
        }
    }

    pub fn take_stings(&mut self) -> Vec<Sting> {
        std::mem::take(&mut self.bands.stings)
    }
}

impl Lot {
    /// A shark's: whom it's after, or goes after now if it `goes` for anybody.
    /// Who's bitten, if somebody is; then it leaves everyone alone for `long`.
    fn hunts<'a>(
        &mut self,
        look: &Look,
        people: impl Iterator<Item = (usize, &'a Watcher)>,
        now: Now,
        goes: bool,
        long: u64,
    ) -> Option<usize> {
        let at = self.at(now.tick);
        if self.treat.is_some() {
            self.hunt = None;
            return None;
        }
        let after = self.hunt.map(|h| h.client);
        let far = if after.is_some() { FOLLOWS } else { NOTICES };
        let near = people
            .filter(|(_, w)| w.prey && after.is_none_or(|c| c == w.client))
            .map(|(k, w)| (k, w, off(w, at, 0.0)))
            .filter(|(_, w, d)| *d < far && swims(look, w))
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let pace = 1.6 * self.kind.swims().map_or(90.0, |t| t.speed);
        match (near, self.hunt) {
            (Some((k, w, d)), Some(h)) if now.tick < h.until => {
                let soon = w.going.clamp_length_max(200.0) * 0.4;
                self.hunt = Some(Hunt {
                    at: w.feet + DVec3::Y * 28.0 + soon,
                    ..h
                });
                if d < BITES {
                    self.calms(now, long);
                    return Some(k);
                }
            }
            (_, Some(_)) => self.calms(now, long),
            (Some((_, w, _)), None) if goes && now.tick >= self.calm_until => {
                self.hunt = Some(Hunt {
                    client: w.client,
                    at: w.feet + DVec3::Y * 28.0,
                    pace,
                    until: now.tick + 450,
                });
            }
            _ => {}
        }
        None
    }

    /// Off again, home or so.
    pub(super) fn calms(&mut self, now: Now, long: u64) {
        self.hunt = None;
        self.calm_until = now.tick + long;
        (self.goal, self.stays) = (self.band.home(), now.tick + 90);
    }
}
