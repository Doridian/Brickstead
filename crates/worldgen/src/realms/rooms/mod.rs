//! The backrooms: under hell's floor, storey under storey of rooms without
//! a window, on down to the end of the world and as far every other way.
//!
//! A storey is one section high and all of one [`Kind`]: papered rooms,
//! pools, a car park, pipes, a hotel, stores. It has one to five floors
//! ([`Floor`]). Each floor is cut into blocks of a section's width, and a
//! block into 4 × 4 modules by walls that aren't quite where the next
//! block's are. All about a module follows from the seed, its floor and its
//! place, so a section needs nothing of its neighbours.
//!
//! One can get everywhere: the first row and column of modules in each
//! block are ways through, joined to each other from block to block, and
//! every other module has a way to the one before it in its row or its
//! column. Stairs ([`Well`]) stand in the second module of the second row,
//! which is in the same place on every floor, one for each two by two
//! blocks to each floor under this one; and from hell some come down to
//! the first ([`entry`]).

use super::*;
use brickstead_common::layer::{CRUST, ROOMS_TO};

mod breakers;
mod draw;
mod furnish;
mod lobby;
mod pipes;
mod pools;
mod rides;
#[cfg(test)]
mod tests;
mod things;
mod tunnels;
mod well;

use lobby::Space;
use pools::Bath;

pub use breakers::{Breaker, breaker, circuit, wired_to};
pub(super) use draw::rooms;
pub(crate) use furnish::{Thing, thing};
pub(super) use rides::{course, springs};
pub(super) use well::hut;
pub use well::{Well, entries, entry, entry_near};

const ROOMS_SALT: u64 = 0xbac4_0000_0000_0081;
const DARK_SALT: u64 = 0xbac4_0000_0000_0082;

/// A block's side, in studs: a section's.
const BLOCK: i64 = N;
/// Where the module with the stairs is in it.
const WELL: (i64, i64) = (24, 40);

/// How deep (plates) the deepest pools are.
const DEEPEST: i64 = 24;

/// Some halls have a shaft in their pool, sheer down through the floor under
/// them, so deep that no light gets to its bottom: how deep (plates), and
/// from where to where it is in its block (studs, both ways). There the rooms
/// under it are ones nobody has to go through ([`Floor::in_shaft`]).
const SHAFT: i64 = 102;
const SHAFT_AT: std::ops::Range<i64> = 42..62;
/// How many of a hundred halls have one.
const SHAFTS: u64 = 85;

/// Where all of it begins (units): the top of the first storey.
pub const TOP: i64 = (ROOMS_TO as i64 + 1 - CRUST as i64) * SIZE;

/// How far height `y` is into it, 0 to 1: the stairs down to it too, once
/// they're out of hell.
pub fn inside(y: f64) -> f32 {
    smooth(ABYSS as f64 + 340.0, ABYSS as f64 + 20.0, y) as f32
}

/// The section (its y) that storey `depth` is.
fn section_of(depth: i64) -> i64 {
    TOP / SIZE - depth
}

