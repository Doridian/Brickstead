//! The cells round water that runs, kept close at hand: how much is in each
//! and whether something's in its way, in blocks of a section's width and a
//! few layers. The world has the truth, and is looked at once for each: what
//! running changed is written back at the end of a tick (`Cells::settle`), and
//! what others change is read anew (`Cells::forget`). Asking the world for
//! every cell took nearly all of a tick's time for water.

use brickstead_common::lattice::{
    SECTION_SIZE, SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox,
};
use brickstead_common::quick::{Map, Set};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::water::{CELL, COLS, Fluid, RUN, Runs};
use brickstead_common::world::World;
use glam::IVec3;

use super::running::WHOLE;
use super::{Cell, cell_box, cells};
use crate::physics::{soft, world_boxes};

const SIDE: usize = COLS;
/// Layers in a block, and blocks in a section.
const LAYERS: usize = 8;
const BLOCKS: usize = SECTION_SIZE as usize / UNITS_PER_PLATE as usize / LAYERS;
const SIZE: usize = SIDE * SIDE * LAYERS;
/// How many cells a side are looked at at once for what's solid.
const PATCH: i64 = 8;
const NONE: u32 = u32::MAX;
/// Most blocks kept (some 200 KB each).
const MOST: usize = 400;

/// Blocks beside each other, two along each axis, have places of their own in
/// `Cells::near`.
const NEAR: usize = 8;

/// What's known of a cell: its fluid in the lowest two bits, and these.
const FLUID: u8 = 3;
const NATURAL: u8 = 1 << 2;
const SOLID: u8 = 1 << 3;
const LOOKED: u8 = 1 << 4;
/// It waits to be worked; it's to be written back.
const WAITS: u8 = 1 << 5;
const CHANGED: u8 = 1 << 6;
/// Its water lies on something, and doesn't fall.
const LIES: u8 = 1 << 7;
/// How much (`RUN`s) how it runs changes before that's told again.
const SHIFT: u8 = 3;

/// What's kept of a cell, all side by side: whoever wants some of it nearly
/// always wants the rest.
#[derive(Clone, Copy)]
struct Kept {
    amount: u8,
    kind: u8,
    /// How fast what's in it runs, along x and z (`running.rs`).
    speed: Speed,
}

struct Block([Kept; SIZE]);

/// How fast water runs along x and z, in 1/[`WHOLE`](super::running::WHOLE)
/// of a stud a round.
pub(crate) type Speed = [i16; 2];

/// What's in a cell: how much, whether it's natural, and of what.
pub(crate) type Held = (i64, bool, Fluid);

/// Where a cell is kept: its block, and where in that.
#[derive(Clone, Copy)]
pub(crate) struct Place(usize, usize);

impl Block {
    /// (A place in a block is always under `SIZE`, which the compiler can't
    /// tell; so it needn't look each time.)
    #[inline(always)]
    fn at(&self, k: usize) -> &Kept {
        const { assert!(SIZE.is_power_of_two()) };
        &self.0[k & (SIZE - 1)]
    }

    #[inline(always)]
    fn at_mut(&mut self, k: usize) -> &mut Kept {
        &mut self.0[k & (SIZE - 1)]
    }
}

#[derive(Default)]
pub(crate) struct Cells {
    blocks: Vec<Box<Block>>,
    /// Where a section's blocks are (`NONE`: not read), and where that is.
    of: Vec<[u32; BLOCKS]>,
    at: Map<SectionPos, usize>,
    /// The section looked at last, as the next is nearly always the same.
    last: Option<(SectionPos, usize)>,
    /// Blocks looked at lately, by where they are (`corner`): most are beside
    /// one that was, and it's what a tick of water does most.
    near: [Option<(Cell, usize)>; NEAR],
    changed: Vec<Cell>,
}

/// The section and block a cell is in, and where in the block.
fn split((x, y, z): Cell) -> ((SectionPos, usize), usize) {
    let (side, tall) = (SIDE as i64, (BLOCKS * LAYERS) as i64);
    let pos = IVec3::new(
        x.div_euclid(side) as i32,
        y.div_euclid(tall) as i32,
        z.div_euclid(side) as i32,
    );
    let (x, z) = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
    let y = y.rem_euclid(tall) as usize;
    let k = x + z * SIDE + y % LAYERS * SIDE * SIDE;
    ((SectionPos(pos), y / LAYERS), k)
}

