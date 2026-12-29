//! Those that live on the bottom: garden eels and starfish that stay where
//! they are, crabs that go a few steps now and then, and an octopus that
//! swims over to somewhere else.

use std::f64::consts::TAU;

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::band::{Change, own};
use glam::DVec3;

use super::Lot;
use super::room::{column, open};
use crate::TICK_HZ;
use crate::fauna::way::{Look, ahead, towards};
use crate::fauna::{Now, Rng};

/// How near (units) one comes before they mind.
fn shy(kind: Kind) -> f64 {
    match kind {
        Kind::Crab => 95.0,
        Kind::Octopus => 105.0,
        _ => 0.0,
    }
}

/// How many live together, how far apart (units), and how level a place they
/// need: within how many units.
pub fn company(kind: Kind) -> ((u64, u64), f64, f64) {
    match kind {
        Kind::Eel => ((9, 18), 85.0, 30.0),
        Kind::Crab => ((2, 4), 90.0, 4.0),
        Kind::Starfish => ((2, 4), 110.0, 1.0),
        Kind::Seahorse => ((2, 4), 32.0, 30.0),
        _ => ((1, 1), 0.0, 4.0),
    }
}

/// How high an octopus rises on its way, at the most.
const RISES: f64 = 60.0;

/// Where one can sit near `at`, on what's level over `wide` units.
fn seat(look: &Look, at: DVec3, wide: f64, level: f64) -> Option<DVec3> {
    let (y, top) = column(look, at)?;
    if (y - at.y).abs() > 65.0 || top < y + 8.0 {
        return None;
    }
    let sides = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
    let flat = sides.into_iter().all(|s| {
        let under = look.ground(at + s * wide);
        under.is_some_and(|u| (u - y).abs() < level)
    });
    flat.then(|| at.with_y(y))
}

impl Lot {
    /// Find seats for `many`. False if there's none.
    pub fn sit(&mut self, look: &Look, rng: &mut Rng, now: Now, many: usize) -> bool {
        let (_, wide, level) = company(self.kind);
        let home = self.band.home();
        let mut all: Vec<DVec3> = Vec::new();
        for _ in 0..3 * many {
            let at = home + rng.way() * wide * rng.unit().sqrt();
            let apart = 0.13 * wide;
            if all.len() < many
                && let Some(at) = seat(look, at, 9.0, level)
                && all.iter().all(|a| a.distance(at) >= apart)
            {
                all.push(at);
            }
        }
        let here = u64::MAX.checked_shr(64 - all.len() as u32).unwrap_or(0);
        self.say(now.tick, Change::Here(here));
        for (k, at) in all.iter().enumerate() {
            let s = self.band.trip(now.tick as u32, *at, *at, 0, 0.0);
            self.say(now.tick, Change::Seat(k as u8, s));
            self.hops.push(now.tick + rng.secs(1.0, 20.0));
        }
        !all.is_empty()
    }

    /// Those that get about do, now and then or from whoever comes near.
    pub fn hop(&mut self, look: &Look, rng: &mut Rng, now: Now, people: &[DVec3]) {
        if !matches!(self.kind, Kind::Crab | Kind::Octopus) {
            return;
        }
        let t = now.tick as f64;
        for k in self.band.members() {
            let Some(at) = self.band.place(k, t) else {
                continue;
            };
            let shy = shy(self.kind) * (0.8 + 0.4 * own(self.band.seed, k, 9));
            let near = (people.iter().copied())
                .filter(|p| p.distance(at) < shy)
                .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
            let sat = self.band.seat(k).is_none_or(|s| s.is_over(now.tick as u32));
            if !sat || (now.tick < self.hops[k] && near.is_none()) {
                continue;
            }
            let crab = self.kind == Kind::Crab;
            let turn = match near {
                Some(p) => towards(at - p) + (rng.unit() - 0.5) * if crab { 1.6 } else { 2.4 },
                None => rng.range(0.0, TAU),
            };
            let far = match (crab, near.is_some()) {
                (true, _) => rng.range(18.0, 63.0),
                (_, true) => rng.range(170.0, 300.0),
                _ => rng.range(60.0, 190.0),
            };
            let to = at + ahead(turn) * far;
            let roams = if crab { 220.0 } else { 600.0 };
            let up = DVec3::Y * if crab { 12.0 } else { 0.5 * RISES };
            let to = (to.with_y(at.y).distance(self.band.home()) < roams)
                .then(|| seat(look, to, if crab { 6.0 } else { 9.0 }, 4.0))
                .flatten()
                .filter(|to| !crab || (to.y - at.y).abs() < 14.0)
                .filter(|to| open(look, at + up, *to + up, 2.0));
            // (Looked for again soon, if there's none.)
            let Some(to) = to else {
                self.hops[k] = now.tick + 9;
                continue;
            };
            let pace = match (crab, near.is_some()) {
                (true, true) => 90.0,
                (true, _) => 26.0,
                (_, true) => 190.0,
                _ => 55.0,
            };
            let takes = (at.distance(to) / pace * TICK_HZ as f64) as u16;
            let rises = if crab { 0.0 } else { RISES };
            // (From where it is when they hear of it.)
            let s = (self.band).trip(now.tick as u32 + 6, at, to, takes.max(1), rises);
            self.say(now.tick, Change::Seat(k as u8, s));
            let rest = if crab { (1.0, 8.0) } else { (15.0, 45.0) };
            self.hops[k] = now.tick + takes as u64 + rng.secs(rest.0, rest.1);
        }
    }
}
