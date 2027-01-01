//! Far terrain (§11): coarse stand-ins beyond the streamed area.
//!
//! A node at level *n* covers 2ⁿ⁻¹ × 2ⁿ⁻¹ section columns with a 32 × 32
//! grid of cells 20·2ⁿ⁻¹ units wide. What's as generated the client makes
//! itself from the generator's heights (§10.3): each cell is a box up to the
//! rounded height, meshed as merged tops and cliff sides in the ordinary quad
//! format, in cell units. Sections that aren't, it's sent by the server as
//! cubes half a cell wide, which take the place of those (`built.rs`).

mod built;
mod city;
mod glow;
mod ground;
mod hell;
mod sky;
mod space;

use std::sync::atomic::{AtomicI32, Ordering};

use brickstead_common::far::{SPLIT, VIEW};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::Layer;
use brickstead_common::shape::Colour;
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::WorldGen;
use brickstead_worldgen::realms;
use brickstead_worldgen::swell;
use glam::{DVec2, DVec3, I64Vec3, IVec2, IVec3};

use crate::mesh::{Quad, SectionMesh, pack_pos};

/// Cells per node side.
const CELLS: usize = 32;
/// Cell width at level 1, in units (2 studs).
const CELL: i64 = 20;
pub use brickstead_common::far::LEVELS as MAX_LEVEL;
/// Trees and rocks are drawn up to this level; beyond it they'd be under
/// a pixel. And up to the other tier by tier, as they're built, or one sees them
/// change.
const TREE_LEVEL: u8 = 3;
const TIER_LEVEL: u8 = 2;
/// How many columns off there's full detail: as the server sends them, or
/// fewer if that's asked for (`Graphics::distance`).
static REACH: AtomicI32 = AtomicI32::new(brickstead_server::STREAM_RADIUS);

pub fn reach() -> i32 {
    REACH.load(Ordering::Relaxed)
}

pub fn set_reach(columns: i32) {
    REACH.store(columns, Ordering::Relaxed);
}

/// Distances from the camera (units) over which streamed sections give way
/// to far terrain, dithered. With 7 columns sent, and the 3 × 3
/// neighbourhood meshing needs, everything within 4.2 is meshed for a
/// camera anywhere in its column (3.6 with 6, 2.8 with 5), and a circle fits that area
/// best, so full detail ends in a round, soft edge instead of a staircase
/// of columns.
pub fn fade() -> (f64, f64) {
    fade_for(reach())
}

pub fn fade_for(reach: i32) -> (f64, f64) {
    match reach {
        ..=5 => (1500.0, 1800.0),
        6 => (1970.0, 2300.0),
        _ => (2350.0, 2680.0),
    }
}