/// Which block a cell is in, of all there are, and its place in
/// `Cells::near`.
#[inline]
fn corner((x, y, z): Cell) -> (Cell, usize) {
    const { assert!(SIDE.is_power_of_two() && LAYERS.is_power_of_two()) };
    let (side, tall) = (SIDE.trailing_zeros(), LAYERS.trailing_zeros());
    let at = (x >> side, y >> tall, z >> side);
    (at, (at.0 & 1 | (at.1 & 1) << 1 | (at.2 & 1) << 2) as usize)
}

/// What cells are read from.
#[derive(Clone, Copy)]
pub(crate) struct Land<'a> {
    pub world: &'a World,
    pub reg: &'a ShapeRegistry,
    pub loaded: &'a Set<SectionPos>,
}

impl Cells {
    /// Forget all of it. (Nothing's waiting to be written back.)
    pub fn clear(&mut self) {
        debug_assert!(self.changed.is_empty());
        self.blocks.clear();
        self.of.clear();
        self.at.clear();
        self.last = None;
        self.near = Default::default();
    }

    pub fn is_full(&self) -> bool {
        self.blocks.len() >= MOST
    }

    /// Section `pos` came or went.
    pub fn forget(&mut self, pos: SectionPos) {
        // (Its blocks' places are left empty until all are cleared.)
        self.at.remove(&pos);
        self.last = None;
        self.near = Default::default();
    }

    /// Bricks changed in section `pos`, or into it: what's in the way there is
    /// to be looked at again.
    pub fn doubt(&mut self, pos: SectionPos) {
        let Some(&t) = self.at.get(&pos) else {
            return;
        };
        for &i in self.of[t].iter().filter(|&&i| i != NONE) {
            for cell in &mut self.blocks[i as usize].0 {
                cell.kind &= !(LOOKED | SOLID);
            }
        }
    }

    /// Others changed the fluids of column (x, z) of section `pos`. What they
    /// put there was at rest: or a spring's water would be as fast as what ran
    /// off, and faster each tick, as from no height at all.
    pub fn reread(&mut self, world: &World, pos: SectionPos, (x, z): (usize, usize)) {
        let Some(&t) = self.at.get(&pos) else {
            return;
        };
        for k in (0..BLOCKS).filter(|&k| self.of[t][k] != NONE) {
            let block = &mut self.blocks[self.of[t][k] as usize];
            let mut had = [0; LAYERS];
            for (y, had) in had.iter_mut().enumerate() {
                let cell = block.at_mut(x + z * SIDE + y * SIDE * SIDE);
                *had = i32::from(std::mem::take(&mut cell.amount));
                cell.kind &= !(FLUID | NATURAL);
            }
            block.read(world, (pos, k), (x, z));
            for (y, had) in had.into_iter().enumerate() {
                let cell = block.at_mut(x + z * SIDE + y * SIDE * SIDE);
                let has = i32::from(cell.amount);
                if has > had {
                    cell.speed = cell.speed.map(|v| (i32::from(v) * had / has) as i16);
                }
            }
        }
    }

    /// Where `c` is kept, for those who ask for more than one thing about it.
    /// None if it isn't loaded.
    #[inline(always)]
    pub fn place(&mut self, land: Land, c: Cell) -> Option<Place> {
        let (at, n) = corner(c);
        match self.near[n] {
            // (One question, not three.)
            Some((near, i)) if (near.0 ^ at.0) | (near.1 ^ at.1) | (near.2 ^ at.2) == 0 => {
                let side = SIDE as i64 - 1;
                let (x, z) = ((c.0 & side) as usize, (c.2 & side) as usize);
                let y = (c.1 & (LAYERS as i64 - 1)) as usize;
                Some(Place(i, x + z * SIDE + y * SIDE * SIDE))
            }
            _ => self.look_up(land, c),
        }
    }

    #[cold]
    #[inline(never)]
    fn look_up(&mut self, land: Land, c: Cell) -> Option<Place> {
        let ((pos, block), k) = split(c);
        let t = match self.last {
            Some((last, t)) if last == pos => t,
            _ => {
                let t = match self.at.get(&pos) {
                    Some(&t) => t,
                    None if land.loaded.contains(&pos) => {
                        self.of.push([NONE; BLOCKS]);
                        self.at.insert(pos, self.of.len() - 1);
                        self.of.len() - 1
                    }
                    None => return None,
                };
                self.last = Some((pos, t));
                t
            }
        };
        if self.of[t][block] == NONE {
            self.of[t][block] = self.blocks.len() as u32;
            self.blocks.push(Block::new(land.world, (pos, block)));
        }
        let i = self.of[t][block] as usize;
        let (at, n) = corner(c);
        self.near[n] = Some((at, i));
        Some(Place(i, k))
    }

