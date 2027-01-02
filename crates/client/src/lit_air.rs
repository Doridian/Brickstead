//! How light it is at any one point, for what has no light of its own: the
//! eye, players and animals, vehicles and bits in the air (§5.1).
//!
//! The light the mesh jobs flood through each section ([`crate::light`]) goes
//! to the GPU. A coarser copy stays here: 4 bits of each kind of light for
//! every 40 units, 8 KB for a section, or nothing where it's all the same.
//! Sections of nothing but air aren't lit; there it goes by what's overhead.

use std::cell::RefCell;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::layer::Layer;
use brickstead_common::quick::Map;
use brickstead_common::water::Fluid;
use brickstead_worldgen::SEA_LEVEL;
use glam::{DVec3, I64Vec3, IVec2, IVec3};

use crate::light::{CELL, DIM, N};
use crate::terrain::Terrain;

/// Cells of the coarser copy along a section's side, and units across one.
const SIDE: usize = N as usize / 2;
const WIDE: i64 = 2 * CELL as i64;
/// What a cell with nothing open in it has instead of light.
const SOLID: u16 = u16::MAX;

/// A section's light, coarsely.
#[derive(Debug, PartialEq)]
pub enum Levels {
    Even(u16),
    Each(Box<[u16]>),
}

impl Levels {
    /// Of a section's light, as `light::light` has it.
    pub fn of(light: &[u8]) -> Self {
        let mut all = vec![SOLID; SIDE * SIDE * SIDE];
        for (i, out) in all.iter_mut().enumerate() {
            let c = [i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE)];
            let mut most: Option<[u8; 4]> = None;
            for k in 0..8 {
                let at = |a: usize| 2 * c[a] + (k >> a & 1) + 1;
                let t = 4 * (at(0) + DIM * (at(1) + DIM * at(2)));
                let texel = [light[t], light[t + 1], light[t + 2], light[t + 3]];
                if !crate::light::marked_solid(texel[0]) {
                    let was = most.unwrap_or_default();
                    most = Some(std::array::from_fn(|ch| was[ch].max(texel[ch])));
                }
            }
            if let Some(m) = most {
                let all = m.iter().rev().fold(0, |v, &l| v << 4 | (l >> 4) as u16);
                // (Never all of everything at once.)
                *out = all.min(SOLID - 1);
            }
        }
        match all.iter().all(|&l| l == all[0]) {
            true => Levels::Even(all[0]),
            false => Levels::Each(all.into()),
        }
    }

    /// Bytes it takes.
    pub fn bytes(&self) -> usize {
        match self {
            Levels::Even(_) => 0,
            Levels::Each(all) => size_of_val(&all[..]),
        }
    }

    fn at(&self, c: IVec3) -> Option<[f32; 4]> {
        let l = match self {
            Levels::Even(l) => *l,
            Levels::Each(all) => all[c.x as usize + SIDE * (c.y as usize + SIDE * c.z as usize)],
        };
        (l != SOLID).then(|| std::array::from_fn(|ch| (l >> (4 * ch) & 15) as f32 / 15.0))
    }
}

/// Full daylight, and no other.
const DAY: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

/// How light it is about the terrain, asked for many points at once: what
/// was looked up is kept.
pub struct LitAir<'a> {
    terrain: &'a Terrain,
    known: RefCell<Map<I64Vec3, Option<[f32; 4]>>>,
}

impl<'a> LitAir<'a> {
    pub fn new(terrain: &'a Terrain) -> Self {
        Self {
            terrain,
            known: Default::default(),
        }
    }

    /// Sky, lamp, crystal and lava light at `p`, 0 to 1 each. None in solid
    /// ground.
    pub fn at(&self, p: DVec3) -> Option<[f32; 4]> {
        let p = self.terrain.over_trough(p);
        let q = p / WIDE as f64 - 0.5;
        let first = q.floor();
        let part = (q - first).to_array();
        let mut sum = [0.0; 4];
        let mut in_all = 0.0;
        for k in 0..8 {
            let d = I64Vec3::new(k & 1, k >> 1 & 1, k >> 2);
            let w: f64 = (0..3)
                .map(|a| if d[a] == 1 { part[a] } else { 1.0 - part[a] })
                .product();
            if w < 1e-3 {
                continue;
            }
            let c = first.as_i64vec3() + d;
            let l = *(self.known.borrow_mut())
                .entry(c)
                .or_insert_with(|| self.terrain.light_in(c));
            if let Some(l) = l {
                (0..4).for_each(|ch| sum[ch] += l[ch] * w as f32);
                in_all += w as f32;
            }
        }
        (in_all > 0.0).then(|| sum.map(|s| s / in_all))
    }

    /// Which light a thing at `p` is drawn in (`Place::light`).
    pub fn packed(&self, p: DVec3) -> f32 {
        // (The depths are lit from all round.)
        if Layer::of(section_of(p).0.y) == Layer::Hell {
            return crate::renderer::DAYLIGHT;
        }
        // (What lies down has joints a little under the ground.)
        let over = || self.at(p + DVec3::Y * CELL as f64);
        packed(self.at(p).or_else(over).unwrap_or_default())
    }

    /// How much daylight there is in the air about an eye at `p`, 0 to 1.
    /// Under water that's as over it, or none under a roof: it's murky by
    /// itself.
    pub fn open(&self, p: DVec3, in_water: bool) -> f32 {
        let sky = self.at(p).map_or(0.0, |l| l[0]);
        let t = (2.0 * sky).min(1.0);
        let lit = t * t * (3.0 - 2.0 * t);
        if in_water && !self.terrain.roofed_all_round(p) {
            return 1.0;
        }
        lit
    }
}