/// Whether column `col` is near enough the camera, at `cam`, that far
/// terrain doesn't show there: wholly within the start of the fade.
pub fn hidden(col: IVec2, cam: DVec3) -> bool {
    let from = col.as_dvec2() * SECTION_SIZE as f64 - DVec2::new(cam.x, cam.z);
    let far = from.abs().max((from + SECTION_SIZE as f64).abs());
    far.length() <= fade().0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LodKey {
    pub layer: Layer,
    pub level: u8,
    /// Node coordinates: columns `x * span .. (x + 1) * span`.
    pub x: i32,
    pub z: i32,
    /// Which part of its layer it is, from the bottom up: those with nothing
    /// in them but what's built can be too tall for one mesh.
    pub part: u8,
}

/// How many sections tall a part of those is.
const PART: i32 = 15;
/// And there are never more of them than this.
pub const PARTS: u8 = 5;

impl LodKey {
    pub fn new(layer: Layer, level: u8, x: i32, z: i32) -> Self {
        Self {
            layer,
            level,
            x,
            z,
            part: 0,
        }
    }

    /// The node of `level` that section `pos` is in.
    pub fn of(pos: SectionPos, level: u8) -> Self {
        let (layer, up) = (Layer::of(pos.0.y), level - 1);
        let part = match layer {
            Layer::Air | Layer::Rim => ((pos.0.y - layer.span().0) / PART) as u8,
            _ => 0,
        };
        Self {
            part,
            ..Self::new(layer, level, pos.0.x >> up, pos.0.z >> up)
        }
    }

    /// Columns per side.
    pub fn span(self) -> i32 {
        1 << (self.level - 1)
    }

    /// Cell width in units.
    pub fn cell(self) -> i64 {
        CELL << (self.level - 1)
    }

    /// Minimum corner, in units (x, z).
    fn origin(self) -> (i64, i64) {
        let s = self.span() as i64 * SECTION_SIZE as i64;
        (self.x as i64 * s, self.z as i64 * s)
    }

    fn children(self) -> [LodKey; 4] {
        let (x, z, level) = (self.x * 2, self.z * 2, self.level - 1);
        let layer = self.layer;
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dz)| LodKey {
            part: self.part,
            ..LodKey::new(layer, level, x + dx, z + dz)
        })
    }

    /// Whether any of the same land is in both.
    pub fn overlaps(self, other: LodKey) -> bool {
        let (fine, coarse) = if self.level < other.level {
            (self, other)
        } else {
            (other, self)
        };
        let up = coarse.level - fine.level;
        (self.layer, self.part) == (other.layer, other.part)
            && (fine.x >> up, fine.z >> up) == (coarse.x, coarse.z)
    }

    /// Distance in columns from `p` (in columns) to the node's footprint.
    pub fn distance_to(self, p: DVec2) -> f64 {
        let s = self.span() as f64;
        let lo = DVec2::new(self.x as f64, self.z as f64) * s;
        let nearest = p.clamp(lo, lo + s);
        p.distance(nearest)
    }
}

/// A meshed node: draw `mesh` scaled by `scale` with its origin at `origin`.
pub struct LodMesh {
    pub origin: DVec3,
    pub scale: f32,
    pub mesh: SectionMesh,
    /// Its lamps, for the night: where from the origin (units) and how
    /// strong, negative for a fire (`Light` in lights.wgsl).
    pub lights: Vec<[f32; 4]>,
}

/// In a quad's upper bits (`terrain.wgsl`): a piece of the sea's top, its
/// corners' shares of the swell under it.
const SEA_TOP: u32 = 1 << 12;

fn is_water_top(q: &Quad) -> bool {
    (q.size >> 20) & 7 == 2 && q.colour & 0xffff == brickstead_common::colour::WATER.0 as u32
}

impl LodMesh {
    /// How many of the last quads are water's surface.
    pub fn water_quads(&self) -> u32 {
        let water = self.mesh.quads.iter().rev();
        water.take_while(|q| is_water_top(q)).count() as u32
    }
}

/// The layers whose far terrain might be drawn for an eye at height `y`,
/// from the bottom up.
pub fn layers(y: f64) -> impl Iterator<Item = Layer> {
    /// (From space the islands are seen a long way down.)
    const HIGH: f64 = 90_000.0;
    Layer::near(y, HIGH)
}

/// The nodes of `layer` to draw around `cam`: finer near it, coarser further
/// out. Also where there's full detail, to stand in for it until it's here;
/// nodes there are a column each.
pub fn select(layer: Layer, cam: DVec3) -> Vec<LodKey> {
    let p = DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
    // Full-detail columns are within this many columns of the camera.
    let full_reach = reach() as f64 + 1.0;
    let top = LodKey::new(layer, MAX_LEVEL, 0, 0).span() as f64;
    let reach = (VIEW + 1.0) as i32;
    let centre = (p / top).floor().as_ivec2();
    let mut out = Vec::new();
    let mut stack: Vec<LodKey> = Vec::new();
    for z in -reach..=reach {
        for x in -reach..=reach {
            let key = LodKey::new(layer, MAX_LEVEL, centre.x + x, centre.y + z);
            if key.distance_to(p) < VIEW * top {
                stack.push(key);
            }
        }
    }
    while let Some(key) = stack.pop() {
        let mut d = key.distance_to(p);
        if layer.is_space() {
            // (Storeys are far apart, too.)
            d = d.hypot(layer.distance(cam.y) / SECTION_SIZE as f64);
        }
        let view = match layer {
            Layer::Hell => HELL_VIEW,
            Layer::Space(_) => SPACE_VIEW,
            _ => f64::MAX,
        };
        if d * SECTION_SIZE as f64 > view {
            continue;
        }
        if key.level == 1 {
            out.push(key);
        } else if d < SPLIT * key.span() as f64 || d < full_reach {
            stack.extend(key.children());
        } else {
            out.push(key);
        }
    }
    out
}

