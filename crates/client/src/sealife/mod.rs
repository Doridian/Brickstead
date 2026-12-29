//! Life under water: shoals of small fish, what drifts and glides through
//! the open sea, and what lives on its bottom.
//!
//! Scenery only, and each client's own, as flocks of birds are; those the
//! server knows of (`fauna/`) can be fed. Who lives where follows from the
//! seed, the day and whether it's night: the water's divided into squares,
//! each home to a few (`kinds.rs`). They come to be far off, where the water
//! hides them, or out of view, and are forgotten further off still.

use std::f64::consts::TAU;

use brickstead_common::lattice::SECTION_SIZE;
use brickstead_common::layer::Layer;
use brickstead_worldgen::{SEA_LEVEL, biome};
use glam::{DQuat, DVec3};

mod bottom;
mod kinds;
mod models;
mod swimming;
mod water;

use crate::animals::View;
use crate::avatar::MIDDLE_AT;
use crate::flocks::Random;
use crate::mesh::SectionMesh;
use crate::renderer::Placed;
use crate::terrain::Terrain;
use bottom::Colony;
use kinds::{HOMES, Kind, Place};
use swimming::{Fright, Shoal};

/// How wide the squares are that have homes in them (units).
const SQUARE: f64 = 720.0;
/// How near (units) one's home has to be for it to come, how far off they
/// can't be seen coming, the small ones and the large, and where they're
/// forgotten.
const FROM: f64 = 1750.0;
const UNSEEN: (f64, f64) = (1300.0, 1600.0);
const GONE: f64 = 2250.0;
/// Out of view they come nearer by than that.
const BEHIND: f64 = 450.0;
/// Most of them at once.
const MOST: usize = 320;
/// Seconds after somebody's come to a place in which they may come to be in
/// sight.
const FRESH: f64 = 6.0;
/// From here on they're moved every other frame only.
const SELDOM: f64 = 600.0;
/// How far from home the most of them are, mostly.
const ROAMS: f64 = 300.0;
/// From here on small ones' tails aren't drawn.
const TAILS: f64 = 800.0;
/// How far off (units) people and hunters are kept away from, at the most.
const FEARED: f64 = 400.0;

/// Somewhere one kind lives.
#[derive(Clone, Copy, Debug)]
struct Home {
    /// Its square, and which of that one's homes it is.
    key: (i64, i64, usize),
    kind: Kind,
    at: DVec3,
    own: u64,
    /// When it's to be looked at again, by [`SeaLife::age`], and how long to
    /// wait after that if they still can't come.
    again: f64,
    waits: f64,
}

/// A look's parts among the figures': the first, where they're jointed, and
/// how big they're drawn.
struct Rig {
    first: usize,
    joints: Vec<DVec3>,
    size: f64,
}

enum Life {
    Shoal(Shoal),
    Colony(Colony),
}

struct Group {
    key: (i64, i64, usize),
    life: Life,
    look: usize,
    /// How big they are, of how big they get: they're there from nothing.
    size: f64,
    /// It makes room for one nearer by.
    leaves: bool,
}

/// When it is, and where somebody looks from.
pub struct Now {
    /// Days on, from midnight.
    pub day: f64,
    pub view: View,
    pub eye: DVec3,
}

#[derive(Default)]
pub struct SeaLife {
    /// Every kind's looks, one after another, and where each kind's start.
    rigs: Vec<Rig>,
    looks: Vec<usize>,
    groups: Vec<Group>,
    homes: Vec<Home>,
    /// Squares still to be looked at, and what was looked for: round which
    /// one, on which day, and whether by night.
    squares: Vec<(i64, i64)>,
    about: Option<(i64, i64, i64, bool)>,
    fresh: f64,
    was: DVec3,
    /// Whether it's the turn of the even ones of those far off.
    even: bool,
    hour: f64,
    age: f64,
    frights: Vec<Fright>,
    drawn: Vec<Placed>,
    rng: Random,
    /// Dev aid: one of each in rows from here.
    pub row: Option<DVec3>,
}

