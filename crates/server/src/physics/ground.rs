//! The world as the physics has it: what's solid and what's wet, in blocks
//! 16 studs across and 40 plates high, each worked out once and kept for as
//! long as its bricks and water stay as they are. Making one takes a tenth of
//! a millisecond or so and only looks at the world, so many are made at once,
//! on the crew's threads.

use std::sync::Arc;

use brickstead_common::colour;
use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::quick::{Map, Set};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::water::{Q, RUN};
use brickstead_common::world::World;
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::swell;
use glam::{I64Vec3, IVec3};

use super::pools::Pool;
use super::solid::{self, CELL, Covered, soft, world_boxes};
use super::units::STUD;
use crate::crew::Crew;
use crate::sections::{section_range, sections_in};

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
                    Some(l) if l.fluid == p.fluid && p.bottom <= l.top => {
                        l.top = l.top.max(p.top);
                        l.runs = p.runs;
                    }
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
    let (mut firm, mut icy) = (Vec::new(), Vec::new());
    world.query(reg, with_beside(at), |_, b| {
        if !soft(reg, &b) {
            let of = if colour::is_slippery(b.kind.colour) {
                &mut icy
            } else {
                &mut firm
            };
            of.extend(world_boxes(reg, &b));
        }
    });
    let mut boxes = solid::ground(block_box(at), firm, icy);
    boxes.sort_unstable_by_key(key);
    boxes
}

/// Something solid, which of its faces are covered, and if it's icy.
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
    let runs = |x, z, top| {
        let run = world.run_at(x, z, top).unwrap_or_default();
        run.map(|v| (v / RUN) as i8)
    };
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
                Some(l) if l.fluid == fluid && bottom <= l.top => {
                    l.top = l.top.max(top);
                    l.runs = runs(x, z, hi);
                }
                _ => pools.push(Pool {
                    bottom,
                    top,
                    fluid,
                    runs: runs(x, z, hi),
                }),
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
    /// What changed since it last caught up: in which section, what version
    /// that was before, and what.
    noted: Vec<(SectionPos, u64, Change)>,
}

/// A change of one version to the next.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    /// A brick that fills some of this box came or went.
    Brick(WorldBox),
    /// The water in it.
    Water(WorldBox),
}

