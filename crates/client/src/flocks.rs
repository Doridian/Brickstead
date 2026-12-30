//! Flocks of birds passing over, now and then, by day and in fair weather:
//! starlings swarming, gulls by the sea, and geese in a V. The server says
//! where each flock goes, and where each bird of it is follows from that
//! (`common/src/fauna/band/`): everybody sees the same ones.
//!
//! Buzzards in rising air, and at dusk bats, that hang in caves by day
//! (`bats.rs`), are scenery only: each player's are their own, as leaves on
//! the wind are. Such a flock follows a point that flies past; each bird also
//! keeps clear of those next to it, flies as they do and stays among them.

use crate::weather::{Clock, WeatherState};
use std::f64::consts::TAU;

use brickstead_common::colour as c;
use brickstead_common::fauna::Species;
use brickstead_common::fauna::band::{Band, BandNews, air, own};
use brickstead_common::shape::Colour;
use brickstead_worldgen::SEA_LEVEL;
use glam::{DQuat, DVec3, Vec3};

mod bats;

use crate::avatar::{MIDDLE_AT, Model};
use crate::mesh::SectionMesh;
use crate::renderer::Placed;
use crate::sound::Sound;
use crate::terrain::Terrain;

/// How far off (units) they're forgotten.
const GONE: f64 = 5200.0;
/// The longest step (seconds) they're moved by at once.
const STEP: f64 = 0.05;
/// Between these heights of the eye there's a sky for them.
const SKY: std::ops::Range<f64> = -1500.0..6000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Starling,
    Gull,
    Goose,
    /// Few, and going round where the air goes up.
    Buzzard,
    /// All over the place, at dusk and before dawn.
    Bat,
}

/// How those that are each player's own fly.
struct Traits {
    /// Fewest and most in a flock.
    many: (u64, u64),
    /// Units a second.
    speed: f64,
    /// How much room each keeps (units).
    room: f64,
    /// How far over the ground they fly, at the least (units).
    over: f64,
    /// How much their way winds (radians).
    winds: f64,
}

impl Kind {
    const ALL: [Kind; 5] = [
        Kind::Starling,
        Kind::Gull,
        Kind::Goose,
        Kind::Buzzard,
        Kind::Bat,
    ];
    /// Parts to a bird: its body and its wings, right and left.
    const PARTS: usize = 3;

    /// Which one the server means.
    fn of(kind: air::Kind) -> Self {
        match kind {
            air::Kind::Starling => Kind::Starling,
            air::Kind::Goose => Kind::Goose,
            air::Kind::Gull => Kind::Gull,
        }
    }

    /// Wingbeats a second, and how much of the time it glides.
    fn beats(self) -> (f64, f64) {
        match self {
            Kind::Starling => (7.0, 0.25),
            Kind::Gull => (2.2, 0.6),
            Kind::Goose => (2.8, 0.0),
            Kind::Buzzard => (1.6, 0.93),
            Kind::Bat => (8.0, 0.0),
        }
    }

    /// What's heard of a flock, and how often (seconds).
    fn calls(self) -> (Sound, f64) {
        match self {
            Kind::Starling => (Sound::Starlings, 16.0),
            Kind::Gull => (Sound::Gull, 9.0),
            Kind::Goose => (Sound::Goose, 5.0),
            Kind::Buzzard => (Sound::Eagle, 40.0),
            Kind::Bat => (Sound::Bat, 3.0),
        }
    }

    /// Half how wide its wings are, half how long it is, and the colours of
    /// its body and its wings, by the body and at the tips.
    fn build(self) -> (f32, f32, [Colour; 3]) {
        match self {
            Kind::Starling => (7.0, 4.2, [c::BLACK, c::DARK_GREY, c::BLACK]),
            Kind::Gull => (14.0, 7.0, [c::WHITE, c::LIGHT_GREY, c::DARK_GREY]),
            Kind::Goose => (15.0, 10.0, [c::BROWN, c::DARK_TAN, c::DARK_GREY]),
            Kind::Buzzard => (19.0, 8.0, [c::BROWN, c::BROWN, c::BLACK]),
            Kind::Bat => (14.0, 6.0, [c::BROWN, c::BLACK, c::BLACK]),
        }
    }

