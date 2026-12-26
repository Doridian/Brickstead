//! What's left of the cities of the depths: planned as those above are
//! (`plan`, `lots`), then burnt, broken and grown over.
//!
//! `fate` says how much of a building still stands and what has burnt of it,
//! `wreck` takes a building's pieces apart by that, `street` cracks the
//! streets and leaves cars on them, and `roots` lays out the red iron that
//! grows over everything. All of it's worked out block by block, or district
//! by district, from the seed alone.

mod fate;
mod roots;
mod street;
#[cfg(test)]
mod tests;
mod wreck;

use std::sync::Arc;

use glam::{DVec2, DVec3, I64Vec3};

use super::lots::{self, Lot, Mass};
use super::plan::{self, Block, District, Found, Rect, Street, Use};
use super::{Site, around, district_at, districts_in, marking, streets, studs, to_plate};
use crate::features::{Build, Piece};
use crate::kept::Kept;
use crate::noise::{chance, gradient2, gradient3, hash2, hash3, pick, range, rnd, smoothstep};
use crate::towns::STOREY;
use crate::{COURSE, PLATE, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::shape::{Colour, ShapeRegistry};

use fate::{Fate, burnt};
pub(crate) use roots::{Limb, roots};
pub(crate) use street::ground;

const SALT: u64 = 0xc171_0000_0000_009b;

fn site(seed: u64) -> Site {
    Site { seed, below: true }
}

/// What still stands on each block, and what's left lying on the streets of
/// each district.
static BLOCKS: Kept<Arc<Vec<Piece>>> = Kept::new(192);
static STREETS: Kept<Arc<Vec<Piece>>> = Kept::new(64);

/// Every piece of a ruined city that reaches into the region (units).
pub(crate) fn for_each(
    wg: &WorldGen,
    reg: &ShapeRegistry,
    [x, y, z]: [(i64, i64); 3],
    mut emit: impl FnMut(Piece),
) {
    let site = site(wg.seed);
    let (xs, zs) = around(x, z, 0);
    let (lo, hi) = (I64Vec3::new(x.0, y.0, z.0), I64Vec3::new(x.1, y.1, z.1));
    let mut some = |pieces: &[Piece]| {
        for &(p, shape, o, c) in pieces {
            if p.cmpge(hi).any() {
                continue;
            }
            if (p + wg.structures.size(shape, o).as_i64vec3())
                .cmpgt(lo)
                .all()
            {
                emit((p, shape, o, c));
            }
        }
    };
    for d in districts_in(site, xs, zs) {
        for b in d.blocks.iter().filter(|b| b.built() && b.at.meets(xs, zs)) {
            if b.low < y.1 && b.top > y.0 {
                let key = (site.key(), b.at.x, b.at.z);
                some(&BLOCKS.get(key, || Arc::new(wreck::build(wg, reg, b))));
            }
        }
        let key = (site.key(), d.at.x, d.at.z);
        some(&STREETS.get(key, || Arc::new(street::litter(wg, reg, &d))));
    }
}

/// What still stands of every building in an area, as seen from afar: in
/// parts no wider than `fine` units.
pub fn masses(seed: u64, x: (i64, i64), z: (i64, i64), fine: i64, mut f: impl FnMut(Mass)) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(site(seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            for l in b.lots.iter().filter(|l| l.at.meets(xs, zs)) {
                let fate = Fate::of(seed, l);
                l.masses(|m| fate.left(m, fine, &mut f));
            }
        }
    }
}
