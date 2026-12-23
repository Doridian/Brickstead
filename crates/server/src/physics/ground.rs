//! The world as the physics has it: what's solid and what's wet, in blocks
//! 16 studs across and 40 plates high, each worked out once and kept for as
//! long as its bricks and water stay as they are. Making one takes a tenth of
//! a millisecond or so and only looks at the world, so many are made at once,
//! on the crew's threads.

use std::sync::Arc;

use glam::{I64Vec3, IVec3};
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox};
use superbrick_common::quick::{Map, Set};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::water::Q;
use superbrick_common::world::World;
use superbrick_worldgen::SEA_LEVEL;
use superbrick_worldgen::swell;

use super::pools::Pool;
use super::solid::{self, CELL, Covered, soft, world_boxes};
use super::units::STUD;
use crate::crew::Crew;
use crate::sections::sections_round;

/// Stud columns along a block's side.
pub const COLUMNS: i64 = 16;
/// How long and high a block is (units).
const SIDE: i64 = COLUMNS * STUD;
/// The layer of blocks just over the sea: what stands out of it is kept with
/// those.
const SHORE: i32 = SEA_LEVEL.div_euclid(SIDE) as i32;

/// A range of blocks, `hi` included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocks {
    lo: IVec3,
    hi: IVec3,
}

impl Blocks {
    fn round(b: WorldBox) -> Self {
        let side = I64Vec3::splat(SIDE);
        Self {
            lo: b.min.div_euclid(side).as_ivec3(),
            hi: (b.max - 1).div_euclid(side).as_ivec3(),
        }
    }

    pub fn iter(self) -> impl Iterator<Item = IVec3> {
        let (lo, hi) = (self.lo, self.hi);
        (lo.z..=hi.z).flat_map(move |z| {
            (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z)))
        })
    }

    /// All that's in them. (What's beside them is taken as it is: if it's
    /// not loaded, they're made anew when it is.)
    pub fn bounds(self) -> WorldBox {
        WorldBox {
            min: self.lo.as_i64vec3() * SIDE,
            max: (self.hi + 1).as_i64vec3() * SIDE,
        }
    }
}

fn block_box(at: IVec3) -> WorldBox {
    let min = at.as_i64vec3() * SIDE;
    WorldBox {
        min,
        max: min + SIDE,
    }
}

/// All that has a say in what block `at` is like: it, and what's right
/// beside it.
fn with_beside(at: IVec3) -> WorldBox {
    let b = block_box(at);
    WorldBox {
        min: b.min - CELL,
        max: b.max + CELL,
    }
}

/// The blocks a body somewhere in `room` can touch, and those whose water it
/// can be in or over, on a sea whose waves reach it if it's `rough` there.
pub fn cover(room: WorldBox, rough: bool) -> (Blocks, Blocks) {
    // Past it, the water round about that says how high the waves are there,
    // and the ground its springs feel for.
    let margin = I64Vec3::new(2 * swell::CELL + 10, 50, 2 * swell::CELL + 10);
    let solid = WorldBox {
        min: room.min - margin,
        max: room.max + margin,
    };
    let mut wet = solid;
    // How deep it is counts too.
    wet.min.y -= MAX_BRICK_EXTENT as i64;
    if rough {
        wet.min.y = wet.min.y.min(SEA_LEVEL - swell::FULL_DEPTH as i64);
        wet.max.y = wet.max.y.max(SEA_LEVEL + 1);
    }
    // (In and over the sea, with what stands out of it.)
    if wet.min.y <= SEA_LEVEL + swell::BANK && wet.max.y >= SEA_LEVEL - swell::BANK {
        wet.min.y = wet.min.y.min(SEA_LEVEL - 1);
        wet.max.y = wet.max.y.max(SEA_LEVEL + 1);
    }
    (Blocks::round(solid), Blocks::round(wet))
}

