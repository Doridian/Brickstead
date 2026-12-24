//! Where foes come to be, and when: only where they belong, out of sight and
//! well off, not where anybody has built, and not on top of each other.

use super::*;
use crate::fauna::way::tile_of;
use superbrick_common::layer::Layer;
use superbrick_worldgen::realms;

/// They come between these distances (units) of a player.
const COME: (f64, f64) = (2000.0, 3300.0);
/// No nearer than this to anybody at all.
const NOBODY: f64 = 1700.0;
/// How far up or down from the player it may be.
const LEVEL: f64 = 600.0;
/// Who's just come here is left alone for so long, and so is who's building
/// (ticks).
const SETTLES: u64 = 40 * TICK_HZ as u64;
const BUILDS: u64 = 60 * TICK_HZ as u64;
/// How often (ticks) somewhere is looked at, for so many players at once.
const EVERY: u64 = 10;
const AT_ONCE: usize = 4;
/// In hell they come where there's this much over them, and so far to go
/// (units) on so many of eight sides: not in a house or a hollow they'd
/// never get out of.
const OPEN: f64 = 150.0;
const WAYS: (f64, usize) = (250.0, 3);
/// Out of a ruined city, and over the sky islands, so many of the places
/// looked at will do.
const RARE: f64 = 0.06;

impl Fauna {
    pub(super) fn foes_about(&self) -> usize {
        self.animals.iter().filter(|a| a.fight.is_some()).count()
    }

    /// Whether `more` foes may come to be near `p`.
    pub(in super::super) fn room_for_foes(&self, p: DVec3, more: usize) -> bool {
        let far = |w: &&Watcher| w.feet.distance_squared(p) as i64;
        let Some(w) = self.watchers.iter().min_by_key(far) else {
            return false;
        };
        let near = |a: &&Animal| a.fight.is_some() && a.at.distance(w.feet) < GONE;
        self.foes_about() + more <= MOST && self.animals.iter().filter(near).count() + more <= ROUND
    }

    /// Whether `p` is in a heavenly city: no foe comes there, nor after
    /// anybody who's there.
    pub fn is_haven(&self, p: DVec3) -> bool {
        let tile = self.map.tiles.get(&tile_of(p));
        tile.is_some_and(|t| t.isle == Some(realms::Isle::City))
    }

    pub(super) fn bring_foes(&mut self, now: Now) {
        if !now.tick.is_multiple_of(EVERY) || self.foes_about() >= MOST {
            return;
        }
        if now.tick.is_multiple_of(600) {
            let here = &self.watchers;
            (self.foes.rest).retain(|c, _| here.iter().any(|w| w.client == *c));
        }
        let many = self.watchers.len();
        let from = (now.tick / EVERY) as usize * AT_ONCE;
        for k in 0..many.min(AT_ONCE) {
            let w = self.watchers[(from + k) % many].clone();
            self.come_near(&w, now);
        }
    }

    fn come_near(&mut self, w: &Watcher, now: Now) {
        let layer = tile_of(w.feet).0;
        let rests = self.foes.rest.get(&w.client).is_some_and(|&t| now.tick < t);
        if !matches!(layer, Layer::Hell | Layer::Sky)
            || !w.prey
            || rests
            || w.speed > PASSING
            || now.tick < w.since + SETTLES
            || w.built_at.is_some_and(|t| now.tick < t + BUILDS)
        {
            return;
        }
        let dir = self.rng.way();
        let r = self.rng.range(COME.0, COME.1);
        let p = w.feet + dir * r;
        let ahead = dir.dot(way::ahead(w.yaw)) > 0.4;
        if ahead && r < UNSEEN || !self.is_wild(p) {
            return;
        }
        if self.is_haven(p) {
            return;
        }
        let Some(s) = self.map.at(p) else { return };
        if (s.ground - w.feet.y).abs() > LEVEL {
            return;
        }
        if layer == Layer::Hell && !self.is_open(p.with_y(s.ground)) {
            return;
        }
        let Some((species, variant)) = self.who_haunts(now, p, layer) else {
            return;
        };
        if self
            .settle(now, species, variant, p.with_y(s.ground))
            .is_some()
        {
            let quiet = now.tick + self.rng.secs(25.0, 50.0);
            self.foes.rest.insert(w.client, quiet);
        }
    }

    /// Whether whoever's at `p` could get about from there.
    fn is_open(&self, p: DVec3) -> bool {
        let look = Look::new(&self.map, p.y);
        let m = medium(Species::RustHound);
        let out = |k: &i32| {
            let to = p + way::ahead(*k as f64 * std::f64::consts::FRAC_PI_4) * WAYS.0;
            way::straight(&look, &m, p, to, 0.0)
        };
        look.at(p).is_some_and(|s| s.roof - s.ground >= OPEN)
            && (0..8).filter(out).count() >= WAYS.1
    }

    /// Whether nobody's near `p`, nor has built or dug there.
    fn is_wild(&self, p: DVec3) -> bool {
        (self.watchers.iter()).all(|o| (o.feet - p).with_y(0.0).length() > NOBODY)
            && self.map.near(p, 1).all(|t| !t.touched)
    }

    fn who_haunts(&mut self, now: Now, p: DVec3, layer: Layer) -> Option<(Species, u8)> {
        if layer == Layer::Sky {
            let one = self.rng.below(2) as u8;
            return self.rng.chance(RARE).then_some((Species::Witch, one));
        }
        let ruins = realms::ruin_at(now.seed, p.x, p.z);
        if !ruins && !self.rng.chance(RARE) {
            return None;
        }
        // (The strong ones stay by their walls.)
        Some(match self.rng.below(if ruins { 10 } else { 8 }) {
            0..5 => (Species::RustHound, 0),
            5..8 => (Species::Cinder, 0),
            _ if self.peeks.near(Species::Wrecker, p, GONE).next().is_some() => return None,
            _ => (Species::Wrecker, 0),
        })
    }
}
