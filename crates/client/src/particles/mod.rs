//! Client-side scenery, little cubes meshed afresh each frame on a fine
//! grid and drawn like scaled terrain:
//!
//! - bits of brick that fly out when a brick is broken, in its colour,
//!   thrown out and up, falling and shrinking away within a second;
//! - bubbles rising from the lava of volcanoes under the sea, wobbling up
//!   to the surface, where they pop;
//! - smoke drifting up out of volcanoes' craters on land;
//! - drops falling from some of the stalactites in caves;
//! - spray jumping up white where a river's water lands below a fall;
//! - what the wind carries off: leaves from the trees, a few on a fair day
//!   and many in a storm, tumbling along until they land; in a gale bits of
//!   grass and snow off the ground too, and spray off the great oceans'
//!   breaking crests;
//! - what volcanoes throw out as they erupt (`erupting.rs`);
//! - steam and drops in the backrooms (`rooms.rs`);
//! - steam where fluids meet (`quench.rs`);
//! - what foes' blows throw up (`fights.rs`), and wheels (`wheels.rs`).
//!
//! Everything but eruptions is meshed around the camera, so only what's within reach of
//! it (half the grid) is drawn.

use brickstead_common::colour;
use brickstead_common::weather::Forced;
use brickstead_worldgen::{SEA_LEVEL, eruption, volcano};
use glam::DVec3;

use crate::mesh::{Quad, SectionMesh, pack_pos};

mod erupting;
mod fights;
mod quench;
mod rooms;
mod wheels;

/// Units per mesh unit: particles are placed to a unit.
pub const SCALE: f32 = 1.0;
/// And in the mesh of what's further off (`Particles::far_mesh`).
pub const FAR_SCALE: f32 = fights::COARSE;
/// At most this many particles at once; vents stop puffing past it.
const MAX: usize = 800;
/// Vents puff only this close to the camera, in units.
const VENT_REACH: f64 = 1500.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Brass,
    Bit,
    Bubble,
    Smoke,
    Spray,
    /// A leaf (or a bit of grass) on the wind.
    Leaf,
    /// Snow blown off the ground, or spray off a wave.
    Drift,
    /// Spray off rocks a wave has hit.
    Surf,
    /// A spark off lava, whirled up by the heat.
    Spark,
    /// Glowing dust, sinking slowly.
    Mote,
    /// Lava thrown up by a bubble bursting.
    Blob,
    /// The fire out of a jet.
    Flame,
    /// Dust knocked out of something: it swells, slows and hangs there.
    Dust,
    /// Bright and gone at once: what a claw or a flash leaves.
    Slash,
    /// A drop of water, till it lands at that height.
    Drop(f64),
    /// Steam: it spreads, slows and rises.
    Steam,
    /// So big, and where it's put: lava and rocks of an eruption.
    Lump(f64),
}

/// A volcano's lava pool, as particles see it: its middle, its radius
/// (units), and whether it's under the sea.
#[derive(Clone, Copy, Debug)]
pub struct Vent {
    pub at: DVec3,
    pub radius: f64,
    pub underwater: bool,
    /// How angry it is now (`volcano::fury`).
    pub fury: f64,
}

impl Vent {
    /// Whether `at` is over it.
    fn over(&self, at: DVec3) -> bool {
        (at - self.at).with_y(0.0).length() < self.radius
    }
}

/// The vents of world `seed` near `cam`, at `secs` on the weather's clock.
pub fn vents_near(seed: u64, cam: DVec3, (secs, forced): (f64, Option<Forced>)) -> Vec<Vent> {
    let (x, z) = (cam.x as i64, cam.z as i64);
    let r = VENT_REACH as i64;
    volcano::near(seed, (x - r, x + r), (z - r, z + r), 0)
        .map(|v| Vent {
            at: DVec3::new(v.x as f64, v.lava as f64, v.z as f64),
            radius: v.pool() as f64,
            underwater: v.underwater,
            fury: eruption::fury(&v, secs, forced) as f64,
        })
        .collect()
}
/// How many bits a broken brick makes, how long they last (seconds), how
/// big they start (units), and how hard they fall (units per second²).
const COUNT: usize = 14;
const LIFE: f64 = 0.8;
const SIZE: f64 = 3.0;
const GRAVITY: f64 = 1500.0;
/// How long spray lasts (seconds), and how near the camera falls spray.
const SPRAY_LIFE: f64 = 0.6;
const SPRAY_REACH: f64 = 450.0;