/// What a storey is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Yellow paper, damp carpet and the hum of tubes.
    Lobby,
    /// White tiles and still water.
    Pools,
    /// Concrete, painted bays and a few cars.
    Garage,
    /// Boiler rooms, and corridors under pipes.
    Pipes,
    /// Red carpet and doors, all alike.
    Hotel,
    /// High racks, hardly a light.
    Stores,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Lobby,
        Kind::Pools,
        Kind::Garage,
        Kind::Pipes,
        Kind::Hotel,
        Kind::Stores,
    ];

    /// The floors and ceilings (plates from the storey's bottom), the
    /// highest first.
    fn floors(self) -> &'static [(i64, i64)] {
        // (Whole courses, to be laid in bricks.)
        const LOW: [(i64, i64); 5] = [(138, 159), (105, 126), (72, 93), (39, 60), (6, 27)];
        match self {
            Kind::Lobby | Kind::Garage | Kind::Hotel => &LOW,
            Kind::Pipes => &[(108, 150), (57, 99), (6, 48)],
            Kind::Pools => &[(105, 153), (27, 78)],
            Kind::Stores => &[(87, 150), (9, 75)],
        }
    }

    /// How many of a hundred ways between two rooms that needn't be there
    /// are, wide open and as a doorway; and of those that have to be, how
    /// many are wide open.
    fn ways(self) -> (u64, u64, u64) {
        match self {
            Kind::Lobby => (34, 26, 60),
            Kind::Pools => (52, 22, 70),
            Kind::Garage => (88, 4, 94),
            Kind::Pipes => (3, 14, 45),
            Kind::Hotel => (4, 8, 0),
            Kind::Stores => (78, 8, 90),
        }
    }

    /// How dark it has to be somewhere (`Floor::gloom`) for its lamps to be
    /// out: the lower, the more of it is.
    fn dims(self) -> f64 {
        match self {
            Kind::Lobby => 0.24,
            Kind::Pools => 0.26,
            Kind::Garage => 0.1,
            Kind::Pipes => 0.06,
            Kind::Hotel => 0.18,
            Kind::Stores => -0.06,
        }
    }
}

/// What storey `depth` (1 is right under hell) is like. The first six are
/// all there is, in order; from there on each six are, shuffled.
pub fn kind(seed: u64, depth: i64) -> Kind {
    const N: i64 = Kind::ALL.len() as i64;
    let k = (depth - 1).max(0);
    let six = |n: i64| {
        let mut all = Kind::ALL;
        if n > 0 {
            let h = mix(seed ^ ROOMS_SALT ^ mix(n as u64));
            for i in (1..all.len()).rev() {
                all.swap(i, (rnd(h, i as u64) % (i as u64 + 1)) as usize);
            }
        }
        all
    };
    let (n, at) = (k / N, (k % N) as usize);
    let mut all = six(n);
    // (Never two the same, one under the other. This leaves the last as it
    // is, which the next six go by.)
    if n > 0 && all[0] == six(n - 1)[N as usize - 1] {
        all.swap(0, 1);
    }
    all[at]
}

/// How far down height `y` (units) is: the number of its storey. In the
/// rock over the first it's 0 or less.
pub fn depth(y: i64) -> i64 {
    TOP / SIZE - y.div_euclid(SIZE)
}

/// One floor of a storey.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floor {
    pub kind: Kind,
    pub depth: i64,
    /// Which of the storey's it is, from the top.
    nth: usize,
    /// Where one stands, and the ceiling (units).
    pub floor: i64,
    pub ceiling: i64,
    seed: u64,
}

impl Floor {
    /// Those of storey `depth`, the highest first.
    pub fn all(seed: u64, depth: i64) -> impl Iterator<Item = Floor> {
        let kind = kind(seed, depth);
        let bottom = section_of(depth) * SIZE;
        let s = mix(seed ^ ROOMS_SALT ^ mix(depth as u64));
        (kind.floors().iter().enumerate()).map(move |(nth, &(lo, hi))| Floor {
            kind,
            depth,
            nth,
            floor: bottom + lo * PLATE,
            ceiling: bottom + hi * PLATE,
            seed: mix(s ^ nth as u64),
        })
    }

    /// The one height `y` is on: down to the bottom of its pools.
    pub fn at(seed: u64, y: i64) -> Option<Floor> {
        if y >= TOP {
            return None;
        }
        let mut all = Self::all(seed, depth(y));
        let mut lowest = None;
        all.find(|f| {
            lowest = Some(*f);
            y >= f.floor - f.sunk() * PLATE
        })
        .or(lowest)
    }

    /// The next one down.
    pub fn under(&self, seed: u64) -> Floor {
        let next = Self::all(seed, self.depth).nth(self.nth + 1);
        next.unwrap_or_else(|| Self::all(seed, self.depth + 1).next().expect("has a floor"))
    }

