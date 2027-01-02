//! The realms over and under the world: islands floating in the sky far
//! above the clouds, and a burning land far below the ground. They're part
//! of the one world, with only empty air in between it and the one, and
//! hard rock (`deep`) before the other: a player can fly there, build a
//! staircase or dig. What's streamed goes by how near it is, up and down
//! too, in slabs ([`Layer`]).
//!
//! The islands and hell are drawn on a [`Canvas`], a section's worth of cells a stud
//! across and a plate high: first the ground, column by column, then what
//! stands on it, each thing whole (and clipped), so sections agree along
//! their borders. The canvas is then laid in bricks: the largest that fit,
//! turned the other way every other course.

use std::sync::Arc;

use glam::{DVec2, DVec3, I64Vec3, IVec3, Vec3Swizzles};

use super::ground::PIECES;
use super::kept::Kept;
use super::noise::{fbm2, gradient2, hash2, mix, rnd, smoothstep as smooth};
use super::{COURSE, FLOOR, PLATE, SIZE, STUD, WorldGen};
use brickstead_common::cable::{Cable, CableKind, LocalCable};
use brickstead_common::colour;
use brickstead_common::lattice::{LocalPos, SectionPos};
use brickstead_common::layer::{
    HELL_FROM, HELL_NEAR, HELL_TO, HELL_TOP, Layer, SKY_FROM, SKY_NEAR, SKY_TO,
};
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::section::{BrickFlags, Section, SectionBrick};
use brickstead_common::shape::{BrickKind, Colour, ShapeRegistry};
use brickstead_common::water::{Fluid, Q, RISE, Span, Water};

mod deep;
mod hell;

pub(crate) use deep::{Bed as DeepBed, above as chimneys_above};
pub use deep::{Chimney, End, Lining, Pocket, Stretch, WARM, chimney, chimneys, pocket, warmth};

pub(crate) use hell::gaps_near;
use hell::hell;
pub use hell::{
    Burnt, ROOF_TOP, Rock, Slab as Bed, UNDER_LEVEL, falls_far, hell_far, hell_features,
    hell_ground, iron_far, lava_level,
};

mod bridges;
mod canvas;
mod feature;
mod growth;
mod heaven;
mod isles;
pub mod rooms;
mod sky;
pub mod space;
#[cfg(test)]
mod tests;
mod whales;

pub use bridges::*;
use canvas::*;
pub use feature::*;
use growth::*;
pub use heaven::*;
pub use isles::*;
use sky::*;
pub use whales::*;

const ISLE_SALT: u64 = 0x5ca1_0000_0000_0041;
const SKY_SALT: u64 = 0x5ca1_0000_0000_0042;
const DRIFT_SALT: u64 = 0x5ca1_0000_0000_0046;
const GREAT_SALT: u64 = 0x5ca1_0000_0000_0045;
const CITY_SALT: u64 = 0x5ca1_0000_0000_0048;
const HELL_SALT: u64 = 0x4e11_0000_0000_0043;
const DEEP_SALT: u64 = 0x4e11_0000_0000_0044;

/// The level of the depths' sea of lava, and the bottom of everything.
pub const LAVA_LEVEL: i64 = HELL_FROM as i64 * SIZE + 1760;
pub const ABYSS: i64 = HELL_FROM as i64 * SIZE;

/// Whether (x, z) is in one of the ruined cities of the depths, or on its
/// edge: a few noises, so cheap to ask. (What's there is on the open land,
/// at `hell_ground(seed, x, z).land`.)
pub fn ruin_at(seed: u64, x: f64, z: f64) -> bool {
    super::city::ruins(seed, x, z) > 0.0
}

/// The nearest place to (x, z) well inside a ruined city.
pub fn nearest_ruin(seed: u64, x: f64, z: f64) -> Option<(f64, f64)> {
    super::biome::ring(x, z, |x, z| {
        let near = [(0, 0), (900, 0), (-900, 0), (0, 900), (0, -900)];
        near.iter()
            .all(|&(i, j)| ruin_at(seed, x + i as f64, z + j as f64))
    })
}

/// How far into the sky, and into the depths, height `y` is: 0 to 1 each,
/// for the sky, fog and light there.
pub fn depth(y: f64) -> (f32, f32) {
    let ease = |from: f64, to: f64| {
        let t = ((y - from) / (to - from)).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t)) as f32
    };
    // (Hell's glow comes a little way up into the deep, and ends in the
    // rock under it.)
    let hell = ease(HELL_NEAR, HELL_TOP as f64 + 100.0);
    (ease(14_000.0, SKY_NEAR), hell * (1.0 - rooms::inside(y)))
}

/// How much of the world's weather there is at height `y`, 1 to 0: none in
/// the realms over and under it, nor in the rock before the lower one.
pub fn weather(y: f64) -> f32 {
    1.0 - (depth(y).0 + buried(y)).min(1.0)
}

