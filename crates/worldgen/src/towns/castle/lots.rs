//! Where things go in the wards of a castle: places for buildings with
//! their backs to the walls, and the paths that join every door.

use std::collections::VecDeque;

use super::mask::{Mask, SIDES};
use super::*;
use crate::harbour::Frame;
use crate::noise::hash2;

/// What can stand in a ward.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum What {
    /// Up to the top of the wall behind it, so many courses.
    Stairs(i64),
    Hall,
    Chapel,
    Barracks,
    Stables,
    Smithy,
    Store,
    Kitchen,
    House,
    Well,
    Fountain,
    Stall,
    Garden,
    Yard,
    Cart,
    Hay,
    Logs,
    Tree,
}

impl What {
    /// How wide its front is and how deep it is, in studs.
    pub fn size(self, h: u64) -> (i64, i64) {
        match self {
            Self::Stairs(up) => (2 * up + 2, super::walls::FLIGHT),
            Self::Hall => (pick(h, 1, &[24, 28, 32]), 14),
            Self::Chapel => (12, pick(h, 1, &[20, 24])),
            Self::Barracks => (pick(h, 1, &[18, 22]), 10),
            Self::Stables => (pick(h, 1, &[17, 22]), 10),
            Self::Smithy => (14, 10),
            Self::Store => (pick(h, 1, &[10, 12]), 10),
            Self::Kitchen => (12, 12),
            Self::House => pick(h, 1, &[(8, 10), (10, 10), (12, 10), (10, 12)]),
            Self::Well => (6, 6),
            Self::Fountain => (8, 8),
            Self::Stall => (6, 5),
            Self::Garden => (12, 10),
            Self::Yard => (16, 12),
            Self::Cart => (8, 4),
            Self::Hay | Self::Logs | Self::Tree => (4, 4),
        }
    }

    /// Where along its front its door is, if a path should lead there.
    pub fn door(self, (w, _): (i64, i64)) -> Option<i64> {
        match self {
            Self::Stairs(_) => Some(0),
            Self::Smithy => Some(4),
            Self::Fountain | Self::Cart | Self::Hay | Self::Logs | Self::Tree => None,
            _ => Some(w / 2 - 1),
        }
    }

    /// Whether it stands with its back to a wall if it can.
    fn by_wall(self) -> bool {
        self <= Self::House || matches!(self, Self::Hay | Self::Logs)
    }
}

/// Something in its place.
#[derive(Clone, Copy, Debug)]
pub struct Lot {
    pub what: What,
    pub at: Frame,
    /// How high the ground is there, in courses.
    pub level: i64,
    pub h: u64,
}

impl Lot {
    /// Its corner and size as it lies.
    pub fn rect(&self) -> ((i64, i64), (i64, i64)) {
        lies(&self.at)
    }
}