/// The fluids of a block, or of all that are over one another.
pub struct Wet {
    /// Where each column's pools start in `pools`, and the last's end.
    from: Vec<u16>,
    pools: Vec<Pool>,
    /// What stands out of the sea in each column (`swell::standing`), -1
    /// where nothing does; none if nothing does anywhere.
    banks: Option<Vec<i16>>,
    /// The highest any of it is.
    pub top: i64,
}

impl Wet {
    pub fn new(columns: impl Iterator<Item = Vec<Pool>>, banks: Option<Vec<i16>>) -> Self {
        let (mut from, mut pools) = (vec![0], Vec::new());
        for c in columns {
            pools.extend(c);
            from.push(pools.len() as u16);
        }
        let top = pools.iter().map(|p| p.top).max().unwrap_or(i64::MIN);
        Self {
            from,
            pools,
            banks,
            top,
        }
    }

    /// The pools of the column `x`, `z` along, from the bottom up.
    pub fn pools(&self, x: i64, z: i64) -> &[Pool] {
        let k = (z * COLUMNS + x) as usize;
        &self.pools[self.from[k] as usize..self.from[k + 1] as usize]
    }

    pub fn bank(&self, x: i64, z: i64) -> Option<i64> {
        let high = self.banks.as_ref()?[(z * COLUMNS + x) as usize];
        (high >= 0).then_some(high as i64)
    }

    /// Those of blocks over one another, from the bottom up, as one.
    pub fn stacked(parts: &[Arc<Wet>]) -> Arc<Wet> {
        if let [one] = parts {
            return one.clone();
        }
        let columns = (0..COLUMNS * COLUMNS).map(|k| {
            let mut all: Vec<Pool> = Vec::new();
            for p in parts.iter().flat_map(|w| w.pools(k % COLUMNS, k / COLUMNS)) {
                match all.last_mut() {
                    Some(l) if l.fluid == p.fluid && p.bottom <= l.top => l.top = l.top.max(p.top),
                    _ => all.push(*p),
                }
            }
            all
        });
        let banks = parts.iter().find_map(|w| w.banks.clone());
        Arc::new(Wet::new(columns, banks))
    }
}

/// What's solid in block `at`, in order of `key`.
fn solid_in(reg: &ShapeRegistry, world: &World, at: IVec3) -> Vec<Solid> {
    let mut boxes = Vec::new();
    world.query(reg, with_beside(at), |_, b| {
        if !soft(reg, &b) {
            boxes.extend(world_boxes(reg, &b));
        }
    });
    let mut boxes = solid::ground(block_box(at), boxes);
    boxes.sort_unstable_by_key(key);
    boxes
}

/// Something solid, and which of its faces are covered.
pub type Solid = (WorldBox, Covered);

/// What a block's solids are in order of.
pub fn key((b, covered): &Solid) -> ([i64; 3], [i64; 3], Covered) {
    (b.min.to_array(), b.max.to_array(), *covered)
}

/// What's wet in block `at`, if anything.
fn wet_in(reg: &ShapeRegistry, world: &World, at: IVec3) -> Option<Arc<Wet>> {
    let within = block_box(at);
    let (x0, z0) = (within.min.x / STUD, within.min.z / STUD);
    let water =
        (world.section(SectionPos::containing(within.min))).is_some_and(|s| !s.water().is_empty());
    let banks = (at.y == SHORE).then(|| {
        let mut banks = vec![-1; (COLUMNS * COLUMNS) as usize];
        for ((x, z), high) in swell::standing(reg, world, x0..x0 + COLUMNS, z0..z0 + COLUMNS) {
            banks[((z - z0) * COLUMNS + x - x0) as usize] = high as i16;
        }
        banks
    });
    let banks = banks.filter(|b| b.iter().any(|&h| h >= 0));
    if !water && banks.is_none() {
        return None;
    }
    let columns = (0..COLUMNS * COLUMNS).map(|k| {
        if !water {
            return Vec::new();
        }
        let (x, z) = (x0 + k % COLUMNS, z0 + k / COLUMNS);
        let mut pools: Vec<Pool> = Vec::new();
        for (lo, hi, _, fluid) in world.fluid_spans(x, z, within.min.y * Q, within.max.y * Q) {
            let (bottom, top) = (lo.div_euclid(Q), hi.div_euclid(Q));
            match pools.last_mut() {
                // Natural and loose, as one.
                Some(l) if l.fluid == fluid && bottom <= l.top => l.top = l.top.max(top),
                _ => pools.push(Pool { bottom, top, fluid }),
            }
        }
        pools
    });
    let wet = Wet::new(columns, banks);
    (!wet.pools.is_empty() || wet.banks.is_some()).then(|| Arc::new(wet))
}

