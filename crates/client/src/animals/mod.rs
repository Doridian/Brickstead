//! How animals look (§15): what they're made of (`models/`), and how they
//! hold themselves and move, from the little the server says: where each
//! is, which way it faces and what it's doing.
//!
//! Every kind is a few parts on joints. What it's doing gives how it should
//! hold itself (`holding.rs`), which it eases into; walking, flapping and
//! breathing go on top of that, by how far it's gone and the time
//! (`posing.rs`). What's a kind's own is in its `Ways` (`kinds.rs`).

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use brickstead_common::fauna::{
    Act, Bond, GRADES, How, Info, News, Place, REACH, SMASH, STOMP, Species, Who, grown, told_every,
};
use brickstead_worldgen::SEA_LEVEL;
use glam::{DQuat, DVec3};

use crate::camera::Camera;
use crate::mesh::SectionMesh;
use crate::physics::Surface;
use brickstead_common::shape::Colour;

use crate::renderer::Placed;
use crate::sealife::Stray;
use crate::sound::Sound;
use crate::terrain::Terrain;

mod followers;
mod holding;
mod kinds;
pub(crate) mod models;
mod posing;
mod thrown;

pub use thrown::burst_of;

use holding::Held;
use kinds::Kind;
use models::{Gait, Role, Shape};

/// Shadows reach this far (units) from who casts them, and a bit more: those
/// just out of view are drawn as well.
const SHADOW: f64 = 60.0;
/// From so many times as far off as they're high they're drawn in one
/// piece: they're five to ten points high there, and their legs one or two.
const STIFF: f64 = 90.0;

/// One said to be further (units) from where it's shown than this is put
/// there.
const SNAPS: f64 = 400.0;

/// What flies off a foe of that kind.
fn bits_of(species: Species) -> u16 {
    match species {
        Species::RustHound => brickstead_common::colour::REDDISH_BROWN.0,
        Species::Cinder => brickstead_common::colour::MAGMA.0,
        Species::Witch => brickstead_common::colour::CRYSTAL_PINK.0,
        Species::Bramble => brickstead_common::colour::LEAF_DARK.0,
        Species::Scarecrow => brickstead_common::colour::YELLOW.0,
        Species::Snowman => brickstead_common::colour::SNOW.0,
        Species::Colossus => brickstead_common::colour::ROCK.0,
        Species::Grin => brickstead_common::colour::BLACK.0,
        Species::Wireman => brickstead_common::colour::COPPER.0,
        Species::Papercut => brickstead_common::colour::WALLPAPER.0,
        Species::BathDuck => brickstead_common::colour::YELLOW.0,
        Species::Snatchbox => brickstead_common::colour::TAN.0,
        _ => brickstead_common::colour::ASH.0,
    }
}

/// Dust off fairies is seen this far off (units).
const DUSTY: f64 = 480.0;
/// Seconds an animal takes to be there when it comes into sight.
const GROW: f64 = 0.5;
/// How often a fox that barks at night screams instead, and how long that is
/// (seconds).
const SCREAMS: f64 = 0.4;
const SCREAM: f64 = 1.2;
/// How long (seconds) one that leaps after something is off the ground.
const LEAP: f64 = 0.55;
/// How often (seconds) a bath duck that's under leaves a bubble, on its way
/// and where it'll come up; how far over it that is (units); and how wide.
const BUBBLES: (f64, f64) = (0.14, 0.035);
const OVER: f64 = 23.0;
const ROUND: f64 = 34.0;
/// And a skunk takes to turn its tail on somebody.
const TAIL_UP: f64 = 0.45;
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
    /// The same look after dusk, if it glows then.
    lit: Option<usize>,
}

/// What's in view, roughly: a cone round the picture.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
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

    pub fn eye(&self) -> DVec3 {
        self.eye
    }

    /// Whether any of what's within `r` of `at` may be in it.
    pub fn shows(&self, at: DVec3, r: f64) -> bool {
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
    /// How many times it's gone to sleep.
    naps: u32,
    /// It's a fox, and screams rather than barks.
    screams: bool,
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
    /// Seconds since a mote last came off it.
    dust: f64,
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
    /// The others of herds and swarms.
    herds: Vec<followers::Herd>,
    /// The server's clock (ticks), as last said.
    clock: f64,
    /// How long (seconds) coyotes are to be left to finish: one sound's a
    /// whole pack of them.
    chorus: f64,
    /// Sounds they've made, and where.
    heard: Vec<(Sound, DVec3)>,
    /// What foes have thrown.
    pub thrown: thrown::Thrown,
    /// Where bits are to fly, and of what colour: one's come to bits, or is
    /// gone from there and elsewhere.
    bits: Vec<(DVec3, u16)>,
    /// Where bubbles burst on the water.
    bubbles: Vec<DVec3>,
    /// What skunks have let off: from where, and which way.
    puffs: Vec<(DVec3, DVec3)>,
    rng: u64,
    /// Time of day, 0 to 1 from midnight.
    hour: f64,
    /// Glowing dust off fairies' wings: from where, and its colour.
    motes: Vec<(DVec3, Colour)>,
    /// What was last to be drawn.
    drawn: Vec<Placed>,
}

