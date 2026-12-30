//! Life under water as it's seen: shoals of small fish, what drifts and glides
//! through the open sea, and what lives on its bottom.
//!
//! The server says what shoals there are, and where each goes; where its
//! members are follows from that (`common/src/fauna/band/`), and all that's
//! done here is to have them look like fish: which way each is turned, how it
//! leans, and its strokes (`posing.rs`). One that's been caught, fed or hit is
//! an animal of its own, and drawn just the same.

use std::f64::consts::{PI, TAU};

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::band::{Band, BandNews, own, sea_kind, sea_look};
use brickstead_common::fauna::{Act, Species, Who};
use brickstead_worldgen::SEA_LEVEL;
use glam::{DQuat, DVec3};

mod models;
mod posing;

use crate::animals::View;
use crate::mesh::SectionMesh;
use crate::renderer::Placed;
use crate::terrain::Terrain;
use posing::{Dweller, Pose, heading, leaning};

/// Ticks a second, as the server counts them.
const HZ: f64 = 30.0;
/// Further out (ticks) than this, the clock's set by what the server says
/// rather than drawn towards it.
const OFF: f64 = 15.0;
/// Those that come nearer than this (units) are there little by little.
const SEEN: f64 = 1200.0;
/// Seconds after somebody's come to a place in which they're there at once.
const FRESH: f64 = 6.0;
/// From here on small ones' tails aren't drawn.
const TAILS: f64 = 800.0;
/// From here on it's not looked what those on the bottom stand on.
const STANDS: f64 = 700.0;

/// A look's parts among the figures': the first, where they're jointed, and
/// how big they're drawn.
struct Rig {
    first: usize,
    joints: Vec<DVec3>,
    size: f64,
}

/// One of them as it's shown.
#[derive(Clone, Copy, Default)]
struct Member {
    at: DVec3,
    vel: DVec3,
    yaw: f64,
    bank: f64,
    /// How far through its stroke it is (turns).
    beat: f64,
    /// What's its own, 0 to 1.
    own: f64,
    /// Out of its hole, or on its way, 0 to 1.
    out: f64,
    way: DVec3,
    /// How much higher what it stands on is than it's said to be, and how
    /// long (seconds) that's good for.
    lift: f64,
    looks: f64,
    /// A crab's claws are up, and it's dug itself in, 0 to 1.
    claws: f64,
    dug: f64,
    /// It's been seen before.
    known: bool,
}

struct Group {
    id: u16,
    kind: Kind,
    band: Band,
    all: Vec<Member>,
    size: f64,
    alarm: f64,
}

/// One that's an animal of its own, as `animals/` has it.
#[derive(Clone, Copy, Debug)]
pub struct Stray {
    pub id: u16,
    pub variant: u8,
    pub at: DVec3,
    pub yaw: f64,
    pub flees: bool,
}

/// When it is, and where somebody looks from.
pub struct Now {
    /// Days on, from midnight.
    pub day: f64,
    pub view: View,
}

/// One of them that's aimed at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aimed {
    pub who: Who,
    pub kind: Kind,
    pub at: DVec3,
}

#[derive(Default)]
pub struct SeaLife {
    /// Every kind's looks, one after another, and where each kind's start.
    rigs: Vec<Rig>,
    looks: Vec<usize>,
    groups: Vec<Group>,
    strays: Vec<(Stray, Member)>,
    /// The server's clock (ticks), as last heard, and going on since.
    clock: f64,
    heard: bool,
    fresh: f64,
    hour: f64,
    age: f64,
    drawn: Vec<Placed>,
    /// Dev aid: one of each in rows from here.
    pub row: Option<DVec3>,
}