    fn parts(self) -> [Model; Self::PARTS] {
        let (span, long, [coat, wing, tip]) = self.build();
        let v = Vec3::new;
        let (w, h) = (0.24 * long, 0.22 * long);
        // Facing -Z, about its middle.
        let ring = |z: f32, k: f32, y: f32| {
            vec![
                v(w * k, y, z),
                v(0.0, y + h * k, z),
                v(-w * k, y, z),
                v(0.0, y - h * k, z),
            ]
        };
        let mut body = Model::default();
        // (Geese stretch their necks out.)
        let neck = if self == Kind::Goose { 0.42 } else { 0.75 };
        body.loft(
            &[
                ring(-long, 0.12, 0.06 * long),
                ring(-0.72 * long, neck, 0.05 * long),
                ring(-0.35 * long, neck.max(0.5), 0.0),
                ring(0.05 * long, 1.0, 0.0),
                ring(0.5 * long, 0.6, 0.0),
                ring(long, 0.25, 0.04 * long),
            ],
            coat,
        );
        let wing = |side: f32| {
            let mut m = Model::default();
            // (Bats' are all skin, from the shoulder to the legs.)
            let broad = if self == Kind::Bat { 1.0 } else { 0.42 };
            let deep = broad * long.min(0.6 * span);
            // Swept back towards the tips.
            let ring = |t: f32| {
                let half = deep * (1.0 - 0.8 * t * t);
                let mid = -0.15 * long + 0.45 * deep * t * (1.0 + t);
                let thick = 0.4 * (1.0 - 0.6 * t);
                let x = side * span * t;
                vec![
                    v(x, thick, mid - half),
                    v(x, thick, mid + half),
                    v(x, -thick, mid + half),
                    v(x, -thick, mid - half),
                ]
            };
            m.loft(&[ring(0.0), ring(0.4), ring(0.75)], wing);
            m.loft(&[ring(0.75), ring(1.0)], tip);
            m
        };
        [body, wing(1.0), wing(-1.0)]
    }
}

struct Bird {
    at: DVec3,
    vel: DVec3,
    /// How it leans into its turns.
    bank: f64,
    /// How far through its wingbeat it is (turns), and its own pace.
    beat: f64,
    own: f64,
}

impl Bird {
    fn new(at: DVec3, vel: DVec3, (beat, own): (f64, f64)) -> Self {
        Self {
            at,
            vel,
            bank: 0.0,
            beat,
            own,
        }
    }

    /// Its wings go on, by `dt` seconds.
    fn beats(&mut self, kind: Kind, dt: f64) {
        self.beat = (self.beat + kind.beats().0 * (0.9 + 0.2 * self.own) * dt).fract();
    }

    /// It's at `at`, `dt` seconds on: which way it flies and leans follows.
    fn flies_to(&mut self, at: DVec3, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let vel = (at - self.at) / dt;
        if self.vel == DVec3::ZERO || vel.length() > 2000.0 {
            // (It's just come.)
            self.vel = if vel.length() > 2000.0 { self.vel } else { vel };
            self.at = at;
            return;
        }
        let was = self.vel;
        self.vel += (vel - self.vel) * (5.0 * dt).min(1.0);
        self.at = at;
        let across = DVec3::new(-was.z, 0.0, was.x).normalize_or_zero();
        let push = (self.vel - was).dot(across) / dt;
        let lean = (-push / (1.6 * self.vel.length().max(50.0))).clamp(-0.9, 0.9);
        self.bank += (lean - self.bank) * (4.0 * dt).min(1.0);
    }
}

/// One that the server says is there.
struct Flight {
    id: u16,
    kind: Kind,
    band: Band,
    birds: Vec<Bird>,
    age: f64,
    call: f64,
}

