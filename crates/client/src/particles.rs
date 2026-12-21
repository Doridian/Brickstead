//! Client-side scenery, little cubes meshed afresh each frame on a fine
//! grid and drawn like scaled terrain:
//!
//! - bits of brick that fly out when a brick is broken, in its colour,
//!   thrown out and up, falling and shrinking away within a second;
//! - bubbles rising from the lava of volcanoes under the sea, wobbling up
//!   to the surface, where they pop;
//! - smoke drifting up out of volcanoes' craters on land;
//! - spray jumping up white where a river's water lands below a fall.
//!
//! Everything is meshed around the camera, so only what's within reach of
//! it (half the grid) is drawn.

use glam::DVec3;
use superbrick_common::colour;
use superbrick_common::worldgen::{SEA_LEVEL, volcano};

use crate::mesh::{Quad, SectionMesh, pack_pos};

/// Units per mesh unit: particles are placed to a unit.
pub const SCALE: f32 = 1.0;
/// At most this many particles at once; vents stop puffing past it.
const MAX: usize = 800;
/// Vents puff only this close to the camera, in units.
const VENT_REACH: f64 = 1500.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Bit,
    Bubble,
    Smoke,
    Spray,
}

/// A volcano's lava pool, as particles see it: its middle, its radius
/// (units), and whether it's under the sea.
#[derive(Clone, Copy, Debug)]
pub struct Vent {
    pub at: DVec3,
    pub radius: f64,
    pub underwater: bool,
}

/// The vents of world `seed` near `cam`.
pub fn vents_near(seed: u64, cam: DVec3) -> Vec<Vent> {
    let (x, z) = (cam.x as i64, cam.z as i64);
    let r = VENT_REACH as i64;
    volcano::near(seed, (x - r, x + r), (z - r, z + r), 0)
        .map(|v| Vent {
            at: DVec3::new(v.x as f64, v.lava as f64, v.z as f64),
            radius: v.pool() as f64,
            underwater: v.underwater,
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
            Kind::Bit => LIFE,
            Kind::Bubble => 30.0,
            Kind::Smoke => 7.0,
            Kind::Spray => SPRAY_LIFE,
        }
    }

    /// How big it is now, in units.
    fn size(&self) -> f64 {
        match self.kind {
            Kind::Bit => SIZE * (1.0 - self.age / LIFE),
            Kind::Bubble => (3.0 + self.age * 0.3).min(6.0),
            Kind::Smoke => (8.0 + self.age * 5.0) * (1.0 - (self.age / 7.0).powi(4)),
            Kind::Spray => 3.0 * (1.0 - self.age / SPRAY_LIFE),
        }
    }
}

#[derive(Default)]
pub struct Particles {
    list: Vec<Particle>,
    /// xorshift state.
    rng: u64,
    /// Where the camera is, which the mesh is built around.
    focus: Option<DVec3>,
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

    pub fn update(&mut self, dt: f64) {
        for p in &mut self.list {
            match p.kind {
                Kind::Bit => p.vel.y -= GRAVITY * dt,
                Kind::Spray => p.vel.y -= 0.5 * GRAVITY * dt,
                Kind::Bubble => {
                    // Rising faster as they go, wobbling side to side.
                    p.vel.y = (p.vel.y + 40.0 * dt).min(160.0);
                    let w = (p.age * 5.0 + p.vel.x).sin() * 25.0;
                    p.pos.x += w * dt;
                }
                Kind::Smoke => {
                    p.vel.y *= 1.0 - 0.1 * dt;
                }
            }
            if p.kind != Kind::Bubble {
                p.pos += p.vel * dt;
            } else {
                p.pos.y += p.vel.y * dt;
                p.pos.z += p.vel.z * dt;
            }
            p.age += dt;
        }
        let surface = SEA_LEVEL as f64 - 2.0;
        self.list
            .retain(|p| p.age < p.life() && !(p.kind == Kind::Bubble && p.pos.y >= surface));
    }

    /// Puff bubbles and smoke out of the vents near the camera at `cam`,
    /// for `dt` seconds.
    pub fn vents(&mut self, cam: DVec3, vents: &[Vent], dt: f64) {
        self.focus = Some(cam);
        for v in vents {
            let near = (v.at - cam).length() < VENT_REACH;
            if !near || self.list.len() >= MAX {
                continue;
            }
            let rate = if v.underwater { 40.0 } else { 6.0 };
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

    /// Where to draw the particles and their mesh, if there are any.
    pub fn mesh(&self) -> Option<(DVec3, SectionMesh)> {
        let first = self.list.first()?;
        let step = SCALE as f64;
        let origin = match self.focus {
            // The grid is centred on the camera.
            Some(f) => (f / step).floor() * step - DVec3::splat(511.0 * step),
            None => {
                let min = self.list.iter().fold(first.pos, |m, p| m.min(p.pos));
                (min / step).floor() * step - DVec3::splat(SIZE)
            }
        };
        let mut mesh = SectionMesh::default();
        for p in &self.list {
            let s = (p.size() / step).round() as i32;
            let c = ((p.pos - origin) / step).round().as_ivec3();
            if s < 1 || c.min_element() < s || c.max_element() + s >= 1023 {
                continue;
            }
            let [x, y, z] = (c - s / 2).to_array();
            let colour = p.colour as u32;
            // The six faces: (corner, face index); u and v are both `s`.
            let faces = [
                ([x + s, y, z], 0),
                ([x, y, z], 1),
                ([x, y + s, z], 2),
                ([x, y, z], 3),
                ([x, y, z + s], 4),
                ([x, y, z], 5),
            ];
            for (corner, face) in faces {
                mesh.quads.push(Quad {
                    pos: pack_pos(corner),
                    size: s as u32 | (s as u32) << 10 | face << 20,
                    colour,
                });
            }
        }
        Some((origin, mesh))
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