    /// From where to where whoever's there is on it, as [`Floor::at`] says.
    pub fn reach(&self, seed: u64) -> (i64, i64) {
        let bottom = section_of(self.depth) * SIZE;
        let all: Vec<Floor> = Self::all(seed, self.depth).collect();
        let from = |f: &Floor| f.floor - f.sunk() * PLATE;
        let lowest = self.nth + 1 == all.len();
        (
            if lowest { bottom } else { from(self) },
            match self.nth {
                0 => bottom + SIZE,
                n => from(&all[n - 1]),
            },
        )
    }

    /// The one over it, if that's in the same storey.
    fn above(&self, seed: u64) -> Option<Floor> {
        let nth = self.nth.checked_sub(1)?;
        Self::all(seed, self.depth).nth(nth)
    }

    /// How high it is (plates).
    fn high(&self) -> i64 {
        (self.ceiling - self.floor) / PLATE
    }

    /// Whether stairs start in block (bx, bz), and whether some come down
    /// into it.
    fn has_stairs(&self, seed: u64, (bx, bz): (i64, i64)) -> (bool, bool) {
        let which = corner(seed, bx, bz);
        let up = which == self.stairs_over()
            && (self.depth > 1 || self.nth > 0 || entry(seed, bx, bz).is_some());
        (which == self.stairs(), up)
    }

    /// What block `b` is like, if this is the pools.
    fn bath(&self, seed: u64, b: (i64, i64)) -> Bath {
        match self.kind {
            Kind::Pools => Bath::of(self, b, self.has_stairs(seed, b) != (false, false)),
            _ => Bath::Rooms,
        }
    }

    /// Whether the pool in block `b` has a shaft in it.
    fn has_shaft(&self, seed: u64, b: (i64, i64)) -> bool {
        self.kind == Kind::Pools
            && self.nth == 0
            && rnd(cell(self.seed ^ 0x5aa7, b.0, b.1), 0) % 100 < SHAFTS
            && self.bath(seed, b) == Bath::Hall
            // (Where a closed slide may be, that has the room.)
            && !rides::is_for(seed, self, &self.under(seed), b)
    }

    /// Whether stud (x, z) is in such a shaft, or no further than `by` from
    /// it: one of its own, or one that comes down through it.
    fn in_shaft(&self, seed: u64, (x, z): (i64, i64), by: i64) -> bool {
        let near = |v: i64| {
            let v = v.rem_euclid(BLOCK);
            (SHAFT_AT.start - by..SHAFT_AT.end + by).contains(&v)
        };
        near(x) && near(z) && {
            let b = (x.div_euclid(BLOCK), z.div_euclid(BLOCK));
            self.has_shaft(seed, b) || self.is_under_shaft(seed, b)
        }
    }

    /// Whether one comes down through it in block `b`.
    fn is_under_shaft(&self, seed: u64, b: (i64, i64)) -> bool {
        self.kind == Kind::Pools && self.above(seed).is_some_and(|f| f.has_shaft(seed, b))
    }

    /// How far (plates) its floor goes down.
    fn sunk(&self) -> i64 {
        match self.kind {
            Kind::Pools => DEEPEST,
            _ => 3,
        }
    }

    /// Which of the four blocks in each two by two its stairs down are in:
    /// never the one the stairs from above come down in, and never 3, which
    /// is for those from hell.
    fn stairs(&self) -> i64 {
        if self.nth + 1 == self.kind.floors().len() {
            2
        } else {
            self.nth as i64 % 2
        }
    }

    /// That of the floor over it (3 for hell).
    fn stairs_over(&self) -> i64 {
        match self.nth {
            0 if self.depth == 1 => 3,
            0 => 2,
            n => (n as i64 - 1) % 2,
        }
    }

    /// How dark it is at a place: about -0.6 to 0.6, in patches.
    fn gloom(&self, x: f64, z: f64) -> f64 {
        let s = self.seed ^ DARK_SALT;
        gradient2(s, x / 2300.0, z / 2300.0) + 0.35 * gradient2(s ^ 1, x / 640.0, z / 640.0)
    }

