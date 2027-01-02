//! Which of a section's bricks are where, to look up those in a box: the
//! slots of those that touch each of its buckets, one after another in one
//! list. (A list for each bucket took as much memory as the bricks
//! themselves, 41 KB of it for a section with nothing in it, and a thousand
//! of them had to be made for each section, copied for an edit to one that's
//! being meshed, and freed.)

use glam::IVec3;

use crate::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, UnitBox};

/// Bucket edge length, in units. Tunable; see the size test for typical
/// bucket occupancy.
const BUCKET: i32 = 80;
/// The grid covers the section plus the reach of its bricks past it.
const GRID_EXTENT: i32 = SECTION_SIZE + MAX_BRICK_EXTENT;
const GRID_DIM: i32 = (GRID_EXTENT + BUCKET - 1) / BUCKET;
const BUCKETS: usize = (GRID_DIM * GRID_DIM * GRID_DIM) as usize;

/// A place in the list with nothing in it.
const FREE: u32 = u32::MAX;
/// How many free places there may be besides as many as are taken.
const SLACK: usize = 1024;

/// Uniform grid of slot lists over a section's bricks, keyed by every
/// bucket each brick's bounding box touches.
#[derive(Clone, Debug, Default)]
pub(super) struct SpatialGrid {
    /// Where each bucket's slots begin in `slots`, and how many there are.
    /// (None at all before there's a brick.)
    buckets: Vec<(u32, u32)>,
    /// A bucket takes up any free place right after its own, whoever had it
    /// before; if there's none it moves to the end, with room to grow.
    slots: Vec<u32>,
    /// How many of those are taken.
    taken: usize,
}

impl SpatialGrid {
    /// Bucket index ranges covering a section-local box, clamped to the grid.
    fn range(b: UnitBox) -> Option<(IVec3, IVec3)> {
        let lo = (b.min / BUCKET).max(IVec3::ZERO);
        let hi = ((b.max - 1).div_euclid(IVec3::splat(BUCKET))).min(IVec3::splat(GRID_DIM - 1));
        lo.cmple(hi).all().then_some((lo, hi))
    }

    fn index(c: IVec3) -> usize {
        ((c.z * GRID_DIM + c.y) * GRID_DIM + c.x) as usize
    }

    /// Which bucket `p` is in.
    pub fn bucket_of(p: IVec3) -> IVec3 {
        (p / BUCKET).clamp(IVec3::ZERO, IVec3::splat(GRID_DIM - 1))
    }

