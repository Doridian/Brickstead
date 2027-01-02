//! Per-section brick storage.
//!
//! Bricks are kept as a struct-of-arrays with slot reuse. A section owns
//! the bricks whose origin (bounding box minimum corner) lies inside it;
//! those bricks may reach up to [`MAX_BRICK_EXTENT`] units past its far
//! faces. Overlap rules across sections are enforced by [`crate::world`].

use glam::IVec3;

use crate::cable::LocalCable;
use crate::lattice::{LocalPos, MAX_BRICK_EXTENT, SECTION_SIZE, UnitBox};
use crate::orientation::Orientation;
use crate::quick::Map;
use crate::shape::{BrickKind, ShapeRegistry};
use crate::water::{Span, Water};

/// Index of a brick within its section. Slots are reused after removal,
/// so a slot only identifies a brick until that brick is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(pub u32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BrickFlags(pub u8);

impl BrickFlags {
    /// Placed by worldgen as terrain; anchors the connection graph.
    pub const NATURAL: BrickFlags = BrickFlags(1);
    /// Came to rest on something after falling, without connecting to it:
    /// debris lying on the ground, which anchors like terrain does. (It's
    /// saved, so it stays 4; 2 is free.)
    pub const RESTING: BrickFlags = BrickFlags(4);

    pub fn contains(self, other: BrickFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether this brick holds up whatever connects to it.
    pub fn anchors(self) -> bool {
        self.0 & (Self::NATURAL.0 | Self::RESTING.0) != 0
    }
}

impl std::ops::BitOr for BrickFlags {
    type Output = BrickFlags;
    fn bitor(self, rhs: Self) -> Self {
        BrickFlags(self.0 | rhs.0)
    }
}

/// A brick as stored in a section, with a section-local position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SectionBrick {
    pub kind: BrickKind,
    pub pos: LocalPos,
    pub orient: Orientation,
    pub flags: BrickFlags,
    /// Its setting, for a brick that has one (a key sensor's key).
    pub state: u32,
}

impl SectionBrick {
    /// Bounding box in section-local units.
    pub fn bounds(&self, reg: &ShapeRegistry) -> UnitBox {
        shape_bounds(reg, self.kind, self.orient).translate(self.pos.get())
    }
}

fn shape_bounds(reg: &ShapeRegistry, kind: BrickKind, orient: Orientation) -> UnitBox {
    reg.get(kind.shape)
        .expect("section holds a shape the registry does not know")
        .placed_bounds(orient)
}

/// 1 for a kind that holds on to walls.
fn clips(reg: &ShapeRegistry, kind: BrickKind) -> u32 {
    reg.get(kind.shape).is_some_and(|s| s.clips()) as u32
}

/// Brick kinds used in a section, reference counted so the encoder can
/// write a compact palette.
#[derive(Clone, Debug, Default)]
struct Palette {
    entries: Vec<(BrickKind, u32)>,
    lookup: Map<BrickKind, u16>,
    free: Vec<u16>,
}

impl Palette {
    fn acquire(&mut self, kind: BrickKind) -> u16 {
        if let Some(&i) = self.lookup.get(&kind) {
            self.entries[i as usize].1 += 1;
            return i;
        }
        let i = match self.free.pop() {
            Some(i) => {
                self.entries[i as usize] = (kind, 1);
                i
            }
            None => {
                let i = u16::try_from(self.entries.len())
                    .ok()
                    .filter(|&i| i != EMPTY)
                    .expect("section palette full");
                self.entries.push((kind, 1));
                i
            }
        };
        self.lookup.insert(kind, i);
        i
    }

    fn release(&mut self, i: u16) {
        let entry = &mut self.entries[i as usize];
        entry.1 -= 1;
        if entry.1 == 0 {
            self.lookup.remove(&entry.0);
            self.free.push(i);
        }
    }

    fn get(&self, i: u16) -> BrickKind {
        self.entries[i as usize].0
    }
}

/// Palette index marking an empty slot.
const EMPTY: u16 = u16::MAX;