/// One that's this player's own.
struct Flock {
    kind: Kind,
    birds: Vec<Bird>,
    /// The point they follow, the way it's going, and how high over the
    /// ground.
    lead: DVec3,
    way: f64,
    high: f64,
    /// Seconds since it came, and until the ground ahead is looked at.
    age: f64,
    look: f64,
    floor: f64,
    /// What they go round, if they do: rising air.
    round: Option<DVec3>,
    /// And until they're heard again.
    call: f64,
}

#[derive(Default)]
pub struct Flocks {
    /// Its first part among the figures'.
    first: usize,
    flights: Vec<Flight>,
    all: Vec<Flock>,
    /// Seconds until another comes, and until rising air's looked for.
    next: f64,
    next_round: f64,
    /// Calls, and where from, since last taken.
    heard: Vec<(Sound, DVec3)>,
    rng: Random,
    bats: bats::Bats,
    /// Dev aid: how many flocks have been asked for.
    asked: f64,
}

/// Random numbers.
#[derive(Default)]
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    /// One from 0 to 1.
    pub fn chance(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl Traits {
    fn of(kind: Kind) -> Self {
        match kind {
            Kind::Buzzard => Self {
                many: (3, 6),
                speed: 190.0,
                room: 85.0,
                over: 1100.0,
                winds: 0.0,
            },
            // (Bats: no others are a player's own.)
            _ => Self {
                many: (14, 32),
                speed: 210.0,
                room: 34.0,
                over: 230.0,
                winds: 1.3,
            },
        }
    }
}

/// How far off (units) birds are seen going round in rising air, how wide
/// they go round, and how long they stay (seconds).
const ROUND_FROM: f64 = 4200.0;
const ROUND: f64 = 260.0;
const ROUND_FOR: f64 = 150.0;

/// What it's like out, for birds.
pub struct Out {
    /// Time of day, 0 to 1 from midnight.
    pub hour: f64,
    /// How hard it rains or snows, and storms, 0 to 1.
    pub foul: f64,
}

impl Out {
    /// `day` days on, in weather that's `here` ([`crate::weather::View`]).
    pub fn new(day: f64, [_, rain, _, storm]: [f32; 4]) -> Self {
        Self {
            hour: day.rem_euclid(1.0),
            foul: rain.max(storm) as f64,
        }
    }

    fn fair(&self) -> bool {
        (0.25..0.77).contains(&self.hour) && self.foul < 0.25
    }

    /// Whether bats are out hunting.
    fn dusk(&self) -> bool {
        let hours = [0.76..0.86, 0.17..0.23];
        hours.iter().any(|h| h.contains(&self.hour)) && self.foul < 0.25
    }
}

impl Flocks {
    /// Their parts, to be drawn as figures' parts from `first` on.
    pub fn new(first: usize, seed: u64) -> (Self, Vec<SectionMesh>) {
        let mut flocks = Self {
            first,
            rng: Random::new(seed),
            ..Self::default()
        };
        flocks.next = 40.0 + 120.0 * flocks.chance();
        let meshes = Kind::ALL.into_iter().flat_map(|k| k.parts()).map(|m| m.0);
        (flocks, meshes.collect())
    }

    pub fn clear(&mut self) {
        self.flights.clear();
        self.all.clear();
        self.bats.clear();
    }

    fn chance(&mut self) -> f64 {
        self.rng.chance()
    }

    /// What the server says of them.
    pub fn told(&mut self, news: &BandNews) {
        self.flights.retain(|f| !news.gone.contains(&f.id));
        for (id, band) in &news.come {
            if band.species != Species::Flock {
                continue;
            }
            let bird = |k| {
                let at = band.place(k, news.tick as f64).unwrap_or(band.home());
                let own = |n| own(band.seed, k, n);
                Bird::new(at, DVec3::ZERO, (own(20), own(21)))
            };
            self.flights.retain(|f| f.id != *id);
            self.flights.push(Flight {
                id: *id,
                kind: Kind::of(air::Kind::of(band.variant)),
                birds: band.members().map(bird).collect(),
                band: band.clone(),
                age: 0.0,
                call: 1.0,
            });
        }
        for (id, change) in &news.news {
            if let Some(f) = self.flights.iter_mut().find(|f| f.id == *id) {
                f.band.change(change.clone());
            }
        }
    }

    /// Those the server says are there, `dt` seconds on, at `clock` by its
    /// ticks.
    pub fn fly(&mut self, dt: f64, clock: f64) {
        for f in &mut self.flights {
            f.age += dt;
            f.band.forget(clock.max(0.0) as u32);
            for (k, b) in f.birds.iter_mut().enumerate() {
                if let Some(at) = f.band.place(k, clock) {
                    b.flies_to(at, dt);
                    b.beats(f.kind, dt);
                }
            }
            f.call -= dt;
            if f.call < 0.0 && !f.birds.is_empty() {
                let (sound, every) = f.kind.calls();
                f.call = every * (0.5 + self.rng.chance());
                let who = (self.rng.chance() * f.birds.len() as f64) as usize;
                self.heard.push((sound, f.birds[who].at));
            }
        }
    }

    /// `dt` seconds on for those of one's own, seen from `eye`.
    pub fn step(&mut self, dt: f64, eye: DVec3, out: &Out, terrain: &Terrain) {
        (self.bats).step(dt, eye, terrain, &mut self.rng, &mut self.heard);
        if !SKY.contains(&eye.y) {
            self.all.clear();
            return;
        }
        let ground = |x: f64, z: f64| terrain.tops(x, z).max(SEA_LEVEL as f64);
        self.next -= dt;
        if self.next < 0.0 {
            self.next = 90.0 + 300.0 * self.chance();
            if self.all.len() < 2 && out.dusk() {
                // (They're no higher than the trees, and seen only near by.)
                self.next *= 0.3;
                let from = self.chance() * TAU;
                self.come(Kind::Bat, eye, from, 1500.0, ground);
            }
        }
        for k in 0..self.all.len() {
            let (chance, who) = (self.chance(), self.chance());
            let f = &mut self.all[k];
            f.step(dt, ground);
            f.call -= dt;
            if f.call < 0.0 {
                let (sound, every) = f.kind.calls();
                f.call = every * (0.5 + chance);
                let bird = &f.birds[(who * f.birds.len() as f64) as usize];
                self.heard.push((sound, bird.at));
            }
        }
        for f in self.all.iter_mut().filter(|f| f.age > ROUND_FOR) {
            f.round = None;
        }
        self.all
            .retain(|f| (f.lead - eye).with_y(0.0).length() < GONE);
    }

    /// Buzzards go round in the rising air near `eye`, `dt` seconds on: how
    /// one on a glider can find it.
    pub fn soar(
        &mut self,
        dt: f64,
        eye: DVec3,
        out: &Out,
        (weather, clock): (&WeatherState, Option<Clock>),
    ) {
        self.next_round -= dt;
        if self.next_round > 0.0 || !SKY.contains(&eye.y) || !out.fair() {
            return;
        }
        self.next_round = 6.0;
        if self.all.iter().any(|f| f.round.is_some()) {
            return;
        }
        let best = clock.and_then(|c| weather.best_lift(eye, out.hour, c));
        if let Some(at) = best.filter(|b| (*b - eye).with_y(0.0).length() < ROUND_FROM) {
            self.go_round(at);
        }
    }

    /// Have some come that go round `at`. (They're there already, when one
    /// comes near.)
    fn go_round(&mut self, at: DVec3) {
        let from = self.chance() * TAU;
        self.come(Kind::Buzzard, at, from, ROUND, |_, _| at.y);
        if let Some(f) = self.all.last_mut() {
            f.round = Some(at);
        }
    }

    pub fn take_heard(&mut self) -> Vec<(Sound, DVec3)> {
        std::mem::take(&mut self.heard)
    }

    /// Dev aid: bats in all caves, and what to say to the server for flocks of
    /// all kinds, one after another, `dt` seconds on (BRICKSTEAD_FLOCKS=1).
    pub fn all_come(&mut self, dt: f64) -> Option<String> {
        self.bats.everywhere = true;
        let was = self.asked;
        self.asked += dt / 3.0;
        let due = self.asked.floor() > was.floor();
        let kind = air::NAMES[self.asked as usize % air::NAMES.len()];
        due.then(|| format!("/animal {kind}"))
    }

    /// A flock, `far` off at bearing `from`, to pass near by.
    fn come(
        &mut self,
        kind: Kind,
        eye: DVec3,
        from: f64,
        far: f64,
        ground: impl Fn(f64, f64) -> f64,
    ) {
        let t = Traits::of(kind);
        let off = DVec3::new(from.sin(), 0.0, from.cos()) * far;
        let mut lead = eye + off;
        let past = DVec3::new(self.chance() - 0.5, 0.0, self.chance() - 0.5) * 1600.0;
        let to = past - off;
        let high = t.over * (1.0 + 0.8 * self.chance());
        let floor = ground(lead.x, lead.z);
        lead.y = floor + high;
        let way = to.x.atan2(to.z);
        let many = t.many.0 + (self.chance() * (t.many.1 - t.many.0 + 1) as f64) as u64;
        let wide = t.room * (many as f64).cbrt();
        let birds = (0..many)
            .map(|_| {
                let at = lead
                    + DVec3::new(
                        self.chance() - 0.5,
                        0.4 * (self.chance() - 0.5),
                        self.chance() - 0.5,
                    ) * 2.0
                        * wide;
                let vel = DVec3::new(way.sin(), 0.0, way.cos()) * t.speed;
                Bird::new(at, vel, (self.chance(), self.chance()))
            })
            .collect();
        self.all.push(Flock {
            kind,
            birds,
            lead,
            way,
            high,
            age: 0.0,
            look: 0.0,
            floor,
            round: None,
            call: 1.0,
        });
    }

    /// Their parts, to be drawn.
    pub fn placed(&self) -> impl Iterator<Item = Placed> {
        let hanging = self.bats.poses();
        let first = self.first_of(Kind::Bat);
        let hanging = hanging.flat_map(move |p| parts(first, p.at, 1.0, p.rot, p.wings));
        let own = self.all.iter().map(|f| (f.kind, f.age, &f.birds));
        let flights = self.flights.iter().map(|f| (f.kind, f.age, &f.birds));
        own.chain(flights)
            .flat_map(move |(kind, age, birds)| {
                let first = self.first_of(kind);
                let glide = kind.beats().1;
                // (There from nothing, far off.)
                let size = (age / 1.5).min(1.0);
                birds.iter().flat_map(move |b| {
                    let v = b.vel.normalize_or(DVec3::NEG_Z);
                    let body = DQuat::from_rotation_y((-v.x).atan2(-v.z))
                        * DQuat::from_rotation_x(v.y.clamp(-1.0, 1.0).asin())
                        * DQuat::from_rotation_z(b.bank);
                    // Beating its wings, or holding them out.
                    let turn = (age * 0.35 + 7.0 * b.own).fract();
                    let beats = ((turn - glide) * 8.0).clamp(0.0, 1.0);
                    let up = 0.12 + beats * (0.1 + 0.65 * (b.beat * TAU).sin());
                    parts(first, b.at, size, body, up)
                })
            })
            .chain(hanging)
    }

    fn first_of(&self, kind: Kind) -> usize {
        let kind = Kind::ALL.iter().position(|&k| k == kind).unwrap_or(0);
        self.first + kind * Kind::PARTS
    }
}

/// The parts, from `first` on, of one at `at` turned as `body`, its wings up
/// by so many radians.
fn parts(first: usize, at: DVec3, size: f64, body: DQuat, up: f64) -> impl Iterator<Item = Placed> {
    (0..Kind::PARTS).map(move |k| {
        let rot = match k {
            0 => body,
            1 => body * DQuat::from_rotation_z(up),
            _ => body * DQuat::from_rotation_z(-up),
        };
        // Meshed about their joints, in the middle of the mesh.
        let at = at - rot * DVec3::splat(MIDDLE_AT) * size;
        (first + k, at, size as f32, rot)
    })
}

impl Flock {
    fn step(&mut self, dt: f64, ground: impl Fn(f64, f64) -> f64) {
        let t = Traits::of(self.kind);
        self.look -= dt;
        if self.look < 0.0 {
            // Over what's ahead in time.
            self.look = 0.7;
            let way = self.lead_way(&t);
            self.floor = (0..4)
                .map(|k| self.lead + way * 350.0 * k as f64)
                .map(|p| ground(p.x, p.z))
                .fold(f64::MIN, f64::max);
        }
        let mut left = dt.min(0.25);
        while left > 0.0 {
            let dt = left.min(STEP);
            left -= dt;
            self.fly(dt, &t);
        }
    }

    /// The way its point is going: on the whole one way, but winding.
    fn lead_way(&self, t: &Traits) -> DVec3 {
        if let Some(middle) = self.round {
            let off = (self.lead - middle).with_y(0.0);
            let out = off.normalize_or(DVec3::X);
            let back = ((off.length() - ROUND) / ROUND).clamp(-1.0, 1.0);
            return (DVec3::new(-out.z, 0.0, out.x) - out * back).normalize();
        }
        let a = self.way + t.winds * ((0.37 * self.age).sin() + 0.45 * (0.83 * self.age).sin());
        DVec3::new(a.sin(), 0.0, a.cos())
    }

    fn fly(&mut self, dt: f64, t: &Traits) {
        self.age += dt;
        let way = self.lead_way(t);
        self.lead += way * t.speed * 0.92 * dt;
        let up = self.floor + self.high - self.lead.y;
        self.lead.y += up.clamp(-120.0, 220.0) * dt;
        let was: Vec<(DVec3, DVec3)> = self.birds.iter().map(|b| (b.at, b.vel)).collect();
        let near = 3.0 * t.room;
        for (i, b) in self.birds.iter_mut().enumerate() {
            let mut push = DVec3::ZERO;
            {
                let (mut apart, mut flow, mut middle, mut n) =
                    (DVec3::ZERO, DVec3::ZERO, DVec3::ZERO, 0.0);
                for (j, &(at, vel)) in was.iter().enumerate() {
                    let off = b.at - at;
                    let d = off.length();
                    if i == j || d > near {
                        continue;
                    }
                    if d < t.room {
                        apart += off / d.max(0.5) * (1.0 - d / t.room);
                    }
                    flow += vel;
                    middle += at;
                    n += 1.0;
                }
                push += apart * 2.2 * t.speed;
                if n > 0.0 {
                    push += (flow / n - b.vel) * 1.1 + (middle / n - b.at) * 0.5;
                }
                // After their point, that swirls about for each a bit
                // differently, so the swarm bulges and stretches.
                let a = 0.9 * self.age + 2.4 * b.own;
                let swirl = DVec3::new(a.sin(), 0.45 * (1.3 * a).cos(), (0.8 * a).cos());
                let to = self.lead + swirl * 2.6 * t.room - b.at;
                push += to.clamp_length_max(400.0) * 1.5;
            }
            let push = push.clamp_length_max(3.0 * t.speed);
            let across = DVec3::new(-b.vel.z, 0.0, b.vel.x).normalize_or_zero();
            b.vel += push * dt;
            // They climb and dive less than they turn.
            b.vel.y = b.vel.y.clamp(-0.4 * t.speed, 0.35 * t.speed);
            let speed = b.vel.length().max(1.0);
            b.vel *= speed.clamp(0.75 * t.speed, 1.35 * t.speed) / speed;
            b.at += b.vel * dt;
            let lean = (-push.dot(across) / (1.6 * t.speed)).clamp(-0.9, 0.9);
            b.bank += (lean - b.bank) * (4.0 * dt).min(1.0);
            b.beats(self.kind, dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::fauna::band::{Change, Lead};

    /// One's own flocks, after `secs` over ground at `y`.
    fn flown(secs: f64, y: f64) -> Vec<Flock> {
        let (mut flocks, _) = Flocks::new(0, 7);
        for kind in [Kind::Buzzard, Kind::Bat] {
            flocks.come(kind, DVec3::ZERO, 1.0, 4600.0, |_, _| y);
        }
        for f in &mut flocks.all {
            for _ in 0..(secs * 60.0) as usize {
                f.step(1.0 / 60.0, |_, _| y);
            }
        }
        flocks.all
    }

    #[test]
    fn a_flock_stays_together_and_apart() {
        for f in flown(12.0, 0.0) {
            let t = Traits::of(f.kind);
            let n = f.birds.len() as f64;
            let middle = f.birds.iter().map(|b| b.at).sum::<DVec3>() / n;
            let wide = f.birds.iter().map(|b| b.at.distance(middle)).sum::<f64>() / n;
            assert!(wide < 8.0 * t.room, "{:?}: {wide}", f.kind);
            let mut close = 0;
            for (i, a) in f.birds.iter().enumerate() {
                let near = |b: &Bird| a.at.distance(b.at) < 0.2 * t.room;
                close += f.birds[..i].iter().filter(|b| near(b)).count();
            }
            assert!(close <= f.birds.len() / 10, "{:?}: {close}", f.kind);
        }
    }

    #[test]
    fn flocks_pass_by_over_the_ground() {
        // (Ground that's far higher than where they came.)
        for f in flown(9.0, 800.0) {
            let near = f.lead.with_y(0.0).length();
            // (Bats flit about, and take their time.)
            let on = if f.kind == Kind::Bat { 80.0 } else { 800.0 };
            assert!(near < 4600.0 - on, "{:?} came no nearer: {near}", f.kind);
            for b in &f.birds {
                assert!(b.at.y > 900.0, "{:?} at {}", f.kind, b.at.y);
            }
        }
    }

    #[test]
    fn birds_stay_in_at_night_and_in_the_rain() {
        let out = |hour, foul| Out { hour, foul }.fair();
        assert!(out(0.5, 0.0));
        assert!(!out(0.9, 0.0));
        assert!(!out(0.5, 0.8));
        assert!(
            Out {
                hour: 0.8,
                foul: 0.0
            }
            .dusk()
        );
    }

    #[test]
    fn birds_are_drawn_by_their_own_parts() {
        let (mut flocks, meshes) = Flocks::new(5, 7);
        assert_eq!(meshes.len(), Kind::ALL.len() * Kind::PARTS);
        flocks.told(&BandNews {
            tick: 100,
            come: vec![(9, geese())],
            ..BandNews::default()
        });
        for k in 0..60 {
            flocks.fly(1.0 / 60.0, 100.0 + 0.5 * k as f64);
        }
        let drawn: Vec<Placed> = flocks.placed().collect();
        assert_eq!(drawn.len(), 9 * Kind::PARTS);
        assert!(drawn.iter().all(|p| (11..14).contains(&p.0)));
        // They fly nose first, the way they go.
        for b in &flocks.flights[0].birds {
            assert!((b.vel - DVec3::X * 270.0).length() < 40.0, "{}", b.vel);
        }
        flocks.told(&BandNews {
            gone: vec![9],
            ..BandNews::default()
        });
        assert_eq!(flocks.placed().count(), 0);
    }

    /// Nine that fly along X.
    fn geese() -> Band {
        let what = (Species::Flock, air::Kind::Goose as u8);
        let mut band = Band::new(what, 3, DVec3::Y * 900.0, 9, 50.0);
        for tick in [90, 200] {
            let secs = (tick - 90) as f64 / 30.0;
            let knot = band.knot(
                tick,
                &Lead {
                    at: DVec3::new(270.0 * secs, 900.0, 0.0),
                    vel: DVec3::X * 270.0,
                    clear: 900.0,
                    down: 200.0,
                    up: 200.0,
                    alarm: 0.0,
                },
            );
            band.change(Change::Knot(knot));
        }
        band
    }

    #[test]
    fn buzzards_go_round_in_rising_air() {
        let (mut flocks, _) = Flocks::new(0, 7);
        let middle = DVec3::new(2000.0, 100.0, 0.0);
        flocks.go_round(middle);
        let f = &mut flocks.all[0];
        for _ in 0..60 * 60 {
            f.step(1.0 / 60.0, |_, _| 100.0);
            let far = (f.lead - middle).with_y(0.0).length();
            assert!((0.5 * ROUND..2.0 * ROUND).contains(&far), "{far} off");
        }
    }
}