impl SeaLife {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize, seed: u64) -> (Self, Vec<SectionMesh>) {
        let mut all = Self {
            rng: Random::new(seed),
            fresh: FRESH,
            ..Self::default()
        };
        let mut meshes = Vec::new();
        for kind in Kind::ALL {
            all.looks.push(all.rigs.len());
            for look in 0..kind.looks() {
                let shape = models::shape(kind, look);
                all.rigs.push(Rig {
                    first: first + meshes.len(),
                    joints: shape.parts.iter().map(|p| p.0).collect(),
                    size: shape.size,
                });
                meshes.extend(shape.parts.into_iter().map(|p| p.1.0));
            }
        }
        (all, meshes)
    }

    pub fn clear(&mut self) {
        self.groups.clear();
        self.homes.clear();
        self.squares.clear();
        self.about = None;
        self.fresh = FRESH;
    }

    /// `dt` seconds on. `people` are where they'd be frightened of them.
    pub fn step(
        &mut self,
        dt: f64,
        now: &Now,
        terrain: &Terrain,
        people: impl Iterator<Item = DVec3>,
    ) {
        self.age += dt;
        self.hour = now.day.rem_euclid(1.0);
        let eye = now.eye;
        let on_land = Layer::of((eye.y / SECTION_SIZE as f64).floor() as i32) != Layer::Ground;
        if on_land || eye.y > SEA_LEVEL as f64 + 4.0 * FROM {
            self.clear();
            return;
        }
        if eye.distance(self.was) > 0.5 * FROM {
            self.fresh = FRESH;
        }
        self.was = eye;
        self.look_for_homes(now, terrain);
        if terrain.is_loaded() && self.squares.is_empty() {
            // (Not over in a few frames, however slow they are.)
            self.fresh -= dt.min(0.05);
        }
        // (There's a lot to find room for all at once, at first.)
        for _ in 0..if self.fresh > 0.0 { 3 } else { 1 } {
            self.settle(now, terrain);
        }
        if self.groups.is_empty() {
            return;
        }
        self.frighten(people);
        let night = self.night();
        self.even = !self.even;
        for (k, g) in self.groups.iter_mut().enumerate() {
            let far = g.life.home().distance(eye);
            let to = if far > GONE || g.leaves { -0.1 } else { 1.0 };
            g.size += (to - g.size).clamp(-dt, 0.6 * dt);
            let mut dt = dt;
            if far > SELDOM + ROAMS {
                if k.is_multiple_of(2) != self.even {
                    continue;
                }
                dt *= 2.0;
            }
            match &mut g.life {
                Life::Shoal(s) => {
                    // (Hunters aren't afraid of each other.)
                    let of = if s.kind.feared() {
                        self.frights
                            .iter()
                            .take_while(|f| f.reach == FEARED)
                            .count()
                    } else {
                        self.frights.len()
                    };
                    s.step(dt, terrain, &self.frights[..of], night, &mut self.rng);
                }
                Life::Colony(c) => c.step(dt, terrain, &self.frights, &mut self.rng),
            }
        }
        self.groups.retain(|g| g.size > 0.0 && g.life.many() > 0);
    }

    fn night(&self) -> bool {
        !(0.24..0.78).contains(&self.hour)
    }

    /// What there is to be afraid of: people first, then hunters.
    fn frighten(&mut self, people: impl Iterator<Item = DVec3>) {
        self.frights.clear();
        self.frights
            .extend(people.map(|at| Fright { at, reach: FEARED }));
        for g in &self.groups {
            if let Life::Shoal(s) = &g.life
                && s.kind.feared()
            {
                let hunters = s.all.iter().take(4);
                (self.frights).extend(hunters.map(|f| Fright {
                    at: f.at,
                    reach: 0.4 * FEARED,
                }));
            }
        }
    }

    /// Find out who lives round about, a square or two at a time.
    fn look_for_homes(&mut self, now: &Now, terrain: &Terrain) {
        let square = |v: f64| (v / SQUARE).floor() as i64;
        let (x, z) = (square(now.eye.x), square(now.eye.z));
        let about = (x, z, now.day.floor() as i64, self.night());
        let reach = (FROM / SQUARE).ceil() as i64;
        if self.about != Some(about) {
            let same = self.about.is_some_and(|a| (a.2, a.3) == (about.2, about.3));
            let old = self.about.replace(about);
            let within = |(i, j): (i64, i64), of: (i64, i64)| {
                (i - of.0).abs() <= reach && (j - of.1).abs() <= reach
            };
            self.homes
                .retain(|h| same && within((h.key.0, h.key.1), (x, z)));
            // Those already looked at, or going to be, needn't be again.
            self.squares.retain(|&s| same && within(s, (x, z)));
            for i in x - reach..=x + reach {
                for j in z - reach..=z + reach {
                    let known = same && old.is_some_and(|o| within((i, j), (o.0, o.1)));
                    if !known {
                        self.squares.push((i, j));
                    }
                }
            }
        }
        for _ in 0..if self.fresh > 0.0 { 6 } else { 2 } {
            let Some((i, j)) = self.squares.pop() else {
                return;
            };
            for k in 0..HOMES {
                self.homes
                    .extend(home(terrain, (i, j, k), about.2, about.3));
            }
        }
    }

    /// Have those of the nearest home come that can.
    fn settle(&mut self, now: &Now, terrain: &Terrain) {
        let off = |at: DVec3| at.distance(now.eye);
        let hidden = |at: DVec3, large: bool| {
            let unseen = if large { UNSEEN.1 } else { UNSEEN.0 };
            off(at) > unseen || (off(at) > BEHIND && !now.view.shows(at, 300.0))
        };
        let there = |h: &Home| self.groups.iter().any(|g| g.key == h.key);
        let next = (self.homes.iter().enumerate())
            .filter(|(_, h)| h.again <= self.age && off(h.at) < FROM)
            .filter(|(_, h)| self.fresh > 0.0 || hidden(h.at, h.kind.large()))
            .filter(|(_, h)| terrain.has_section(h.at) && !there(h))
            .min_by(|a, b| off(a.1.at).total_cmp(&off(b.1.at)));
        let Some((n, &h)) = next else {
            return;
        };
        let mut h = h;
        self.homes[n].again = self.age + 1.5;
        let many: usize = self.groups.iter().map(|g| g.life.many()).sum();
        if many > MOST {
            // The furthest makes room for one that's a good deal nearer.
            let furthest = (self.groups.iter_mut())
                .filter(|g| hidden(g.life.home(), true))
                .max_by(|a, b| off(a.life.home()).total_cmp(&off(b.life.home())));
            if let Some(g) = furthest.filter(|g| off(g.life.home()) > off(h.at) + 300.0) {
                g.leaves = true;
            }
            return;
        }
        if !h.kind.likes().is_empty() {
            const NEAR: f64 = 280.0;
            let round = [(NEAR, 0.0), (-NEAR, 0.0), (0.0, NEAR), (0.0, -NEAR)];
            let known = |&(x, z): &(f64, f64)| terrain.has_section(h.at + DVec3::new(x, 0.0, z));
            if !round.iter().all(known) {
                return;
            }
            let bed = h.at.with_y(terrain.ground(h.at.x, h.at.z));
            match water::growing(terrain, bed, NEAR, h.kind.likes()) {
                Some(at) => {
                    let up = h.at.y - bed.y;
                    h.at = at + DVec3::new(5.0, up, 5.0);
                }
                None if h.kind.grows_by().is_some() => {
                    self.homes.swap_remove(n);
                    return;
                }
                None => {}
            }
        }
        let life = if h.kind.swims().is_some() {
            Shoal::new(h.kind, h.at, terrain, &mut self.rng).map(Life::Shoal)
        } else {
            Colony::new(h.kind, h.at, terrain, &mut self.rng).map(Life::Colony)
        };
        if life.is_none() {
            // (No room there: that's not likely to change soon.)
            self.homes[n].waits *= 2.0;
            self.homes[n].again = self.age + h.waits;
        }
        if let Some(life) = life {
            let own = (h.own >> 32) as usize;
            let look = match h.kind {
                // Pale ones by day where it's deep: others look black there.
                Kind::Jelly if !self.night() && h.at.y < SEA_LEVEL as f64 - 350.0 => 1 + own % 2,
                // (The rest of them glow, or are in a fright.)
                Kind::Jelly => own % 3,
                Kind::Octopus => 0,
                k => own % k.looks(),
            };
            self.groups.push(Group {
                key: h.key,
                life,
                look,
                // (Where one's just come to they were already.)
                size: if self.fresh > 0.0 { 1.0 } else { 0.0 },
                leaves: false,
            });
        }
    }

    /// Work out how they're to be drawn, those that `view` shows.
    pub fn pose(&mut self, view: &View) {
        let mut out = std::mem::take(&mut self.drawn);
        out.clear();
        for g in &self.groups {
            let shows = |at: DVec3, size: f64| view.shows(at, 90.0 + 40.0 * size);
            match &g.life {
                Life::Shoal(s) => {
                    for f in &s.all {
                        let grown = 0.86 + 0.28 * f.own;
                        let size = g.size * grown * (1.0 - f.lost).max(0.05);
                        if !shows(f.at, size) {
                            continue;
                        }
                        let look = match s.kind {
                            // (One after another as it gets dark.)
                            Kind::Jelly if self.glows(f.own) => g.look + 3,
                            _ => g.look,
                        };
                        let pose = Pose {
                            kind: s.kind,
                            look,
                            at: f.at,
                            rot: match s.kind {
                                Kind::Jelly => leaning(f.vel, f.own),
                                _ => heading(f.vel, f.bank),
                            },
                            size,
                            beat: f.beat,
                            alarm: s.alarm,
                            whole: f.at.distance(view.eye()) < TAILS,
                        };
                        self.swimmer(&pose, &mut out);
                    }
                }
                Life::Colony(c) => {
                    for d in &c.all {
                        let size = g.size * (0.86 + 0.28 * d.own);
                        if shows(d.at, size) {
                            let look = match c.kind {
                                Kind::Octopus => (c.alarm > 0.35) as usize,
                                _ => g.look,
                            };
                            self.dweller((c.kind, look), d, (c.age, c.alarm), size, &mut out);
                        }
                    }
                }
            }
        }
        if let Some(from) = self.row {
            self.show_row(from, &mut out);
        }
        self.drawn = out;
    }

    /// Their parts, to be drawn, as last worked out.
    pub fn placed(&self) -> impl Iterator<Item = Placed> {
        self.drawn.iter().copied()
    }

    /// Whether a jellyfish glows by now.
    fn glows(&self, own: f64) -> bool {
        !(0.23 + 0.03 * own..0.76 + 0.03 * own).contains(&self.hour)
    }

    fn rig(&self, kind: Kind, look: usize) -> &Rig {
        &self.rigs[self.looks[kind as usize] + look]
    }

    /// Dev aid: one of each look, standing in rows of six.
    fn show_row(&self, from: DVec3, out: &mut Vec<Placed>) {
        let looks = (Kind::ALL.into_iter()).flat_map(|k| (0..k.looks()).map(move |l| (k, l)));
        for (n, (kind, look)) in looks.enumerate() {
            let at = from + DVec3::new((n % 6) as f64 * 75.0, -((n / 6) as f64) * 70.0, 0.0);
            let turn = DQuat::from_rotation_y(0.9);
            if kind.swims().is_some() {
                let pose = Pose {
                    kind,
                    look,
                    at,
                    rot: turn,
                    size: 1.0,
                    beat: (0.4 * self.age).fract(),
                    alarm: 0.0,
                    whole: true,
                };
                self.swimmer(&pose, out);
            } else {
                let d = bottom::Dweller::shown_at(at, 0.9 + TAU / 2.0);
                self.dweller((kind, look), &d, (self.age, 0.0), 1.0, out);
            }
        }
    }

    fn swimmer(&self, p: &Pose, out: &mut Vec<Placed>) {
        let rig = self.rig(p.kind, p.look);
        let size = rig.size * p.size;
        let (x, y, z) = (
            DQuat::from_rotation_x,
            DQuat::from_rotation_y,
            DQuat::from_rotation_z,
        );
        let wave = |late: f64| ((p.beat - late) * TAU).sin();
        let joint = |body: DQuat, k: usize| p.at + body * rig.joints[k] * size;
        match p.kind {
            Kind::Jelly => {
                // It draws its bell together, and is pushed up by that.
                let open = 0.1 * wave(0.0);
                let up = p.at + p.rot * DVec3::Y * (3.0 * wave(0.3) * p.size);
                let bell = size * (1.0 + open);
                out.push(put(rig.first, up, p.rot, bell));
                let hang = p.rot * x(0.12 * wave(0.45)) * z(0.1 * wave(0.7));
                let at = up + p.rot * rig.joints[1] * bell;
                out.push(put(rig.first + 1, at, hang, size * (1.0 - 0.5 * open)));
            }
            Kind::Manta | Kind::Stingray => {
                let (up, sweep) = if p.kind == Kind::Manta {
                    (0.42, 0.1)
                } else {
                    (0.3, 0.05)
                };
                let body = p.rot * x(0.05 * wave(0.25));
                out.push(put(rig.first, p.at, body, size));
                for (k, side) in [(1, 1.0), (2, -1.0)] {
                    let turn = z(side * (0.08 + up * wave(0.0))) * y(side * sweep * wave(0.25));
                    out.push(put(rig.first + k, joint(body, k), body * turn, size));
                }
            }
            Kind::Turtle => {
                let body = p.rot * x(0.05 * wave(0.2));
                out.push(put(rig.first, p.at, body, size));
                for k in 1..5 {
                    let side = if k % 2 == 1 { 1.0 } else { -1.0 };
                    let turn = if k < 3 {
                        z(side * (0.05 + 0.6 * wave(0.0)))
                            * y(-side * 0.35 * wave(0.2))
                            * x(0.4 * wave(0.25))
                    } else {
                        z(side * -0.15) * y(-side * 0.25 * wave(0.4))
                    };
                    out.push(put(rig.first + k, joint(body, k), body * turn, size));
                }
            }
            kind => {
                // From side to side, the tail behind the body.
                let (sway, swing) = match kind {
                    Kind::Shark => (0.07, 0.34),
                    Kind::Angler => (0.05, 0.4),
                    _ => (0.1, 0.55),
                };
                let hard = 1.0 + 0.4 * p.alarm;
                let body = p.rot * y(sway * hard * wave(0.0));
                out.push(put(rig.first, p.at, body, size));
                let small = !matches!(kind, Kind::Shark | Kind::Tuna);
                if p.whole || !small {
                    let turn = y(-swing * hard * wave(0.18));
                    out.push(put(rig.first + 1, joint(body, 1), body * turn, size));
                }
            }
        }
    }

    fn dweller(
        &self,
        (kind, look): (Kind, usize),
        d: &bottom::Dweller,
        (age, alarm): (f64, f64),
        size: f64,
        out: &mut Vec<Placed>,
    ) {
        let rig = self.rig(kind, look);
        let size = rig.size * size;
        let (x, y, z) = (
            DQuat::from_rotation_x,
            DQuat::from_rotation_y,
            DQuat::from_rotation_z,
        );
        let t = age + 30.0 * d.own;
        let yaw = y(d.yaw);
        match kind {
            Kind::Eel => {
                // Swaying in the current; the deeper in the sand, the less.
                let sway = d.out * (0.13 * (0.9 * t).sin() + 0.05 * (2.1 * t).sin());
                let rot = yaw * x(0.08 + 0.6 * sway) * z(sway);
                let at = d.at - DVec3::Y * (1.0 - d.out) * 31.0 * size;
                if d.out > 0.0 {
                    out.push(put(rig.first, at, rot, size));
                }
            }
            Kind::Seahorse => {
                let rot = yaw * x(0.1 + 0.08 * (0.8 * t).sin()) * z(0.06 * (0.6 * t).sin());
                let at = d.shown(age);
                out.push(put(rig.first, at, rot, size));
                let fin = rot * y(0.5 * (TAU * d.beat).sin());
                out.push(put(
                    rig.first + 1,
                    at + rot * rig.joints[1] * size,
                    fin,
                    size,
                ));
            }
            Kind::Crab => {
                let step = |late: f64| d.out * (TAU * (d.beat - late)).sin();
                let up = 0.7 * d.out * (2.0 * TAU * d.beat).sin().abs();
                let at = d.at + DVec3::Y * up;
                let body = yaw * z(0.05 * step(0.0));
                out.push(put(rig.first, at, body, size));
                for k in 1..5 {
                    let side = if k % 2 == 1 { 1.0 } else { -1.0 };
                    let turn = if k < 3 {
                        z(side * 0.22 * step(0.25 * side))
                    } else {
                        // Claws up at whoever comes.
                        let feels = 0.12 * (1.7 * t + side).sin();
                        x(0.9 * alarm + feels) * y(side * 0.15 * (1.1 * t).sin())
                    };
                    out.push(put(
                        rig.first + k,
                        at + body * rig.joints[k] * size,
                        body * turn,
                        size,
                    ));
                }
            }
            Kind::Octopus => {
                // Head first through the water, its arms behind it.
                let along = DQuat::from_rotation_arc(DVec3::Y, d.way.normalize_or(DVec3::Y));
                let body = DQuat::IDENTITY.slerp(along, 0.9 * d.out) * yaw;
                let squeeze = (TAU * d.beat).sin();
                let breath = 1.0 + 0.02 * (1.6 * t).sin() + 0.05 * d.out * squeeze;
                let at = d.at + DVec3::Y * 9.0 * d.out * size;
                out.push(put(rig.first, at, body, size * breath));
                for k in 0..models::ARMS {
                    let n = 1 + k * models::PIECES;
                    let own = t * 0.7 + 2.4 * k as f64;
                    let turn = (k as f64 + 0.5) / models::ARMS as f64 * TAU;
                    // (Curling this way and that, each in its own time.)
                    let down = 0.17 + d.out * (1.1 + 0.22 * squeeze);
                    let idle = 1.0 - d.out;
                    let first = body * y(turn + 0.16 * idle * own.sin()) * x(down);
                    let foot = at + body * rig.joints[n] * size;
                    out.push(put(rig.first + n, foot, first, size));
                    let knee = foot + first * DVec3::Z * models::ARM * size;
                    let curl = idle * (0.2 + 0.55 * (0.8 * own).sin());
                    let lift = -0.1 * idle * (1.0 + (0.9 * own).cos()) + 0.12 * d.out;
                    let second = first * y(curl) * x(lift);
                    out.push(put(rig.first + n + 1, knee, second, size));
                }
            }
            _ => out.push(put(rig.first, d.at, yaw, size)),
        }
    }
}