/// Most of those kept, should nothing look at them for long.
const MOST_NOTED: usize = 20_000;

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
        let mut noted: Map<SectionPos, Vec<(u64, Change)>> = Map::default();
        for (pos, from, what) in self.noted.drain(..).filter(|_| !changed.is_empty()) {
            noted.entry(pos).or_default().push((from, what));
        }
        let mut gone = Set::default();
        for pos in changed {
            let was = self.seen.remove(&pos).flatten();
            let is = world.section(pos).map(|s| s.version());
            // If each change since is known, only what they touched is made
            // anew: what a crash breaks is a few bricks, and a section is in
            // 343 blocks, at a tenth of a millisecond each.
            let mut at = was;
            let mut changes = Vec::new();
            for &(from, what) in noted.get(&pos).into_iter().flatten() {
                if Some(from) == at {
                    at = Some(from + 1);
                    changes.push(what);
                }
            }
            // All its bricks can reach, and what's beside that.
            let whole = WorldBox {
                min: pos.origin(),
                max: pos.origin() + (SECTION_SIZE + MAX_BRICK_EXTENT) as i64,
            };
            if at.is_some() && at == is {
                self.seen.insert(pos, is);
            } else {
                changes = vec![Change::Brick(whole)];
            }
            for what in changes {
                self.forget(what, &mut gone);
            }
        }
        gone
    }

    /// Forget the blocks that have something of `what` in them or beside
    /// them, and add them to `gone`.
    fn forget(&mut self, what: Change, gone: &mut Set<IVec3>) {
        let (Change::Brick(b) | Change::Water(b)) = what;
        let solid = matches!(what, Change::Brick(_));
        let round = WorldBox {
            min: b.min - CELL,
            max: b.max + CELL,
        };
        for at in Blocks::round(round).iter() {
            let gone_solid = solid && self.solids.remove(&at).is_some();
            if gone_solid | self.wets.remove(&at).is_some() {
                gone.insert(at);
            }
        }
    }

    /// This was changed in section `pos`, whose version was `from` before.
    pub fn note(&mut self, pos: SectionPos, from: u64, what: Change) {
        if self.noted.len() >= MOST_NOTED {
            // (Those sections are looked at whole then.)
            self.noted.clear();
        }
        self.noted.push((pos, from, what));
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
        // The few sections it takes, to look at from other threads: the same
        // for many of them, and none for most of those up in the air.
        let mut part = World::new();
        let mut looked: Map<(IVec3, IVec3), bool> = Map::default();
        let mut something = |at: IVec3| {
            let round = section_range(with_beside(at));
            *looked.entry(round).or_insert_with(|| {
                let mut some = false;
                for pos in sections_in(round) {
                    let section = world.section_arc(pos);
                    let version = section.map(|s| s.version());
                    self.seen.entry(pos).or_insert(version);
                    if let Some(s) = section {
                        part.insert_section(pos, s.clone());
                        some = true;
                    }
                }
                some
            })
        };
        let nothing = Arc::new(Vec::new());
        let mut todo = Vec::new();
        for m in missing {
            match m {
                Missing::Solid(at) if !something(at) => {
                    self.solids.insert(at, nothing.clone());
                }
                Missing::Wet(at) if !something(at) => {
                    self.wets.insert(at, None);
                }
                _ => todo.push(m),
            }
        }
        let reg = reg.clone();
        let made = crew.map(todo, move |m| match m {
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
        // (Many blocks need the same few sections.)
        let mut ranges = Set::default();
        for &at in self.solids.keys().chain(self.wets.keys()) {
            ranges.insert(section_range(with_beside(at)));
        }
        let seen: Set<SectionPos> = ranges.into_iter().flat_map(sections_in).collect();
        self.seen.retain(|p, _| seen.contains(p));
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::orientation::Orientation;
    use brickstead_common::shape::{BrickKind, Colour};
    use brickstead_common::water::Fluid;
    use brickstead_common::world::Brick;

    use super::*;

    /// Every block there is of the three sections each way round the middle.
    fn all() -> Set<Missing> {
        let round = WorldBox {
            min: I64Vec3::splat(-640),
            max: I64Vec3::splat(640),
        };
        (Blocks::round(round).iter())
            .flat_map(|at| [Missing::Solid(at), Missing::Wet(at)])
            .collect()
    }

    fn looks(g: &Ground) -> Vec<String> {
        let mut out: Vec<String> = (g.solids.iter().map(|(at, s)| format!("{at} {s:?}")))
            .chain(g.wets.iter().map(|(at, w)| {
                let w = w.as_ref().map(|w| (&w.from, &w.pools, &w.banks));
                format!("{at} {w:?}")
            }))
            .collect();
        out.sort_unstable();
        out
    }

    /// Bricks and water come and go at random, some of it told of and some
    /// not: what's kept is always what would be made of the world as it is,
    /// and what's told of has little made anew.
    #[test]
    fn what_is_kept_is_what_there_is_whatever_changes() {
        let reg = Arc::new(ShapeRegistry::builtin());
        let mut crew = Crew::default();
        let mut world = World::new();
        let mut kept = Ground::default();
        let mut dice = 88172645463325252u64;
        let mut roll = |n: i64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 20) as i64 % n
        };
        let names = ["brick_2x4", "plate_8x8", "slope_2x2", "brick_1x1"];
        let names = names.map(|n| reg.by_name(n)).into_iter().flatten();
        let shapes: Vec<_> = names.collect();
        assert!(shapes.len() >= 3);
        let mut bricks: Vec<Brick> = Vec::new();
        kept.make(&reg, &world, all(), &mut crew);
        let mut least = usize::MAX;
        for round in 0..60 {
            // (Now and then nobody tells.)
            let told = round % 5 > 0;
            for _ in 0..1 + roll(8) {
                let version = |w: &World, p| w.section(p).map_or(0, |s| s.version());
                if roll(6) == 0 {
                    let (x, z, y) = (roll(100) - 50, roll(100) - 50, roll(900) - 450);
                    let spans = [(y * Q, (y + 8) * Q, false, Fluid::Water)];
                    let set = world.set_fluid(x, z, y * Q, (y + 8) * Q, &spans);
                    for pos in set {
                        let from = version(&world, pos);
                        world.set_version(pos, from + 1);
                        let min = I64Vec3::new(x * STUD, pos.origin().y, z * STUD);
                        let max = min + I64Vec3::new(STUD, SECTION_SIZE as i64, STUD);
                        kept.note(pos, from, Change::Water(WorldBox { min, max }));
                    }
                    continue;
                }
                let grid = I64Vec3::new(10, 4, 10);
                let b = if roll(3) == 0 && !bricks.is_empty() {
                    bricks.swap_remove(roll(bricks.len() as i64) as usize)
                } else {
                    Brick {
                        kind: BrickKind {
                            shape: shapes[roll(shapes.len() as i64) as usize],
                            colour: Colour(1),
                        },
                        pos: I64Vec3::new(roll(100) - 50, roll(250) - 125, roll(100) - 50) * grid,
                        orient: Orientation::yaw(roll(4) as u8),
                        flags: Default::default(),
                        state: 0,
                    }
                };
                let pos = SectionPos::containing(b.pos);
                let from = version(&world, pos);
                match world.find(&reg, b.key()) {
                    Some(r) => drop(world.remove(&reg, r)),
                    None if world.place(&reg, b).is_ok() => bricks.push(b),
                    None => continue,
                }
                let shape = reg.get(b.kind.shape).unwrap();
                let whole = shape.placed_bounds(b.orient).to_world(b.pos);
                if told {
                    kept.note(pos, from, Change::Brick(whole));
                }
            }
            let gone = kept.catch_up(&world);
            if told {
                least = least.min(gone.len());
            }
            let missing = all().into_iter().filter(|m| match m {
                Missing::Solid(at) => !kept.solids.contains_key(at),
                Missing::Wet(at) => !kept.wets.contains_key(at),
            });
            let missing = missing.collect();
            kept.make(&reg, &world, missing, &mut crew);
            let mut anew = Ground::default();
            anew.make(&reg, &world, all(), &mut crew);
            assert_eq!(looks(&kept), looks(&anew), "round {round}");
        }
        assert!(least < 10, "{least}");
    }
}