fn lies(f: &Frame) -> ((i64, i64), (i64, i64)) {
    let size = if f.turn.is_multiple_of(2) {
        (f.w, f.d)
    } else {
        (f.d, f.w)
    };
    ((f.x, f.z), size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// A wall, or outside.
    Out,
    Free,
    /// By something: a path can lead there, but nothing else is built.
    Gap,
    Taken,
    Path,
}

/// The ground of a castle, as far as it's been given away.
pub struct Ground {
    pub w: i64,
    cells: Vec<Cell>,
    /// Which ward each cell is in.
    zones: Vec<u8>,
    /// How many cells aren't free before each, both ways.
    sums: Vec<i32>,
}

impl Ground {
    pub fn new(w: i64) -> Self {
        let n = (w * w) as usize;
        Self {
            w,
            cells: vec![Cell::Out; n],
            zones: vec![0; n],
            sums: Vec::new(),
        }
    }

    fn at(&self, x: i64, z: i64) -> Option<usize> {
        let inside = (0..self.w).contains(&x) && (0..self.w).contains(&z);
        inside.then(|| (z * self.w + x) as usize)
    }

    pub fn cell(&self, x: i64, z: i64) -> Cell {
        self.at(x, z).map_or(Cell::Out, |k| self.cells[k])
    }

    pub fn open(&mut self, m: &Mask, zone: u8) {
        for (x, z) in m.iter() {
            if let Some(k) = self.at(x, z) {
                (self.cells[k], self.zones[k]) = (Cell::Free, zone);
            }
        }
    }

    pub fn set(&mut self, ((x, z), (w, d)): ((i64, i64), (i64, i64)), to: Cell) {
        for j in z..z + d {
            for i in x..x + w {
                if let Some(k) = self.at(i, j) {
                    self.cells[k] = to;
                }
            }
        }
    }

    /// Give a rectangle away, with a stud left clear all round it.
    pub fn take(&mut self, ((x, z), (w, d)): ((i64, i64), (i64, i64))) {
        for j in z - 1..z + d + 1 {
            for i in x - 1..x + w + 1 {
                if let Some(k) = self.at(i, j)
                    && self.cells[k] == Cell::Free
                {
                    self.cells[k] = Cell::Gap;
                }
            }
        }
        self.set(((x, z), (w, d)), Cell::Taken);
    }

    /// Count what's not free, for [`Self::all_free`].
    fn count(&mut self) {
        let w = self.w as usize + 1;
        self.sums.clear();
        self.sums.resize(w * w, 0);
        for j in 1..w {
            let mut row = 0;
            for i in 1..w {
                row += (self.cells[(j - 1) * (w - 1) + i - 1] != Cell::Free) as i32;
                self.sums[j * w + i] = self.sums[(j - 1) * w + i] + row;
            }
        }
    }

    fn all_free(&self, ((x, z), (w, d)): ((i64, i64), (i64, i64))) -> bool {
        if x < 0 || z < 0 || x + w > self.w || z + d > self.w {
            return false;
        }
        let s = |i: i64, j: i64| self.sums[(j * (self.w + 1) + i) as usize];
        s(x + w, z + d) - s(x, z + d) - s(x + w, z) + s(x, z) == 0
    }

    /// Lead a path two studs wide from what's in front of a door, the four
    /// cells of `from`, to the nearest there is.
    pub fn lead(&mut self, from: [(i64, i64); 4]) -> bool {
        let start = from
            .into_iter()
            .fold((i64::MAX, i64::MAX), |a, b| (a.0.min(b.0), a.1.min(b.1)));
        let zone = self.at(start.0, start.1).map_or(0, |k| self.zones[k]);
        let block = |(x, z): (i64, i64)| [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)];
        let clear = |g: &Self, p| {
            block(p).iter().all(|&(x, z)| {
                g.at(x, z).is_some_and(|k| {
                    g.zones[k] == zone && !matches!(g.cells[k], Cell::Out | Cell::Taken)
                })
            })
        };
        let there = |g: &Self, p| block(p).iter().all(|&(x, z)| g.cell(x, z) == Cell::Path);
        if zone == 0 || !clear(self, start) {
            return false;
        }
        // Where each was come to from.
        let mut came = vec![u8::MAX; self.cells.len()];
        let mut next = VecDeque::from([start]);
        came[self.at(start.0, start.1).expect("clear")] = 4;
        while let Some(p) = next.pop_front() {
            if there(self, p) {
                let mut p = p;
                loop {
                    let ((x, z), how) = (p, came[self.at(p.0, p.1).expect("been there")]);
                    self.set(((x, z), (2, 2)), Cell::Path);
                    let Some((dx, dz)) = SIDES.get(how as usize) else {
                        return true;
                    };
                    p = (x - dx, z - dz);
                }
            }
            for (k, (dx, dz)) in SIDES.into_iter().enumerate() {
                let q = (p.0 + dx, p.1 + dz);
                if let Some(n) = self.at(q.0, q.1)
                    && came[n] == u8::MAX
                    && clear(self, q)
                {
                    came[n] = k as u8;
                    next.push_back(q);
                }
            }
        }
        false
    }

    /// The four cells in front of a frame's own (x, -1).
    fn front(f: &Frame, x: i64) -> [(i64, i64); 4] {
        [(x, -1), (x + 1, -1), (x, -2), (x + 1, -2)].map(|(i, j)| f.place(i, j))
    }

    /// Find the best place in ward `zone` for `what`, lead a path to its
    /// door and give it away. `walk` is what one walks on along the walls,
    /// `middle` where doors look to.
    pub fn find(
        &mut self,
        what: What,
        (zone, level): (u8, i64),
        walk: &Mask,
        middle: (i64, i64),
        h: u64,
    ) -> Option<Lot> {
        self.count();
        let (w, d) = what.size(h);
        let mut best: Vec<(i64, Frame)> = Vec::new();
        for turn in 0..4 {
            let mut f = Frame {
                x: 0,
                z: 0,
                w,
                d,
                turn,
            };
            let (_, (lw, ld)) = lies(&f);
            // (Every other place each way will do, and takes a quarter of the
            // time, but stairs have to stand right by their wall.)
            let (step, by) = match what {
                What::Stairs(_) => (1, (0, 0)),
                _ => (2, ((h >> 50) as i64 & 1, (h >> 51) as i64 & 1)),
            };
            for z in (by.1..self.w - ld).step_by(step) {
                for x in (by.0..self.w - lw).step_by(step) {
                    (f.x, f.z) = (x, z);
                    let zoned = self.zones[(z * self.w + x) as usize] == zone;
                    if !zoned || !self.all_free(((x, z), (lw, ld))) {
                        continue;
                    }
                    if let Some(score) = self.score(what, &f, walk, middle, h) {
                        best.push((score, f));
                    }
                }
            }
        }
        // (What's first of equals doesn't hang on how they're sorted.)
        let key = |&(s, f): &(i64, Frame)| (s, f.x, f.z, f.turn);
        const TRIED: usize = 40;
        if best.len() > TRIED {
            best.select_nth_unstable_by_key(TRIED, key);
            best.truncate(TRIED);
        }
        best.sort_unstable_by_key(key);
        for (_, f) in best.into_iter().step_by(5) {
            let before = self.cells.clone();
            self.take(lies(&f));
            if what
                .door((w, d))
                .is_none_or(|x| self.lead(Self::front(&f, x)))
            {
                return Some(Lot {
                    what,
                    at: f,
                    level,
                    h,
                });
            }
            self.cells = before;
        }
        None
    }

    /// How well `what` would stand there, the less the better, if it can.
    fn score(&self, what: What, f: &Frame, walk: &Mask, middle: (i64, i64), h: u64) -> Option<i64> {
        if let What::Stairs(_) = what {
            let along = |x: i64| {
                let (i, j) = f.place(x, f.d);
                walk.has(i, j)
            };
            if !along(0) || !along(f.w - 1) || !along(f.w / 2) {
                return None;
            }
        }
        let (fx, fz) = f.place(f.w / 2, -2);
        if self.cell(fx, fz) == Cell::Out {
            return None;
        }
        // How far behind it a wall is.
        let back = (0..10).find(|&n| {
            let (i, j) = f.place(f.w / 2, f.d + n);
            self.cell(i, j) == Cell::Out
        });
        let off = (fx - middle.0).abs().max((fz - middle.1).abs());
        let jitter = (hash2(h, f.x / 3, f.z / 3 + 1000 * f.turn as i64) % 24) as i64;
        let behind = back.unwrap_or(12);
        Some(
            jitter
                + if what.by_wall() {
                    6 * behind + off / 4
                } else {
                    off / 2 + jitter
                },
        )
    }
}