fn wrapped(a: f64) -> f64 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Animals {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize) -> (Self, Vec<SectionMesh>) {
        let mut all = Self {
            rng: 0x9e37_79b9_7f4a_7c15,
            hour: 0.5,
            ..Self::default()
        };
        let mut meshes = Vec::new();
        for species in Species::ALL {
            all.first.insert(species, all.rigs.len());
            let looks = models::looks(species);
            // (Those that glow have each twice, foes once for each grade.)
            let glows = models::glows(species);
            let grades = models::grades(species) as usize;
            let many = looks * if glows { 2 } else { grades };
            for look in 0..many {
                let lit = glows && look >= looks;
                let Shape {
                    gait,
                    parts,
                    size,
                    hips,
                    leg,
                    top,
                } = if grades > 1 {
                    models::graded(species, (look % looks) as u8, (look / looks) as u8)
                } else {
                    models::shape(species, (look % looks) as u8, lit)
                };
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
                    lit: (glows && !lit).then_some(all.rigs.len() + looks),
                });
                let own = meshes.len();
                meshes.extend(parts.into_iter().map(|p| p.2.0));
                let rig = all.rigs.last_mut().expect("just made");
                if let Some([up, down]) = posing::in_one_piece(species, rig, &meshes[own..]) {
                    rig.stiff = Some([first + meshes.len(), first + meshes.len() + 1]);
                    meshes.extend([up, down]);
                }
            }
        }
        for m in models::bolts() {
            all.thrown.meshes.push(first + meshes.len());
            meshes.push(m.0);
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
    /// from `at` on, all at `act` (BRICKSTEAD_ZOO=act, from 0).
    pub fn zoo(&mut self, at: DVec3, act: u8, kinds: std::ops::Range<usize>, lean: f64) {
        let (mut here, mut moves) = (Vec::new(), Vec::new());
        let mut p = DVec3::ZERO;
        for &species in Species::ALL.get(kinds).unwrap_or(&Species::ALL) {
            let young = !matches!(species.called(0, true), n if n == species.called(0, false));
            let looks = species.variants().len();
            let grades = if species.hostile() {
                GRADES as usize
            } else {
                1
            };
            for v in 0..looks * grades + young as usize {
                let young = young && v == looks;
                let id = 60_000 + here.len() as u16;
                here.push(Info {
                    id,
                    species,
                    variant: if young { 0 } else { (v % looks) as u8 },
                    young,
                    bond: Bond::Wild,
                    grade: if young { 0 } else { (v / looks) as u8 },
                    name: None,
                });
                let wide = species.traits().long * 1.6 + 9.0;
                if p.x + wide > 330.0 {
                    let deep = if species.hostile() { 130.0 } else { 62.0 };
                    p = DVec3::new(0.0, 0.0, p.z + deep);
                }
                p.x += wide;
                let fly = act == 12
                    || !matches!(
                        self.rigs[self.first[&species]].gait,
                        Gait::Beast | Gait::Bird | Gait::Hover | Gait::Ball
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
        self.herds.clear();
        self.thrown.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.herds.is_empty()
    }

    /// Which rig one has.
    fn rig_of(&self, i: &Info) -> usize {
        let look = models::look(i.species, i.variant, i.young);
        let grade = i.grade.min(models::grades(i.species) - 1) as usize;
        self.first[&i.species] + look + grade * models::looks(i.species)
    }

    /// What the server says of them, to somebody at `eye`: what's new, and
    /// where those that moved are now.
    pub fn told(&mut self, news: News, moves: Vec<(u16, Place)>, eye: DVec3) {
        for id in &news.gone {
            self.all.remove(id);
        }
        let crowd = news.crowd();
        let mut new: HashMap<u16, Info> = news.here.into_iter().map(|i| (i.id, i)).collect();
        for (id, to) in moves {
            let to_now = (to.at(), to.facing(), to.lean());
            let info = new.remove(&id);
            let rig = info.as_ref().map(|i| self.rig_of(i));
            match self.all.get_mut(&id) {
                Some(a) => {
                    if let (Some(info), Some(rig)) = (info, rig) {
                        a.rig = rig;
                        a.info = info;
                    }
                    if to.act != a.act {
                        // (Into the sea, that was.)
                        if a.info.species == Species::Gull && a.act == Act::Pounce {
                            self.heard.push((Sound::GullDive, a.at));
                        }
                        (a.act, a.acting) = (to.act, 0.0);
                        a.naps += u32::from(to.act == Act::Sleep);
                        if a.act == Act::Crumble {
                            let mid = 0.5 * a.info.species.traits().tall;
                            self.bits
                                .push((a.at + DVec3::Y * mid, bits_of(a.info.species)));
                        }
                    }
                    // (Here, and then there.)
                    if a.info.species == Species::Witch && to_now.0.distance(a.at) > SNAPS {
                        let up = DVec3::Y * 24.0;
                        let colour = bits_of(a.info.species);
                        self.bits
                            .extend([a.at + up, to_now.0 + up].map(|p| (p, colour)));
                        self.heard.push((Sound::Blink, a.at));
                    }
                    a.afloat = to.afloat;
                    a.heads_for(to_now, eye, crowd);
                }
                None => {
                    let (Some(info), Some(rig)) = (info, rig) else {
                        continue;
                    };
                    let mut a = Animal::new(info, rig, &to);
                    // (Out of a herd: it's been there all along.)
                    if self.herds.iter().any(|h| h.had(a.info.species, a.at)) {
                        a.age = GROW;
                    }
                    self.all.insert(id, a);
                }
            }
        }
    }

    /// `dt` seconds on, at `clock` by the server's (ticks). Those in the sea
    /// ride its swell.
    pub fn step(&mut self, dt: f64, clock: f64, eye: DVec3, terrain: Option<&Terrain>) {
        self.clock = clock;
        self.herds_go(dt, clock, eye, terrain);
        let many = self.everyone().count();
        let sea: Option<(&Terrain, &Surface)> =
            terrain.and_then(|t| Some((t, t.surface.as_ref()?)));
        // (Sounds: one animal a frame has a chance to.)
        let who = (self.chance() * many as f64) as usize;
        let odds = self.chance() / dt.max(1e-3) / many.max(1) as f64;
        let screams = !(0.22..0.8).contains(&self.hour) && self.chance() < SCREAMS;
        let mut heard = Vec::new();
        let herds = self.herds.iter_mut().flat_map(|h| h.shown_mut());
        for (k, a) in self.all.values_mut().chain(herds).enumerate() {
            let rig = &self.rigs[a.rig];
            if a.acting == 0.0 {
                a.screams = screams && a.act == Act::Bark && a.info.species == Species::Fox;
            }
            a.step(dt, rig, eye, sea);
            let near = a.at.distance(eye) < 3500.0;
            if near && (a.acting == 0.0 || k == who) {
                heard.extend(a.sound(odds).map(|s| (s, a.at)));
            }
            if a.info.species == Species::Fairy && a.at.distance(eye) < DUSTY {
                let flies = a.speed > 20.0 || a.act == Act::Roll;
                let every = if flies { 0.07 } else { 0.8 };
                a.dust += dt;
                if a.dust > every && !matches!(a.act, Act::Sit | Act::Sleep) {
                    a.dust = 0.0;
                    let colour = models::dust(a.info.variant);
                    self.motes.push((a.at + DVec3::Y * 8.0, colour));
                }
            }
            if a.info.species == Species::BathDuck && near {
                let over = a.at + DVec3::Y * OVER;
                if a.act == Act::Hide {
                    a.dust += dt;
                    let goes = a.speed > 30.0;
                    let every = if goes { BUBBLES.0 } else { BUBBLES.1 };
                    if a.dust > every {
                        a.dust = 0.0;
                        // (All round where it'll be, as wide as it strikes.)
                        let (s, c) = (a.time * 41.0).sin_cos();
                        let out = if goes { 8.0 } else { ROUND };
                        self.bubbles.push(over + DVec3::new(c, 0.0, s) * out);
                    }
                } else if a.act == Act::Pounce && a.acting == 0.0 {
                    let white = brickstead_common::colour::WHITE.0;
                    self.bits.extend([(over, white), (a.at, white)]);
                }
            }
            let was = a.acting;
            a.acting += dt;
            let down = a.arms_up();
            if a.act == Act::Smash && was < down && a.acting >= down && near {
                heard.push((Sound::Slam, a.at));
            }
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

    /// Foe `id`'s blow comes down, whatever it was last said to be doing: so
    /// that it's seen to strike when what it strikes gives.
    pub fn lands(&mut self, id: u16, how: How) {
        let Some(a) = self.all.get_mut(&id) else {
            return;
        };
        match how {
            How::Club | How::Stomp => {
                let down = a.arms_up();
                if a.act != Act::Smash || a.acting < down {
                    (a.act, a.acting) = (Act::Smash, down - 1e-6);
                }
            }
            How::Bite | How::Rake if a.act != Act::Strike => {
                (a.act, a.acting) = (Act::Strike, 0.0);
            }
            _ => {}
        }
    }

    pub fn take_heard(&mut self) -> Vec<(Sound, DVec3)> {
        std::mem::take(&mut self.heard)
    }

    /// Where bits fly, and of what colour.
    pub fn take_bits(&mut self) -> Vec<(DVec3, u16)> {
        std::mem::take(&mut self.bits)
    }

    /// It's `hour` (0 to 1 from midnight): some glow from dusk on.
    pub fn set_hour(&mut self, hour: f64) {
        self.hour = hour;
    }

    pub fn take_bubbles(&mut self) -> Vec<DVec3> {
        std::mem::take(&mut self.bubbles)
    }

    pub fn take_motes(&mut self) -> Vec<(DVec3, Colour)> {
        std::mem::take(&mut self.motes)
    }

    pub fn take_puffs(&mut self) -> Vec<(DVec3, DVec3)> {
        std::mem::take(&mut self.puffs)
    }

    /// Their parts, to be drawn: of those `camera` shows, in a picture
    /// `aspect` as wide as high, that aren't too small to see.
    pub fn placed(&mut self, camera: &Camera, aspect: f32) -> impl Iterator<Item = Placed> {
        self.seen_in(View::new(camera, aspect))
    }

    fn seen_in(&mut self, view: View) -> impl Iterator<Item = Placed> {
        self.drawn.clear();
        let mut drawn = std::mem::take(&mut self.drawn);
        for (_, a) in self.everyone() {
            let mut rig = &self.rigs[a.rig];
            if let Some(lit) = rig.lit.filter(|_| a.glows(self.hour)) {
                rig = &self.rigs[lit];
            }
            let far = a.at.distance_squared(view.eye);
            let small = |per: f64| far > (per * (rig.top + 4.0)).powi(2);
            // (In the hive, a squirrel in its nest, a rabbit down its hole.)
            let hidden = a.act == Act::Hide
                && match a.info.species {
                    Species::Bee => a.acting > 0.4,
                    Species::Rabbit => a.acting > 0.35,
                    s => s == Species::Squirrel,
                };
            if hidden
                || matches!(a.info.species, Species::Sea | Species::Flock)
                || small(500.0)
                || !view.shows(a.at, SHADOW + 3.0 * rig.top)
            {
                continue;
            }
            match rig.stiff.filter(|_| small(STIFF)).and_then(|s| a.stiff(s)) {
                Some(one) => drawn.push(one),
                None => a.pose(rig, &mut drawn),
            }
        }
        self.drawn = drawn;
        self.drawn.iter().copied()
    }

    /// Those that came out of a shoal, which are drawn with those in it.
    pub fn strays(&self) -> impl Iterator<Item = Stray> {
        let sea = self.all.values().filter(|a| a.info.species == Species::Sea);
        sea.map(|a| Stray {
            id: a.info.id,
            variant: a.info.variant,
            at: a.at,
            yaw: a.yaw,
            flees: a.act == Act::Flee,
        })
    }

    /// The nearest one looked at from `eye` along `dir`, within reach.
    pub fn aimed(&self, eye: DVec3, dir: DVec3, within: f64) -> Option<Who> {
        let tame =
            |i: &Info| i.species != Species::Sea && (i.species.eats() || i.bond == Bond::Yours);
        self.nearest(eye, dir, within, tame)
    }

    /// What's known of animal `id`.
    pub fn info(&self, id: u16) -> Option<&Info> {
        self.all.get(&id).map(|a| &a.info)
    }

    /// The nearest foe there, still to be beaten.
    pub fn foe(&self, eye: DVec3, dir: DVec3, within: f64) -> Option<u16> {
        match self.nearest(eye, dir, within, |i| i.species.hostile())? {
            Who::One(id) => Some(id).filter(|id| self.all[id].act != Act::Crumble),
            Who::Member { .. } => None,
        }
    }

    fn nearest(
        &self,
        eye: DVec3,
        dir: DVec3,
        within: f64,
        which: impl Fn(&Info) -> bool,
    ) -> Option<Who> {
        self.everyone()
            .filter(|(_, a)| which(&a.info))
            .filter_map(|(who, a)| {
                let t = a.info.species.traits();
                let small = if a.info.young { 0.6 } else { 1.0 };
                let mid = a.at + DVec3::Y * 0.5 * t.tall * small;
                // (Small ones are given a little room.)
                let r = 0.6 * t.tall.max(t.long) * small + 5.0;
                let d = mid - eye;
                let along = d.dot(dir);
                let off = (d - dir * along).length();
                let near = d.length() < REACH.min(within + r) && along > 0.0;
                (near && off < r).then_some((who, along))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|a| a.0)
    }

    /// Tags: over the one aimed at, what it is and what E does; and pets'
    /// names, near by.
    pub fn labels(&self, aimed: Option<Who>, eye: DVec3) -> Vec<(DVec3, String)> {
        // (They're meant a frame later, too.)
        let same = |who: Who| match (aimed, who) {
            (
                Some(Who::Member { band, member, .. }),
                Who::Member {
                    band: b, member: m, ..
                },
            ) => (band, member) == (b, m),
            (aimed, who) => aimed == Some(who),
        };
        let mut out = Vec::new();
        for (who, a) in self.everyone() {
            let i = &a.info;
            let called = i
                .name
                .as_deref()
                .unwrap_or(i.species.called(i.variant, i.young));
            let over = a.at + DVec3::Y * (self.rigs[a.rig].top * a.size() + 12.0);
            if same(who) {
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
            naps: 0,
            screams: false,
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
            dust: 0.0,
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
        if to.0.distance(self.from.0) > SNAPS {
            self.from = self.to;
        }
    }

    /// Whether it glows at that hour: from dusk to dawn, each beginning in
    /// its own time.
    fn glows(&self, hour: f64) -> bool {
        let own = 0.025 * (self.info.id as f64 * 0.618).fract();
        !(0.24 - own..0.75 + own).contains(&hour)
    }

    fn size(&self) -> f64 {
        self.info.species.size(self.info.young) * grown(self.info.grade)
    }

    /// How long (seconds) it has its arms up before they come down.
    fn arms_up(&self) -> f64 {
        match self.info.species {
            Species::Colossus => STOMP,
            _ => SMASH,
        }
    }

    /// What's heard of it: when it starts something, or now and then
    /// (`odds`, smaller the likelier).
    fn sound(&self, odds: f64) -> Option<Sound> {
        let (species, ways) = (self.info.species, self.info.species.ways());
        if self.acting == 0.0 {
            if self.screams {
                return Some(Sound::FoxScream);
            }
            if let Some(cry) = ways.cries.iter().find(|c| c.0 == self.act) {
                return Some(cry.1);
            }
            if self.act == Act::Strike {
                return Some(Sound::PawHit);
            }
        }
        let (every, sound) = match species {
            Species::Duck if self.info.young => (9.0, Sound::Duckling),
            Species::Gull if self.act == Act::Fly => (22.0, Sound::Gull),
            // (Ducks quack in their sleep.)
            Species::Duck => ways.murmur?,
            _ if self.act == Act::Sleep => return None,
            _ => ways.murmur?,
        };
        (odds < 1.0 / every).then_some(sound)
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
            let sea = surface.sea_at(at.x, at.z);
            if self.time > self.share.1 {
                let share = Surface::part(&sea, terrain, at.x, at.z);
                // Not all in one frame, next time.
                self.share = (share, self.time + 0.5 + 0.05 * (self.info.id % 8) as f64);
            }
            self.lift = self.share.0 * sea.height(at.x, at.z, surface.secs);
        } else {
            self.share.1 = 0.0;
        }
        self.at = at + DVec3::Y * self.lift;
        let to = self.hold(rig);
        let quick = match self.act {
            Act::Pounce | Act::Fly | Act::Roll | Act::Strike | Act::Stamp | Act::Hop => 14.0,
            Act::Flinch => 20.0,
            Act::Smash if self.acting > self.arms_up() => 24.0,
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
            // (Once round.)
            Gait::Ball => TAU * leg,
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
}

#[cfg(test)]
mod tests;