impl Life {
    fn home(&self) -> DVec3 {
        match self {
            Life::Shoal(s) => s.home,
            Life::Colony(c) => c.home,
        }
    }

    fn many(&self) -> usize {
        match self {
            Life::Shoal(s) => s.all.len(),
            Life::Colony(c) => c.all.len(),
        }
    }
}

/// How one that swims is to be drawn.
struct Pose {
    kind: Kind,
    look: usize,
    at: DVec3,
    rot: DQuat,
    size: f64,
    beat: f64,
    alarm: f64,
    /// With its tail.
    whole: bool,
}

/// Turned the way it's going, leaning over by `bank`.
fn heading(vel: DVec3, bank: f64) -> DQuat {
    let v = vel.normalize_or(DVec3::NEG_Z);
    DQuat::from_rotation_y((-v.x).atan2(-v.z))
        * DQuat::from_rotation_x(v.y.clamp(-1.0, 1.0).asin())
        * DQuat::from_rotation_z(bank)
}

/// Upright, but tipped a little the way it drifts.
fn leaning(vel: DVec3, own: f64) -> DQuat {
    let v = vel.normalize_or(DVec3::Y);
    let tip = DQuat::from_rotation_arc(DVec3::Y, (v * 0.35 + DVec3::Y).normalize());
    tip * DQuat::from_rotation_y(own * TAU)
}