/// How far off (units) the depths are drawn: past that there's nothing but
/// haze, and under their roof no sky to see anything against.
const HELL_VIEW: f64 = 52_000.0;
/// And space's rocks: further off they're too small to see.
const SPACE_VIEW: f64 = 24_000.0;

pub use built::Sent;
pub use glow::GLOW_LEVEL;

/// Build a node: what's seen of `key` from afar, where it isn't as the seed
/// has it as `sent`. (Which may have sections beside it too, for what their
/// lamps light in it.)
pub fn mesh(wg: &WorldGen, key: LodKey, sent: &Sent) -> LodMesh {
    let mut changed = built::read(sent, key.level);
    let glow = glow::Glow::new(wg, key, &changed);
    changed.retain(|&pos, _| LodKey::of(pos, key.level) == key);
    let (mut lod, seeded) = match key.layer {
        Layer::Sky => sky::mesh(wg, key),
        Layer::Hell => hell::mesh(wg, key),
        Layer::Space(_) => space::mesh(wg, key),
        // (Nothing but what's built.)
        Layer::Air | Layer::Rim => {
            let (x, z) = key.origin();
            let nothing = LodMesh {
                origin: DVec3::new(x as f64, 0.0, z as f64),
                scale: 1.0,
                mesh: SectionMesh::default(),
                lights: Vec::new(),
            };
            (nothing, Default::default())
        }
        _ => ground::mesh(wg, key, &changed),
    };
    built::add(&mut lod, key, &changed, &seeded);
    glow.shine(&mut lod);
    lod
}

/// One face, of colour `colour`: which and how `u` and `v` lie is as in
/// [`Quad`].
fn put(quads: &mut Vec<Quad>, p: [i32; 3], u: i32, v: i32, face: u32, colour: u16) {
    quads.push(Quad {
        pos: pack_pos(p.map(|v| v.min(1023))),
        size: u.min(1023) as u32 | (v.min(1023) as u32) << 10 | face << 20,
        colour: colour as u32,
    });
}

/// The six faces of a box from `a` to `b` (world units) in a node of
/// `unit`-sized steps from `o`.
fn cuboid(quads: &mut Vec<Quad>, o: DVec3, unit: i64, [a, b]: [DVec3; 2], c: Colour) {
    let r = |v: DVec3| ((v - o) / unit as f64).round().as_ivec3();
    let lo = r(a).clamp(IVec3::ZERO, IVec3::splat(1000));
    let hi = r(b).max(lo + 1).min(IVec3::splat(1023));
    let (p, s) = (lo, hi - lo);
    put(quads, [p.x, hi.y, p.z], s.z, s.x, 2, c.0);
    put(quads, [p.x, p.y, p.z], s.z, s.x, 3, c.0);
    put(quads, [hi.x, p.y, p.z], s.y, s.z, 0, c.0);
    put(quads, [p.x, p.y, p.z], s.y, s.z, 1, c.0);
    put(quads, [p.x, p.y, hi.z], s.x, s.y, 4, c.0);
    put(quads, [p.x, p.y, p.z], s.x, s.y, 5, c.0);
}

#[cfg(test)]
mod tests;