    /// Whether module (x, z), counted through all blocks, is no room but
    /// solid: only some nobody has to go through.
    fn is_solid(&self, (x, z): (i64, i64)) -> bool {
        let few = match self.kind {
            Kind::Pipes => 25,
            Kind::Hotel => 12,
            Kind::Lobby => 9,
            Kind::Pools => 8,
            Kind::Garage | Kind::Stores => return false,
        };
        let (i, j) = (x.rem_euclid(4), z.rem_euclid(4));
        if i == 0 || j == 0 || i + j <= 3 {
            // (The stairs, and what's beside them.)
            return false;
        }
        let through = |i: i64, j: i64, x: i64, z: i64, west: bool| {
            i < 4 && j < 4 && goes_west(cell(self.seed, x, z), (i, j)) == west
        };
        rnd(cell(self.seed, x, z), 2) % 100 < few
            && !through(i + 1, j, x + 1, z, true)
            && !through(i, j + 1, x, z + 1, false)
    }

    /// How far into the dark a place (units) is: the lamps are out from 0
    /// up. Further down more of them are.
    fn darkness(&self, x: f64, z: f64) -> f64 {
        let worse = (0.004 * self.depth as f64).min(0.22);
        self.gloom(x, z) - self.kind.dims() + worse
    }

    /// Whether the lamps are out at a place.
    pub fn is_dark(&self, x: f64, z: f64) -> bool {
        self.darkness(x, z) > 0.0
    }
}

/// Whether it's lit at `p` as generated. None out of the backrooms.
pub fn is_lit(seed: u64, p: DVec3) -> Option<bool> {
    let f = Floor::at(seed, p.y.floor() as i64)?;
    Some(!f.is_dark(p.x, p.z))
}

/// Which of the four in its two by two block (bx, bz) is, shuffled from
/// place to place.
fn corner(seed: u64, bx: i64, bz: i64) -> i64 {
    let (gx, gz) = (bx.div_euclid(2), bz.div_euclid(2));
    let turn = (cell(seed ^ ROOMS_SALT, gx, gz) % 4) as i64;
    (bx.rem_euclid(2) + 2 * bz.rem_euclid(2) + turn) % 4
}

/// A place's own number. (`hash2` gives places on opposite sides of the
/// origin the same one.)
fn cell(seed: u64, x: i64, z: i64) -> u64 {
    mix(mix(seed ^ x as u64) ^ z as u64)
}

/// How two modules side by side are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Wall,
    /// A doorway from and to so many studs from the corner.
    Door(i64, i64),
    Open,
}

/// One room's worth of a floor: between two lines each way.
#[derive(Clone, Copy, Debug)]
struct Module {
    /// Which it is in its block, and counted through all of them.
    at: (i64, i64),
    here: (i64, i64),
    /// Its corner, with the walls towards -x and -z on its first studs, and
    /// where the next ones begin (studs).
    lo: (i64, i64),
    hi: (i64, i64),
    hash: u64,
    /// Its block's own number, and what that's like in the pools.
    block: u64,
    bath: Bath,
    /// What it is of the papered rooms.
    space: Space,
    solid: bool,
    /// Its block has a shaft in its pool.
    shaft: bool,
    /// Towards -x and towards -z.
    west: Way,
    north: Way,
    /// There are stairs in it or right beside it: what's in the way of them
    /// isn't there.
    by_stairs: bool,
    /// Its lamps are out, or many of them.
    dark: bool,
    dim: bool,
}

/// Where the lines are that cut `block` up along one axis (studs), and the
/// next one's first.
fn lines(seed: u64, axis: u64, block: i64) -> [i64; 5] {
    let h = |b: i64| cell(seed, b, axis as i64 + 77);
    let first = |b: i64| b * BLOCK + 2 * (h(b) % 8) as i64;
    let o = block * BLOCK;
    let last = o + 48 + 2 * (rnd(h(block), 1) % 5) as i64;
    [first(block), o + WELL.0, o + WELL.1, last, first(block + 1)]
}