/// How long leaves blow about, and snow and spray (seconds); how many there
/// are at most; and how far from the camera they come loose (units).
const LEAF_LIFE: f64 = 9.0;
const SURF_LIFE: f64 = 1.1;
const SPARK_LIFE: f64 = 2.4;
const MOTE_LIFE: f64 = 1.8;
const BLOB_LIFE: f64 = 1.6;
const FLAME_LIFE: f64 = 0.16;
const DRIFT_LIFE: f64 = 1.6;
/// How near (units) stalactites are that are seen to drip, and how often one
/// does (seconds, on the whole).
const DRIPS_WITHIN: f64 = 320.0;
const DRIPS_EVERY: f64 = 3.5;
const LEAVES: usize = 210;
const BLOWN_FROM: f64 = 480.0;
/// How far off (units, along an axis) particles are drawn (`mesh`).
const DRAWN: f64 = 505.0;
/// How many spots are tried for each leaf that's to come loose.
const TRIES: f64 = 6.0;

struct Particle {
    pos: DVec3,
    vel: DVec3,
    age: f64,
    colour: u16,
    kind: Kind,
}

impl Particle {
    /// How long it lasts, in seconds.
    fn life(&self) -> f64 {
        match self.kind {
            Kind::Brass => 0.48,
            Kind::Bit => LIFE,
            Kind::Bubble => 30.0,
            Kind::Smoke => 7.0,
            Kind::Spray => SPRAY_LIFE,
            Kind::Leaf => LEAF_LIFE,
            Kind::Drift => DRIFT_LIFE,
            Kind::Surf => SURF_LIFE,
            Kind::Spark => SPARK_LIFE,
            Kind::Mote => MOTE_LIFE,
            Kind::Blob => BLOB_LIFE,
            Kind::Flame => FLAME_LIFE,
            Kind::Dust => fights::DUST_LIFE,
            Kind::Slash => fights::SLASH_LIFE,
            Kind::Drop(_) => 3.0,
            Kind::Steam => rooms::STEAM_LIFE,
            Kind::Lump(_) => 1.0,
        }
    }

    /// How big it is now, in units.
    fn size(&self) -> f64 {
        match self.kind {
            Kind::Brass => 1.0,
            Kind::Bit => SIZE * (1.0 - self.age / LIFE),
            Kind::Bubble => (3.0 + self.age * 0.3).min(6.0),
            Kind::Smoke => (8.0 + self.age * 5.0) * (1.0 - (self.age / 7.0).powi(4)),
            Kind::Spray => 3.0 * (1.0 - self.age / SPRAY_LIFE),
            Kind::Leaf => 5.0 * ((LEAF_LIFE - self.age) / 0.8).min(1.0),
            Kind::Drift => 4.0 * (1.0 - self.age / DRIFT_LIFE),
            Kind::Surf => 6.0 * (1.0 - self.age / SURF_LIFE),
            Kind::Spark => 2.0 * (1.0 - self.age / SPARK_LIFE).sqrt(),
            Kind::Mote => 1.6 * (1.0 - self.age / MOTE_LIFE).sqrt(),
            Kind::Blob => 2.0 + 3.0 * (1.0 - self.age / BLOB_LIFE),
            Kind::Flame => 10.0 * (1.0 - self.age / FLAME_LIFE),
            Kind::Dust => {
                let k = self.age / fights::DUST_LIFE;
                (3.0 + 5.0 * k.sqrt()) * (1.0 - k * k)
            }
            Kind::Slash => 4.5 * (1.0 - self.age / fights::SLASH_LIFE).sqrt(),
            Kind::Drop(_) => 2.0,
            Kind::Lump(size) => size,
            Kind::Steam => {
                let k = self.age / rooms::STEAM_LIFE;
                (2.5 + 11.0 * k.sqrt()) * (1.0 - k * k)
            }
        }
    }

    /// Its sides now, in units: leaves are thin, and turn over and over as
    /// they fly.
    fn sides(&self, times: f64) -> [i32; 3] {
        let s = (self.size() * times).round() as i32;
        let mut sides = [s; 3];
        if self.kind == Kind::Brass {
            sides[(self.age * 18.) as usize % 3] = 2;
        }
        if self.kind == Kind::Leaf {
            let turn = if self.vel == DVec3::ZERO {
                1
            } else {
                (self.age * 5.0 + self.vel.z * 0.02).rem_euclid(3.0) as usize
            };
            sides[turn] = s.min(1);
        }
        sides
    }