/// Bucket edge length of the spatial grid, in units. Tunable; see the
/// size test for typical bucket occupancy.
const BUCKET: i32 = 80;
/// The grid covers the section plus the reach of its bricks past it.
const GRID_EXTENT: i32 = SECTION_SIZE + MAX_BRICK_EXTENT;
const GRID_DIM: i32 = (GRID_EXTENT + BUCKET - 1) / BUCKET;

/// Uniform grid of slot lists over a section's bricks, keyed by every
/// bucket each brick's bounding box touches.
#[derive(Clone, Debug)]
struct SpatialGrid {
    buckets: Vec<Vec<u32>>,
}

impl Default for SpatialGrid {
    fn default() -> Self {
        Self {
            buckets: vec![Vec::new(); (GRID_DIM * GRID_DIM * GRID_DIM) as usize],
        }
    }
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

    fn bucket_of(p: IVec3) -> IVec3 {
        (p / BUCKET).clamp(IVec3::ZERO, IVec3::splat(GRID_DIM - 1))
    }

    fn for_each_bucket(b: UnitBox, mut f: impl FnMut(IVec3, usize)) {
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

    fn insert(&mut self, slot: u32, b: UnitBox) {
        Self::for_each_bucket(b, |_, i| self.buckets[i].push(slot));
    }

    /// Put the slots with these bounds in an empty grid.
    fn fill(&mut self, bounds: &[UnitBox]) {
        let mut sizes = vec![0u32; self.buckets.len()];
        for &b in bounds {
            Self::for_each_bucket(b, |_, i| sizes[i] += 1);
        }
        for (bucket, n) in self.buckets.iter_mut().zip(sizes) {
            bucket.reserve_exact(n as usize);
        }
        for (slot, &b) in bounds.iter().enumerate() {
            self.insert(slot as u32, b);
        }
    }

    fn remove(&mut self, slot: u32, b: UnitBox) {
        Self::for_each_bucket(b, |_, i| {
            let bucket = &mut self.buckets[i];
            if let Some(at) = bucket.iter().position(|&s| s == slot) {
                bucket.swap_remove(at);
            }
        });
    }
}

#[derive(Clone, Debug, Default)]
pub struct Section {
    palette: Palette,
    kind: Vec<u16>,
    pos: Vec<LocalPos>,
    orient: Vec<Orientation>,
    flags: Vec<BrickFlags>,
    free: Vec<u32>,
    len: usize,
    /// How many of its bricks hold on to walls (`BrickShape::clips`).
    clips: u32,
    version: u64,
    grid: SpatialGrid,
    /// Cables whose first end is here (§5.4).
    cables: Vec<LocalCable>,
    /// Each slot's brick's setting (a key sensor's key), 0 for most.
    state: Vec<u32>,
    /// Its water (`water.rs`).
    water: Water,
}

impl Section {
    pub fn new() -> Self {
        Self::default()
    }

    /// One of `bricks`, as if each were [`Self::insert`]ed in turn, but
    /// quicker: room is made for all of them at once.
    pub fn of(reg: &ShapeRegistry, bricks: impl IntoIterator<Item = SectionBrick>) -> Self {
        let bricks = bricks.into_iter();
        let mut out = Self::default();
        let most = bricks.size_hint().0;
        out.kind.reserve_exact(most);
        out.pos.reserve_exact(most);
        out.orient.reserve_exact(most);
        out.flags.reserve_exact(most);
        out.state.reserve_exact(most);
        let mut bounds = Vec::with_capacity(most);
        // (Most are the same kind as the one before.)
        let mut last = None;
        for brick in bricks {
            let k = match last {
                Some((kind, k)) if kind == brick.kind => {
                    out.palette.entries[k as usize].1 += 1;
                    k
                }
                _ => out.palette.acquire(brick.kind),
            };
            last = Some((brick.kind, k));
            bounds.push(brick.bounds(reg));
            out.clips += clips(reg, brick.kind);
            out.kind.push(k);
            out.pos.push(brick.pos);
            out.orient.push(brick.orient);
            out.flags.push(brick.flags);
            out.state.push(brick.state);
        }
        u32::try_from(bounds.len()).expect("section slot space full");
        out.grid.fill(&bounds);
        out.len = bounds.len();
        out.version = bounds.len() as u64;
        out
    }

