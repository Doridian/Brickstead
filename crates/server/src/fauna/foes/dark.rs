//! Those of the backrooms, who keep to the dark there: grins, which come at
//! one from behind and shy from a flashlight, and wiremen, who see nothing
//! at all but hear whoever moves. Neither goes where a lamp shines. And who
//! comes in the backrooms, and when, the others there too.

use brickstead_common::colour::{FLAME, MAGMA};
use brickstead_common::protocol::HandLight;
use brickstead_worldgen::realms::rooms::{Floor, Kind};

use super::*;
use crate::ground::Lamp;

/// How far (units) from a lamp it's light, across and up.
const SHINES: (f64, f64) = (165.0, 300.0);
/// How far a flashlight does, and how far off the middle of what its holder
/// sees (the cosine).
const BEAM: (f64, f64) = (900.0, 0.93);
/// Round somebody with a torch they're slow from here on.
const TORCH: (f64, f64) = (260.0, 0.45);
/// They look so far ahead for where the light starts.
const EDGE: f64 = 45.0;
/// How far (units) a grin leaps from, and how many at once.
const LEAPS: (f64, f64) = (45.0, 130.0);
const AT_ONCE: usize = 2;
/// How long (ticks) it gathers itself first, and a wireman has its arms up;
/// and how near that comes.
const CROUCHES: u64 = 20;
const LIFTS: u64 = 27;
const ARMS: f64 = 70.0;

/// They come between these distances (units) of a player down there, and no
/// nearer than that to anybody.
const COME: (f64, f64) = (650.0, 1900.0);
/// How long (seconds) it's quiet after some have come, for one in the dark
/// and for one in the light.
const QUIET: [(f64, f64); 2] = [(10.0, 24.0), (40.0, 80.0)];
/// How long (ticks) one who's just come down is left alone.
const SETTLES: u64 = 12 * TICK_HZ as u64;
/// So many of them are wiremen.
const WIREMEN: f64 = 0.28;
/// How loud somebody is, by how fast (units a second) they go: from
/// standing still to a run.
const LOUD: (f64, f64) = (25.0, 200.0);
/// Those that don't mind light come so seldom (of the places looked at,
/// three a second), and not so soon after one's come down (ticks); and then
/// it's quiet for so long (seconds).
const BY_LIGHT: f64 = 0.02;
const SETTLES_BY_LIGHT: u64 = 35 * TICK_HZ as u64;
const QUIET_BY_LIGHT: (f64, f64) = (50.0, 90.0);
/// So many of them at most round one player, and how long (ticks) one stays
/// that has nobody to go for and isn't seen.
pub(super) const BOLD: usize = 3;
const BORED: u64 = 60 * TICK_HZ as u64;
/// None comes nearer than this (units) to another that's by itself.
const ALONE: f64 = 2500.0;

/// Whether `species` keeps to the dark.
pub(super) fn is_dark(species: Species) -> bool {
    matches!(species, Species::Grin | Species::Wireman)
}

/// How far off `w` is heard, of how far somebody who runs is.
pub(super) fn heard(w: &Watcher) -> f64 {
    let k = ((w.speed - LOUD.0) / (LOUD.1 - LOUD.0)).clamp(0.0, 1.0);
    // (Whoever stands still isn't, unless it bumps into them.)
    if w.speed < LOUD.0 {
        0.04
    } else {
        (0.3 + 0.7 * k) * w.posture.noticed()
    }
}

impl Fauna {
    /// Whether a lamp shines on who stands at `p`.
    pub(in super::super) fn in_light(&self, p: DVec3) -> bool {
        self.is_lit_by(p, |_| true)
    }

    /// Whether something burns by whoever stands at `p`.
    pub(super) fn by_fire(&self, p: DVec3) -> bool {
        self.is_lit_by(p, |l| [FLAME, MAGMA].contains(&l.colour))
    }

    /// Whether one of the lamps `which` says shines on who stands at `p`.
    fn is_lit_by(&self, p: DVec3, which: impl Fn(&Lamp) -> bool) -> bool {
        if !way::tile_of(p).0.is_rooms() {
            return false;
        }
        let look = Look::new(&self.map, p.y);
        let from = p + DVec3::Y * 40.0;
        let lamps = self.map.near(p, 1).flat_map(|t| &t.lamps);
        let mut near = lamps.filter(|l| l.on && which(l)).filter_map(|l| {
            let d = l.at.as_dvec3() - p;
            let flat = d.with_y(0.0);
            let there = (-50.0..SHINES.1).contains(&d.y) && flat.length() < SHINES.0;
            there.then_some(flat)
        });
        near.any(|flat| {
            // (The last bit may be the wall it's on.)
            let far = (flat.length() - 15.0).max(0.0);
            let n = (far / 15.0).ceil() as u32;
            let way = flat.normalize_or_zero();
            (1..=n).all(|k| !in_the_way(&look, from + way * far * (k as f64 / n as f64), 0.0))
        })
    }

