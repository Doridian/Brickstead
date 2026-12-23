//! How animals look (§15): what they're made of (`models.rs`), and how they
//! hold themselves and move, from the little the server says: where each
//! is, which way it faces and what it's doing.
//!
//! Every kind is a few parts on joints. What it's doing gives how it should
//! hold itself (`Held`), which it eases into; walking, flapping and
//! breathing go on top of that, by how far it's gone and the time.

use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use glam::{DQuat, DVec3};
use superbrick_common::fauna::{Act, Bond, Info, News, Place, REACH, Species, told_every};
use superbrick_worldgen::SEA_LEVEL;

use superbrick_common::shape::Colour;

use crate::avatar::Model;
use crate::camera::Camera;
use crate::mesh::SectionMesh;
use crate::physics::Surface;
use crate::renderer::Placed;
use crate::sound::{BARK_EVERY, Sound};
use crate::terrain::Terrain;

mod models;

use models::{Gait, Role, Shape};

/// Shadows reach this far (units) from who casts them, and a bit more: those
/// just out of view are drawn as well.
const SHADOW: f64 = 60.0;
/// From so many times as far off as they're high they're drawn in one
/// piece: they're five to ten points high there, and their legs one or two.
const STIFF: f64 = 90.0;

/// Seconds an animal takes to be there when it comes into sight.
const GROW: f64 = 0.5;
/// How long (seconds) one that leaps after something is off the ground.
const LEAP: f64 = 0.55;
/// And one that strikes, about it; and how long a skunk takes to turn its
/// tail on somebody.
const BLOW: f64 = 0.6;
const TAIL_UP: f64 = 0.45;
/// Seconds from one of a crow's caws to the next.
const CAW_EVERY: f64 = 0.45;

trait Gaited {
    /// It moves in its own way in this, whatever its speed.
    fn has_its_own_gait(self) -> bool;
}

impl Gaited for Act {
    fn has_its_own_gait(self) -> bool {
        use Act::*;
        matches!(
            self,
            Pounce | Warn | Climb | Stalk | Roll | Bow | Shake | Strike | Stamp | Spray | Curl
        )
    }
}

/// How an animal holds itself: angles in radians, up and forward positive.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// How high its hips are, of standing.
    hips: f64,
    /// Its body, head and tail.
    pitch: f64,
    head: f64,
    turn: f64,
    tail: f64,
    /// Its front and back legs, from straight down.
    front: f64,
    back: f64,
    /// Its wings spread, or claws up, 0 to 1.
    open: f64,
    /// How far (units) it's sunk into the ground or the water.
    sink: f64,
    /// How far over on its back it is, 0 to 1.
    over: f64,
}

impl Held {
    fn ease(&mut self, to: Held, k: f64) {
        for (v, to) in [
            (&mut self.hips, to.hips),
            (&mut self.pitch, to.pitch),
            (&mut self.head, to.head),
            (&mut self.turn, to.turn),
            (&mut self.tail, to.tail),
            (&mut self.front, to.front),
            (&mut self.back, to.back),
            (&mut self.open, to.open),
            (&mut self.sink, to.sink),
            (&mut self.over, to.over),
        ] {
            *v += (to - *v) * k;
        }
    }
}

/// One look as it's drawn: where its parts are among the figures' meshes.
struct Rig {
    gait: Gait,
    first: usize,
    parts: Vec<(Role, DVec3)>,
    size: f64,
    hips: (f64, f64),
    leg: f64,
    /// How high its back is.
    back: f64,
    top: f64,
    /// The whole of it in one piece, standing and lying down, for far off.
    stiff: Option<[usize; 2]>,
}

/// What's in view, roughly: a cone round the picture.
#[derive(Clone, Copy, Debug)]
pub struct View {
    eye: DVec3,
    ahead: DVec3,
    /// Of half how wide it is.
    sin: f64,
    cos: f64,
}

impl View {
    pub fn new(camera: &Camera, aspect: f32) -> Self {
        let up = (0.5 * camera.fov_y as f64).tan();
        let corner = (up * (1.0 + aspect as f64 * aspect as f64).sqrt()).atan();
        Self {
            eye: camera.pos,
            ahead: camera.forward().as_dvec3().normalize_or(DVec3::NEG_Z),
            sin: corner.sin(),
            cos: corner.cos(),
        }
    }

    /// Whether any of what's within `r` of `at` may be in it.
    fn shows(&self, at: DVec3, r: f64) -> bool {
        // (The cone, moved back so that what touches it is in it.)
        let d = at - self.eye + self.ahead * (r / self.sin);
        d.dot(self.ahead) >= d.length() * self.cos
    }
}

struct Animal {
    info: Info,
    rig: usize,
    /// Where it's been told to be, where it was shown then, and how long
    /// it takes from there and has been at it (seconds): its place, which
    /// way it faces, and how far its nose is up.
    to: (DVec3, f64, f64),
    from: (DVec3, f64, f64),
    takes: f64,
    since: f64,
    act: Act,
    /// How long it's been at that.
    acting: f64,
    afloat: bool,
    /// As shown.
    at: DVec3,
    yaw: f64,
    lean: f64,
    speed: f64,
    climb: f64,
    turning: f64,
    held: Held,
    /// How far through its stride it is (turns), how wide that is, and how
    /// much of a gallop.
    phase: f64,
    stride: f64,
    gallop: f64,
    /// It goes head down.
    down: f64,
    age: f64,
    time: f64,
    /// How much of the sea's swell there is where it is, and when that was
    /// looked up; how high that has it now.
    share: (f64, f64),
    lift: f64,
}

#[derive(Default)]
pub struct Animals {
    rigs: Vec<Rig>,
    /// Which rig each species' first look has.
    first: HashMap<Species, usize>,
    all: HashMap<u16, Animal>,
    /// How long (seconds) coyotes are to be left to finish: one sound's a
    /// whole pack of them.
    chorus: f64,
    /// Sounds they've made, and where.
    heard: Vec<(Sound, DVec3)>,
    /// What skunks have let off: from where, and which way.
    puffs: Vec<(DVec3, DVec3)>,
    rng: u64,
    /// What was last to be drawn.
    drawn: Vec<Placed>,
}

/// Models of all of one of `species`, standing and lying down, of its parts'
/// meshes; without what's too small to be seen from as far off as they're
/// for. None for those that always move.
fn in_one_piece(species: Species, rig: &Rig, parts: &[SectionMesh]) -> Option<[SectionMesh; 2]> {
    let lies = match rig.gait {
        Gait::Beast => Act::Sleep,
        Gait::Bird => Act::Sit,
        _ => return None,
    };
    Some([Act::Idle, lies].map(|act| {
        let info = Info {
            id: 0,
            species,
            variant: 0,
            young: false,
            bond: Bond::Wild,
            name: None,
        };
        let mut a = Animal::new(info, 0, &Place::new(DVec3::ZERO, 0.0, 0.0, act, false));
        a.age = 2.0 * GROW;
        a.held = a.hold(rig);
        let mut placed = Vec::new();
        a.pose(rig, &mut placed);
        let mut all = Model::default();
        for (part, at, size, turn) in placed {
            for q in &parts[part - rig.first].free {
                let corners = q.corners.map(|c| {
                    let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                    let c = DVec3::from_array(c) * (size * crate::avatar::SCALE) as f64;
                    (at + turn * c).as_vec3()
                });
                let (lo, hi) = (corners.into_iter())
                    .fold((corners[0], corners[0]), |(lo, hi), c| {
                        (lo.min(c), hi.max(c))
                    });
                if (hi - lo).max_element() as f64 > 0.05 * rig.top {
                    all.quad(corners, Colour(q.colour_edges as _));
                }
            }
        }
        all.0
    }))
}

