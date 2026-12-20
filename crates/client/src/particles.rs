//! Bits of brick that fly out when a brick is broken: client-side scenery
//! only. Each is a little cube in the brick's colour, thrown out and up,
//! falling and shrinking away within a second. They're meshed afresh each
//! frame (a few dozen quads) on a fine grid and drawn like scaled terrain.

use glam::DVec3;

use crate::mesh::{Quad, SectionMesh, pack_pos};

/// Units per mesh unit: particles are placed to half a unit.
pub const SCALE: f32 = 0.5;
/// How many bits a broken brick makes, how long they last (seconds), how
/// big they start (units), and how hard they fall (units per second²).
const COUNT: usize = 14;
const LIFE: f64 = 0.8;
const SIZE: f64 = 3.0;
const GRAVITY: f64 = 1500.0;

struct Particle {
    pos: DVec3,
    vel: DVec3,
    age: f64,
    colour: u16,
}

#[derive(Default)]
pub struct Particles {
    list: Vec<Particle>,
    /// xorshift state.
    rng: u64,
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
            });
        }
    }

    pub fn update(&mut self, dt: f64) {
        for p in &mut self.list {
            p.vel.y -= GRAVITY * dt;
            p.pos += p.vel * dt;
            p.age += dt;
        }
        self.list.retain(|p| p.age < LIFE);
    }

    /// Where to draw the particles and their mesh, if there are any.
    pub fn mesh(&self) -> Option<(DVec3, SectionMesh)> {
        let first = self.list.first()?;
        let min = self.list.iter().fold(first.pos, |m, p| m.min(p.pos));
        let step = SCALE as f64;
        let origin = (min / step).floor() * step - DVec3::splat(SIZE);
        let mut mesh = SectionMesh::default();
        for p in &self.list {
            let s = (SIZE * (1.0 - p.age / LIFE) / step).round() as i32;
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
}