/// How far out of reach of the sun, the sky and all that's under it height
/// `y` is, 0 to 1: all of the way in the deep.
pub fn buried(y: f64) -> f32 {
    smooth(0.0, 1.0, (FLOOR as f64 - 50.0 - y) / 1200.0) as f32
}

/// How thick the veil of haze is between the world and the sky islands at
/// height `y`, 0 to 1: the ground's gone in it before the islands are out.
pub fn veil(y: f64) -> f32 {
    let t = (1.0 - ((y - (SKY_NEAR - 3000.0)) / 9000.0).abs()).max(0.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// A number from `lo` to `hi` from `h`'s `k`th draw.
fn pick(h: u64, k: u64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * (rnd(h, k) & 0xffff) as f64 / 65535.0
}

/// Which way the `k`th draw of `h` points (not sines: they differ from
/// machine to machine).
fn way(h: u64, k: u64) -> DVec2 {
    let v = DVec2::new(pick(h, k, -1.0, 1.0), pick(h, k + 1000, -1.0, 1.0));
    v.normalize_or(DVec2::X)
}

/// A height to the nearest plate.
fn plates(y: f64) -> i64 {
    (y as i64 + PLATE / 2).div_euclid(PLATE) * PLATE
}

impl WorldGen {
    /// Section `pos` of the sky or the depths.
    pub(super) fn generate_realm(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        match Layer::of(pos.0.y) {
            Layer::Sky => sky(self, reg, pos.origin()),
            Layer::Hell => hell(self, reg, pos.origin()),
            Layer::Deep(_) => self.generate_deep(reg, pos.origin()),
            Layer::Rooms(_) => rooms::rooms(self, reg, pos.origin()),
            Layer::Space(_) => space::space(self, reg, pos.origin()),
            Layer::Ground | Layer::Air | Layer::Rim => Section::new(),
        }
    }

    /// What of a section that's not on the ground has to be known before it's
    /// made: the springs in the pools, which are to run by the time somebody
    /// gets there.
    pub(super) fn springs(&self, pos: SectionPos) -> Vec<crate::features::Piece> {
        match Layer::of(pos.0.y) {
            Layer::Rooms(_) => rooms::springs(self, pos.origin()),
            _ => Vec::new(),
        }
    }

    /// Where what the land's spring at `p` gives runs: a place in each section
    /// that a piece of its slide, or of those beside it, or the pool at its end
    /// reaches into. Nothing
    /// if it's not at the top of one.
    pub fn course(&self, p: I64Vec3) -> Vec<DVec3> {
        let pos = SectionPos::containing(p);
        match Layer::of(pos.0.y) {
            Layer::Rooms(_) => rooms::course(self, pos.origin(), p),
            _ => Vec::new(),
        }
    }

    /// The lowest and highest sections of column (x, z) in `layer` with
    /// something of the generator's to see. Nothing at all: the highest is
    /// just under the layer.
    pub fn layer_bounds(&self, layer: Layer, x: i32, z: i32) -> (i32, i32) {
        let first = layer.span().0;
        match layer {
            Layer::Ground => self.column_bounds(x, z),
            Layer::Deep(_) => layer.span(),
            Layer::Air | Layer::Rim => (first, first - 1),
            Layer::Rooms(_) => layer.span(),
            Layer::Space(_) => space::bounds(self.seed, layer, x, z),
            Layer::Sky => {
                let (ox, oz) = (x as i64 * SIZE, z as i64 * SIZE);
                let reach = FEATURE_REACH;
                let isles = Isles::near(
                    self.seed,
                    (ox - reach, ox + SIZE + reach),
                    (oz - reach, oz + SIZE + reach),
                );
                let top = isles.0.iter().map(|i| i.span().1).max();
                let spans = bridges(self.seed, (ox, ox + SIZE), (oz, oz + SIZE));
                let top = top.max(spans.iter().map(|b| b.heights().1).max());
                // (From the layer's start: things may be built under the
                // islands. What's empty there is quick to make.)
                (
                    first,
                    top.map_or(first - 1, |t| (t.div_euclid(SIZE) as i32).min(SKY_TO)),
                )
            }
            // (There's something to see all the way up: caves, land, roof
            // and what's in it.)
            Layer::Hell => (HELL_FROM, HELL_TO),
        }
    }
}

/// Where loose crystals stand on islands near the middle, `n` at most,
/// for tests.
#[cfg(test)]
pub(super) fn sample(seed: u64, n: usize) -> Vec<I64Vec3> {
    let mut out = Vec::new();
    for k in 0..n as i64 {
        let at = (k * 3000, k * 3000 + SIZE);
        sky_features(seed, at, at, |f| {
            if f.what == What::Flower && colour::is_crystal(f.colour) && out.len() <= k as usize {
                out.push(f.at.as_i64vec3());
            }
        });
    }
    out
}