fn wrapped(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Member {
    fn new(own: f64) -> Self {
        Self {
            own,
            beat: own,
            yaw: TAU * own,
            out: 0.0,
            ..Self::default()
        }
    }

    /// It's at `at` by now, `dt` seconds on.
    fn swims(&mut self, kind: Kind, at: DVec3, dt: f64, alarm: f64) {
        let Some(t) = kind.swims() else { return };
        if !self.known || self.at.distance(at) > 200.0 {
            // (Wherever it goes next is the way it goes.)
            (self.at, self.vel) = (at, DVec3::ZERO);
            self.known = true;
            return;
        }
        if dt <= 0.0 {
            return;
        }
        let vel = (at - self.at) / dt;
        let first = self.vel == DVec3::ZERO;
        let ease = if first { 1.0 } else { (7.0 * dt).min(1.0) };
        self.vel += (vel - self.vel) * ease;
        self.at = at;
        let speed = self.vel.length();
        let flat = self.vel.with_y(0.0).length();
        if flat > 0.5 {
            let yaw = (-self.vel.x).atan2(-self.vel.z);
            let turn = wrapped(yaw - self.yaw);
            // (No quicker than one can turn, however it's pushed about.)
            let most = (2.5 + 6.0 * alarm) * dt * if first { 1e9 } else { 1.0 };
            let turned = turn.clamp(-most, most);
            self.yaw = wrapped(self.yaw + turned);
            let lean = if first {
                0.0
            } else {
                (0.35 * turned / dt).clamp(-0.6, 0.6)
            };
            self.bank += (lean - self.bank) * (3.0 * dt).min(1.0);
        }
        let pace = 0.55 + 0.45 * (speed / t.speed).min(3.0);
        self.beat = (self.beat + t.beat * pace * (0.9 + 0.2 * self.own) * dt).fract();
    }

    /// Which way it's turned.
    fn turned(&self, kind: Kind) -> DQuat {
        if kind == Kind::Jelly {
            return leaning(self.vel, self.own);
        }
        let v = self.vel;
        let up = v.y.atan2(v.with_y(0.0).length().max(6.0)).clamp(-1.0, 1.0);
        heading(self.yaw, up, self.bank)
    }

    fn dwells(&self) -> Dweller {
        Dweller {
            at: self.at,
            yaw: self.yaw,
            own: self.own,
            out: self.out,
            way: self.way,
            beat: self.beat,
            claws: self.claws,
            dug: self.dug,
        }
    }
}

/// How near (units) those on the bottom let anyone come.
fn shy(kind: Kind) -> f64 {
    match kind {
        Kind::Eel => 150.0,
        Kind::Crab => 95.0,
        Kind::Octopus => 105.0,
        _ => 0.0,
    }
}

impl Group {
    /// `dt` seconds on, at `clock`. `people` are near by.
    fn step(&mut self, (clock, age, dt): (f64, f64, f64), people: &[DVec3], land: Ground) {
        if self.kind.swims().is_some() {
            self.alarm = self.band.lead(clock).map_or(0.0, |l| l.alarm);
            for k in self.band.members() {
                if let Some(at) = self.band.place(k, clock) {
                    self.all[k].swims(self.kind, at, dt, self.alarm);
                }
            }
            return;
        }
        let mut worst: f64 = 0.0;
        let shy = shy(self.kind);
        for k in self.band.members() {
            let Some(at) = self.band.place(k, clock) else {
                continue;
            };
            let m = &mut self.all[k];
            let near = (people.iter().map(|p| p.distance(at))).fold(f64::MAX, f64::min);
            if near < shy * (0.8 + 0.4 * m.own) {
                worst = worst.max(1.0 - 0.6 * near / shy);
            }
            let seat = self.band.seat_at(k, clock);
            let going = seat.and_then(|s| s.going(clock));
            if self.kind == Kind::Crab
                && let Some(s) = seat
            {
                m.holds(s.act, s.faces().filter(|_| going.is_none()), dt);
            }
            m.dwells_at(
                self.kind,
                at,
                going,
                (age, dt),
                near < shy || self.alarm > 0.3,
            );
            m.stands(land, dt);
        }
        self.alarm = (self.alarm - 0.22 * dt).max(worst);
    }
}

/// What's looked up of the ground: from where, and in what.
type Ground<'a> = (DVec3, Option<&'a Terrain>);

impl Member {
    /// A crab does `act`, and turns to `face` for that.
    fn holds(&mut self, act: Act, face: Option<f64>, dt: f64) {
        let goes = |v: &mut f64, to: bool| {
            *v += (to as u8 as f64 - *v).clamp(-3.0 * dt, 3.0 * dt);
        };
        goes(&mut self.claws, matches!(act, Act::Warn));
        goes(&mut self.dug, act == Act::Hide);
        if act == Act::Eat {
            self.beat = (self.beat + 0.4 * dt).fract();
            self.claws = 0.35 + 0.3 * (TAU * 2.0 * self.beat).sin();
        }
        if let Some(yaw) = face {
            self.yaw += wrapped(yaw - self.yaw) * (6.0 * dt).min(1.0);
        }
    }