    /// Whether somebody has a flashlight on `a`.
    fn is_dazzled(&self, a: &Animal) -> bool {
        self.watchers.iter().any(|w| {
            let d = a.at - w.feet;
            w.light == HandLight::Flashlight
                && d.length() < BEAM.0
                && d.with_y(0.0).normalize_or_zero().dot(way::ahead(w.yaw)) > BEAM.1
                && self.in_sight(a.species, a.at, w)
        })
    }

    /// Whether `i` has light to get away from, or to stop before; and sees
    /// to that.
    pub(super) fn shuns_light(&mut self, i: usize, now: Now) -> bool {
        let a = &self.animals[i];
        let at = a.at;
        if a.species == Species::Grin && self.is_dazzled(a) {
            // It covers its eyes, and can be got at.
            let a = &mut self.animals[i];
            a.way.clear();
            halt(a);
            a.act = Act::Huddle;
            a.think_at = now.tick + 3;
            return true;
        }
        if a.act == Act::Huddle {
            self.animals[i].act = Act::Idle;
        }
        let a = &self.animals[i];
        if self.in_light(at) {
            let m = medium(a.species);
            let look = Look::new(&self.map, at.y);
            let ways = (0..16).map(|k| (k as f64 * 2.4, 110.0 + 25.0 * (k / 4) as f64));
            let dark = ways
                .map(|(turn, far)| at + way::ahead(a.yaw + turn) * far)
                .find(|&p| way::straight(&look, &m, at, p, 0.0) && !self.in_light(p));
            let a = &mut self.animals[i];
            a.think_at = now.tick + 10;
            a.act = Act::Idle;
            match dark {
                Some(p) => go(a, p, a.species.traits().run),
                None => return false,
            }
            return true;
        }
        let ahead = at + way::ahead(a.yaw) * EDGE;
        if a.speed > 5.0 && self.in_light(ahead) {
            let a = &mut self.animals[i];
            a.way.clear();
            halt(a);
            a.think_at = now.tick + 6;
            return true;
        }
        false
    }

    /// How fast `i` goes for `w`, of its usual.
    fn dares(&self, i: usize, w: &Watcher) -> f64 {
        let near = self.animals[i].at.distance(w.feet) < TORCH.0;
        if w.light == HandLight::Torch && near {
            TORCH.1
        } else {
            1.0
        }
    }

    /// Whether whoever it's after has got to where it won't go; then it
    /// stands there and looks.
    fn waits_for(&mut self, i: usize, w: &Watcher, act: Act) -> bool {
        let far = self.animals[i].at.distance(w.feet);
        if far > 320.0 || !self.in_light(w.feet) {
            return false;
        }
        let a = &mut self.animals[i];
        a.way.clear();
        halt(a);
        face(a, w.feet);
        a.act = act;
        true
    }

    /// Slowly while one looks, quickly while one doesn't, and then at one's
    /// throat.
    pub(super) fn grin(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.waits_for(i, w, Act::Warn) {
            return;
        }
        let a = &self.animals[i];
        let (m, t) = (medium(a.species), a.species.traits());
        let far = (w.feet - a.at).with_y(0.0).length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        let look = Look::new(&self.map, a.at.y);
        let clear = level && far < 400.0 && way::straight(&look, &m, a.at, w.feet, 0.0);
        if clear {
            g.reaches(now);
        }
        if clear && far < LEAPS.1 {
            let turn = self.striking(g) < AT_ONCE;
            if far > LEAPS.0 && turn && self.is_ready(i, now) {
                self.wind_up(i, Blow::Leap, w.feet, CROUCHES, now);
                self.ready(i, now, (1.8, 3.2));
                return;
            }
            // (Back a bit, for the next one.)
            let a = &mut self.animals[i];
            let off = (a.at - w.feet).with_y(0.0).normalize_or(DVec3::X);
            let back = w.feet + off * 0.8 * LEAPS.1;
            a.act = Act::Stalk;
            if look.at(back).is_some_and(|s| m.holds(&s)) && far < 0.6 * LEAPS.1 {
                go(a, back, t.walk);
            } else {
                halt(a);
            }
            face(a, w.feet);
            return;
        }
        let seen = self.looked_at(&self.animals[i]);
        let pace = if seen { 1.8 * t.walk } else { t.run } * self.dares(i, w);
        let a = &mut self.animals[i];
        a.act = if seen { Act::Stalk } else { Act::Idle };
        go(a, w.feet, pace);
    }