    /// What kinds of brick are in it, each once: far quicker to look through
    /// than all its bricks.
    pub fn kinds(&self) -> impl Iterator<Item = BrickKind> {
        let used = self.palette.entries.iter().filter(|(_, n)| *n > 0);
        used.map(|&(kind, _)| kind)
    }

    /// Number of bricks.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether any of its bricks holds on to a wall.
    pub fn has_clips(&self) -> bool {
        self.clips > 0
    }

    /// No bricks, cables or water.
    pub fn is_empty(&self) -> bool {
        self.len == 0 && self.cables.is_empty() && self.water.is_empty()
    }

    /// Its water.
    pub fn water(&self) -> &Water {
        &self.water
    }

    /// Set the spans of water column (x, z). Returns whether that changed
    /// anything. The version is left: water changes are sent a tick's
    /// worth at a time, each one version (`ServerMsg::Water`).
    pub fn set_water(&mut self, x: usize, z: usize, spans: Vec<Span>) -> bool {
        self.water.set(x, z, spans)
    }

    /// The same with `Water::refill`.
    pub fn refill(
        &mut self,
        x: usize,
        z: usize,
        cells: &[(u16, u16, crate::water::Fluid)],
        new: &mut Vec<crate::water::Span>,
    ) -> bool {
        self.water.refill(x, z, cells, new)
    }

    /// The same with `Water::set_runs`.
    pub fn set_runs(&mut self, x: usize, z: usize, runs: Vec<(u8, crate::water::Runs)>) {
        self.water.set_runs(x, z, runs);
    }

    /// Replace all its water (as generated or loaded).
    pub fn put_water(&mut self, water: Water) {
        self.water = water;
    }

    /// The cables kept here.
    pub fn cables(&self) -> &[LocalCable] {
        &self.cables
    }

    /// Keep a cable here, unless it's here already or there's no room.
    pub fn add_cable(&mut self, c: LocalCable) -> bool {
        if self.cables.len() >= crate::cable::MAX_PER_SECTION || self.cables.contains(&c) {
            return false;
        }
        self.cables.push(c);
        self.version += 1;
        true
    }

    /// Let go of a cable. Returns whether it was here.
    pub fn remove_cable(&mut self, c: &LocalCable) -> bool {
        let Some(i) = self.cables.iter().position(|x| x == c) else {
            return false;
        };
        self.cables.remove(i);
        self.version += 1;
        true
    }

    /// Change the setting of the brick in `slot`. Returns whether there's
    /// one there.
    pub fn set_state(&mut self, slot: Slot, v: u32) -> bool {
        if self.get(slot).is_none() {
            return false;
        }
        self.state[slot.0 as usize] = v;
        self.version += 1;
        true
    }

    /// Incremented on every change. Network edits are ordered by it.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn set_version(&mut self, v: u64) {
        self.version = v;
    }

    /// Add a brick without checking for overlap. Callers must have checked
    /// overlap through [`crate::world::World`].
    pub fn insert(&mut self, reg: &ShapeRegistry, brick: SectionBrick) -> Slot {
        let bounds = brick.bounds(reg);
        let k = self.palette.acquire(brick.kind);
        let slot = match self.free.pop() {
            Some(s) => {
                let i = s as usize;
                self.kind[i] = k;
                self.pos[i] = brick.pos;
                self.orient[i] = brick.orient;
                self.flags[i] = brick.flags;
                self.state[i] = brick.state;
                s
            }
            None => {
                let s = u32::try_from(self.kind.len()).expect("section slot space full");
                self.kind.push(k);
                self.pos.push(brick.pos);
                self.orient.push(brick.orient);
                self.flags.push(brick.flags);
                self.state.push(brick.state);
                s
            }
        };
        self.grid.insert(slot, bounds);
        self.len += 1;
        self.clips += clips(reg, brick.kind);
        self.version += 1;
        Slot(slot)
    }