    #[inline]
    pub fn held(&mut self, land: Land, c: Cell) -> Held {
        let at = self.place(land, c);
        self.held_at(at)
    }

    #[inline]
    pub fn held_at(&self, at: Option<Place>) -> Held {
        let Some(Place(i, k)) = at else {
            return (0, false, Fluid::Water);
        };
        let cell = self.blocks[i].at(k);
        let fluid = Fluid::from_index(cell.kind & FLUID).unwrap_or_default();
        (cell.amount as i64, cell.kind & NATURAL != 0, fluid)
    }

    /// Put `amount` of loose `fluid` in cell `c`, in place of what's there.
    pub fn hold(&mut self, land: Land, c: Cell, amount: i64, fluid: Fluid) {
        let Some(Place(i, k)) = self.place(land, c) else {
            return;
        };
        let cell = self.blocks[i].at_mut(k);
        cell.amount = amount.clamp(0, CELL) as u8;
        if cell.kind & CHANGED == 0 {
            self.changed.push(c);
        }
        cell.kind = cell.kind & !(FLUID | NATURAL) | fluid.index() | CHANGED;
    }

    /// Whether nothing can run into cell `c`: a brick fills some of it, or
    /// it's not loaded.
    #[inline]
    pub fn blocked(&mut self, land: Land, c: Cell) -> bool {
        let at = self.place(land, c);
        self.blocked_at(land, c, at)
    }

    #[inline]
    pub fn blocked_at(&mut self, land: Land, c: Cell, at: Option<Place>) -> bool {
        let Some(Place(i, k)) = at else {
            return true;
        };
        let block = &mut self.blocks[i];
        if block.at(k).kind & LOOKED == 0 {
            block.look(land, c, k);
        }
        block.at(k).kind & SOLID != 0
    }

    /// Whether what falls stops over cell `c`: it's blocked, or full.
    pub fn stops(&mut self, land: Land, c: Cell) -> bool {
        let at = self.place(land, c);
        self.room(land, c, at, 0).is_some()
    }

    /// How many cells there's room in from `c` (which is at `at`) down, over
    /// one that's blocked or full. None if it's more than `most`.
    #[inline]
    pub fn room(&mut self, land: Land, c: Cell, at: Option<Place>, most: i64) -> Option<i64> {
        let mut at = at;
        for down in 0..=most {
            let c = (c.0, c.1 - down, c.2);
            if down > 0 {
                at = match at {
                    // (Right under it, in the same block.)
                    Some(Place(i, k)) if k >= SIDE * SIDE => Some(Place(i, k - SIDE * SIDE)),
                    _ => self.place(land, c),
                };
            }
            let full = at.is_none_or(|Place(i, k)| self.blocks[i].at(k).amount as i64 >= CELL);
            if full || self.blocked_at(land, c, at) {
                return Some(down);
            }
        }
        None
    }

    /// How fast what's in `c` runs.
    pub fn speed(&mut self, land: Land, c: Cell) -> Speed {
        let Some(Place(i, k)) = self.place(land, c) else {
            return [0; 2];
        };
        self.blocks[i].at(k).speed
    }

    pub fn set_speed(&mut self, land: Land, c: Cell, speed: Speed) {
        let Some(Place(i, k)) = self.place(land, c) else {
            return;
        };
        let cell = self.blocks[i].at_mut(k);
        if cell.speed != speed && cell.kind & CHANGED == 0 {
            cell.kind |= CHANGED;
            self.changed.push(c);
        }
        cell.speed = speed;
    }

    /// Note whether what's in `c` lies on something.
    pub fn lies(&mut self, land: Land, c: Cell, does: bool) {
        if let Some(Place(i, k)) = self.place(land, c) {
            let kind = &mut self.blocks[i].at_mut(k).kind;
            *kind = *kind & !LIES | if does { LIES } else { 0 };
        }
    }

    /// Put `more` fluid that runs at `speed` into `c`, which has `held` of it:
    /// together they run the way both did by turns. If that was much the same
    /// they're none the slower for it. (Cells are so big that what runs in a
    /// bend is mixed in every one, and would soon stand still.)
    pub fn pour(
        &mut self,
        land: Land,
        c: Cell,
        (held, more, fluid): (i64, i64, Fluid),
        speed: Speed,
    ) {
        let Some(Place(i, k)) = self.place(land, c) else {
            return;
        };
        let cell = self.blocks[i].at_mut(k);
        let old = cell.speed;
        cell.speed = if held <= 0 || old == speed {
            speed
        } else {
            let (here, much) = (held as f32, more as f32);
            let [u, v] = [old, speed].map(|s| s.map(f32::from));
            let mix = [0, 1].map(|a| (u[a] * here + v[a] * much) / (here + much));
            let square = |s: [f32; 2]| s[0] * s[0] + s[1] * s[1];
            let alike = u[0] * v[0] + u[1] * v[1] > 0.0;
            let by = if alike {
                let all = (square(u) * here + square(v) * much) / (here + much);
                (all / square(mix)).sqrt()
            } else {
                1.0
            };
            mix.map(|v| (v * by) as i16)
        };
        self.hold(land, c, held + more, fluid);
    }