fn wrapped(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Animals {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize) -> (Self, Vec<SectionMesh>) {
        let mut all = Self {
            rng: 0x9e37_79b9_7f4a_7c15,
            ..Self::default()
        };
        let mut meshes = Vec::new();
        for species in Species::ALL {
            all.first.insert(species, all.rigs.len());
            for look in 0..models::looks(species) {
                let Shape {
                    gait,
                    parts,
                    size,
                    hips,
                    leg,
                    top,
                } = models::shape(species, look as u8);
                // (Bodies stand as modelled: their highest corner's it.)
                let back = models::height(&parts[0].2);
                all.rigs.push(Rig {
                    gait,
                    first: first + meshes.len(),
                    parts: parts.iter().map(|p| (p.0, p.1)).collect(),
                    size,
                    hips,
                    leg,
                    back,
                    top,
                    stiff: None,
                });
                let own = meshes.len();
                meshes.extend(parts.into_iter().map(|p| p.2.0));
                let rig = all.rigs.last_mut().expect("just made");
                if let Some([up, down]) = in_one_piece(species, rig, &meshes[own..]) {
                    rig.stiff = Some([first + meshes.len(), first + meshes.len() + 1]);
                    meshes.extend([up, down]);
                }
            }
        }
        (all, meshes)
    }

    fn chance(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Dev aid: one of every look of the `kinds` (of `Species::ALL`), in rows
    /// from `at` on, all at `act` (SUPERBRICK_ZOO=act, from 0).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn zoo(&mut self, at: DVec3, act: u8, kinds: std::ops::Range<usize>, lean: f64) {
        let (mut here, mut moves) = (Vec::new(), Vec::new());
        let mut p = DVec3::ZERO;
        for &species in Species::ALL.get(kinds).unwrap_or(&Species::ALL) {
            let young = !matches!(species.called(0, true), n if n == species.called(0, false));
            for v in 0..species.variants().len() + young as usize {
                let young = v == species.variants().len();
                let id = 60_000 + here.len() as u16;
                here.push(Info {
                    id,
                    species,
                    variant: if young { 0 } else { v as u8 },
                    young,
                    bond: Bond::Wild,
                    name: None,
                });
                let wide = species.traits().long * 1.6 + 9.0;
                if p.x + wide > 330.0 {
                    p = DVec3::new(0.0, 0.0, p.z + 62.0);
                }
                p.x += wide;
                let fly = act == 12
                    || !matches!(
                        self.rigs[self.first[&species]].gait,
                        Gait::Beast | Gait::Bird | Gait::Crab
                    );
                let to = at + p + DVec3::Y * if fly { 16.0 } else { 0.0 };
                p.x += wide;
                let act = Act::ALL[act as usize % Act::ALL.len()];
                moves.push((id, Place::new(to, 2.6, lean, act, false)));
            }
        }
        self.told(News::come(here), moves, at);
    }

    pub fn clear(&mut self) {
        self.all.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// What the server says of them, to somebody at `eye`: what's new, and
    /// where those that moved are now.
    pub fn told(&mut self, news: News, moves: Vec<(u16, Place)>, eye: DVec3) {
        for id in &news.gone {
            self.all.remove(id);
        }
        let crowd = news.crowd();
        let rigs = |i: &Info| self.first[&i.species] + models::look(i.species, i.variant, i.young);
        let mut new: HashMap<u16, Info> = news.here.into_iter().map(|i| (i.id, i)).collect();
        for (id, to) in moves {
            let to_now = (to.at(), to.facing(), to.lean());
            let info = new.remove(&id);
            match self.all.get_mut(&id) {
                Some(a) => {
                    if let Some(info) = info {
                        a.rig = rigs(&info);
                        a.info = info;
                    }
                    if to.act != a.act {
                        // (Into the sea, that was.)
                        if a.info.species == Species::Gull && a.act == Act::Pounce {
                            self.heard.push((Sound::GullDive, a.at));
                        }
                        (a.act, a.acting) = (to.act, 0.0);
                    }
                    a.afloat = to.afloat;
                    a.heads_for(to_now, eye, crowd);
                }
                None => {
                    let Some(info) = info else { continue };
                    let rig = rigs(&info);
                    self.all.insert(id, Animal::new(info, rig, &to));
                }
            }
        }
    }

    /// `dt` seconds on. Those in the sea ride its swell.
    pub fn step(&mut self, dt: f64, eye: DVec3, terrain: Option<&Terrain>) {
        let sea: Option<(&Terrain, &Surface)> =
            terrain.and_then(|t| Some((t, t.surface.as_ref()?)));
        // (Sounds: one animal a frame has a chance to.)
        let who = (self.chance() * self.all.len() as f64) as usize;
        let odds = self.chance() / dt.max(1e-3) / self.all.len().max(1) as f64;
        let mut heard = Vec::new();
        for (k, a) in self.all.values_mut().enumerate() {
            let rig = &self.rigs[a.rig];
            a.step(dt, rig, eye, sea);
            let near = a.at.distance(eye) < 3500.0;
            if near && (a.acting == 0.0 || k == who) {
                heard.extend(a.sound(odds).map(|s| (s, a.at)));
            }
            let was = a.acting;
            a.acting += dt;
            if a.act == Act::Spray && was < TAIL_UP && a.acting >= TAIL_UP && near {
                let back = DVec3::new(a.yaw.sin(), 0.0, a.yaw.cos());
                self.puffs.push((a.at + back * 9.0 + DVec3::Y * 9.0, back));
            }
        }
        self.chorus -= dt;
        for h in heard {
            if h.0 == Sound::Coyote {
                if self.chorus > 0.0 {
                    continue;
                }
                self.chorus = 6.0;
            }
            self.heard.push(h);
        }
    }

    pub fn take_heard(&mut self) -> Vec<(Sound, DVec3)> {
        std::mem::take(&mut self.heard)
    }

    pub fn take_puffs(&mut self) -> Vec<(DVec3, DVec3)> {
        std::mem::take(&mut self.puffs)
    }

    /// Their parts, to be drawn: of those `view` shows that aren't too small
    /// to see.
    pub fn placed(&mut self, view: &View) -> impl Iterator<Item = Placed> {
        self.drawn.clear();
        for a in self.all.values() {
            let rig = &self.rigs[a.rig];
            let far = a.at.distance_squared(view.eye);
            let small = |per: f64| far > (per * (rig.top + 4.0)).powi(2);
            // (In the hive, a squirrel in its nest, a rabbit down its hole.)
            let hidden = a.act == Act::Hide
                && match a.info.species {
                    Species::Bee => a.acting > 0.4,
                    Species::Rabbit => a.acting > 0.35,
                    s => s == Species::Squirrel,
                };
            if hidden || small(500.0) || !view.shows(a.at, SHADOW + 3.0 * rig.top) {
                continue;
            }
            match rig.stiff.filter(|_| small(STIFF)).and_then(|s| a.stiff(s)) {
                Some(one) => self.drawn.push(one),
                None => a.pose(rig, &mut self.drawn),
            }
        }
        self.drawn.iter().copied()
    }

    /// The nearest one looked at from `eye` along `dir`, within reach.
    pub fn aimed(&self, eye: DVec3, dir: DVec3, within: f64) -> Option<u16> {
        self.all
            .values()
            .filter(|a| a.info.species.eats() || a.info.bond == Bond::Yours)
            .filter_map(|a| {
                let t = a.info.species.traits();
                let small = if a.info.young { 0.6 } else { 1.0 };
                let mid = a.at + DVec3::Y * 0.5 * t.tall * small;
                // (Small ones are given a little room.)
                let r = 0.6 * t.tall.max(t.long) * small + 5.0;
                let d = mid - eye;
                let along = d.dot(dir);
                let off = (d - dir * along).length();
                let near = d.length() < REACH.min(within + r) && along > 0.0;
                (near && off < r).then_some((a.info.id, along))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|a| a.0)
    }

    /// Tags: over the one aimed at, what it is and what E does; and pets'
    /// names, near by.
    pub fn labels(&self, aimed: Option<u16>, eye: DVec3) -> Vec<(DVec3, String)> {
        let mut out = Vec::new();
        for a in self.all.values() {
            let i = &a.info;
            let called = i
                .name
                .as_deref()
                .unwrap_or(i.species.called(i.variant, i.young));
            let over = a.at + DVec3::Y * (self.rigs[a.rig].top * a.size() + 12.0);
            if aimed == Some(i.id) {
                let hint = match i.bond {
                    Bond::Yours => " (E: stay or come)",
                    Bond::Theirs => "",
                    Bond::Wild => " (E: feed)",
                };
                out.push((over, format!("{called}{hint}")));
            } else if i.name.is_some() && a.at.distance(eye) < 1500.0 {
                out.push((over, called.to_string()));
            }
        }
        out
    }
}

impl Animal {
    fn new(info: Info, rig: usize, place: &Place) -> Self {
        let seed = info.id as f64 * 0.618;
        let to = (place.at(), place.facing(), place.lean());
        Self {
            info,
            rig,
            to,
            from: to,
            takes: 0.1,
            since: 0.0,
            act: place.act,
            acting: 10.0,
            afloat: place.afloat,
            at: to.0,
            yaw: to.1,
            lean: to.2,
            speed: 0.0,
            climb: 0.0,
            turning: 0.0,
            held: Held {
                hips: 1.0,
                ..Held::default()
            },
            phase: seed.fract(),
            stride: 0.0,
            gallop: 0.0,
            down: 0.0,
            age: 0.0,
            time: 10.0 * seed.fract(),
            share: (0.0, -1.0),
            lift: 0.0,
        }
    }

    /// It's said to be at `to` (its place, which way it faces and how far
    /// its nose is up), and goes there from where it's shown.
    fn heads_for(&mut self, to: (DVec3, f64, f64), eye: DVec3, crowd: f64) {
        // It takes as long as it'll be until the next word, and a bit for
        // that to be late. (The server goes by where it last heard the
        // player was: rather too long than too short.)
        let far = to.0.distance(eye) + 80.0;
        self.takes = 0.1 * told_every(far, crowd) as f64 * 1.2;
        self.from = (self.at - DVec3::Y * self.lift, self.yaw, self.lean);
        self.to = (to.0, self.yaw + wrapped(to.1 - self.yaw), to.2);
        self.since = 0.0;
        if to.0.distance(self.from.0) > 400.0 {
            self.from = self.to;
        }
    }

    fn size(&self) -> f64 {
        self.info.species.size(self.info.young)
    }

    /// What's heard of it: when it starts something, or now and then
    /// (`odds`, smaller the likelier).
    fn sound(&self, odds: f64) -> Option<Sound> {
        let new = self.acting == 0.0;
        let often = |every: f64| odds < 1.0 / every;
        match self.info.species {
            Species::Wolf if new && self.act == Act::Howl => Some(Sound::Howl),
            Species::Coyote if new && self.act == Act::Howl => Some(Sound::Coyote),
            Species::Crow if new && self.act == Act::Bark => Some(Sound::Crow),
            Species::Gull if new => match self.act {
                Act::Bark => Some(Sound::GullLong),
                Act::Flee | Act::Warn => Some(Sound::GullAlarm),
                Act::Fly => Some(Sound::GullFlap),
                _ => None,
            },
            Species::Fox if new && self.act == Act::Bark => Some(Sound::Bark),
            _ if new && self.act == Act::Strike => Some(Sound::PawHit),
            Species::Bear if new && self.act == Act::Warn => Some(Sound::Growl),
            Species::Bear if new && self.act == Act::Charge => Some(Sound::BearRoar),
            Species::Lion if new && matches!(self.act, Act::Howl | Act::Charge) => {
                Some(Sound::LionRoar)
            }
            Species::Tiger if new && matches!(self.act, Act::Warn | Act::Charge) => {
                Some(Sound::TigerRoar)
            }
            Species::Lion if new && self.act == Act::Warn => Some(Sound::BigCat),
            Species::Deer if new && matches!(self.act, Act::Warn | Act::Charge) => {
                Some(Sound::Stag)
            }
            _ if new && self.act == Act::Charge => Some(Sound::Growl),
            Species::Skunk if new && self.act == Act::Stamp => Some(Sound::SkunkStamp),
            Species::Skunk if new && self.act == Act::Spray => Some(Sound::SkunkSpray),
            Species::Rabbit if new && self.act == Act::Stamp => Some(Sound::RabbitThump),
            Species::Duck if self.info.young => often(9.0).then_some(Sound::Duckling),
            Species::Duck => often(24.0).then_some(Sound::Quack),
            _ if self.act == Act::Sleep => None,
            Species::Gull if self.act == Act::Fly => often(22.0).then_some(Sound::Gull),
            Species::Gull => often(30.0).then_some(Sound::GullMutter),
            Species::Songbird => often(25.0).then_some(Sound::Songbird),
            Species::Parrot => often(25.0).then_some(Sound::Parrot),
            Species::Cat => often(35.0).then_some(Sound::Cat),
            // (Mostly they're quiet.)
            Species::Cougar => often(90.0).then_some(Sound::Cougar),
            Species::Cheetah => often(45.0).then_some(Sound::Cheetah),
            Species::SnowLeopard => often(80.0).then_some(Sound::SnowLeopard),
            s if s.big_cat() => often(90.0).then_some(Sound::BigCat),
            Species::Hedgehog => often(18.0).then_some(Sound::Hedgehog),
            Species::Deer => often(50.0).then_some(Sound::Deer),
            Species::Raccoon => often(35.0).then_some(Sound::Raccoon),
            Species::Squirrel => often(30.0).then_some(Sound::Squirrel),
            Species::Bee => often(5.0).then_some(Sound::Bee),
            _ => None,
        }
    }

    fn step(&mut self, dt: f64, rig: &Rig, eye: DVec3, sea: Option<(&Terrain, &Surface)>) {
        self.time += dt;
        self.age += dt;
        self.since += dt;
        let k = (self.since / self.takes).min(1.0);
        let was = self.at - DVec3::Y * self.lift;
        let at = self.from.0.lerp(self.to.0, k);
        let yaw = self.from.1 + (self.to.1 - self.from.1) * k;
        let ease = |rate: f64| 1.0 - (-dt * rate).exp();
        if dt > 0.0 {
            let moved = at - was;
            let flat = moved.with_y(0.0).length();
            self.speed += (flat / dt - self.speed) * ease(9.0);
            self.climb += (moved.y / dt - self.climb) * ease(6.0);
            self.turning += (wrapped(yaw - self.yaw) / dt - self.turning) * ease(5.0);
            let gone = if self.act == Act::Climb {
                moved.length()
            } else {
                flat
            };
            self.pace(rig, gone, ease(8.0));
        }
        self.yaw = yaw;
        self.lean = self.from.2 + (self.to.2 - self.from.2) * k;
        // The swell under it: how much of it there is there changes only
        // slowly, and is dear to look up.
        self.lift = 0.0;
        let level = SEA_LEVEL as f64;
        if self.afloat
            && (level - 200.0..level + 3.0).contains(&at.y)
            && at.distance_squared(eye) < 3500.0 * 3500.0
            && let Some((terrain, surface)) = sea
        {
            if self.time > self.share.1 {
                let share = surface.part(terrain, at.x, at.z);
                // Not all in one frame, next time.
                self.share = (share, self.time + 0.5 + 0.05 * (self.info.id % 8) as f64);
            }
            self.lift = self.share.0 * surface.sea.height(at.x, at.z, surface.secs);
        } else {
            self.share.1 = 0.0;
        }
        self.at = at + DVec3::Y * self.lift;
        let to = self.hold(rig);
        let quick = match self.act {
            Act::Pounce | Act::Fly | Act::Roll | Act::Strike | Act::Stamp => 14.0,
            _ => 6.5,
        };
        self.held.ease(to, ease(quick));
    }

    /// `gone` units on: how far through its stride it is.
    fn pace(&mut self, rig: &Rig, gone: f64, ease: f64) {
        let t = self.info.species.traits();
        let mut fast = ((self.speed - 1.7 * t.walk) / (0.5 * t.run)).clamp(0.0, 1.0);
        if self.info.species == Species::Rabbit {
            // It hops, however slowly.
            fast = 1.0;
        }
        self.gallop += (fast - self.gallop) * ease;
        let leg = rig.leg * rig.size * self.size();
        // Two steps, longer the faster it goes.
        let one = match rig.gait {
            Gait::Beast => leg * (2.3 + 3.2 * self.gallop) + 0.05 * self.speed,
            Gait::Bird => 2.6 * leg + 2.0,
            Gait::Crab => 7.0,
            _ => 20.0,
        };
        self.phase = (self.phase + gone / one.max(1.0)).fract();
        // (It walks a good deal slower than it flies.)
        let walk = if self.info.species == Species::Gull {
            50.0
        } else {
            t.walk
        };
        let wide = (self.speed / (0.45 * walk).max(8.0)).min(1.0);
        self.stride += (wide - self.stride) * ease;
        let down = if self.act == Act::Climb && self.climb < -4.0 {
            1.0
        } else if self.climb > 4.0 || self.act != Act::Climb {
            0.0
        } else {
            self.down.round()
        };
        self.down += (down - self.down) * ease;
    }

    /// How it should hold itself, doing what it does.
    fn hold(&self, rig: &Rig) -> Held {
        let t = self.time;
        let slow = |every: f64| (t * TAU / every).sin();
        // Looking about: a glance now one way, now the other.
        let glance = (0.9 * (t * 0.7).sin() + 0.5 * (t * 1.9).sin()).clamp(-0.8, 0.8);
        let glance = if glance.abs() < 0.45 { 0.0 } else { glance };
        let stand = Held {
            hips: 1.0,
            turn: 0.35 * glance * (1.0 - self.stride),
            ..Held::default()
        };
        match rig.gait {
            Gait::Beast => self.hold_beast(rig, stand, glance, &slow),
            Gait::Bird => self.hold_bird(rig, stand, glance, &slow),
            Gait::Crab => Held {
                open: match self.act {
                    Act::Warn => 1.0,
                    Act::Forage | Act::Eat => 0.35 + 0.3 * slow(0.7),
                    _ => 0.15,
                },
                sink: if self.act == Act::Hide { 9.0 } else { 0.0 },
                ..stand
            },
            _ => stand,
        }
    }

    fn hold_beast(&self, rig: &Rig, stand: Held, glance: f64, slow: &dyn Fn(f64) -> f64) -> Held {
        let species = self.info.species;
        let between = (rig.hips.1 - rig.hips.0).max(1.0);
        // Its hips down to `low` of standing, and its front feet still on
        // the ground.
        let sit = |low: f64| Held {
            hips: low,
            pitch: ((1.0 - low) * rig.leg / between).clamp(-1.0, 1.0).asin(),
            back: low.clamp(0.0, 1.0).acos(),
            // (Its legs lie on the ground, not half in it.)
            sink: -0.12 * rig.leg,
            ..stand
        };
        // How far down its head has to go to be at the ground.
        let reach = match species {
            Species::Deer => -1.95,
            Species::Bear => -0.75,
            s if s.big_cat() => -0.9,
            Species::Wolf | Species::Coyote => -0.95,
            Species::Squirrel | Species::Hedgehog => -0.4,
            Species::Rabbit => -0.55,
            _ => -0.8,
        };
        // Tails: down at ease on most, up on a cat.
        let at_ease = match species {
            Species::Cat => 0.35,
            Species::Squirrel | Species::Bear | Species::Rabbit | Species::Hedgehog => 0.0,
            Species::Skunk => 0.35,
            Species::Deer => -0.5,
            Species::Wolf | Species::Coyote => -0.95,
            // Hanging, the end curled up.
            s if s.big_cat() => -0.75,
            _ => -0.6,
        };
        let stand = Held {
            tail: at_ease,
            ..stand
        };
        let sit = |low: f64| Held {
            tail: match species {
                Species::Squirrel => 0.45,
                _ => 0.1 - 0.2 * low,
            },
            ..sit(low)
        };
        // Running: stretched out, tail behind.
        if self.stride > 0.5 && !self.act.has_its_own_gait() {
            return Held {
                head: match species {
                    // Antlers first.
                    Species::Deer if self.act == Act::Charge => -0.95,
                    Species::Deer => -0.35 * self.gallop - 0.1,
                    _ if self.act == Act::Charge => -0.3,
                    _ => -0.1,
                },
                turn: 0.0,
                tail: match (self.act, species) {
                    // A deer's white flag goes up: danger! Others tuck
                    // theirs in.
                    (Act::Flee, Species::Deer) => 1.1,
                    // (A cheetah steers with its.)
                    (_, Species::Cheetah) => -0.1 + 0.25 * slow(0.6),
                    (Act::Flee, _) => at_ease - 0.35,
                    _ => at_ease * (1.0 - 0.8 * self.gallop),
                },
                ..stand
            };
        }
        let ball = Held {
            // Down on its belly, its head tucked right in: only spines to be
            // seen.
            hips: 0.12,
            front: 1.45,
            back: 1.45,
            head: -3.0,
            sink: -0.15 * rig.leg,
            turn: 0.0,
            tail: 0.0,
            ..stand
        };
        match self.act {
            Act::Curl => ball,
            Act::Sleep if species == Species::Hedgehog => ball,
            Act::Strike => {
                // Up, and down on them with a paw; or a toss of the head.
                let p = (self.acting / BLOW).clamp(0.0, 1.0);
                let k = (p * PI).sin();
                if species == Species::Deer {
                    Held {
                        head: -1.2 + 1.5 * p,
                        turn: 0.3 * k,
                        ..stand
                    }
                } else {
                    Held {
                        pitch: 0.75 * k,
                        front: 1.5 * k - 0.4 * p,
                        head: -0.3 - 0.3 * k,
                        turn: 0.0,
                        tail: at_ease + 0.5,
                        ..stand
                    }
                }
            }
            Act::Charge => Held {
                head: -0.3,
                turn: 0.0,
                tail: at_ease + 0.5,
                ..stand
            },
            Act::Stamp => {
                let up = slow(0.33).max(0.0);
                let hind = species == Species::Rabbit;
                Held {
                    front: if hind { 0.0 } else { 0.55 * up },
                    back: if hind { 0.6 * up } else { 0.0 },
                    head: 0.12,
                    turn: 0.0,
                    tail: at_ease + 0.7,
                    ..stand
                }
            }
            Act::Spray => Held {
                // Tail straight up, looking round at them.
                pitch: -0.12,
                front: 0.7,
                head: 0.1,
                turn: 0.9,
                tail: 1.45,
                ..stand
            },
            Act::Idle => Held {
                head: 0.04 * slow(3.0),
                ..stand
            },
            Act::Alert => Held {
                head: 0.18,
                turn: 0.5 * glance,
                tail: at_ease + 0.25,
                ..stand
            },
            Act::Forage => Held {
                // Down, nibbling, and now and then along the ground.
                head: reach + 0.07 * slow(0.55),
                turn: 0.25 * slow(4.7),
                pitch: if species == Species::Deer { -0.06 } else { 0.0 },
                ..stand
            },
            Act::Eat => Held {
                head: 0.35 * reach + 0.1 * slow(0.4),
                turn: 0.0,
                tail: at_ease + 0.3 + 0.12 * slow(0.6),
                ..stand
            },
            Act::Sit if species == Species::Squirrel => Held {
                // Upright, with something between its paws.
                pitch: 0.95,
                front: 1.35 + 0.1 * slow(0.3),
                head: -0.75 + 0.06 * slow(0.3),
                back: 1.2,
                hips: 0.5,
                tail: 0.75,
                ..stand
            },
            Act::Sit if species == Species::Deer => Held {
                hips: 0.34,
                front: 1.25,
                back: 1.2,
                turn: 0.5 * glance,
                ..stand
            },
            Act::Sit if species == Species::Rabbit => Held {
                // A loaf of it, on all fours.
                hips: 0.75,
                front: 0.7,
                back: 0.7,
                sink: -0.3 * rig.leg,
                turn: 0.5 * glance,
                ..stand
            },
            Act::Sit => Held {
                head: -0.35,
                turn: 0.6 * glance,
                ..sit(0.3)
            },
            Act::Wash => match species {
                Species::Raccoon => Held {
                    // Its paws in the water.
                    head: -0.55,
                    front: 0.35 + 0.3 * slow(0.5),
                    pitch: -0.12,
                    ..stand
                },
                // Licking a side.
                _ => Held {
                    head: -0.75 + 0.18 * slow(0.6),
                    turn: 0.95,
                    ..sit(0.3)
                },
            },
            Act::Sleep => Held {
                hips: if species == Species::Deer { 0.32 } else { 0.4 },
                front: 1.3,
                back: 1.25,
                head: 0.55 * reach.max(-1.1) + 0.03 * slow(4.0),
                turn: 0.75,
                tail: at_ease * 0.5,
                ..stand
            },
            Act::Rear => Held {
                pitch: 1.18 + 0.03 * slow(2.5),
                front: 0.55,
                head: -0.95,
                turn: 0.5 * glance,
                back: 0.12,
                ..stand
            },
            Act::Stalk => Held {
                // Flat to the ground, eyes ahead, its tail straight out.
                hips: 0.6,
                front: 0.95,
                back: 0.95,
                head: -0.12,
                tail: -0.2 + 0.1 * slow(0.8),
                turn: 0.0,
                ..stand
            },
            Act::Flee => Held {
                tail: if species == Species::Deer { 1.1 } else { -1.0 },
                ..stand
            },
            Act::Bow => {
                // Its chest down on its front legs, its rump up.
                let pitch: f64 = -0.42;
                let low = rig.leg + between * pitch.sin();
                Held {
                    pitch,
                    front: (low / rig.leg).clamp(0.1, 1.0).acos(),
                    back: -0.12,
                    head: 0.55,
                    turn: 0.0,
                    tail: 0.75,
                    ..stand
                }
            }
            Act::Roll => Held {
                over: 1.0,
                front: 0.55,
                back: -0.45,
                // (Chin to its chest, off the ground.)
                head: -0.95 + 0.15 * slow(0.9),
                turn: 0.4 * slow(1.3),
                tail: 0.0,
                ..stand
            },
            Act::Swat if species == Species::Bear => Held {
                // Up to its wrists in the river, eyes on the fish.
                pitch: -0.14,
                head: -0.5 + 0.08 * slow(1.1),
                turn: 0.2 * slow(1.7),
                ..stand
            },
            Act::Swat => Held {
                head: -0.45 + 0.1 * slow(0.6),
                turn: -0.15,
                tail: 0.3 * slow(0.9),
                ..sit(0.6)
            },
            Act::Drink => Held {
                // Down to the water, and hardly moving but for its tongue.
                head: 1.12 * reach + 0.025 * slow(0.35),
                pitch: if species == Species::Deer {
                    -0.14
                } else {
                    -0.1
                },
                front: 0.12,
                turn: 0.0,
                ..stand
            },
            Act::Huddle if species == Species::Deer => Held {
                hips: 0.34,
                front: 1.25,
                back: 1.2,
                head: -0.75 + 0.02 * slow(2.2),
                turn: 0.0,
                tail: -1.0,
                ..stand
            },
            Act::Huddle => Held {
                // Hunched up, nose to its chest.
                head: -0.7 + 0.02 * slow(0.25),
                turn: 0.0,
                tail: -0.1,
                ..sit(0.42)
            },
            Act::Shake => Held {
                head: -0.25,
                tail: at_ease + 0.4,
                ..stand
            },
            Act::Warn => Held {
                head: if species == Species::Bear {
                    -0.25
                } else {
                    -0.4
                } + 0.07 * slow(0.5),
                pitch: -0.07,
                tail: at_ease + 0.7,
                turn: 0.12 * slow(1.1),
                ..stand
            },
            Act::Bark => {
                // Its head thrown up at each of three yaps (`Sound::Bark`).
                let k = (self.acting / BARK_EVERY).fract();
                let yap = if self.acting < 3.0 * BARK_EVERY {
                    (1.0 - k / 0.7).max(0.0)
                } else {
                    0.0
                };
                Held {
                    head: -0.3 + 0.42 * yap,
                    turn: 0.0,
                    ..sit(0.3)
                }
            }
            Act::Howl => Held {
                head: 0.62 + 0.05 * slow(1.7),
                turn: 0.0,
                ..sit(0.3)
            },
            Act::Pounce => {
                let p = (self.acting / LEAP).clamp(0.0, 1.0);
                Held {
                    pitch: 0.75 * (1.0 - 2.0 * p),
                    head: -0.5 * p,
                    front: 0.9,
                    back: -0.9 + 1.4 * p,
                    tail: 0.3,
                    ..stand
                }
            }
            Act::Climb => Held {
                front: 0.35,
                back: -0.35,
                hips: 0.75,
                tail: 0.0,
                turn: 0.0,
                ..stand
            },
            _ => stand,
        }
    }

    fn hold_bird(&self, rig: &Rig, stand: Held, glance: f64, slow: &dyn Fn(f64) -> f64) -> Held {
        let _ = rig;
        let species = self.info.species;
        // How upright it sits.
        let up = match species {
            Species::Parrot => 0.75,
            Species::Songbird => 0.4,
            Species::Crow => 0.3,
            Species::Gull => 0.1,
            _ => 0.0,
        };
        let stand = Held {
            pitch: up,
            head: -up,
            turn: 0.9 * glance * (1.0 - self.stride),
            ..stand
        };
        let float = match species {
            _ if !self.afloat => 0.0,
            Species::Gull => 4.6,
            _ => 3.2,
        };
        let held = match self.act {
            // Down after a fish, wings half shut.
            Act::Pounce => Held {
                pitch: -0.85,
                head: 0.25,
                turn: 0.0,
                open: 0.45,
                front: -1.3,
                back: -1.3,
                ..stand
            },
            // Off with what I've found! Or with you.
            Act::Warn => Held {
                pitch: up - 0.2,
                head: 0.15,
                turn: 0.0,
                open: 0.6,
                ..stand
            },
            // Treading, and watching what comes up.
            Act::Stamp => Held {
                pitch: up - 0.2,
                head: -0.45,
                turn: 0.0,
                ..stand
            },
            Act::Fly | Act::Flee => Held {
                pitch: 0.08,
                head: -0.05,
                turn: 0.0,
                open: 1.0,
                front: -1.3,
                back: -1.3,
                ..stand
            },
            Act::Forage | Act::Eat => {
                // A few pecks, then up for a look.
                let peck = (self.time * 1.1).fract();
                let k = if peck < 0.65 {
                    0.75 + 0.25 * slow(0.28)
                } else {
                    0.0
                };
                Held {
                    pitch: up - (0.55 + up) * k,
                    head: -up - 0.6 * k,
                    turn: 0.0,
                    ..stand
                }
            }
            // Up on end, only the tail showing.
            Act::Dabble => Held {
                pitch: -1.35 + 0.08 * slow(0.9),
                head: -0.3,
                turn: 0.0,
                sink: 1.5,
                ..stand
            },
            Act::Wash => Held {
                head: -up - 0.45 + 0.15 * slow(0.5),
                turn: 2.0,
                open: 0.12 + 0.08 * slow(0.5),
                ..stand
            },
            Act::Sleep => Held {
                // Beak in its feathers.
                turn: 2.5,
                head: -up - 0.35,
                sink: if self.afloat { 0.0 } else { 0.6 * rig.leg },
                ..stand
            },
            Act::Sit => Held {
                sink: if self.afloat { 0.0 } else { 0.75 * rig.leg },
                ..stand
            },
            Act::Huddle => Held {
                // Its head in its shoulders, all puffed up.
                sink: 0.6 * rig.leg,
                head: -up - 0.5,
                turn: 0.0,
                open: 0.1,
                ..stand
            },
            Act::Shake => Held {
                open: 0.3 + 0.2 * slow(0.12),
                ..stand
            },
            Act::Bark => {
                // Bowing with every caw, its wings a little out.
                let k = (self.acting / CAW_EVERY).fract();
                let caw = if self.acting < 3.0 * CAW_EVERY {
                    (1.0 - k / 0.75).max(0.0)
                } else {
                    0.0
                };
                Held {
                    pitch: up - 0.6 * caw,
                    head: -up + 0.75 * caw,
                    turn: 0.0,
                    open: 0.22 * caw,
                    ..stand
                }
            }
            Act::Alert => Held {
                pitch: up + 0.12,
                ..stand
            },
            _ => stand,
        };
        Held {
            sink: held.sink + float,
            ..held
        }
    }

    /// All of it as one of the `models`, if it's doing what those show.
    fn stiff(&self, models: [usize; 2]) -> Option<Placed> {
        let h = &self.held;
        let odd = self.flies() || matches!(self.act, Act::Climb | Act::Dabble | Act::Rear);
        if odd || h.over > 0.1 {
            return None;
        }
        // (Birds sink where they sit.)
        let lies = h.hips < 0.6 || (!self.afloat && h.sink > 0.5);
        let grown = (self.age / GROW).clamp(0.05, 1.0);
        let size = self.size() * grown;
        let turn = DQuat::from_rotation_y(self.yaw) * DQuat::from_rotation_x(self.lean);
        let sunk = if self.afloat { h.sink * size } else { 0.0 };
        let at = self.at - DVec3::Y * sunk;
        let at = at - turn * DVec3::splat(crate::avatar::MIDDLE_AT) * size;
        Some((models[lies as usize], at, size as f32, turn))
    }

    /// Where its parts are now, added to `out`.
    fn pose(&self, rig: &Rig, out: &mut Vec<Placed>) {
        let x = DQuat::from_rotation_x;
        let y = DQuat::from_rotation_y;
        let z = DQuat::from_rotation_z;
        let h = &self.held;
        let grown = (self.age / GROW).min(1.0);
        let size = rig.size * self.size() * (grown * (2.0 - grown)).max(0.05);
        let t = self.time;
        let step = |off: f64| ((self.phase + off) * TAU).sin();
        let flies = self.flies();

        // The whole of it: which way it faces, and its body about its hips.
        let mut root = y(self.yaw) * x(self.lean);
        // On a slope its legs stay nearly upright, unless it's lying down.
        // Its feet would be off the ground so: it's that much lower.
        let upright = 0.75 * self.lean * ((h.hips - 0.4) / 0.5).clamp(0.0, 1.0);
        let mut lift = -h.sink;
        let (mut pitch, mut roll, mut sway) = (h.pitch, 0.0, 0.0);
        let hips = match rig.gait {
            Gait::Beast => DVec3::new(0.0, rig.leg, rig.hips.1),
            Gait::Bird => DVec3::new(0.0, rig.leg + 3.0, 0.0),
            _ => DVec3::ZERO,
        };
        match rig.gait {
            Gait::Beast => {
                lift += rig.leg * (h.hips - 1.0);
                lift -= rig.leg * (1.0 - upright.cos());
                let g = self.gallop * self.stride;
                // Up and down with its steps; rocking at a gallop.
                lift += self.stride * rig.leg * (0.03 * step(0.0).abs() + 0.16 * g * step(0.1));
                pitch += 0.16 * g * step(0.35);
                roll += 0.025 * self.stride * (1.0 - g) * step(0.0);
                if self.info.species == Species::Rabbit {
                    lift += 0.9 * rig.leg * self.stride * step(0.0).abs();
                    if self.act == Act::Hide {
                        lift -= 5.0 * rig.leg * (self.acting / 0.35).min(1.0);
                    }
                }
                if self.act == Act::Pounce {
                    let p = (self.acting / LEAP).clamp(0.0, 1.0);
                    lift += 4.0 * p * (1.0 - p) * 1.6 * rig.leg;
                }
                if self.act == Act::Climb {
                    root = root * z(PI * self.down) * x(FRAC_PI_2);
                }
                // Over on its back, from side to side; lower, being only
                // as high as it's thick.
                roll += h.over * (PI + 0.35 * (t * 5.0).sin());
                lift -= h.over * (1.8 * rig.leg - rig.back);
                if self.act == Act::Shake {
                    roll += 0.22 * (t * 34.0).sin();
                }
                // Breathing, asleep above all.
                lift += 0.012 * rig.leg * (t * 1.6).sin();
            }
            Gait::Bird => {
                if flies {
                    roll = (0.35 * self.turning).clamp(-0.7, 0.7);
                    lift += 0.4 * (t * self.flaps() * TAU).cos();
                } else if self.info.species.swims() {
                    // A waddle, or a paddle.
                    let wide = match self.info.species {
                        _ if self.afloat => 0.03,
                        Species::Gull => 0.05,
                        _ => 0.14,
                    };
                    roll = wide * self.stride * step(0.0);
                    sway = 0.5 * roll;
                    if self.afloat {
                        pitch += 0.02 * (t * 1.3).sin();
                    }
                } else {
                    // Hops.
                    lift += 1.6 * self.stride * step(0.0).abs() * rig.leg * 0.5;
                }
            }
            Gait::Fish => {
                pitch = (self.climb / (self.speed + 20.0)).clamp(-0.6, 0.6);
                let beat = (t * (1.2 + 0.035 * self.speed) * TAU).sin();
                sway = 0.12 * beat;
                roll = (-0.12 * self.turning).clamp(-0.4, 0.4);
            }
            Gait::Crab => {
                lift += 0.4 * self.stride * (step(0.0) * 2.0).sin().abs();
                roll = 0.03 * self.stride * step(0.0);
                pitch = 0.18 * (h.open - 0.3).max(0.0);
            }
            Gait::Bug => {
                pitch = -0.1;
                if self.act == Act::Fly {
                    lift += 1.4 / size * (t * 5.0).sin();
                    roll = (0.2 * self.turning).clamp(-0.5, 0.5);
                }
            }
            Gait::Still => {}
        }
        let body = root * y(sway) * x(pitch) * z(roll);
        let place = |p: DVec3| {
            let turned = body * (p - hips);
            self.at + (root * (hips + DVec3::Y * lift) + turned) * size
        };

        out.extend(rig.parts.iter().enumerate().map(|(i, &(role, joint))| {
            let mut at = place(joint);
            let mut scale = size;
            let turn = match role {
                Role::Body => body,
                Role::Head => {
                    if self.info.young && rig.gait == Gait::Beast {
                        // Big heads, being little.
                        scale *= 1.32;
                    }
                    // It nods with its steps.
                    let nod = 0.05 * self.stride * step(0.25);
                    let shake = if self.act == Act::Shake {
                        z(0.35 * (t * 34.0 + 1.2).sin())
                    } else {
                        DQuat::IDENTITY
                    };
                    // Nearer level than its back is, on a slope: more
                    // so going down, when the ground's out of its way,
                    // and not when it's down to the ground.
                    let level = if self.lean > 0.0 { 0.4 } else { 0.7 };
                    let level = level * (1.0 + 2.0 * h.head).clamp(0.0, 1.0) * self.lean;
                    body * y(h.turn) * x(h.head + nod - level) * shake
                }
                Role::Leg(k) => self.leg(rig, k, h, &root, &body, upright, &step),
                Role::Tail => match rig.gait {
                    Gait::Fish => {
                        let beat = (t * (1.2 + 0.035 * self.speed) * TAU + 1.2).cos();
                        body * y(0.45 * beat)
                    }
                    Gait::Bird => {
                        let fan = if flies { 0.0 } else { 0.25 * h.pitch };
                        body * y(0.1 * step(0.0) * self.stride) * x(fan)
                    }
                    _ => {
                        let wag = match self.act {
                            Act::Eat | Act::Bow => 0.4 * (t * 9.0).sin(),
                            Act::Stalk
                                if self.info.species == Species::Cat
                                    || self.info.species.big_cat() =>
                            {
                                0.4 * (t * 4.0).sin()
                            }
                            Act::Sleep | Act::Spray => 0.0,
                            _ => 0.14 * (t * 1.7).sin() + 0.1 * self.stride * step(0.0),
                        };
                        // (Level, whatever its body does, but for
                        // squirrels', which stand up from it.)
                        let level = if self.info.species == Species::Squirrel {
                            0.0
                        } else {
                            pitch
                        };
                        body * y(wag) * x(-h.tail - level)
                    }
                },
                Role::Wing(right) => {
                    let side = if right { 1.0 } else { -1.0 };
                    let beat = self.beat();
                    if rig.gait == Gait::Bug {
                        body * z(side * beat)
                    } else {
                        // Folded, it lies back along its side.
                        let spread = z(side * beat * h.open);
                        let folded = folded(side);
                        body * folded.slerp(spread, h.open.clamp(0.0, 1.0))
                    }
                }
                Role::Claw(right) => {
                    let side = if right { 1.0 } else { -1.0 };
                    let snap = 0.12 * h.open * (t * 7.0 + side).sin();
                    body * x(0.95 * h.open + snap) * y(side * 0.35 * h.open)
                }
            };
            // Meshed about their joints, in the middle of the mesh.
            at -= turn * DVec3::splat(crate::avatar::MIDDLE_AT) * scale;
            (rig.first + i, at, scale as f32, turn)
        }));
    }

    /// How its leg `k` is turned.
    #[allow(clippy::too_many_arguments)]
    fn leg(
        &self,
        rig: &Rig,
        k: u8,
        h: &Held,
        root: &DQuat,
        body: &DQuat,
        upright: f64,
        step: &dyn Fn(f64) -> f64,
    ) -> DQuat {
        let x = DQuat::from_rotation_x;
        let front = k < 2;
        match rig.gait {
            Gait::Crab => {
                let off = if k == 0 || k == 3 { 0.0 } else { 0.5 };
                let side = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
                let reach = 0.32 * self.stride * step(off);
                let up = 0.22 * self.stride * step(off + 0.25).max(0.0);
                *body * DQuat::from_rotation_z(side * (up + 0.35 * reach))
            }
            Gait::Bird => {
                let off = if k == 2 { 0.0 } else { 0.5 };
                let paddle = if self.afloat { 0.9 } else { 0.55 };
                let hops = !self.info.species.swims();
                let swing = if hops { 0.0 } else { step(off) };
                if self.act == Act::Stamp {
                    let tread = (self.time * 11.0 + if k == 2 { 0.0 } else { PI }).sin();
                    *root * x(0.4 * tread)
                } else if self.flies() {
                    *body * x(h.back)
                } else {
                    *root * x(paddle * self.stride * swing + h.back)
                }
            }
            _ => {
                // Corner to corner at a walk; front and back at a gallop.
                let walk = step(if k == 0 || k == 3 { 0.0 } else { 0.5 });
                let run = step(match k {
                    0 => 0.0,
                    1 => 0.09,
                    2 => 0.5,
                    _ => 0.58,
                });
                let g = self.gallop;
                let wide = (0.42 + 0.33 * g) * self.stride;
                let swing = wide * (walk * (1.0 - g) + run * g);
                let own = if front { h.front } else { h.back };
                if self.act == Act::Climb {
                    return *body * x(own + 1.2 * swing);
                }
                if h.over > 0.5 {
                    // In the air, every one for itself.
                    return *body * x(own + 0.45 * (self.time * 8.0 + 1.9 * k as f64).sin());
                }
                if self.act == Act::Swat && k == 0 {
                    // Out, and back.
                    let out = (self.time * 5.5).sin().max(-0.3);
                    return *root * x(0.75 + 0.75 * out - upright);
                }
                // From straight down, however its body's tilted; sideways
                // it goes with that. On a slope they're nearer upright.
                *root * x(own + swing - upright)
            }
        }
    }

    /// A bird in the air. (Beasts that pounce or flee aren't.)
    fn flies(&self) -> bool {
        matches!(self.act, Act::Fly | Act::Flee | Act::Pounce)
    }

    /// Wingbeats a second.
    fn flaps(&self) -> f64 {
        match self.info.species {
            Species::Duck => 6.5,
            Species::Parrot => 3.6,
            Species::Songbird => 9.0,
            Species::Crow => 4.2,
            Species::Gull if self.act == Act::Flee => 4.0,
            Species::Gull => 2.6,
            Species::Bee => 17.0,
            _ => 5.2,
        }
    }

    /// How far up its wings are now.
    fn beat(&self) -> f64 {
        let t = self.time;
        let s = (t * self.flaps() * TAU).sin();
        match self.info.species {
            Species::Bee if self.act == Act::Fly => 0.35 + 0.75 * s,
            Species::Bee => -0.1,
            // Together over its back, and slowly open and shut, at rest.
            Species::Butterfly if self.act != Act::Fly => 0.9 + 0.55 * (t * 1.4).sin(),
            Species::Butterfly => 0.35 + 0.95 * s,
            // A bout of beating, then a glide.
            Species::Crow if (t * 0.35).fract() > 0.8 => 0.1,
            Species::Parrot if (t * 0.45).fract() > 0.7 => 0.12,
            // On stiff wings most of the way, a few slow beats between.
            Species::Gull if self.act == Act::Fly => {
                let k = (t * 0.17).fract();
                let beats = (8.0 * k).min(8.0 * (0.36 - k)).clamp(0.0, 1.0);
                0.14 + 0.03 * (t * 0.9).sin() + 0.6 * beats * s
            }
            Species::Gull if self.act == Act::Pounce => 0.35,
            Species::Songbird if (t * 1.3).fract() > 0.72 => 0.0,
            _ => 0.12 + 0.75 * s,
        }
    }
}

/// How a folded wing lies: along the body, its flat to the side, front edge
/// up.
fn folded(side: f64) -> DQuat {
    // What points out goes back, what points ahead goes up.
    let m = glam::DMat3::from_cols(DVec3::Z * side, DVec3::NEG_X * side, DVec3::NEG_Y);
    let q = DQuat::from_mat3(&m);
    // Its tip a little up and in.
    DQuat::from_rotation_y(side * 0.12) * q
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything round the origin.
    const ROUND: View = View {
        eye: DVec3::ZERO,
        ahead: DVec3::X,
        sin: 1.0,
        cos: -1.0,
    };

    fn told(all: &mut Animals, info: &Info, at: DVec3, act: Act, new: bool) {
        let here = if new { vec![info.clone()] } else { Vec::new() };
        let m = Place::new(at, 0.0, 0.0, act, false);
        all.told(News::come(here), vec![(info.id, m)], at);
    }

    fn info(species: Species, variant: u8, young: bool) -> Info {
        Info {
            id: 1,
            species,
            variant,
            young,
            bond: Bond::Wild,
            name: None,
        }
    }

    /// Every look has its parts (which fit their meshes: building one that
    /// doesn't panics), none empty nor too much to draw many of.
    #[test]
    fn every_kind_has_its_parts() {
        let (all, meshes) = Animals::new(10);
        assert!(meshes.iter().all(|m| !m.free.is_empty()));
        assert!(all.rigs.iter().all(|r| r.first >= 10));
        for rig in &all.rigs {
            let own = &meshes[rig.first - 10..][..rig.parts.len()];
            let quads: usize = own.iter().map(|m| m.free.len()).sum();
            assert!(quads < 1500, "{quads}");
        }
        for s in Species::ALL {
            for v in 0..=s.variants().len() as u8 {
                for young in [false, true] {
                    assert!(models::look(s, v, young) < models::looks(s));
                }
            }
        }
    }

    /// Between one word from the server and the next they glide, and end up
    /// where they were said to be.
    #[test]
    fn they_glide_to_where_theyre_said_to_be() {
        let (mut all, _) = Animals::new(0);
        let fox = info(Species::Fox, 0, false);
        let start = DVec3::new(1e6, 40.0, -300.0);
        told(&mut all, &fox, start, Act::Idle, true);
        let mut was = start;
        for n in 1..=30 {
            told(
                &mut all,
                &fox,
                start + DVec3::X * 12.0 * n as f64,
                Act::Idle,
                false,
            );
            for _ in 0..6 {
                all.step(1.0 / 60.0, start, None);
                let at = all.all[&1].at;
                assert!(at.x >= was.x && at.x - was.x < 4.0, "{}", at.x - was.x);
                was = at;
            }
        }
        for _ in 0..30 {
            all.step(1.0 / 60.0, start, None);
        }
        let a = &all.all[&1];
        assert!(a.at.distance(start + DVec3::X * 360.0) < 0.3);
        assert!(a.speed < 5.0);
    }

    /// In a crowd those further off are told of rarely, and glide all the
    /// same: no faster nor slower than they go, and without a jump.
    #[test]
    fn those_rarely_told_of_go_evenly() {
        for (far, crowd) in [(300.0, 1.0), (2500.0, 1.0), (1000.0, 4.0), (4000.0, 4.0)] {
            let (mut all, _) = Animals::new(0);
            let eye = DVec3::X * far;
            let every = told_every(far, crowd) as usize;
            let mut was = DVec3::ZERO;
            for frame in 0..60 * 12 {
                if frame % (6 * every) == 0 {
                    // Round in a wide circle, 60 units a second.
                    let turn = frame as f64 / 60.0 * 0.3;
                    let at = DVec3::new(200.0 * turn.sin(), 0.0, 200.0 * turn.cos());
                    let mut news = News::default();
                    if frame == 0 {
                        news = News::come(vec![info(Species::Wolf, 0, false)]);
                    }
                    news.set_crowd(crowd);
                    let place = Place::new(at, turn, 0.0, Act::Idle, false);
                    all.told(news, vec![(1, place)], eye);
                }
                all.step(1.0 / 60.0, eye, None);
                let at = all.all[&1].at;
                let speed = at.distance(was) * 60.0;
                was = at;
                if frame > 60 * 5 {
                    assert!((45.0..70.0).contains(&speed), "{far} off: {speed}");
                }
            }
        }
    }

    /// Told that it leans, up a slope, it's the head that goes up.
    #[test]
    fn going_uphill_their_heads_are_higher() {
        let (mut all, _) = Animals::new(0);
        let high = |all: &mut Animals, lean: f64| {
            all.clear();
            let m = Place::new(DVec3::ZERO, 1.0, lean, Act::Idle, false);
            let here = vec![info(Species::Bear, 0, false)];
            all.told(News::come(here), vec![(1, m)], DVec3::ZERO);
            all.step(1.0 / 30.0, DVec3::ZERO, None);
            let rig = &all.rigs[all.all[&1].rig];
            let head = rig.parts.iter().position(|p| p.0 == Role::Head).unwrap();
            let placed = all.placed(&ROUND).nth(head).unwrap();
            placed.1.y
        };
        let (up, level, down) = (
            high(&mut all, 0.4),
            high(&mut all, 0.0),
            high(&mut all, -0.4),
        );
        assert!(
            up > level + 2.0 && down < level - 2.0,
            "{up} {level} {down}"
        );
    }

    /// On a slope, up or down, all four feet are on it still.
    #[test]
    fn their_feet_are_on_the_slope() {
        let (mut all, meshes) = Animals::new(0);
        let kinds = Species::ALL.into_iter().filter(|s| s.legs(false).is_some());
        for (species, lean) in kinds.flat_map(|s| [-0.7, -0.35, 0.35, 0.7].map(|l| (s, l))) {
            all.clear();
            let m = Place::new(DVec3::ZERO, 0.0, lean, Act::Idle, false);
            let here = vec![info(species, 0, false)];
            all.told(News::come(here), vec![(1, m)], DVec3::ZERO);
            for _ in 0..60 {
                all.step(1.0 / 30.0, DVec3::ZERO, None);
            }
            let placed: Vec<_> = all.placed(&ROUND).collect();
            let rig = &all.rigs[all.all[&1].rig];
            for (part, at, size, rot) in placed {
                let role = rig.parts[part - rig.first].0;
                if !matches!(role, Role::Leg(_)) {
                    continue;
                }
                let corners = meshes[part].free.iter().flat_map(|q| q.corners);
                let over = corners.map(|c| {
                    let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                    let p = at + rot * DVec3::from_array(c) * (size * crate::avatar::SCALE) as f64;
                    // (It faces -Z, up the slope or down it.)
                    p.y + p.z * m.lean().tan()
                });
                let low = over.fold(f64::MAX, f64::min);
                // (The edge of a flat paw is in a steep slope a little.)
                let least = if lean.abs() > 0.5 { -7.0 } else { -4.0 };
                assert!(
                    (least..2.5).contains(&low),
                    "{species:?}, {lean}: {role:?} {low}"
                );
            }
        }
    }

    /// The room the server keeps for them (`Species::body`) is what they
    /// take as they're drawn, whatever they're doing.
    #[test]
    fn they_are_no_larger_than_the_server_thinks() {
        use Act::*;
        let (mut all, meshes) = Animals::new(0);
        // (Not in the air, nor up a tree.)
        let acts = [
            Idle, Alert, Forage, Sit, Sleep, Rear, Warn, Howl, Wash, Eat, Bark, Stalk, Flee, Roll,
            Swat, Drink, Huddle, Shake, Charge, Strike, Stamp,
        ];
        for species in Species::ALL {
            for act in acts {
                let Some(body) = species.body(act, false) else {
                    continue;
                };
                if species == Species::Deer && matches!(act, Howl | Bark) {
                    // (They never do.)
                    continue;
                }
                // How far ahead, behind and to either side, and how low.
                let (mut nose, mut rump, mut tail, mut wide) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                let mut low = f64::MAX;
                for v in 0..species.variants().len() as u8 {
                    all.clear();
                    told(&mut all, &info(species, v, false), DVec3::ZERO, act, true);
                    for k in 0..150 {
                        all.step(1.0 / 30.0, DVec3::ZERO, None);
                        if k < 45 || k % 3 > 0 {
                            continue;
                        }
                        let placed: Vec<_> = all.placed(&ROUND).collect();
                        let rig = &all.rigs[all.all[&1].rig];
                        for (part, at, size, rot) in placed {
                            let role = rig.parts[part - rig.first].0;
                            for c in meshes[part].free.iter().flat_map(|q| q.corners) {
                                let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                                let size = (size * crate::avatar::SCALE) as f64;
                                let p = at + rot * DVec3::from_array(c) * size;
                                if role == Role::Tail {
                                    tail = tail.max(p.z);
                                    continue;
                                }
                                (nose, rump) = (nose.max(-p.z), rump.max(p.z));
                                wide = wide.max(p.x.abs());
                                if role == Role::Body {
                                    low = low.min(p.y);
                                }
                            }
                        }
                    }
                }
                let took = format!("{species:?} {act:?}: {nose:.1} {rump:.1} {tail:.1} {wide:.1}");
                assert!(nose < body.nose + 3.5, "{took}, {body:?}");
                assert!(rump < body.rump + 4.5, "{took}, {body:?}");
                assert!(tail < body.tail.max(body.rump) + 4.5, "{took}, {body:?}");
                assert!(wide < body.half.max(body.brow) + 3.5, "{took}, {body:?}");
                if act == Idle {
                    // Nor much smaller, or they'd keep off things for nothing.
                    assert!(nose > body.nose - 8.0 && rump > body.rump - 4.0, "{took}");
                    assert!((low - body.belly).abs() < 2.0, "{took}, {low:.1} up");
                }
            }
        }
    }

    /// Standing, their feet are on the ground, and sitting they stay there.
    #[test]
    fn feet_stay_on_the_ground() {
        let (mut all, meshes) = Animals::new(0);
        for (species, act) in [
            (Species::Bear, Act::Idle),
            (Species::Wolf, Act::Howl),
            (Species::Fox, Act::Sit),
            (Species::Fox, Act::Bark),
            (Species::Deer, Act::Forage),
            (Species::Duck, Act::Idle),
            (Species::Coyote, Act::Idle),
            (Species::Coyote, Act::Howl),
            (Species::Coyote, Act::Bow),
            (Species::Fox, Act::Roll),
            (Species::Wolf, Act::Roll),
            (Species::Cat, Act::Stalk),
            (Species::Fox, Act::Huddle),
            (Species::Deer, Act::Huddle),
            (Species::Bear, Act::Drink),
            (Species::Lion, Act::Idle),
            (Species::Lion, Act::Sleep),
            (Species::Cheetah, Act::Sit),
            (Species::SnowLeopard, Act::Stalk),
            (Species::Tiger, Act::Huddle),
            (Species::Crow, Act::Idle),
            (Species::Gull, Act::Idle),
            (Species::Rabbit, Act::Idle),
            (Species::Rabbit, Act::Sit),
            (Species::Hedgehog, Act::Forage),
            (Species::Hedgehog, Act::Curl),
            (Species::Skunk, Act::Spray),
            (Species::Bear, Act::Strike),
        ] {
            all.clear();
            told(&mut all, &info(species, 0, false), DVec3::ZERO, act, true);
            for _ in 0..200 {
                all.step(1.0 / 60.0, DVec3::ZERO, None);
            }
            let lowest = (all.placed(&ROUND))
                .flat_map(|(part, at, size, rot)| {
                    let corners = meshes[part].free.iter().flat_map(|q| q.corners);
                    corners
                        .map(move |c| {
                            let p = DVec3::new(
                                (c & 1023) as f64,
                                (c >> 10 & 1023) as f64,
                                (c >> 20 & 1023) as f64,
                            );
                            (at + rot * p * (size * crate::avatar::SCALE) as f64).y
                        })
                        .collect::<Vec<_>>()
                })
                .fold(f64::MAX, f64::min);
            let tall = species.traits().tall;
            assert!(lowest.abs() < 0.12 * tall, "{species:?} {act:?}: {lowest}");
        }
    }

    /// A pack that howls together is one sound, a crow's caw its own.
    #[test]
    fn coyotes_howl_as_one_and_crows_caw() {
        let (mut all, _) = Animals::new(0);
        let mut one = |id: u16, species: Species, act: Act, new: bool| {
            let mut i = info(species, 0, false);
            i.id = id;
            told(&mut all, &i, DVec3::X * 40.0 * id as f64, act, new);
            all.step(0.02, DVec3::ZERO, None);
            all.take_heard()
        };
        let mut heard = Vec::new();
        for (act, new) in [(Act::Idle, true), (Act::Howl, false)] {
            for id in 0..4 {
                heard.extend(one(id, Species::Coyote, act, new));
            }
        }
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].0, Sound::Coyote);
        one(9, Species::Crow, Act::Idle, true);
        assert_eq!(one(9, Species::Crow, Act::Bark, false)[0].0, Sound::Crow);
    }

    /// One cloud for each time a skunk turns its back, and out behind it.
    #[test]
    fn a_skunk_sprays_once_and_backwards() {
        let (mut all, _) = Animals::new(0);
        let skunk = info(Species::Skunk, 0, false);
        told(&mut all, &skunk, DVec3::ZERO, Act::Idle, true);
        all.step(0.1, DVec3::ZERO, None);
        told(&mut all, &skunk, DVec3::ZERO, Act::Spray, false);
        let mut puffs = Vec::new();
        for _ in 0..90 {
            all.step(1.0 / 60.0, DVec3::ZERO, None);
            puffs.extend(all.take_puffs());
        }
        assert_eq!(puffs.len(), 1);
        // (It faces -z.)
        assert!(puffs[0].1.z > 0.9 && puffs[0].0.z > 0.0, "{puffs:?}");
    }

    #[test]
    fn whats_aimed_at_is_found_and_says_what_e_does() {
        let (mut all, _) = Animals::new(0);
        let at = DVec3::new(0.0, 0.0, -200.0);
        told(&mut all, &info(Species::Cat, 0, false), at, Act::Sit, true);
        all.step(0.1, DVec3::ZERO, None);
        let eye = DVec3::new(0.0, 50.0, 0.0);
        let dir = (at + DVec3::Y * 7.0 - eye).normalize();
        assert_eq!(all.aimed(eye, dir, 480.0), Some(1));
        assert_eq!(all.aimed(eye, dir, 100.0), None, "behind something");
        assert_eq!(all.aimed(eye, DVec3::X, 480.0), None);
        assert_eq!(all.labels(Some(1), eye)[0].1, "wild cat (E: feed)");
    }

    /// What a frame's share of them costs, up to a zoo of thousands within
    /// 24 m, all round whoever looks: `cargo test --release
    /// -p superbrick-client --lib -- --ignored --nocapture what_animals`
    #[test]
    #[ignore = "a measurement"]
    fn what_animals_cost_a_frame() {
        let camera = Camera::new(DVec3::ZERO);
        println!("animals | in view | parts drawn | faces | step, ms | parts, ms");
        let views = [("all", ROUND), ("70°", View::new(&camera, 1.78))];
        for (n, (name, view)) in [64u16, 1000, 4000]
            .into_iter()
            .flat_map(|n| views.map(|v| (n, v)))
        {
            let (mut all, meshes) = Animals::new(0);
            let mut places = Vec::new();
            for k in 0..n {
                let mut i = info(Species::ALL[k as usize % Species::ALL.len()], 0, false);
                i.id = k;
                // (Evenly all over the round.)
                let (r, turn) = (2400.0 * (k as f64 / n as f64).sqrt(), 2.4 * k as f64);
                let at = DVec3::new(r * turn.sin(), -50.0, r * turn.cos());
                places.push((i, at));
            }
            for (i, at) in &places {
                told(&mut all, i, *at, Act::Idle, true);
            }
            let (mut step, mut parts, mut faces, mut place) = (0.0, 0, 0, 0.0);
            let frames = 60_000 / n as usize;
            let mut out: Vec<Placed> = Vec::new();
            for f in 0..frames {
                if f % 20 == 0 {
                    // Half of them walk.
                    for (i, at) in places.iter_mut().filter(|p| p.0.id % 2 == 0) {
                        *at += DVec3::X * 4.0;
                        told(&mut all, i, *at, Act::Idle, false);
                    }
                }
                let t = std::time::Instant::now();
                all.step(1.0 / 200.0, DVec3::ZERO, None);
                step += t.elapsed().as_secs_f64();
                let t = std::time::Instant::now();
                out.clear();
                out.extend(all.placed(&view));
                out.sort_by_key(|p| p.0);
                place += t.elapsed().as_secs_f64();
                parts += out.len();
                faces += out.iter().map(|p| meshes[p.0].free.len()).sum::<usize>();
            }
            let ms = 1e3 / frames as f64;
            println!(
                "{n:7} | {name:7} | {:11} | {:6} | {:.3} | {:.3}",
                parts / frames,
                faces / frames,
                step * ms,
                place * ms
            );
        }
    }
}
