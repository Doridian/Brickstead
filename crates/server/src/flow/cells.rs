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

struct Block {
    amount: [u8; SIZE],
    kind: [u8; SIZE],
    /// How fast what's in each runs, along x and z (`running.rs`).
    speed: [Speed; SIZE],
}

/// How fast water runs along x and z, in 1/[`WHOLE`](super::running::WHOLE)
/// of a stud a round.
pub(crate) type Speed = [i16; 2];

/// What's in a cell: how much, whether it's natural, and of what.
pub(crate) type Held = (i64, bool, Fluid);

/// Where a cell is kept: its block, and where in that.
#[derive(Clone, Copy)]
struct Place(usize, usize);

#[derive(Default)]
pub(crate) struct Cells {
    blocks: Vec<Box<Block>>,
    /// Where a section's blocks are (`NONE`: not read), and where that is.
    of: Vec<[u32; BLOCKS]>,
    at: Map<SectionPos, usize>,
    /// The section looked at last, as the next is nearly always the same.
    last: Option<(SectionPos, usize)>,
    /// The block looked at last, and its lowest cell: most are beside one
    /// that was, and it's what a tick of water does most.
    near: Option<(Cell, usize)>,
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
        self.near = None;
    }

    pub fn is_full(&self) -> bool {
        self.blocks.len() >= MOST
    }

    /// Section `pos` came or went.
    pub fn forget(&mut self, pos: SectionPos) {
        // (Its blocks' places are left empty until all are cleared.)
        self.at.remove(&pos);
        self.last = None;
        self.near = None;
    }

    /// Bricks changed in section `pos`, or into it: what's in the way there is
    /// to be looked at again.
    pub fn doubt(&mut self, pos: SectionPos) {
        let Some(&t) = self.at.get(&pos) else {
            return;
        };
        for &i in self.of[t].iter().filter(|&&i| i != NONE) {
            for kind in &mut self.blocks[i as usize].kind {
                *kind &= !(LOOKED | SOLID);
            }
        }
    }

    /// Others changed the fluids of column (x, z) of section `pos`.
    pub fn reread(&mut self, world: &World, pos: SectionPos, (x, z): (usize, usize)) {
        let Some(&t) = self.at.get(&pos) else {
            return;
        };
        for k in (0..BLOCKS).filter(|&k| self.of[t][k] != NONE) {
            let block = &mut self.blocks[self.of[t][k] as usize];
            for y in 0..LAYERS {
                let c = x + z * SIDE + y * SIDE * SIDE;
                block.amount[c] = 0;
                block.kind[c] &= !(FLUID | NATURAL);
            }
            block.read(world, (pos, k), (x, z));
        }
    }

    #[inline]
    fn place(&mut self, land: Land, c: Cell) -> Option<Place> {
        if let Some((low, i)) = self.near {
            let [x, y, z] = [c.0 - low.0, c.1 - low.1, c.2 - low.2].map(|v| v as usize);
            // (What's below it is huge as that.)
            if x < SIDE && y < LAYERS && z < SIDE {
                return Some(Place(i, x + z * SIDE + y * SIDE * SIDE));
            }
        }
        self.look_up(land, c)
    }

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
        let (side, tall) = (SIDE as i64, LAYERS as i64);
        let low = |v: i64, by: i64| v - v.rem_euclid(by);
        let y = low(c.1, (BLOCKS * LAYERS) as i64) + block as i64 * tall;
        self.near = Some(((low(c.0, side), y, low(c.2, side)), i));
        Some(Place(i, k))
    }

    pub fn held(&mut self, land: Land, c: Cell) -> Held {
        let Some(Place(i, k)) = self.place(land, c) else {
            return (0, false, Fluid::Water);
        };
        let b = &self.blocks[i];
        let fluid = Fluid::from_index(b.kind[k] & FLUID).unwrap_or_default();
        (b.amount[k] as i64, b.kind[k] & NATURAL != 0, fluid)
    }

    /// Put `amount` of loose `fluid` in cell `c`, in place of what's there.
    pub fn hold(&mut self, land: Land, c: Cell, amount: i64, fluid: Fluid) {
        let Some(Place(i, k)) = self.place(land, c) else {
            return;
        };
        let b = &mut self.blocks[i];
        b.amount[k] = amount.clamp(0, CELL) as u8;
        if b.kind[k] & CHANGED == 0 {
            self.changed.push(c);
        }
        b.kind[k] = b.kind[k] & !(FLUID | NATURAL) | fluid.index() | CHANGED;
    }

    /// Whether nothing can run into cell `c`: a brick fills some of it, or
    /// it's not loaded.
    pub fn blocked(&mut self, land: Land, c: Cell) -> bool {
        let Some(Place(i, k)) = self.place(land, c) else {
            return true;
        };
        let block = &mut self.blocks[i];
        if block.kind[k] & LOOKED == 0 {
            block.look(land, c, k);
        }
        block.kind[k] & SOLID != 0
    }

    /// Whether what falls stops over cell `c`: it's blocked, or full.
    pub fn stops(&mut self, land: Land, c: Cell) -> bool {
        let Some(Place(i, k)) = self.place(land, c) else {
            return true;
        };
        self.blocks[i].amount[k] as i64 >= CELL || self.blocked(land, c)
    }

    /// How fast what's in `c` runs.
    pub fn speed(&mut self, land: Land, c: Cell) -> Speed {
        let Some(Place(i, k)) = self.place(land, c) else {
            return [0; 2];
        };
        self.blocks[i].speed[k]
    }

    pub fn set_speed(&mut self, land: Land, c: Cell, speed: Speed) {
        let Some(Place(i, k)) = self.place(land, c) else {
            return;
        };
        let b = &mut self.blocks[i];
        if b.speed[k] != speed && b.kind[k] & CHANGED == 0 {
            b.kind[k] |= CHANGED;
            self.changed.push(c);
        }
        b.speed[k] = speed;
    }

    /// Note whether what's in `c` lies on something.
    pub fn lies(&mut self, land: Land, c: Cell, does: bool) {
        if let Some(Place(i, k)) = self.place(land, c) {
            let kind = &mut self.blocks[i].kind[k];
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
        let b = &mut self.blocks[i];
        let old = b.speed[k];
        b.speed[k] = if held <= 0 || old == speed {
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
        let b = &mut self.blocks[i];
        let new = b.amount[k] > 0 && b.kind[k] & WAITS == 0;
        if new {
            b.kind[k] |= WAITS;
        }
        new
    }

    pub fn work(&mut self, land: Land, c: Cell) {
        if let Some(Place(i, k)) = self.place(land, c) {
            self.blocks[i].kind[k] &= !WAITS;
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
        all.sort_unstable_by_key(|&(x, y, z)| (z, x, y));
        let (mut cells, mut runs) = (Vec::new(), Vec::new());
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
                let b = &mut self.blocks[self.of[t][block] as usize];
                b.kind[k] &= !CHANGED;
                if b.kind[k] & NATURAL != 0 {
                    // (Only its speed can have.)
                    continue;
                }
                let fluid = Fluid::from_index(b.kind[k] & FLUID).unwrap_or_default();
                let layer = c.1.rem_euclid(tall) as u16;
                cells.push((layer, b.amount[k] as u16, fluid));
                let lies = b.amount[k] > 0 && fluid != Fluid::Aether && b.kind[k] & LIES != 0;
                let speed = if lies { b.speed[k] } else { [0; 2] };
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
            if world.refill(pos, col, &cells) || told.is_some() {
                did(pos, col, cells.iter().any(|c| c.2 == Fluid::Lava));
            }
        }
        all.clear();
        self.changed = all;
    }
}

/// How the cells of a column are to be said to run, of which `now` do at such
/// speeds (in order up) and the others as `told` before, if that's worth
/// saying.
fn retold(told: &[(u8, Runs)], now: &[(u8, Speed)]) -> Option<Vec<(u8, Runs)>> {
    let mut differs = false;
    let mut new: Vec<(u8, Runs)> = (told.iter())
        .filter(|t| !now.iter().any(|n| n.0 == t.0))
        .copied()
        .collect();
    for &(layer, speed) in now {
        // (A stud a round, in units a second.)
        let fastest = (UNITS_PER_STUD * super::ROUNDS as i32 * crate::TICK_HZ as i32) as f32;
        let run = speed.map(|v| (v as f32 / WHOLE as f32 * fastest / RUN).round() as i8);
        let old = told.iter().find(|t| t.0 == layer).map_or([0; 2], |t| t.1);
        let near = (0..2).all(|k| run[k].abs_diff(old[k]) < SHIFT);
        let keeps = near && (run == [0; 2]) == (old == [0; 2]);
        differs |= !keeps;
        let run = if keeps { old } else { run };
        if run != [0; 2] {
            new.push((layer, run));
        }
    }
    new.sort_unstable_by_key(|r| r.0);
    differs.then_some(new)
}

impl Block {
    fn new(world: &World, key: (SectionPos, usize)) -> Box<Self> {
        let mut block = Box::new(Block {
            amount: [0; SIZE],
            kind: [0; SIZE],
            speed: [[0; 2]; SIZE],
        });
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
                let c = x + z * SIDE + (y - base) as usize * SIDE * SIDE;
                let n = hi.min((y + 1) * CELL) - lo.max(y * CELL);
                self.amount[c] += n as u8;
                let natural = if s.natural { NATURAL } else { 0 };
                self.kind[c] = self.kind[c] & !FLUID | s.fluid.index() | natural;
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
            for kind in &mut self.kind[k + j * SIDE..][..PATCH as usize] {
                *kind = *kind & !SOLID | LOOKED;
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
                    self.kind[k + i + j * SIDE] |= SOLID;
                }
            }
        });
    }
}