/// The blocks worked out so far.
#[derive(Default)]
pub struct Ground {
    pub solids: Map<IVec3, Arc<Vec<Solid>>>,
    pub wets: Map<IVec3, Option<Arc<Wet>>>,
    /// The sections they were made of, as they were then.
    seen: Map<SectionPos, Option<u64>>,
}

/// Something to make.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Missing {
    Solid(IVec3),
    Wet(IVec3),
}

enum Made {
    Solid(IVec3, Vec<Solid>),
    Wet(IVec3, Option<Arc<Wet>>),
}

impl Ground {
    /// Forget the blocks whose bricks or water have changed; which they are.
    pub fn catch_up(&mut self, world: &World) -> Set<IVec3> {
        let changed: Vec<SectionPos> = (self.seen.iter())
            .filter(|(p, v)| world.section(**p).map(|s| s.version()) != **v)
            .map(|(p, _)| *p)
            .collect();
        let mut gone = Set::default();
        for pos in changed {
            self.seen.remove(&pos);
            // All its bricks can reach, and what's beside that.
            let min = pos.origin() - CELL;
            let max = pos.origin() + (SECTION_SIZE + MAX_BRICK_EXTENT) as i64 + CELL;
            for at in Blocks::round(WorldBox { min, max }).iter() {
                if self.solids.remove(&at).is_some() | self.wets.remove(&at).is_some() {
                    gone.insert(at);
                }
            }
        }
        gone
    }

    /// Make what's `missing`.
    pub fn make(
        &mut self,
        reg: &Arc<ShapeRegistry>,
        world: &World,
        missing: Set<Missing>,
        crew: &mut Crew,
    ) {
        if missing.is_empty() {
            return;
        }
        // The few sections it takes, to look at from other threads.
        let mut part = World::new();
        for m in &missing {
            let (Missing::Solid(at) | Missing::Wet(at)) = *m;
            for pos in sections_round(with_beside(at)) {
                self.seen.entry(pos).or_insert_with(|| {
                    let s = world.section_arc(pos)?;
                    Some(s.version())
                });
                if let Some(s) = world.section_arc(pos) {
                    part.insert_section(pos, s.clone());
                }
            }
        }
        let reg = reg.clone();
        let made = crew.map(missing.into_iter().collect(), move |m| match m {
            Missing::Solid(at) => Made::Solid(at, solid_in(&reg, &part, at)),
            Missing::Wet(at) => Made::Wet(at, wet_in(&reg, &part, at)),
        });
        for m in made {
            match m {
                Made::Solid(at, boxes) => drop(self.solids.insert(at, Arc::new(boxes))),
                Made::Wet(at, wet) => drop(self.wets.insert(at, wet)),
            }
        }
    }

    /// The sections what's kept was made of.
    pub fn sections(&self) -> impl Iterator<Item = SectionPos> {
        self.seen.keys().copied()
    }

    /// Keep only the blocks `used` says.
    pub fn retain(&mut self, used: impl Fn(IVec3) -> bool) {
        self.solids.retain(|&at, _| used(at));
        self.wets.retain(|&at, _| used(at));
        let mut seen = Set::default();
        for &at in self.solids.keys().chain(self.wets.keys()) {
            seen.extend(sections_round(with_beside(at)));
        }
        self.seen.retain(|p, _| seen.contains(p));
    }
}