    /// Straight to where it last heard somebody, and round itself with both
    /// arms.
    pub(super) fn wireman(&mut self, i: usize, g: &mut Group, w: &Watcher, now: Now) {
        if self.waits_for(i, w, Act::Idle) {
            return;
        }
        let a = &self.animals[i];
        let far = (w.feet - a.at).with_y(0.0).length();
        let level = (w.feet.y - a.at.y).abs() < ways::HIGH_UP;
        if level && far < 400.0 {
            g.reaches(now);
        }
        // (It only knows of them while they make a noise.)
        let quiet = g.after.is_some_and(|q| now.tick > q.seen + 20);
        if level && far < ARMS && !quiet {
            if self.is_ready(i, now) {
                self.wind_up(i, Blow::Rake, w.feet, LIFTS, now);
                self.ready(i, now, (1.6, 2.4));
            } else {
                face(&mut self.animals[i], w.feet);
            }
            return;
        }
        let pace = self.animals[i].species.traits().run * self.dares(i, w);
        let a = &mut self.animals[i];
        if quiet {
            // It stands there, its head on one side.
            a.act = Act::Warn;
            if a.aim.is_none() || far < 1.5 * ARMS {
                a.way.clear();
                halt(a);
            }
            return;
        }
        a.act = Act::Stalk;
        go(a, w.feet, pace);
    }

    /// Whether `i`, who's one of those who don't mind light and has nobody to
    /// go for, has had enough of it: then it's gone, once nobody sees it, and
    /// there's room for another.
    pub(super) fn is_bored(&mut self, i: usize, now: Now) -> bool {
        let a = &self.animals[i];
        let Some(f) = &a.fight else { return false };
        if is_dark(a.species)
            || !way::tile_of(a.at).0.is_rooms()
            || now.tick < f.last.max(a.born) + BORED
            || self
                .watchers
                .iter()
                .any(|w| self.in_sight(a.species, a.at, w))
        {
            return false;
        }
        if let Some(f) = &mut self.animals[i].fight {
            f.gone = Some(now.tick);
        }
        true
    }

    /// Who'd come to be at a place in a storey of `kind`, and its variant:
    /// where it's lit, or there's `deep` water, only those who don't mind.
    fn who_lurks(
        &mut self,
        now: Now,
        w: &Watcher,
        kind: Kind,
        (lit, deep): (bool, bool),
    ) -> Option<(Species, u8)> {
        let at_ease = now.tick >= w.since + SETTLES_BY_LIGHT;
        if at_ease && self.rng.chance(BY_LIGHT) {
            match kind {
                Kind::Lobby => return Some((Species::Papercut, 0)),
                Kind::Hotel => return Some((Species::Papercut, 1)),
                Kind::Stores => return Some((Species::Snatchbox, 0)),
                Kind::Pools if deep => return Some((Species::BathDuck, 0)),
                _ => {}
            }
        }
        if lit || deep {
            return None;
        }
        let blind = self.rng.chance(WIREMEN);
        Some((
            if blind {
                Species::Wireman
            } else {
                Species::Grin
            },
            0,
        ))
    }

    /// Some of them, somewhere near `w`, who's in the backrooms: in the dark,
    /// if they're of those.
    pub(super) fn come_in_the_rooms(&mut self, w: &Watcher, now: Now) {
        if now.tick < w.since + SETTLES {
            return;
        }
        let p = w.feet + self.rng.way() * self.rng.range(COME.0, COME.1);
        let nobody = |o: &Watcher| o.feet.distance(p) > 0.95 * COME.0;
        let Some(s) = self.map.at(p) else { return };
        let p = p.with_y(s.ground);
        let Some(floor) = Floor::at(now.seed, p.y.floor() as i64 + 1) else {
            return;
        };
        let (lit, deep) = (self.in_light(p), medium(Species::BathDuck).holds(&s));
        let Some((species, variant)) = self.who_lurks(now, w, floor.kind, (lit, deep)) else {
            return;
        };
        let p = p.with_y(surface(species, &s));
        let seen = |o: &Watcher| self.in_sight(species, p, o);
        // (Not up on the shelves, nor where somebody lives.)
        let alone = !matches!(species, Species::Grin);
        if p.y - floor.floor as f64 > 13.0
            || !medium(species).holds(&s)
            || !self.watchers.iter().all(nobody)
            || self.is_built_at(p)
            || self.watchers.iter().any(seen)
            || alone && self.peeks.near(species, p, ALONE).next().is_some()
        {
            return;
        }
        if self.settle(now, species, variant, p).is_some() {
            let (least, most) = if is_dark(species) {
                QUIET[self.in_light(w.feet) as usize]
            } else {
                QUIET_BY_LIGHT
            };
            let quiet = now.tick + self.rng.secs(least, most);
            self.foes.rest.insert(w.client, quiet);
        }
    }
}