    /// One on the bottom's at `at`, so far on its way to somewhere else.
    fn dwells_at(
        &mut self,
        kind: Kind,
        at: DVec3,
        going: Option<(f64, DVec3)>,
        (age, dt): (f64, f64),
        hides: bool,
    ) {
        let gone = if self.known {
            at.distance(self.at)
        } else {
            0.0
        };
        (self.at, self.known) = (at, true);
        match kind {
            Kind::Eel => {
                let quick = if hides { 5.0 } else { 0.35 };
                let to = if hides { 0.0 } else { 1.0 };
                self.out += (to - self.out).clamp(-quick * dt, quick * dt);
            }
            Kind::Seahorse => {
                // Slowly round, now this way, now that.
                self.yaw += 0.25 * (0.31 * age + TAU * self.own).sin() * dt;
                self.beat = (self.beat + 6.0 * dt).fract();
            }
            Kind::Crab => {
                let to = going.is_some() as u8 as f64;
                self.out += (to - self.out).clamp(-3.0 * dt, 5.0 * dt);
                self.beat = (self.beat + gone / 14.0).fract();
                if let Some((_, way)) = going {
                    // Its side to where it's going.
                    self.yaw = way.x.atan2(way.z) + TAU / 4.0;
                }
            }
            Kind::Octopus => {
                self.beat = (self.beat + if hides { 1.4 } else { 0.8 } * dt).fract();
                self.out = going.map_or(0.0, |(k, _)| (4.0 * k.min(1.0 - k)).clamp(0.0, 1.0));
                if let Some((k, way)) = going {
                    self.way = (way + DVec3::Y * (1.0 - 2.0 * k)).normalize_or(DVec3::Y);
                }
            }
            _ => {}
        }
    }

    /// It stands on what's really there: the server's word for how high that
    /// is is a rough one.
    fn stands(&mut self, (eye, terrain): Ground, dt: f64) {
        self.looks -= dt;
        if self.looks < 0.0
            && self.at.distance_squared(eye) < STANDS * STANDS
            && let Some(t) = terrain
            && self.out < 0.5
        {
            self.looks = 0.8 + 0.4 * self.own;
            let from = self.at + DVec3::Y * 30.0;
            let down = t.raycast_firm(from, DVec3::NEG_Y, 60.0);
            self.lift = down.map_or(0.0, |d| 30.0 - d.2);
        }
        self.at.y += self.lift * (1.0 - self.out);
    }
}

impl SeaLife {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize) -> (Self, Vec<SectionMesh>) {
        let mut all = Self {
            fresh: FRESH,
            ..Self::default()
        };
        let mut meshes = Vec::new();
        for kind in Kind::ALL {
            all.looks.push(all.rigs.len());
            for look in 0..models::looks(kind) {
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
        self.strays.clear();
        (self.heard, self.fresh) = (false, FRESH);
    }

    /// What the server's clock says by now (ticks).
    pub fn clock(&self) -> f64 {
        self.clock
    }

    /// What the server says of them, to somebody at `eye`.
    pub fn told(&mut self, news: BandNews, eye: DVec3) {
        let off = news.tick as f64 - self.clock;
        if !self.heard || off.abs() > OFF {
            self.clock = news.tick as f64;
        } else {
            self.clock += 0.1 * off;
        }
        self.heard = true;
        self.groups.retain(|g| !news.gone.contains(&g.id));
        for (id, band) in news.come {
            if band.species != Species::Sea {
                continue;
            }
            let near = band.home().distance(eye) < SEEN && self.fresh <= 0.0;
            let seed = band.seed;
            let group = Group {
                id,
                kind: sea_kind(band.variant),
                band,
                all: (0..brickstead_common::fauna::band::MOST)
                    .map(|k| Member::new(own(seed, k, 20)))
                    .collect(),
                size: if near { 0.0 } else { 1.0 },
                alarm: 0.0,
            };
            self.groups.retain(|g| g.id != id);
            self.groups.push(group);
        }
        for (id, change) in news.news {
            if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
                g.band.change(change);
            }
        }
    }