    /// `dt` seconds on, in that `wind`.
    fn go_on(&mut self, wind: DVec3, dt: f64) {
        self.age += dt;
        if self.age < 0.0 {
            return;
        }
        let p = self;
        let pull = GRAVITY * crate::camera::weight(p.pos.y);
        match p.kind {
            Kind::Bit | Kind::Brass => p.vel.y -= pull * dt,
            Kind::Spray | Kind::Surf => p.vel.y -= 0.5 * pull * dt,
            Kind::Bubble => {
                // Rising faster as they go, wobbling side to side.
                p.vel.y = (p.vel.y + 40.0 * dt).min(160.0);
                let w = (p.age * 5.0 + p.vel.x).sin() * 25.0;
                p.pos.x += w * dt;
            }
            Kind::Smoke => {
                p.vel.y *= 1.0 - 0.1 * dt;
            }
            Kind::Blob => p.vel.y -= 0.5 * pull * dt,
            Kind::Flame | Kind::Slash | Kind::Lump(_) => {}
            Kind::Dust => {
                let to = 0.15 * wind + DVec3::Y * 8.0;
                p.vel += (to - p.vel) * (4.0 * dt).min(1.0);
            }
            Kind::Drop(_) => p.vel.y -= pull * dt,
            Kind::Steam => p.vel += (DVec3::Y * 45.0 - p.vel) * (3.0 * dt).min(1.0),
            Kind::Spark => {
                // Up on the hot air, each its own way.
                let own = p.vel.z * 0.05 + p.age * 3.0;
                let to = DVec3::new((own * 1.7).sin() * 60.0, 90.0, (own * 1.3).cos() * 60.0);
                p.vel += (to - p.vel) * (1.6 * dt).min(1.0);
            }
            Kind::Mote => {
                // Down, from side to side.
                let a = p.age * 2.4 + p.vel.x;
                p.pos += DVec3::new(a.sin(), 0.0, (1.3 * a).cos()) * 6.0 * dt;
            }
            // (One lying still has landed.)
            Kind::Leaf if p.vel == DVec3::ZERO => {}
            Kind::Leaf => {
                // Each its own way, swirling.
                let own = p.colour as f64 + (LEAF_LIFE + p.pos.y) * 0.01;
                let (a, b) = (p.age * 2.6 + own, p.age * 1.7 + 2.0 * own);
                let swirl =
                    DVec3::new(a.sin(), 0.7 * b.sin(), a.cos()) * (30.0 + 0.22 * wind.length());
                let to = 0.6 * wind + swirl - DVec3::Y * 45.0;
                p.vel += (to - p.vel) * (2.5 * dt).min(1.0);
            }
            Kind::Drift => {
                let to = 1.2 * wind - DVec3::Y * 60.0;
                p.vel += (to - p.vel) * (3.0 * dt).min(1.0);
            }
        }
        if p.kind != Kind::Bubble {
            p.pos += p.vel * dt;
        } else {
            p.pos.y += p.vel.y * dt;
            p.pos.z += p.vel.z * dt;
        }
    }
}

#[derive(Default)]
pub struct Particles {
    list: Vec<Particle>,
    /// What blows have thrown up; not there yet before its age is 0.
    fights: Vec<Particle>,
    /// The wheels near the camera a frame ago: which, where their middle
    /// was, and how big they are.
    rolled: Vec<((u32, usize), DVec3, f64)>,
    /// xorshift state.
    rng: u64,
    /// Where the camera is, which the mesh is built around.
    focus: Option<DVec3>,
    /// The wind (units a second).
    wind: DVec3,
    /// The tips of the stalactites that drip near the camera, what the drops
    /// land on, and seconds till each one's next.
    tips: Vec<(DVec3, f64, f64)>,
    /// Seconds till they're looked for again.
    look: f64,
    /// Steam in the backrooms (`rooms.rs`).
    rooms: rooms::Rooms,
    /// Seconds till fluids that meet are heard again (`quench.rs`).
    hissed: f64,
    /// Volcanoes that erupt (`erupting.rs`).
    erupting: erupting::Eruptions,
}

impl Particles {
    /// Throw out bits from a broken brick filling `min`..`max` (units).
    pub fn burst(&mut self, min: DVec3, max: DVec3, colour: u16) {
        let centre = (min + max) / 2.0;
        for _ in 0..COUNT {
            let at = min + (max - min) * DVec3::new(self.next(), self.next(), self.next());
            let out = (at - centre).normalize_or(DVec3::Y) * (60.0 + 120.0 * self.next());
            let up = DVec3::Y * (100.0 + 150.0 * self.next());
            let age = self.next() * 0.2 * LIFE;
            self.list.push(Particle {
                pos: at,
                vel: out + up,
                age,
                colour,
                kind: Kind::Bit,
            });
        }
    }