/// A part, its joint at `at`. (They're meshed about their joints, in the
/// middle of the mesh.)
fn put(part: usize, at: DVec3, rot: DQuat, size: f64) -> Placed {
    let corner = at - rot * DVec3::splat(MIDDLE_AT) * size;
    (part, corner, size as f32, rot)
}

/// Who lives in home `key`, on that day or in that night, if anyone does.
fn home(t: &Terrain, key: (i64, i64, usize), day: i64, night: bool) -> Option<Home> {
    let (i, j, k) = key;
    let own = kinds::own(t.seed(), (i, j), k, day);
    let part = |shift: u32| ((own >> shift) % 1024) as f64 / 1024.0;
    // (Rivers are narrow: they're looked for in a few places.)
    let (x, z, level) = (0..if k == 0 { 8 } else { 1 }).find_map(|n| {
        let spot = |shift: u32| (part(shift) + 0.618 * n as f64 * (1 + shift / 20) as f64).fract();
        let (x, z) = (
            (i as f64 + spot(8)) * SQUARE,
            (j as f64 + spot(20)) * SQUARE,
        );
        Some((x, z, water::level(t, x, z)?))
    })?;
    let ground = t.ground(x, z);
    let place = Place {
        depth: level - ground,
        salt: level == SEA_LEVEL as f64,
        warm: biome::warm_water(t.seed(), x, z),
        night,
    };
    let kind = kinds::lives(place, k, own >> 40)?;
    let y = kind.swims().map_or(ground, |s| {
        let (lo, hi) = (ground + s.high.0, ground + s.high.1);
        let top = (level - 40.0).max(ground + 0.5 * place.depth);
        lo.min(top) + (hi.min(top) - lo.min(top)).max(0.0) * part(30)
    });
    Some(Home {
        key,
        kind,
        at: DVec3::new(x, y, z),
        own,
        again: 0.0,
        waits: 1.5,
    })
}

#[cfg(test)]
mod tests;