    /// Note that `c` waits. False if it did, is dry or isn't loaded.
    pub fn wait(&mut self, land: Land, c: Cell) -> bool {
        let Some(Place(i, k)) = self.place(land, c) else {
            return false;
        };
        let cell = self.blocks[i].at_mut(k);
        let new = cell.amount > 0 && cell.kind & WAITS == 0;
        if new {
            cell.kind |= WAITS;
        }
        new
    }

    pub fn work(&mut self, land: Land, c: Cell) {
        if let Some(Place(i, k)) = self.place(land, c) {
            self.blocks[i].at_mut(k).kind &= !WAITS;
        }
    }

    /// Write what changed back into `world`, and say which columns did, in
    /// what's in them or how it runs, and whether it's lava.
    pub fn settle(
        &mut self,
        world: &mut World,
        mut did: impl FnMut(SectionPos, (usize, usize), bool),
    ) {
        let mut all = std::mem::take(&mut self.changed);
        // By column, then up.
        let tall = (BLOCKS * LAYERS) as i64;
        sort_by_column(&mut all);
        let (mut cells, mut runs, mut spans) = (Vec::new(), Vec::new(), Vec::new());
        let same = |a: &Cell, b: &Cell| {
            (a.0, a.2, a.1.div_euclid(tall)) == (b.0, b.2, b.1.div_euclid(tall))
        };
        for run in all.chunk_by(same) {
            let (x, y, z) = run[0];
            let pos = split(run[0]).0.0;
            cells.clear();
            runs.clear();
            for &c in run {
                let ((pos, block), k) = split(c);
                let Some(&t) = self.at.get(&pos) else {
                    continue;
                };
                let b = self.blocks[self.of[t][block] as usize].at_mut(k);
                b.kind &= !CHANGED;
                if b.kind & NATURAL != 0 {
                    // (Only its speed can have.)
                    continue;
                }
                let fluid = Fluid::from_index(b.kind & FLUID).unwrap_or_default();
                let layer = c.1.rem_euclid(tall) as u16;
                cells.push((layer, b.amount as u16, fluid));
                let lies = b.amount > 0 && fluid != Fluid::Aether && b.kind & LIES != 0;
                let speed = if lies { b.speed } else { [0; 2] };
                runs.push((layer as u8, speed));
            }
            debug_assert_eq!(y.div_euclid(tall), pos.0.y as i64);
            let side = SIDE as i64;
            let col = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
            let told = world
                .section(pos)
                .map_or(&[][..], |s| s.water().runs(col.0, col.1));
            let told = retold(told, &runs);
            if let Some(told) = &told {
                world.set_runs(pos, col, told.clone());
            }
            if world.refill(pos, col, &cells, &mut spans) || told.is_some() {
                did(pos, col, cells.iter().any(|c| c.2 == Fluid::Lava));
            }
        }
        all.clear();
        self.changed = all;
    }
}

/// Sort by z, then x, then y: as one number each, which takes a third of the
/// time.
fn sort_by_column(all: &mut [Cell]) {
    const BITS: u32 = 42;
    const MIDDLE: i64 = 1 << (BITS - 1);
    // (Places are 64-bit units, and a cell's at least four of them: what's
    // further out than this nobody gets to.)
    let part = |v: i64| (v + MIDDLE) as u128 & ((1 << BITS) - 1);
    let mut keys: Vec<u128> = (all.iter())
        .map(|&(x, y, z)| part(z) << (2 * BITS) | part(x) << BITS | part(y))
        .collect();
    keys.sort_unstable();
    for (c, k) in all.iter_mut().zip(keys) {
        let back = |by: u32| ((k >> by) as i64 & ((1 << BITS) - 1)) - MIDDLE;
        *c = (back(BITS), back(0), back(2 * BITS));
    }
}