fn section_of(p: DVec3) -> SectionPos {
    SectionPos::containing(p.floor().as_i64vec3())
}

/// `light` as `POINT` in parts/light.wgsl has it.
fn packed([sky, lamp, crystal, lava]: [f32; 4]) -> f32 {
    if [sky, lamp, crystal, lava] == DAY {
        return crate::renderer::DAYLIGHT;
    }
    let bits = |v: f32, most: f32| (v.clamp(0.0, 1.0) * most + 0.5) as u32;
    let all = bits(sky, 31.0) | bits(lamp, 31.0) << 5 | bits(crystal, 15.0) << 10;
    (all | bits(lava, 15.0) << 14 | 6 << 18) as f32
}

/// How deep (units) under the surface in a trough what floats is lit as it is
/// over it, at most.
const AFLOAT: f64 = 60.0;

impl Terrain {
    /// `p`, or as far over the sea's level as that's out of the water if the
    /// waves go down past it there: light is worked out for a sea lying still.
    fn over_trough(&self, p: DVec3) -> DVec3 {
        let level = SEA_LEVEL as f64;
        let Some(s) = self.surface.filter(|_| p.y < level + WIDE as f64) else {
            return p;
        };
        // (What floats is a little under, which shows in a deep one.)
        let high = s.sea_at(p.x, p.z).height(p.x, p.z, s.secs);
        if p.y < level + high + high.clamp(-AFLOAT, 0.0) {
            return p;
        }
        let at = p.floor().as_i64vec3().with_y(SEA_LEVEL - 1);
        let mut sea = false;
        let cell = WorldBox {
            min: at,
            max: at + 1,
        };
        self.fluid_boxes(cell, |w, f| {
            sea |= f == Fluid::Water && w.max.y == SEA_LEVEL
        });
        if sea {
            p.with_y(level + WIDE as f64)
        } else {
            p
        }
    }

    /// The light in cell `c` (of `WIDE` units); none if it's solid.
    fn light_in(&self, c: I64Vec3) -> Option<[f32; 4]> {
        let side = SIDE as i64;
        let pos = SectionPos(c.div_euclid(I64Vec3::splat(side)).as_ivec3());
        if let Some(l) = self.levels.get(&pos) {
            return l.at(c.rem_euclid(I64Vec3::splat(side)).as_ivec3());
        }
        if !self.known.contains(&pos) {
            return Some(DAY);
        }
        let meshed = self.meshed.contains(&pos);
        if meshed && self.world.section(pos).is_some_and(|s| !s.is_empty()) {
            // Nothing in it shows: it's solid all through. (What's only just here
            // gets its light with its mesh, and nobody's black till then.)
            return None;
        }
        // Under the open sky, or as far as light gets from beside there.
        let (x, z) = (c.x * WIDE + WIDE / 2, c.z * WIDE + WIDE / 2);
        if !self.roofed(pos, x, z) {
            return Some(DAY);
        }
        const OFF: i64 = 5 * CELL as i64;
        let beside = [(OFF, 0), (-OFF, 0), (0, OFF), (0, -OFF)];
        let open = |(dx, dz)| !self.roofed(pos, x + dx, z + dz);
        let sky = if beside.into_iter().any(open) {
            10.0 / 15.0
        } else {
            0.0
        };
        Some([sky, 0.0, 0.0, 0.0])
    }

    /// Whether something covers (x, z) over section `pos`.
    fn roofed(&self, pos: SectionPos, x: i64, z: i64) -> bool {
        let cell = I64Vec3::new(x, 0, z).div_euclid(I64Vec3::splat(CELL as i64));
        let own = cell.div_euclid(I64Vec3::splat(N as i64));
        let c = cell - own * N as i64;
        let bit = (c.x + N as i64 * c.z) as usize;
        let slab = (Layer::of(pos.0.y), IVec2::new(own.x as i32, own.z as i32));
        let top = self.columns.get(&slab).copied().unwrap_or(pos.0.y);
        (pos.0.y + 1..=top).any(|y| {
            let over = SectionPos(IVec3::new(own.x as i32, y, own.z as i32));
            (self.roofs.get(&over)).is_some_and(|r| r[bit / 64] >> (bit % 64) & 1 != 0)
        })
    }

    /// Whether there's ground (or some other roof) over `p` and all round it.
    fn roofed_all_round(&self, p: DVec3) -> bool {
        let at = p.floor().as_i64vec3();
        let pos = section_of(p);
        // What's in its own section counts if it's over it.
        let own_top = |x: i64, z: i64| {
            let line = brickstead_common::lattice::WorldBox {
                min: I64Vec3::new(x, at.y, z),
                max: I64Vec3::new(x + 1, (pos.0.y as i64 + 1) * SECTION_SIZE as i64, z + 1),
            };
            let mut any = false;
            self.solid_boxes(line, |_| any = true);
            any
        };
        const OFF: i64 = 6 * CELL as i64;
        let round = [(0, 0), (OFF, 0), (-OFF, 0), (0, OFF), (0, -OFF)];
        // (Past a wall it may well be open: none of that gets here.)
        let walled = |dx: i64, dz: i64| {
            let to = at + I64Vec3::new(dx, 0, dz);
            let line = brickstead_common::lattice::WorldBox {
                min: at.min(to),
                max: at.max(to) + 1,
            };
            let mut any = false;
            self.solid_boxes(line, |_| any = true);
            any
        };
        let covered = round.map(|(dx, dz)| own_top(at.x + dx, at.z + dz) || walled(dx, dz));
        (round.into_iter().zip(covered))
            .all(|((dx, dz), own)| own || self.roofed(pos, at.x + dx, at.z + dz))
    }
}