    /// `dt` seconds on. `people` are where they'd be frightened of them, and
    /// `strays` those that are by themselves.
    pub fn step(
        &mut self,
        dt: f64,
        now: &Now,
        terrain: Option<&Terrain>,
        people: &[DVec3],
        strays: impl Iterator<Item = Stray>,
    ) {
        self.age += dt;
        self.clock += dt * HZ;
        // (Not over in a few frames, however slow they are.)
        self.fresh -= dt.min(0.05);
        self.hour = now.day.rem_euclid(1.0);
        let eye = now.view.eye();
        let mut near = Vec::new();
        for g in &mut self.groups {
            g.size = (g.size + 0.6 * dt).min(1.0);
            near.clear();
            if shy(g.kind) > 0.0 {
                let home = g.band.home();
                let reach = 900.0 * 900.0;
                near.extend(people.iter().filter(|p| p.distance_squared(home) < reach));
            }
            g.step((self.clock, self.age, dt), &near, (eye, terrain));
            g.band.forget(self.clock.max(0.0) as u32);
        }
        let was = std::mem::take(&mut self.strays);
        for s in strays {
            let old = was.iter().find(|w| w.0.id == s.id).map(|w| w.1);
            let mut m = old.unwrap_or_else(|| Member::new((s.id as f64 * 0.618).fract()));
            let kind = sea_kind(s.variant);
            if kind.swims().is_some() {
                m.swims(kind, s.at, dt, s.flees as u8 as f64);
                if m.vel.length() < 4.0 {
                    m.yaw = s.yaw;
                }
            } else {
                let way = s.at - m.at;
                let moves = m.known && way.length() > 4.0 * dt;
                // (Halfway there, as far as anyone knows.)
                let going = moves.then(|| (0.5, way.normalize_or(DVec3::Y)));
                m.dwells_at(kind, s.at, going, (self.age, dt), s.flees);
                if kind != Kind::Crab {
                    m.yaw = s.yaw;
                }
            }
            self.strays.push((s, m));
        }
    }

    /// Whichever is looked at from `eye` along `dir`, no further off than
    /// `within`, that `may` be. It needn't be hit by more than `room`.
    pub fn aimed(
        &self,
        (eye, dir): (DVec3, DVec3),
        (within, room): (f64, f64),
        may: impl Fn(Kind) -> bool,
    ) -> Option<Aimed> {
        let mut best: Option<(f64, Aimed)> = None;
        let mut look = |who: Who, kind: Kind, at: DVec3| {
            let mid = if kind.swims().is_some() {
                at
            } else {
                at + DVec3::Y * if kind == Kind::Seahorse { 24.0 } else { 6.0 }
            };
            let r = 0.8 * kind.half() + room;
            let d = mid - eye;
            let along = d.dot(dir);
            let off = (d - dir * along).length();
            let near = along > 0.0 && d.length() < within + r;
            if near && off < r && best.is_none_or(|b| along < b.0) {
                best = Some((along, Aimed { who, kind, at }));
            }
        };
        for g in self.groups.iter().filter(|g| may(g.kind)) {
            let far = within + g.band.reach() + 200.0;
            let middle = g.band.lead(self.clock).map_or(g.band.home(), |l| l.at);
            if g.kind.swims().is_some() && middle.distance_squared(eye) > far * far {
                continue;
            }
            for k in g.band.members().filter(|&k| g.all[k].known) {
                let who = Who::Member {
                    band: g.id,
                    member: k as u8,
                    when: self.clock,
                };
                look(who, g.kind, g.all[k].at);
            }
        }
        for (s, m) in &self.strays {
            let kind = sea_kind(s.variant);
            if may(kind) {
                look(Who::One(s.id), kind, m.at);
            }
        }
        best.map(|b| b.1)
    }

    /// Dev aid: where the nearest of those called `name` is.
    pub fn nearest(&self, name: &str, to: DVec3) -> Option<DVec3> {
        let groups = self.groups.iter().filter(|g| g.kind.name() == name);
        let all = groups.flat_map(|g| g.band.members().map(|k| &g.all[k]));
        let strays = self
            .strays
            .iter()
            .filter(|s| sea_kind(s.0.variant).name() == name);
        (all.chain(strays.map(|s| &s.1))
            .filter(|m| m.known)
            .map(|m| m.at))
        .min_by(|a, b| a.distance(to).total_cmp(&b.distance(to)))
    }