    /// Each bucket that `b` touches: where it is, and its index.
    pub fn for_each_bucket(b: UnitBox, mut f: impl FnMut(IVec3, usize)) {
        let Some((lo, hi)) = Self::range(b) else {
            return;
        };
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let c = IVec3::new(x, y, z);
                    f(c, Self::index(c));
                }
            }
        }
    }

    /// The slots in bucket `i`.
    pub fn bucket(&self, i: usize) -> &[u32] {
        let (at, n) = self.buckets.get(i).copied().unwrap_or_default();
        &self.slots[at as usize..][..n as usize]
    }

    /// How many slots the fullest bucket has.
    pub fn fullest(&self) -> usize {
        self.buckets.iter().map(|b| b.1 as usize).max().unwrap_or(0)
    }

    pub fn insert(&mut self, slot: u32, b: UnitBox) {
        self.buckets.resize(BUCKETS, (0, 0));
        Self::for_each_bucket(b, |_, i| {
            let (at, n) = self.buckets[i];
            if self.slots.get((at + n) as usize) != Some(&FREE) {
                self.make_room(i);
            }
            let (at, n) = self.buckets[i];
            self.slots[(at + n) as usize] = slot;
            self.buckets[i].1 += 1;
            self.taken += 1;
        });
    }

    /// Have a free place after bucket `i`'s own.
    fn make_room(&mut self, i: usize) {
        if self.slots.len() > 2 * self.taken + SLACK {
            self.tidy();
        }
        let (from, n) = self.buckets[i];
        let (from, n, at) = (from as usize, n as usize, self.slots.len());
        self.slots.extend_from_within(from..from + n);
        self.slots[from..from + n].fill(FREE);
        self.slots.resize(at + (n + 1).next_power_of_two(), FREE);
        self.buckets[i].0 = at as u32;
    }

    /// Put the buckets one after another, with no free places.
    fn tidy(&mut self) {
        let mut slots = Vec::with_capacity(self.taken + SLACK);
        for (at, n) in &mut self.buckets {
            let from = slots.len() as u32;
            slots.extend_from_slice(&self.slots[*at as usize..][..*n as usize]);
            *at = from;
        }
        self.slots = slots;
    }

    /// Put the slots with these bounds in an empty grid.
    pub fn fill(&mut self, bounds: &[UnitBox]) {
        if bounds.is_empty() {
            return;
        }
        self.buckets = vec![(0, 0); BUCKETS];
        for &b in bounds {
            Self::for_each_bucket(b, |_, i| self.buckets[i].1 += 1);
        }
        for (at, n) in &mut self.buckets {
            *at = self.taken as u32;
            self.taken += std::mem::take(n) as usize;
        }
        self.slots = vec![FREE; self.taken];
        for (slot, &b) in bounds.iter().enumerate() {
            Self::for_each_bucket(b, |_, i| {
                let (at, n) = &mut self.buckets[i];
                self.slots[(*at + *n) as usize] = slot as u32;
                *n += 1;
            });
        }
    }

    pub fn remove(&mut self, slot: u32, b: UnitBox) {
        Self::for_each_bucket(b, |_, i| {
            if let Some(k) = self.bucket(i).iter().position(|&s| s == slot) {
                let (at, n) = &mut self.buckets[i];
                let last = (*at + *n - 1) as usize;
                self.slots.swap(*at as usize + k, last);
                self.slots[last] = FREE;
                *n -= 1;
                self.taken -= 1;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However bricks come and go, each bucket has those it would have with a
    /// list of its own, in the same order; and what's free is never much.
    #[test]
    fn each_bucket_has_its_own_slots_in_order() {
        let mut state = 7u64;
        let mut rnd = |n: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) % n
        };
        let mut of = |_| {
            let min = IVec3::new(rnd(640) as i32, rnd(640) as i32, rnd(640) as i32);
            UnitBox::new(min, min + 1 + IVec3::splat(rnd(200) as i32))
        };
        let mut all: Vec<Option<UnitBox>> = (0..500).map(&mut of).map(Some).collect();
        let mut grid = SpatialGrid::default();
        assert!(grid.bucket(5).is_empty(), "before there's any");
        let first: Vec<UnitBox> = all.iter().flatten().copied().collect();
        grid.fill(&first);
        let mut lists = vec![Vec::new(); BUCKETS];
        for (slot, &b) in first.iter().enumerate() {
            SpatialGrid::for_each_bucket(b, |_, i| lists[i].push(slot as u32));
        }
        let mut pick = 1u64;
        for step in 0..6000 {
            pick = pick.wrapping_mul(6364136223846793005).wrapping_add(3);
            let slot = (pick >> 33) as usize % all.len();
            // (Nearly all go in the middle of it, and then come again.)
            let goes = all[slot].take();
            if let Some(b) = goes {
                grid.remove(slot as u32, b);
                SpatialGrid::for_each_bucket(b, |_, i| {
                    let at = lists[i].iter().position(|&s| s == slot as u32);
                    lists[i].swap_remove(at.expect("it's there"));
                });
            } else if !(2000..3000).contains(&step) {
                let b = of(0);
                all[slot] = Some(b);
                grid.insert(slot as u32, b);
                SpatialGrid::for_each_bucket(b, |_, i| lists[i].push(slot as u32));
            }
            if step % 50 == 0 {
                assert!((0..BUCKETS).all(|i| grid.bucket(i) == lists[i]), "{step}");
                let taken: usize = lists.iter().map(Vec::len).sum();
                assert_eq!(grid.taken, taken);
            }
        }
        assert!(grid.slots.len() <= 3 * grid.taken + 2 * SLACK);
        assert_eq!(grid.fullest(), lists.iter().map(Vec::len).max().unwrap());
    }
}