impl Module {
    /// Whether it's on one of the ways through.
    fn is_way(&self) -> bool {
        self.at.0 == 0 || self.at.1 == 0
    }

    /// How wide and long it is inside its walls (studs).
    fn size(&self) -> (i64, i64) {
        (self.hi.0 - self.lo.0 - 1, self.hi.1 - self.lo.1 - 1)
    }
}

/// Which way module (i, j) of a block, which isn't on a way through, has
/// its own way on to: -x, or else -z.
fn goes_west(hash: u64, (i, j): (i64, i64)) -> bool {
    // (Not by where the stairs may be.)
    match (i, j) {
        (2, 1) => false,
        (1, 2) => true,
        _ => rnd(hash, 1).is_multiple_of(2),
    }
}

/// All the modules of a floor that reach a section.
struct Plan {
    floor: Floor,
    modules: Vec<Module>,
    /// In the pools: all modules of the blocks round it by row, the number
    /// of the first, and what's past the sides of each of `modules`.
    round: Vec<Module>,
    first: (i64, i64),
    sides: Vec<[pools::Side; 4]>,
}

impl Plan {
    /// Those of `floor` in block (bx, bz) and what of the ones before it
    /// reaches in there.
    fn of(seed: u64, floor: Floor, (bx, bz): (i64, i64)) -> Self {
        let mut modules = Vec::with_capacity(25);
        for (cx, cz) in [(bx - 1, bz - 1), (bx, bz - 1), (bx - 1, bz), (bx, bz)] {
            let (xs, zs) = (lines(floor.seed, 0, cx), lines(floor.seed, 1, cz));
            for (i, j) in (0..4).flat_map(|j| (0..4).map(move |i| (i, j))) {
                let hi = (xs[i as usize + 1], zs[j as usize + 1]);
                // (And what's right before the section, for its corners.)
                if hi.0 >= bx * BLOCK && hi.1 >= bz * BLOCK {
                    let lo = (xs[i as usize], zs[j as usize]);
                    modules.push(module(seed, &floor, (cx, cz), (i, j), (lo, hi)));
                }
            }
        }
        let mut plan = Self {
            floor,
            modules,
            round: Vec::new(),
            first: (4 * bx - 4, 4 * bz - 4),
            sides: Vec::new(),
        };
        if floor.kind == Kind::Pools {
            for (j, i) in (0..12).flat_map(|j| (0..12).map(move |i| (j, i))) {
                let (cx, cz, i, j) = (bx - 1 + i / 4, bz - 1 + j / 4, i % 4, j % 4);
                let (xs, zs) = (lines(floor.seed, 0, cx), lines(floor.seed, 1, cz));
                let (lo, hi) = (
                    (xs[i as usize], zs[j as usize]),
                    (xs[i as usize + 1], zs[j as usize + 1]),
                );
                (plan.round).push(module(seed, &floor, (cx, cz), (i, j), (lo, hi)));
            }
            plan.find_sides();
        }
        plan
    }

    /// In the pools, the module that's number (x, z), if it's near.
    fn module(&self, x: i64, z: i64) -> Option<&Module> {
        let (i, j) = (x - self.first.0, z - self.first.1);
        let near = (0..12).contains(&i) && (0..12).contains(&j);
        near.then(|| self.round.get((j * 12 + i) as usize))?
    }

    /// The module stud (x, z) is in, by its place in `modules`.
    fn at(&self, x: i64, z: i64) -> usize {
        let has = |m: &Module| (m.lo.0..m.hi.0).contains(&x) && (m.lo.1..m.hi.1).contains(&z);
        self.modules.iter().position(has).expect("a module")
    }
}