    /// What a skunk has for whoever's behind it: a cloud from `at` along
    /// `dir`, that hangs about a little.
    pub fn puff(&mut self, at: DVec3, dir: DVec3) {
        for _ in 0..40 {
            let mut some = || 2.0 * self.next() - 1.0;
            let off = DVec3::new(some(), some(), some());
            let vel = dir * (120.0 + 420.0 * self.next()) + off * 110.0 + DVec3::Y * 90.0;
            let age = self.next() * 0.4 * DRIFT_LIFE;
            self.list.push(Particle {
                pos: at + 3.0 * off,
                vel,
                age,
                colour: brickstead_common::colour::LIME.0,
                kind: Kind::Drift,
            });
        }
    }

    /// A bit of glowing dust come off something at `at`.
    pub fn mote(&mut self, at: DVec3, colour: u16) {
        if self.list.len() >= MAX {
            return;
        }
        let off = DVec3::new(self.next() - 0.5, self.next() - 0.5, self.next() - 0.5);
        let (sinks, age) = (9.0 + 8.0 * self.next(), 0.5 * self.next());
        self.list.push(Particle {
            pos: at + 9.0 * off,
            vel: DVec3::new(8.0 * off.x, -sinks, 8.0 * off.z),
            age,
            colour,
            kind: Kind::Mote,
        });
    }

    /// A few bits of `colour` struck off at `at`.
    pub fn chip(&mut self, at: DVec3, colour: u16) {
        for _ in 0..4 {
            let out = DVec3::new(self.next() - 0.5, self.next(), self.next() - 0.5);
            let age = (0.4 + self.next() * 0.3) * LIFE;
            self.list.push(Particle {
                pos: at,
                vel: out * 110.0,
                age,
                colour,
                kind: Kind::Bit,
            });
        }
    }

    pub fn update(&mut self, dt: f64) {
        let surface = SEA_LEVEL as f64 - 2.0;
        let wind = self.wind;
        let mut landed = Vec::new();
        for all in [&mut self.list, &mut self.fights] {
            all.iter_mut().for_each(|p| p.go_on(wind, dt));
            all.retain(|p| {
                let there = match p.kind {
                    Kind::Bubble => p.pos.y >= surface,
                    Kind::Drop(floor) if p.pos.y < floor => {
                        landed.push(p.pos.with_y(floor));
                        true
                    }
                    _ => false,
                };
                p.age < p.life() && !there
            });
        }
        landed.into_iter().for_each(|at| self.dropped(at));
        self.thin_out();
    }

    /// Drops falling from some of the stalactites near the camera at `cam`,
    /// for `dt` seconds.
    pub fn drips(&mut self, cam: DVec3, terrain: &crate::terrain::Terrain, dt: f64) {
        self.look -= dt;
        if self.look < 0.0 {
            // (Looking takes some time, and they don't go anywhere.)
            self.look = 1.5;
            let was = std::mem::take(&mut self.tips);
            for (tip, floor) in terrain.dripping(cam, DRIPS_WITHIN) {
                let wait = was.iter().find(|w| w.0 == tip).map(|w| w.2);
                let wait = wait.unwrap_or_else(|| DRIPS_EVERY * self.next());
                self.tips.push((tip, floor, wait));
            }
        }
        let mut tips = std::mem::take(&mut self.tips);
        for (tip, floor, wait) in &mut tips {
            *wait -= dt;
            if *wait < 0.0 && self.list.len() < MAX {
                *wait = DRIPS_EVERY * (0.4 + self.next());
                self.list.push(Particle {
                    pos: *tip,
                    vel: DVec3::ZERO,
                    age: 0.0,
                    colour: colour::GLASS.0,
                    kind: Kind::Drop(*floor),
                });
            }
        }
        self.tips = tips;
    }

    /// Lava flung out of an angry volcano, in bursts.
    fn thrown(&mut self, cam: DVec3, v: &Vent, dt: f64) {
        let near = (v.at - cam).length() < 2.0 * VENT_REACH;
        if v.underwater || v.fury < 0.7 || !near || self.next() > 1.1 * dt {
            return;
        }
        for _ in 0..(8.0 + 22.0 * self.next()) as usize {
            if self.list.len() >= MAX {
                return;
            }
            let (a, out) = (self.next() * std::f64::consts::TAU, self.next());
            let aside = DVec3::new(a.cos(), 0.0, a.sin());
            let up = 380.0 + 420.0 * self.next();
            self.list.push(Particle {
                pos: v.at + aside * out * 0.4 * v.radius + DVec3::Y * 4.0,
                vel: aside * 170.0 * out + DVec3::Y * up,
                age: 0.0,
                colour: colour::LAVA.0,
                kind: Kind::Blob,
            });
        }
    }

