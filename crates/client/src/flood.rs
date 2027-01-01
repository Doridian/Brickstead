//! How light spreads from cell to cell (`light.rs`), from brightest to
//! dimmest: one level less per cell.
//!
//! An opaque cell is one that's covered seen along some axis. Most have
//! something open in them all the same, as the lattice is finer than cells
//! are: a slot between two bricks is lower than one. What's open of such a
//! cell passes light on between the faces it joins, and nowhere else, so what
//! comes in over a floor doesn't get under it.

use glam::IVec3;

use crate::light::{LAVA_MAX, SOLID, WATER};

/// How many levels more light loses on its way through a crack no more than
/// a plate high.
const CRACK: u8 = 2;

/// The sub-cells beside each face of a cell (-x, +x, -y, +y, -z, +z).
const FACES: [u32; 6] = [0x55555, 0xaaaaa, 0xf, 0xf0000, 0x33333, 0xccccc];

/// Whether the solid sub-cells `m` cover the cell seen along some axis.
pub fn opaque(m: u32) -> bool {
    let m = m & SOLID;
    let down = (m | m >> 4 | m >> 8 | m >> 12 | m >> 16) & 0xf == 0xf;
    let along_x = (m | m >> 1) & 0x55555 == 0x55555;
    let along_z = (m | m >> 2) & 0x33333 == 0x33333;
    down || along_x || along_z
}

/// Whether the solid sub-cells `m` seal the cell's face towards `dir`: the
/// layer of sub-cells along it is full. Light can't cross that face, even out
/// of a cell it lights itself (a lamp on a floor plate sharing its cell).
fn sealed(m: u32, dir: usize) -> bool {
    m & FACES[dir] == FACES[dir]
}

/// The sub-cells past face `dir` of the next cell that `from` touch.
fn across(from: u32, dir: usize) -> u32 {
    let at = from & FACES[dir];
    match dir {
        0 => at << 1,
        1 => at >> 1,
        2 => at << 16,
        3 => at >> 16,
        4 => at << 2,
        _ => at >> 2,
    }
}

/// All of `open` that's joined to `from`, which is in it.
fn joined(from: u32, open: u32) -> u32 {
    let mut got = from;
    loop {
        let x = (got & FACES[0]) << 1 | (got & FACES[1]) >> 1;
        let z = (got & FACES[4]) << 2 | (got & FACES[5]) >> 2;
        let more = (got | x | z | got << 4 | got >> 4) & open;
        if more == got {
            return got;
        }
        got = more;
    }
}

/// Cells waiting to spread their light, by level; of opaque ones, which of
/// their sub-cells it's in (none for others, which are lit all through).
#[derive(Default)]
pub struct Buckets([Vec<(u32, u32)>; LAVA_MAX as usize + 1]);

impl Buckets {
    pub fn push(&mut self, level: u8, idx: usize) {
        self.0[level as usize].push((idx as u32, 0));
    }
}

/// The light in what's open of opaque cells: for each cell which sub-cells it
/// has come to, and how much at most in the bits over those. (One number each,
/// not a map of the few that matter: in tiled halls there are so many that a
/// map made meshing one take half as long again.)
#[derive(Default)]
pub struct Slots(Vec<u32>);

const LEVEL: u32 = SOLID.trailing_ones();

impl Slots {
    pub fn level(&self, idx: usize) -> u8 {
        self.0.get(idx).map_or(0, |s| (s >> LEVEL) as u8)
    }

    /// Light of `level` comes into `entry` of cell `idx`, whose sub-cells
    /// `open` are. (It comes brightest first, so where it has been before it
    /// was no darker.)
    fn enter(&mut self, queue: &mut Buckets, idx: usize, level: u8, entry: u32, open: u32) {
        let slot = &mut self.0[idx];
        let new = entry & !*slot;
        if new == 0 || level == 0 {
            return;
        }
        let all = joined(new, open);
        let most = (*slot >> LEVEL).max(level as u32);
        *slot = (*slot & SOLID) | all | most << LEVEL;
        queue.0[level as usize].push((idx as u32, all));
    }
}

/// Queue the lit cells that can brighten another: those beside something
/// darker. Out in the open that's next to none of them.
pub fn queue_edges(levels: &[u8], queue: &mut Buckets, size: IVec3) {
    let size = size.as_usizevec3().to_array();
    let steps = [1, size[0], size[0] * size[1]];
    let mut idx = 0;
    for k in 0..size[2] {
        for j in 0..size[1] {
            for i in 0..size[0] {
                let level = levels[idx];
                let at = [i, j, k];
                let edge = level >= 2
                    && (0..3).any(|a| {
                        (at[a] > 0 && levels[idx - steps[a]] < level - 1)
                            || (at[a] + 1 < size[a] && levels[idx + steps[a]] < level - 1)
                    });
                if edge {
                    queue.push(level, idx);
                }
                idx += 1;
            }
        }
    }
}

/// Spread light from brightest to dimmest: one level less per cell into
/// every open neighbour (two through water) across a face neither seals,
/// keeping the brightest. What's in opaque cells is told apart.
pub fn flood(levels: &mut [u8], cells: &[u32], queue: &mut Buckets, size: IVec3) -> Slots {
    let (sx, sy, sz) = (size.x as usize, size.y as usize, size.z as usize);
    let mut slots = Slots(vec![0; cells.len()]);
    for level in (2..=LAVA_MAX).rev() {
        let list = std::mem::take(&mut queue.0[level as usize]);
        for &(idx, within) in &list {
            let idx = idx as usize;
            if within == 0 && levels[idx] != level {
                continue; // brightened since
            }
            let (x, y, z) = (idx % sx, idx / sx % sy, idx / (sx * sy));
            let near = [
                (x > 0).then(|| idx - 1),
                (x + 1 < sx).then(|| idx + 1),
                (y > 0).then(|| idx - sx),
                (y + 1 < sy).then(|| idx + sx),
                (z > 0).then(|| idx - sx * sy),
                (z + 1 < sz).then(|| idx + sx * sy),
            ];
            let from = if within == 0 {
                !cells[idx] & SOLID
            } else {
                within
            };
            for (dir, n) in near.into_iter().enumerate() {
                let Some(n) = n else { continue };
                let m = cells[n];
                if m & SOLID == SOLID {
                    continue;
                }
                let to = (level - 1).saturating_sub((m & WATER != 0) as u8);
                let shut = opaque(m);
                if within == 0 && !shut {
                    if !sealed(cells[idx], dir) && !sealed(m, dir ^ 1) && to > levels[n] {
                        levels[n] = to;
                        queue.push(to, n);
                    }
                    continue;
                }
                let gap = across(from, dir) & !m;
                if gap == 0 {
                    continue;
                }
                let crack = !(2..4).contains(&dir) && gap.count_ones() <= 2;
                let to = to.saturating_sub(CRACK * crack as u8);
                if shut {
                    slots.enter(queue, n, to, gap, !m & SOLID);
                } else if to > levels[n] {
                    levels[n] = to;
                    queue.push(to, n);
                }
            }
        }
        queue.0[level as usize] = list;
        queue.0[level as usize].clear();
    }
    for b in &mut queue.0 {
        b.clear();
    }
    slots
}