/// How the cells of a column are to be said to run, of which `now` do at such
/// speeds (in order up) and the others as `told` before, if that's worth
/// saying.
fn retold(told: &[(u8, Runs)], now: &[(u8, Speed)]) -> Option<Vec<(u8, Runs)>> {
    // How a cell was told to run, and how it's to be told now.
    let tell = |&(layer, speed): &(u8, Speed)| {
        // (A stud a round, in units a second.)
        let fastest = (UNITS_PER_STUD * super::ROUNDS as i32 * crate::TICK_HZ as i32) as f32;
        let run = speed.map(|v| (v as f32 / WHOLE as f32 * fastest / RUN).round() as i8);
        let old = told.iter().find(|t| t.0 == layer).map_or([0; 2], |t| t.1);
        let near = (0..2).all(|k| run[k].abs_diff(old[k]) < SHIFT);
        let keeps = near && (run == [0; 2]) == (old == [0; 2]);
        (old, if keeps { old } else { run })
    };
    if !now.iter().map(tell).any(|(old, new)| old != new) {
        return None;
    }
    let mut new: Vec<(u8, Runs)> = (told.iter())
        .filter(|t| !now.iter().any(|n| n.0 == t.0))
        .copied()
        .collect();
    let running = now.iter().map(|n| (n.0, tell(n).1));
    new.extend(running.filter(|r| r.1 != [0; 2]));
    new.sort_unstable_by_key(|r| r.0);
    Some(new)
}

impl Block {
    fn new(world: &World, key: (SectionPos, usize)) -> Box<Self> {
        let empty = Kept {
            amount: 0,
            kind: 0,
            speed: [0; 2],
        };
        let mut block = Box::new(Block([empty; SIZE]));
        if let Some(s) = world.section(key.0) {
            for (x, z, _) in s.water().columns() {
                block.read(world, key, (x, z));
            }
        }
        block
    }

    /// Read column (x, z)'s fluids.
    fn read(&mut self, world: &World, (pos, k): (SectionPos, usize), (x, z): (usize, usize)) {
        let Some(section) = world.section(pos) else {
            return;
        };
        let base = (k * LAYERS) as i64;
        for s in section.water().column(x, z) {
            let (lo, hi) = (s.lo as i64, s.hi as i64);
            let first = lo.div_euclid(CELL).max(base);
            let last = (hi - 1).div_euclid(CELL).min(base + LAYERS as i64 - 1);
            for y in first..=last {
                let cell = self.at_mut(x + z * SIDE + (y - base) as usize * SIDE * SIDE);
                let n = hi.min((y + 1) * CELL) - lo.max(y * CELL);
                cell.amount += n as u8;
                let natural = if s.natural { NATURAL } else { 0 };
                cell.kind = cell.kind & !FLUID | s.fluid.index() | natural;
            }
        }
    }

    /// Look which cells of the patch `c` (kept at `k`) is in are solid: one
    /// question of the world costs little more for all of them.
    fn look(&mut self, land: Land, c: Cell, k: usize) {
        let (px, pz) = (c.0.rem_euclid(PATCH), c.2.rem_euclid(PATCH));
        let first = (c.0 - px, c.1, c.2 - pz);
        let k = k - px as usize - pz as usize * SIDE;
        for j in 0..PATCH as usize {
            for cell in &mut self.0[k + j * SIDE..][..PATCH as usize] {
                cell.kind = cell.kind & !SOLID | LOOKED;
            }
        }
        let whole = WorldBox {
            min: cell_box(first).min,
            max: cell_box((first.0 + PATCH - 1, first.1, first.2 + PATCH - 1)).max,
        };
        land.world.query(land.reg, whole, |_, b| {
            // (Water runs through grass.)
            if soft(land.reg, &b) {
                return;
            }
            for x in world_boxes(land.reg, &b) {
                let part = WorldBox {
                    min: x.min.max(whole.min),
                    max: x.max.min(whole.max),
                };
                if part.min.cmpge(part.max).any() {
                    continue;
                }
                for (x, _, z) in cells(part) {
                    let (i, j) = ((x - first.0) as usize, (z - first.2) as usize);
                    self.at_mut(k + i + j * SIDE).kind |= SOLID;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_sorted_by_column_then_up_on_either_side_of_the_middle() {
        let far = 1 << 38;
        let some = [-far, -65, -1, 0, 1, 64, far];
        let mut all: Vec<Cell> = (0..343)
            .map(|k| k * 100 % 343)
            .map(|k| (some[k % 7], some[k / 7 % 7], some[k / 49]))
            .collect();
        let mut want = all.clone();
        want.sort_by_key(|&(x, y, z)| (z, x, y));
        sort_by_column(&mut all);
        assert_eq!(all, want);
    }
}