    /// Where one that was aimed at is by now, and how fast it goes, if it's
    /// still there.
    pub fn where_is(&self, who: Who) -> Option<(DVec3, DVec3)> {
        let m = match who {
            Who::Member { band, member, .. } => {
                let g = self.groups.iter().find(|g| g.id == band)?;
                g.all
                    .get(member as usize)
                    .filter(|_| g.band.has(member as usize))?
            }
            Who::One(id) => &self.strays.iter().find(|s| s.0.id == id)?.1,
        };
        m.known.then_some((m.at, m.vel))
    }

    /// Work out how they're to be drawn, those that `view` shows.
    pub fn pose(&mut self, view: &View) {
        let mut out = std::mem::take(&mut self.drawn);
        out.clear();
        for g in &self.groups {
            let look = sea_look(g.band.variant) as usize;
            for k in g.band.members() {
                let m = &g.all[k];
                if m.known {
                    self.show((g.kind, look), m, (g.size, g.alarm), view, &mut out);
                }
            }
        }
        for (s, m) in &self.strays {
            let look = (sea_kind(s.variant), sea_look(s.variant) as usize);
            self.show(look, m, (1.0, s.flees as u8 as f64), view, &mut out);
        }
        if let Some(from) = self.row {
            self.show_row(from, &mut out);
        }
        self.drawn = out;
    }

    fn show(
        &self,
        (kind, look): (Kind, usize),
        m: &Member,
        (size, alarm): (f64, f64),
        view: &View,
        out: &mut Vec<Placed>,
    ) {
        let size = size * (0.86 + 0.28 * m.own);
        if size <= 0.0 || !view.shows(m.at, 90.0 + 40.0 * size) {
            return;
        }
        let look = match kind {
            // (One after another as it gets dark. Pale ones by day where it's
            // deep: others look black there.)
            Kind::Jelly if self.glows(m.own) => look + 3,
            Kind::Jelly if m.at.y < SEA_LEVEL as f64 - 350.0 => 1 + look % 2,
            Kind::Octopus => (alarm > 0.35) as usize,
            _ => look,
        };
        if kind.swims().is_none() {
            self.dweller((kind, look), &m.dwells(), (self.age, alarm), size, out);
            return;
        }
        let pose = Pose {
            kind,
            look,
            at: m.at,
            rot: m.turned(kind),
            size,
            beat: m.beat,
            alarm,
            whole: m.at.distance(view.eye()) < TAILS,
        };
        self.swimmer(&pose, out);
    }

    /// One of `kind` in somebody's hand, at `at` and turned `rot`.
    pub fn in_hand(&self, kind: Kind, at: DVec3, rot: DQuat, size: f64) -> Vec<Placed> {
        let mut out = Vec::new();
        let beat = (0.9 * self.age).fract();
        if kind.swims().is_some() {
            let pose = Pose {
                kind,
                look: 0,
                at,
                rot,
                size,
                beat,
                alarm: 0.0,
                whole: true,
            };
            self.swimmer(&pose, &mut out);
        } else {
            let d = Dweller {
                at: at
                    - DVec3::Y
                        * if kind == Kind::Seahorse {
                            24.0 * size
                        } else {
                            0.0
                        },
                yaw: PI,
                own: 0.0,
                out: 0.0,
                way: DVec3::Y,
                beat,
                claws: 0.0,
                dug: 0.0,
            };
            self.dweller((kind, 0), &d, (self.age, 0.0), size, &mut out);
        }
        out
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
        let looks =
            (Kind::ALL.into_iter()).flat_map(|k| (0..models::looks(k)).map(move |l| (k, l)));
        for (n, (kind, look)) in looks.enumerate() {
            let at = from + DVec3::new((n % 6) as f64 * 75.0, -((n / 6) as f64) * 70.0, 0.0);
            if kind.swims().is_some() {
                let pose = Pose {
                    kind,
                    look,
                    at,
                    rot: DQuat::from_rotation_y(0.9),
                    size: 1.0,
                    beat: (0.4 * self.age).fract(),
                    alarm: 0.0,
                    whole: true,
                };
                self.swimmer(&pose, out);
            } else {
                let d = Dweller {
                    at,
                    yaw: 0.9 + TAU / 2.0,
                    own: 0.5,
                    out: 1.0,
                    way: DVec3::Y,
                    beat: 0.0,
                    claws: 0.0,
                    dug: 0.0,
                };
                self.dweller((kind, look), &d, (self.age, 0.0), 1.0, out);
            }
        }
    }
}

#[cfg(test)]
mod tests;