    /// Puff bubbles and smoke out of the vents near the camera at `cam`,
    /// for `dt` seconds.
    pub fn vents(&mut self, cam: DVec3, vents: &[Vent], dt: f64) {
        self.focus = Some(cam);
        for v in vents {
            self.thrown(cam, v, dt);
            let near = (v.at - cam).length() < VENT_REACH;
            // (By the crater its smoke is drawn by `heat.wgsl`: bits of it
            // are too coarse to be among.)
            let by = !v.underwater && (v.at - cam).length() < v.radius + 500.0;
            if !near || by || self.list.len() >= MAX {
                continue;
            }
            let rate = if v.underwater {
                40.0
            } else {
                3.0 + 9.0 * v.fury
            };
            let n = rate * dt;
            let count = n.floor() as usize + (self.next() < n.fract()) as usize;
            for _ in 0..count {
                // Somewhere on the pool, a little over it.
                let (a, r) = (
                    self.next() * std::f64::consts::TAU,
                    self.next().sqrt() * v.radius,
                );
                let at = v.at + DVec3::new(a.cos() * r, 4.0, a.sin() * r);
                let p = if v.underwater {
                    Particle {
                        pos: at,
                        vel: DVec3::new(self.next() * 6.0, 30.0 + 40.0 * self.next(), 0.0),
                        age: 0.0,
                        colour: colour::GLASS.0,
                        kind: Kind::Bubble,
                    }
                } else {
                    let drift = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5) * 30.0;
                    Particle {
                        pos: at,
                        vel: drift + DVec3::Y * (60.0 + 40.0 * self.next()),
                        age: 0.0,
                        colour: if self.next() < 0.5 {
                            colour::DARK_GREY.0
                        } else {
                            colour::ASH.0
                        },
                        kind: Kind::Smoke,
                    }
                };
                self.list.push(p);
            }
        }
    }

    /// What comes off the lava near the camera at `cam` in `terrain`, for
    /// `dt` seconds: sparks, and here and there a bubble bursting and
    /// throwing some of it up. (Its smoke is drawn by `heat.wgsl`.)
    pub fn lava(&mut self, cam: DVec3, terrain: &crate::terrain::Terrain, vents: &[Vent], dt: f64) {
        self.focus = Some(cam);
        let n = 900.0 * dt;
        for _ in 0..(n as usize + (self.next() < n.fract()) as usize).min(60) {
            if self.list.len() >= MAX {
                return;
            }
            let (dx, dz) = (2.0 * self.next() - 1.0, 2.0 * self.next() - 1.0);
            let (at, what) = (cam + DVec3::new(dx, 0.0, dz) * DRAWN, self.next());
            // (Most of it lies still.)
            if what > 0.3 {
                continue;
            }
            // (A crater's is half-molten rock.)
            let crater = vents
                .iter()
                .find(|v| !v.underwater && v.over(at) && (v.at.y - cam.y).abs() < DRAWN);
            let Some(y) = crater
                .map(|v| v.at.y + 2.0)
                .or_else(|| terrain.lava_top(at))
            else {
                continue;
            };
            let at = at.with_y(y);
            let mut push =
                |vel: DVec3, age: f64, colour: brickstead_common::shape::Colour, kind| {
                    self.list.push(Particle {
                        pos: at,
                        vel,
                        age,
                        colour: colour.0,
                        kind,
                    });
                };
            let any = |s: f64| (s * 7919.0).fract() - 0.5;
            if what < 0.007 {
                // Thrown up, to come down again just as it's gone.
                for k in 0..7 {
                    let s = what * 1000.0 + k as f64 * 0.37;
                    let up = 190.0 + 170.0 * (any(s) + 0.5);
                    let vel = DVec3::new(any(s + 0.1), 0.0, any(s + 0.2)) * 110.0;
                    let flight = (4.0 * up / GRAVITY).min(BLOB_LIFE);
                    let (colour, kind) = if k < 5 {
                        (colour::LAVA, Kind::Blob)
                    } else {
                        (colour::FLAME, Kind::Spark)
                    };
                    let age = if k < 5 { BLOB_LIFE - flight } else { 0.8 };
                    push(vel + DVec3::Y * up, age, colour, kind);
                }
            } else if what < 0.2 {
                let vel = DVec3::new(any(what), 0.0, any(what + 0.3)) * 120.0;
                let up = 90.0 + 130.0 * (any(what + 0.6) + 0.5);
                push(
                    vel + DVec3::Y * up,
                    0.9 * (any(what + 0.8) + 0.5),
                    colour::FLAME,
                    Kind::Spark,
                );
            }
        }
    }

    /// Spray up from the feet of falls (`water::Currents::falls`) near
    /// the camera at `cam`, for `dt` seconds.
    pub fn spray(&mut self, cam: DVec3, falls: &[DVec3], dt: f64) {
        self.focus = Some(cam);
        for &f in falls {
            if (f - cam).length() > SPRAY_REACH || self.list.len() >= MAX {
                continue;
            }
            let n = 10.0 * dt;
            let count = n.floor() as usize + (self.next() < n.fract()) as usize;
            for _ in 0..count {
                let at = f + DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5) * 30.0;
                let out = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5) * 80.0;
                let vel = out + DVec3::Y * (90.0 + 90.0 * self.next());
                self.list.push(Particle {
                    pos: at,
                    vel,
                    age: 0.0,
                    colour: colour::WHITE.0,
                    kind: Kind::Spray,
                });
            }
        }
    }

    /// Drops thrown up where water has just come.
    pub fn rushes(&mut self, cam: DVec3, fronts: &[crate::glide::Front]) {
        for f in fronts {
            if f.at.distance(cam) > SPRAY_REACH || self.list.len() >= MAX {
                continue;
            }
            for _ in 0..f.wide.div_ceil(3).min(4) {
                let off = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5);
                let up = DVec3::Y * (40.0 + 70.0 * self.next());
                self.list.push(Particle {
                    pos: f.at + 12.0 * off + DVec3::Y * 3.0,
                    vel: 90.0 * off + up,
                    age: 0.0,
                    colour: colour::WHITE.0,
                    kind: Kind::Spray,
                });
            }
        }
    }

    /// Fire out of the running jets near the camera at `cam` for `dt`
    /// seconds: from each nozzle, the way it blows, and a little smoke.
    pub fn jets(&mut self, cam: DVec3, jets: impl Iterator<Item = (DVec3, DVec3)>, dt: f64) {
        for (at, out) in jets.filter(|j| j.0.distance(cam) < DRAWN) {
            let n = 110.0 * dt;
            for _ in 0..n.floor() as usize + (self.next() < n.fract()) as usize {
                if self.list.len() >= MAX {
                    return;
                }
                let mut some = || self.next() - 0.5;
                let off = DVec3::new(some(), some(), some());
                let smoke = self.next() < 0.06;
                let (colour, kind) = match self.next() {
                    _ if smoke => (colour::LIGHT_GREY, Kind::Drift),
                    x if x < 0.4 => (colour::LAMP, Kind::Flame),
                    _ => (colour::LAVA, Kind::Flame),
                };
                let (fast, late) = (self.next(), self.next());
                self.list.push(Particle {
                    pos: at + 9.0 * off,
                    vel: out * (260.0 + 160.0 * fast) + 60.0 * off,
                    age: late * 0.3 * FLAME_LIFE,
                    colour: colour.0,
                    kind,
                });
            }
        }
    }

    /// Let the wind, blowing as `hard` as that (0 to 1), carry things off
    /// round the camera at `cam` for `dt` seconds: from the `tops` of what
    /// stands in `terrain`, where they land again. Trees `shed` (0 to 1)
    /// leaves in autumn, wind or no wind.
    pub fn blow(
        &mut self,
        cam: DVec3,
        hard: f64,
        tops: &crate::weather::WeatherState,
        terrain: &crate::terrain::Terrain,
        shed: f64,
        dt: f64,
    ) {
        use brickstead_common::colour::Finish;
        self.focus = Some(cam);
        let way = tops.way();
        self.wind = way * (40.0 + 800.0 * hard);
        let brick = |at: DVec3, deep: i64| {
            let min = at.floor().as_i64vec3();
            let region = brickstead_common::lattice::WorldBox {
                min: min - glam::I64Vec3::new(0, deep, 0),
                max: min + glam::I64Vec3::ONE,
            };
            let mut found = None;
            let reg = terrain.registry();
            terrain.world().query(reg, region, |_, b| {
                // (Not flowers and grass.)
                if reg.get(b.kind.shape).is_some_and(|s| !s.is_soft()) {
                    found = Some(b.kind.colour);
                }
            });
            found
        };
        // What's blown past where it could be drawn makes room for more.
        self.list.retain(|p| {
            !matches!(p.kind, Kind::Leaf | Kind::Drift) || (p.pos - cam).abs().max_element() < DRAWN
        });
        let mut blown = 0;
        for p in &mut self.list {
            if !matches!(p.kind, Kind::Leaf | Kind::Drift) {
                continue;
            }
            blown += 1;
            // Against a wall it's thrown back a little, and slides down it.
            // (One still in the tree it's from gets out first.)
            let step = p.vel.with_y(0.0) * dt;
            let far = step.length();
            if far > 0.01 && brick(p.pos, 0).is_none() {
                let way = step / far;
                let looks = ((far + 4.0) / 6.0).ceil();
                let hit = (1..=looks as i32)
                    .any(|i| brick(p.pos + way * (far + 4.0) * i as f64 / looks, 0).is_some());
                if hit {
                    p.vel.x *= -0.15;
                    p.vel.z *= -0.15;
                    if p.kind == Kind::Drift {
                        p.age = p.life();
                    }
                }
            }
            if p.kind == Kind::Leaf && p.vel != DVec3::ZERO && p.age > 0.5 {
                // Landed, or in the water: there a moment longer.
                if brick(p.pos, 1).is_some() {
                    p.vel = DVec3::ZERO;
                    p.age = p.age.max(LEAF_LIFE - 2.5);
                }
            }
        }
        // Waves against the rocks, thrown up the higher the higher they are.
        let n = 3500.0 * dt;
        for _ in 0..(n as usize + (self.next() < n.fract()) as usize).min(120) {
            let (dx, dz) = (2.0 * self.next() - 1.0, 2.0 * self.next() - 1.0);
            let at = cam + DVec3::new(dx, 0.0, dz) * DRAWN;
            let Some((y, rise)) = terrain.slaps_at(at.x, at.z) else {
                continue;
            };
            for _ in 0..12 {
                if self.list.len() >= MAX {
                    break;
                }
                let out = DVec3::new(self.next() - 0.5, 0.0, self.next() - 0.5);
                let up = (1.0 + self.next()) * (GRAVITY * (10.0 + 0.6 * rise.min(120.0))).sqrt();
                let age = 0.3 * self.next() * SURF_LIFE;
                self.list.push(Particle {
                    pos: at.with_y(y) + out * 40.0,
                    vel: out * 160.0 + 0.1 * self.wind + DVec3::Y * up,
                    age,
                    colour: colour::WHITE.0,
                    kind: Kind::Surf,
                });
            }
        }
        // More than evenly more of them the harder it blows.
        let n = TRIES * 210.0 * hard.max(0.4 * shed).powf(1.6) * dt;
        let count = n.floor() as usize + (self.next() < n.fract()) as usize;
        for _ in 0..count.min(120) {
            if blown >= LEAVES || self.list.len() >= MAX {
                return;
            }
            let (dx, dz) = (2.0 * self.next() - 1.0, 2.0 * self.next() - 1.0);
            // (More from upwind, so they come past.)
            let at = cam + DVec3::new(dx, 0.0, dz) * BLOWN_FROM - way * 60.0;
            let mut push = |s: &mut Self, y: f64, colour: u16, kind| {
                let up = 30.0 + 90.0 * s.next();
                s.list.push(Particle {
                    pos: at.with_y(y),
                    vel: 0.5 * s.wind + DVec3::Y * up,
                    age: 0.0,
                    colour,
                    kind,
                });
                blown += 1;
            };
            // Most spots have no tree, so there are many tries for leaves,
            // and what lies all over is picked up at only some of them.
            let some = self.next() * TRIES < 1.0;
            if let Some(y) = terrain.breaking_at(at.x, at.z).filter(|_| some) {
                push(self, y + 4.0, colour::WHITE.0, Kind::Drift);
                continue;
            }
            let Some(top) = tops.top(at.x, at.z).filter(|t| (t - cam.y).abs() < DRAWN) else {
                continue;
            };
            let Some(c) = brick(at.with_y(top), 14) else {
                continue;
            };
            let y = top + 3.0;
            match colour::finish(c) {
                Finish::Leaf => {
                    // (One that's in the air keeps its colour, which goes by
                    // the place for those on a tree.)
                    let green = [colour::LEAF, colour::LEAF_DARK, colour::LEAF_LIGHT];
                    let turned = [colour::LEAF_YELLOW, colour::LEAF_ORANGE, colour::LEAF_RED];
                    let turns = green.contains(&c) && self.next() < 2.0 * shed;
                    let c = if turns {
                        turned[(self.next() * 3.0) as usize % 3]
                    } else {
                        c
                    };
                    push(self, y, c.0, Kind::Leaf);
                }
                Finish::Turf if some && hard > 0.45 && self.next() < 0.35 => {
                    push(self, y, c.0, Kind::Leaf);
                }
                _ if some && c == colour::SNOW && hard > 0.35 => push(self, y, c.0, Kind::Drift),
                _ => {}
            }
        }
    }

    /// Where to draw the particles and their mesh, if there are any.
    pub fn mesh(&self) -> Option<(DVec3, SectionMesh)> {
        // (Right before the eye a bit of a brick would fill the picture.)
        let eye = self.focus;
        let size = |p: &Particle| {
            let far = eye.map_or(f64::MAX, |e| p.pos.distance(e));
            ((far - 15.0) / 60.0).clamp(0.0, 1.0)
        };
        let fights = self.fights.iter().map(|p| (p, size(p)));
        meshed(self.list.iter().map(|p| (p, 1.0)).chain(fights), eye, SCALE)
    }

    /// The same for blows further off, at the scale of `FAR_SCALE`.
    pub fn far_mesh(&self) -> Option<(DVec3, SectionMesh)> {
        let eye = self.focus?;
        let far = |p: &&Particle| (p.pos - eye).abs().max_element() >= DRAWN;
        let far = self.fights.iter().filter(far).map(|p| (p, 1.0));
        meshed(far, self.focus, FAR_SCALE)
    }

    /// A number in 0..1.
    fn next(&mut self) -> f64 {
        if self.rng == 0 {
            self.rng = 0x9e37_79b9_7f4a_7c15;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Where to draw `all`, each so many times its size, seen from `focus`, and their mesh of `scale` units per
/// mesh unit, if there are any.
fn meshed<'a>(
    all: impl Iterator<Item = (&'a Particle, f64)> + Clone,
    focus: Option<DVec3>,
    scale: f32,
) -> Option<(DVec3, SectionMesh)> {
    let first = all.clone().next()?.0;
    let step = scale as f64;
    let origin = match focus {
        // The grid is centred on the camera.
        Some(f) => (f / step).floor() * step - DVec3::splat(511.0 * step),
        None => {
            let min = all.clone().fold(first.pos, |m, p| m.min(p.0.pos));
            (min / step).floor() * step - DVec3::splat(SIZE)
        }
    };
    let mut mesh = SectionMesh::default();
    for (p, times) in all.filter(|p| p.0.age >= 0.0) {
        // (However coarse, there's something of each.)
        let coarse = |s: i32| match s {
            1.. => ((s as f32 / scale).round() as i32).max(1),
            _ => s,
        };
        let sides = p.sides(times).map(coarse);
        let s = sides.into_iter().max().unwrap_or(0);
        let c = ((p.pos - origin) / step).round().as_ivec3();
        if s < 1 || c.min_element() < s || c.max_element() + s >= 1023 {
            continue;
        }
        let [x, y, z] = (c - s / 2).to_array();
        let [w, h, d] = sides;
        let colour = p.colour as u32;
        // The six faces: (corner, face index, its sides along u and v:
        // the two axes after its own).
        let faces = [
            ([x + w, y, z], 0, h, d),
            ([x, y, z], 1, h, d),
            ([x, y + h, z], 2, d, w),
            ([x, y, z], 3, d, w),
            ([x, y, z + d], 4, w, h),
            ([x, y, z], 5, w, h),
        ];
        for (corner, face, u, v) in faces {
            mesh.quads.push(Quad {
                pos: pack_pos(corner),
                size: u as u32 | (v as u32) << 10 | face << 20,
                colour,
            });
        }
    }
    Some((origin, mesh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_fly_up_then_fall_and_fade() {
        let mut p = Particles::default();
        p.burst(DVec3::ZERO, DVec3::new(20.0, 12.0, 40.0), 2);
        assert_eq!(p.list.len(), COUNT);
        let (_, mesh) = p.mesh().unwrap();
        assert_eq!(mesh.quads.len(), COUNT * 6);
        p.update(0.05);
        assert!(p.list.iter().all(|b| b.vel.y > 0.0 || b.pos.y > -50.0));
        for _ in 0..20 {
            p.update(0.05);
        }
        assert!(p.list.is_empty());
        assert!(p.mesh().is_none());
    }

    #[test]
    fn bubbles_rise_from_a_vent_and_pop_at_the_surface() {
        let mut p = Particles::default();
        let floor = SEA_LEVEL as f64 - 400.0;
        let vent = Vent {
            at: DVec3::new(0.0, floor, 0.0),
            radius: 50.0,
            underwater: true,
            fury: 0.5,
        };
        let cam = DVec3::new(100.0, floor + 100.0, 0.0);
        for _ in 0..30 {
            p.vents(cam, &[vent], 0.05);
            p.update(0.05);
        }
        assert!(!p.list.is_empty());
        assert!(
            p.list
                .iter()
                .all(|b| b.kind == Kind::Bubble && b.pos.y > floor)
        );
        let (_, mesh) = p.mesh().unwrap();
        assert!(!mesh.quads.is_empty());
        // Without puffing more, they all reach the surface and pop.
        for _ in 0..400 {
            p.update(0.05);
        }
        assert!(p.list.is_empty());
        // Far from the camera nothing puffs.
        p.vents(cam + DVec3::X * 1e5, &[vent], 1.0);
        assert!(p.list.is_empty());
    }
}