/// Module `at` of block `block` on `floor`, between `lo` and `hi`.
fn module(
    seed: u64,
    floor: &Floor,
    block: (i64, i64),
    at: (i64, i64),
    (lo, hi): ((i64, i64), (i64, i64)),
) -> Module {
    let (bx, bz) = block;
    let here = (4 * bx + at.0, 4 * bz + at.1);
    let hash = cell(floor.seed, here.0, here.1);
    let (down, up) = floor.has_stairs(seed, block);
    let by_stairs = (down || up) && (at.0 - 1).abs() + (at.1 - 1).abs() < 2;
    let bath = floor.bath(seed, block);
    // (A hall's all one.)
    let is_hall = |of: (i64, i64)| {
        floor.bath(seed, of) == Bath::Hall || Space::of(seed, floor, of) != Space::Rooms
    };
    let hall = is_hall(block);
    let is_solid = |here: (i64, i64)| {
        let of = (here.0.div_euclid(4), here.1.div_euclid(4));
        // (The four rooms a shaft comes down through: no others have their
        // way on through those.)
        let by_shaft = here.0.rem_euclid(4) >= 2 && here.1.rem_euclid(4) >= 2;
        (by_shaft && floor.is_under_shaft(seed, of)) || (floor.is_solid(here) && !is_hall(of))
    };
    let solid = is_solid(here);
    let way = |west: bool| {
        let (i, j) = at;
        let k = if west { 10 } else { 20 };
        let beside = if west { (i - 1, j) } else { (i, j - 1) };
        if at == (1, 1) && down {
            // In from the way through beside it, by the landing.
            return if west { Way::Door(1, 5) } else { Way::Wall };
        }
        if beside == (1, 1) && down {
            return Way::Wall;
        }
        if (at == (1, 1) || beside == (1, 1)) && up {
            return Way::Open;
        }
        let must = if i > 0 && j > 0 {
            goes_west(hash, at) == west
        } else if west {
            j == 0
        } else {
            i == 0
        };
        let there = if west {
            (here.0 - 1, here.1)
        } else {
            (here.0, here.1 - 1)
        };
        if solid || is_solid(there) {
            return Way::Wall;
        }
        let long = if west { hi.1 - lo.1 } else { hi.0 - lo.0 } - 1;
        let doorway = || {
            let want = match floor.kind {
                Kind::Hotel | Kind::Pipes => 4,
                Kind::Garage => 10,
                _ => 5 + (rnd(hash, k + 1) % 4) as i64,
            };
            let w = want.min(long);
            let from = 1 + (rnd(hash, k + 2) % (long - w + 1) as u64) as i64;
            Way::Door(from, from + w)
        };
        let next = (there.0.div_euclid(4), there.1.div_euclid(4));
        if hall && next == block && beside.0 > 0 && beside.1 > 0 {
            return Way::Open;
        }
        if bath == Bath::Canals || floor.bath(seed, next) == Bath::Canals {
            // Open along them, and doors off to the sides.
            let along = if west { j == 0 } else { i == 0 };
            return match rnd(hash, k) % 100 {
                _ if along => Way::Open,
                _ if must => doorway(),
                0..25 => doorway(),
                _ => Way::Wall,
            };
        }
        let (wide, door, must_wide) = floor.kind.ways();
        match (must, rnd(hash, k) % 100) {
            (true, d) if d < must_wide => Way::Open,
            (true, _) => doorway(),
            (false, d) if d < wide => Way::Open,
            (false, d) if d < wide + door => doorway(),
            _ => Way::Wall,
        }
    };
    let mid = |a: i64, b: i64| ((a + b) * STUD / 2) as f64;
    let darkness = floor.darkness(mid(lo.0, hi.0), mid(lo.1, hi.1));
    Module {
        at,
        here,
        lo,
        hi,
        hash,
        block: cell(floor.seed ^ 0xb10c, bx, bz),
        bath,
        space: Space::of(seed, floor, block),
        solid,
        shaft: floor.has_shaft(seed, block),
        west: way(true),
        north: way(false),
        by_stairs,
        dark: darkness > 0.0,
        dim: darkness > -0.09,
    }
}