    pub fn remove(&mut self, reg: &ShapeRegistry, slot: Slot) -> Option<SectionBrick> {
        let brick = self.get(slot)?;
        let i = slot.0 as usize;
        self.grid.remove(slot.0, brick.bounds(reg));

        self.palette.release(self.kind[i]);
        self.kind[i] = EMPTY;
        self.free.push(slot.0);
        self.len -= 1;
        self.clips -= clips(reg, brick.kind);
        self.version += 1;
        Some(brick)
    }

    pub fn get(&self, slot: Slot) -> Option<SectionBrick> {
        let i = slot.0 as usize;
        let k = *self.kind.get(i)?;
        (k != EMPTY).then(|| SectionBrick {
            kind: self.palette.get(k),
            pos: self.pos[i],
            orient: self.orient[i],
            flags: self.flags[i],
            state: self.state[i],
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = (Slot, SectionBrick)> + '_ {
        (0..self.kind.len() as u32).filter_map(|s| self.get(Slot(s)).map(|b| (Slot(s), b)))
    }

    /// Bricks whose bounding box intersects `query` (section-local units;
    /// may extend outside the section).
    pub fn query(
        &self,
        reg: &ShapeRegistry,
        query: UnitBox,
        mut f: impl FnMut(Slot, SectionBrick),
    ) {
        SpatialGrid::for_each_bucket(query, |c, i| {
            for &s in &self.grid.buckets[i] {
                let b = self.get(Slot(s)).expect("grid points at live slots");
                let bounds = b.bounds(reg);
                // A brick spanning several buckets is listed in each; report
                // it only from the bucket holding the overlap's min corner.
                if bounds.intersects(query)
                    && SpatialGrid::bucket_of(bounds.min.max(query.min)) == c
                {
                    f(Slot(s), b);
                }
            }
        });
    }

    /// Largest number of bricks in any grid bucket (for tuning [`BUCKET`]).
    pub fn max_bucket_len(&self) -> usize {
        self.grid.buckets.iter().map(Vec::len).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Colour;

    fn brick(reg: &ShapeRegistry, pos: IVec3) -> SectionBrick {
        SectionBrick {
            kind: BrickKind {
                shape: reg.by_name("brick_2x4").unwrap(),
                colour: Colour(1),
            },
            pos: LocalPos::new(pos),
            orient: Orientation::IDENTITY,
            flags: BrickFlags::default(),
            state: 0,
        }
    }

    #[test]
    fn insert_remove_reuses_slots() {
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        let a = s.insert(&reg, brick(&reg, IVec3::ZERO));
        let b = s.insert(&reg, brick(&reg, IVec3::new(100, 0, 0)));
        assert_eq!(s.len(), 2);
        assert!(s.remove(&reg, a).is_some());
        assert!(s.remove(&reg, a).is_none());
        let c = s.insert(&reg, brick(&reg, IVec3::new(200, 0, 0)));
        assert_eq!(c, a);
        assert_eq!(s.len(), 2);
        assert_eq!(s.iter().count(), 2);
        assert_eq!(s.get(b).unwrap().pos.get(), IVec3::new(100, 0, 0));
        assert_eq!(s.version(), 4);
    }

    #[test]
    fn query_finds_bricks_once_including_overhang() {
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        // 2x4 brick at the far edge reaches 20 units past the section.
        s.insert(&reg, brick(&reg, IVec3::new(630, 0, 0)));
        let mut hits = 0;
        s.query(
            &reg,
            UnitBox::new(IVec3::new(0, 0, 0), IVec3::new(700, 100, 100)),
            |_, _| hits += 1,
        );
        assert_eq!(hits, 1);
        hits = 0;
        s.query(
            &reg,
            UnitBox::new(IVec3::new(645, 0, 0), IVec3::new(646, 1, 1)),
            |_, _| hits += 1,
        );
        assert_eq!(hits, 1, "overhanging part is found");
        hits = 0;
        s.query(
            &reg,
            UnitBox::new(IVec3::new(0, 20, 0), IVec3::new(640, 40, 640)),
            |_, _| hits += 1,
        );
        assert_eq!(hits, 0);
    }
}
