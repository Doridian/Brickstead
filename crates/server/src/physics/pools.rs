//! The fluids round bodies, a stud column at a time, and how much of the
//! swell each stretch of sea has.

use std::cell::RefCell;
use std::sync::Arc;

use glam::DVec3;
use superbrick_common::lattice::WorldBox;
use superbrick_common::quick::Map;
use superbrick_common::water::Fluid;
use superbrick_worldgen::SEA_LEVEL;
use superbrick_worldgen::swell::{self, Sea};
use superbrick_worldgen::waves;

use super::ground::{COLUMNS, Wet};
use super::units::STUD;

/// A stretch of fluid in a stud column, `bottom` to `top` (units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pool {
    pub bottom: i64,
    pub top: i64,
    pub fluid: Fluid,
}

/// Shares of the swell worked out: of cells, and of the corners between
/// them.
#[derive(Default)]
struct Shares {
    cells: Map<(i64, i64), f64>,
    corners: Map<(i64, i64), f64>,
}

/// The fluids and banks by some bodies.
#[derive(Default)]
pub struct Pools {
    /// By which columns of blocks (`ground.rs`) they're in.
    pub tiles: Map<(i32, i32), Arc<Wet>>,
    /// The world's seed, if there's a swell.
    pub seed: Option<u64>,
    /// Shares of the swell worked out from those, for as long as they're
    /// the same.
    shares: RefCell<Shares>,
}

impl Pools {
    pub fn new(tiles: Map<(i32, i32), Arc<Wet>>, seed: Option<u64>) -> Self {
        Self {
            tiles,
            seed,
            shares: Default::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Whether something with these bounds may be in any of it, or be soon,
    /// however high the waves are.
    pub fn may_reach(&self, b: WorldBox) -> bool {
        let low = b.min.y as f64 - swell::HIGHEST - waves::MOST - 100.0;
        let tile = |v: i64| v.div_euclid(COLUMNS * STUD) as i32;
        (tile(b.min.z - 100)..=tile(b.max.z + 100)).any(|z| {
            (tile(b.min.x - 100)..=tile(b.max.x + 100))
                .any(|x| (self.tiles.get(&(x, z))).is_some_and(|t| t.top as f64 > low))
        })
    }

    /// The fluid in stud column (x, z), from the bottom up.
    pub fn at(&self, x: i64, z: i64) -> &[Pool] {
        let tile = (x.div_euclid(COLUMNS) as i32, z.div_euclid(COLUMNS) as i32);
        (self.tiles.get(&tile)).map_or(&[], |t| {
            t.pools(x.rem_euclid(COLUMNS), z.rem_euclid(COLUMNS))
        })
    }

    /// How high (units) what's in stud column (x, z) stands out of the sea
    /// (`swell::standing`), if anything does.
    fn bank(&self, x: i64, z: i64) -> Option<i64> {
        let tile = (x.div_euclid(COLUMNS) as i32, z.div_euclid(COLUMNS) as i32);
        (self.tiles.get(&tile))?.bank(x.rem_euclid(COLUMNS), z.rem_euclid(COLUMNS))
    }

    /// The fluid at `p`, or else the first under it.
    pub fn pool_at(&self, p: DVec3) -> Option<Pool> {
        let pools = self.at((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
        // (Swell and waves can raise its surface past where it's taken to be.)
        let reach = |q: &Pool| {
            let swell = if q.top == SEA_LEVEL {
                swell::HIGHEST
            } else {
                0.0
            };
            p.y - waves::MOST - swell
        };
        (pools
            .iter()
            .find(|q| q.top as f64 >= reach(q) && (q.bottom as f64) <= p.y))
        .or_else(|| pools.iter().rev().find(|q| (q.top as f64) < p.y))
        .copied()
    }

    /// How much of the swell the water of `pool` has at (x, z): all the sea
    /// has some, as it's drawn, by how deep the water near it is, and nothing
    /// but the sea.
    pub fn swell_part(&self, pool: Pool, sea: &Sea, x: f64, z: f64) -> f64 {
        if pool.fluid != Fluid::Water || pool.top != SEA_LEVEL || sea.most() <= 0.0 {
            return 0.0;
        }
        let per = swell::CELL / STUD;
        let Shares { cells, corners } = &mut *self.shares.borrow_mut();
        let mut cell = |cx: i64, cz: i64| {
            *cells.entry((cx, cz)).or_insert_with(|| {
                let columns = (0..per * per).map(|i| {
                    let column = (cx * per + i % per, cz * per + i / per);
                    let sea = Some(self.at(column.0, column.1)).and_then(|pools| {
                        pools
                            .iter()
                            .find(|p| p.fluid == Fluid::Water && p.top == SEA_LEVEL)
                    });
                    match sea {
                        Some(p) => swell::Column::Wet((p.top - p.bottom) as f64),
                        None => self
                            .bank(column.0, column.1)
                            .map_or(swell::Column::Open, |h| swell::Column::Dry(h as f64)),
                    }
                });
                swell::cell_share(columns, || {
                    let mid = |c: i64| (c * swell::CELL + swell::CELL / 2) as f64;
                    self.seed
                        .map_or_else(Default::default, |s| swell::shore(s, mid(cx), mid(cz)))
                })
            })
        };
        sea.part(swell::share_at(
            |gx, gz| *(corners.entry((gx, gz))).or_insert_with(|| swell::corner(&mut cell, gx, gz)),
            x,
            z,
        ))
    }
}
