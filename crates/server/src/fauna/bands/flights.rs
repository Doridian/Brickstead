//! Flocks passing over high up: starlings swarming, geese in a V, and gulls
//! by the sea. They come into sight far off, pass near by somebody and are
//! gone again, by day and in fair weather; and everybody there sees the same
//! ones.

use std::f64::consts::TAU;

use brickstead_common::fauna::Species;
use brickstead_common::fauna::band::air::Kind;
use brickstead_common::fauna::band::{Band, Change, Lead, PAST};
use brickstead_common::layer::Layer;
use brickstead_worldgen::{Biome, SEA_LEVEL, biome};
use glam::DVec3;

use super::{AHEAD, TOTAL};
use crate::TICK_HZ;
use crate::fauna::way::ahead;
use crate::fauna::{Fauna, Now, PASSING, layer_of};

/// How far off (units) they come into sight, and where they're forgotten.
const FROM: f64 = 4600.0;
const GONE: f64 = 5600.0;
/// Most over one place, and in all.
const OVER_ONE: usize = 2;
const MOST: usize = 24;
/// How long (ticks) from one knot to the next.
const KNOT: u64 = 30;
/// Between these heights somebody's at there's a sky for them.
const SKY: std::ops::Range<f64> = -1500.0..6000.0;
/// How long (seconds) till another passes by somebody.
const EVERY: (f64, f64) = (90.0, 390.0);

/// A flock on its way.
pub struct Flight {
    pub band: Band,
    pub(super) news: Vec<(u64, Change)>,
    kind: Kind,
    /// Which way it's going on the whole, and how high over the ground.
    way: f64,
    high: f64,
    came: u64,
}

impl Flight {
    pub fn at(&self, tick: u64) -> DVec3 {
        let lead = self.band.lead(tick as f64);
        lead.map_or(self.band.home(), |l| l.at)
    }

    fn say(&mut self, tick: u64, change: Change) {
        self.band.change(change.clone());
        self.news.push((tick, change));
    }

    /// Which way it goes at `tick`: on the whole one way, but winding.
    fn heads(&self, tick: u64) -> DVec3 {
        let age = tick.saturating_sub(self.came) as f64 / TICK_HZ as f64;
        let winds = (0.37 * age).sin() + 0.45 * (0.83 * age).sin();
        ahead(self.way + self.kind.traits().winds * winds)
    }

    /// Lay the way as far ahead as it's needed, over what `tops` says is in it.
    fn lay(&mut self, now: Now, tops: impl Fn(DVec3) -> f64) {
        let t = self.kind.traits();
        while let Some(last) = self.band.last_knot().copied() {
            if last.tick as u64 > now.tick + AHEAD {
                break;
            }
            let was = self.band.lead_of(&last);
            let tick = (last.tick as u64 + KNOT).max(now.tick + 1);
            let secs = KNOT as f64 / TICK_HZ as f64;
            let way = self.heads(tick);
            let floor = (0..5)
                .map(|k| tops(was.at + way * 330.0 * k as f64))
                .fold(f64::MIN, f64::max);
            let up = (floor + self.high - was.at.y).clamp(-120.0, 220.0);
            let vel = way * 0.92 * t.speed + DVec3::Y * up;
            let at = was.at + 0.5 * (was.vel + vel) * secs;
            let knot = self.band.knot(tick as u32, &Lead { at, vel, ..was });
            self.say(now.tick, Change::Knot(knot));
        }
    }

    fn forget(&mut self, tick: u64) {
        self.band.forget(tick as u32);
        self.news.retain(|n| n.0 + PAST as u64 >= tick);
    }
}

/// How high the ground is at `p`, or the sea, as the seed has it.
fn ground(seed: u64, p: DVec3) -> f64 {
    // (And the houses of a city, which aren't on the map from further off.)
    let houses = match biome::biome(seed, p.x, p.z) {
        Biome::City => 500.0,
        _ => 0.0,
    };
    biome::land_height(seed, p.x, p.z).max(SEA_LEVEL as f64) + houses
}

impl Fauna {
    pub(super) fn flights_tick(&mut self, now: Now) {
        for f in self.bands.flights.values_mut() {
            // (Over what's been built, too, as far as that's known.)
            let map = &self.map;
            f.lay(now, |p| {
                let top = map.at(p.with_y(0.0)).map_or(f64::MIN, |s| s.top);
                ground(now.seed, p).max(top)
            });
        }
        if !now.tick.is_multiple_of(30) {
            return;
        }
        let watchers = &self.watchers;
        self.bands.flights.retain(|_, f| {
            f.forget(now.tick);
            let at = f.at(now.tick);
            (watchers.iter()).any(|w| (w.feet - at).with_y(0.0).length() < GONE)
        });
        if !self.wild {
            return;
        }
        let k = (now.tick / 30) as usize % self.watchers.len().max(1);
        let Some(w) = self.watchers.get(k).cloned() else {
            return;
        };
        let under = layer_of(w.feet) == Layer::Ground && SKY.contains(&w.feet.y);
        if !under || w.speed > PASSING {
            return;
        }
        let first = self.rng.secs(0.4 * EVERY.0, EVERY.1);
        let due = *self.bands.flies.entry(w.client).or_insert(now.tick + first);
        if now.tick < due {
            return;
        }
        let next = now.tick + self.rng.secs(EVERY.0, EVERY.1);
        self.bands.flies.insert(w.client, next);
        let there = |f: &Flight| f.at(now.tick).distance(w.feet) < 2.0 * GONE;
        let over = self.bands.flights.values().filter(|f| there(f)).count();
        if over >= OVER_ONE || !(0.25..0.77).contains(&now.day) || w.wet {
            return;
        }
        let low = biome::land_height(now.seed, w.feet.x, w.feet.z) < SEA_LEVEL as f64 + 20.0;
        let kind = match self.rng.unit() {
            _ if low => Kind::Gull,
            k if k < 0.6 => Kind::Starling,
            _ => Kind::Goose,
        };
        let from = self.rng.range(0.0, TAU);
        self.flies_by(kind, w.feet, from, FROM, now);
    }

    /// A flock comes from `far` off at bearing `from`, to pass near by `to`.
    fn flies_by(&mut self, kind: Kind, to: DVec3, from: f64, far: f64, now: Now) -> Option<usize> {
        let b = &self.bands;
        if b.flights.len() >= MOST || b.all.len() + b.with.len() + b.flights.len() >= TOTAL + MOST {
            return None;
        }
        let t = kind.traits();
        let rng = &mut self.rng;
        let off = ahead(from) * far;
        let past = rng.way() * rng.range(0.0, 800.0);
        let high = t.over * rng.range(1.0, 1.8);
        let at = to + off;
        let at = at.with_y(ground(now.seed, at) + high);
        let way = crate::fauna::way::towards(past - off);
        let many = rng.range(t.many.0 as f64, t.many.1 as f64 + 1.0) as usize;
        let wide = 1.15 * t.room * (many as f64).cbrt();
        let seed = rng.below(u32::MAX as usize) as u32;
        let what = (Species::Flock, kind as u8);
        let mut f = Flight {
            band: Band::new(what, seed, at, many, wide),
            news: Vec::new(),
            kind,
            way,
            high,
            came: now.tick,
        };
        let lead = Lead {
            at,
            vel: f.heads(now.tick) * 0.92 * t.speed,
            clear: 900.0,
            down: 260.0,
            up: 260.0,
            alarm: 0.0,
        };
        let knot = f.band.knot((now.tick as u32).saturating_sub(1), &lead);
        f.band.change(Change::Knot(knot));
        let many = f.band.many();
        let id = self.bands.free_id();
        self.bands.flights.insert(id, f);
        Some(many)
    }

    /// `/animal goose` and such: they come from where player `client` looks.
    pub(in crate::fauna) fn summon_flight(
        &mut self,
        client: u32,
        variant: u8,
        now: Now,
    ) -> Option<usize> {
        let w = self.watchers.iter().find(|w| w.client == client)?.clone();
        self.flies_by(Kind::of(variant), w.feet, w.yaw, 1800.0, now)
    }
}
