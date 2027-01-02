//! Which sections can't be seen from the camera's, as others are before them:
//! rooms behind walls, caves under the ground one stands on.
//!
//! For each section it's known which pairs of its six sides one can see
//! through between ([`Joins`]), worked out with its mesh. From the camera's
//! section on, only through sides that are joined and only away from it, a
//! search finds all that may be seen; the rest needn't be drawn. That holds
//! wherever in its section the camera is and whichever way it looks, so it's
//! done again only as it goes to another or a section changes. (After
//! tomcc.github.io/2014/08/31/visibility-1.html.)
//!
//! It must never hide what can be seen, so only what's surely filled stops
//! sight (`BrickShape::solid`), at the lattice's own resolution: unlike light,
//! which stops at a cell that's covered along some axis (`light.rs`).

use std::collections::VecDeque;

use brickstead_common::colour;
use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, UnitBox};
use brickstead_common::quick::Map;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;
use glam::{DVec3, IVec3};

/// Cells a stud wide and a plate high: 64 to a row, `HIGH` × `DEEP` rows.
const WIDTH: IVec3 = IVec3::new(10, 4, 10);
const HIGH: usize = SECTION_SIZE as usize / 4;
const DEEP: usize = SECTION_SIZE as usize / 10;

/// Which sides of a section one can see between: for each side (-x, +x, -y,
/// +y, -z, +z) the others, six bits each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Joins(u64);

impl Default for Joins {
    fn default() -> Self {
        Self::OPEN
    }
}

/// What a section's mesh says of who sees what.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    pub joins: Joins,
    /// The axes (a bit each) along which some of its bricks reach out of it:
    /// they're drawn with it, but seen from the next.
    pub reaches: u8,
    /// It has cables, which may hang anywhere.
    pub strung: bool,
}

impl Joins {
    /// Nothing's in the way.
    pub const OPEN: Self = Self((1 << 36) - 1);
    /// Nothing's to be seen through it.
    pub const SHUT: Self = Self(0);

    /// All of `sides` are joined to each other.
    fn join(&mut self, sides: u64) {
        for a in (0..6).filter(|a| sides >> a & 1 != 0) {
            self.0 |= sides << (6 * a);
        }
    }

    /// The sides seen from any of `sides`.
    fn from(self, sides: u8) -> u8 {
        let all = (0..6).filter(|a| sides >> a & 1 != 0);
        all.fold(0, |m, a| m | (self.0 >> (6 * a) & 63) as u8)
    }
}

/// The filled cells: a row along x for each (y, z).
type Cells = Vec<u64>;

fn row(y: usize, z: usize) -> usize {
    y + HIGH * z
}

/// Fill the cells that are all within `b`.
fn fill(cells: &mut Cells, b: UnitBox) {
    let up = |v: i32, w: i32| v.max(0).div_euclid(w) + (v.max(0) % w != 0) as i32;
    let lo = [0, 1, 2].map(|a| up(b.min[a], WIDTH[a]) as usize);
    let hi = [0, 1, 2].map(|a| (b.max[a].clamp(0, SECTION_SIZE) / WIDTH[a]) as usize);
    if (0..3).any(|a| lo[a] >= hi[a]) {
        return;
    }
    let wide = hi[0] - lo[0];
    let bits = (u64::MAX >> (64 - wide)) << lo[0];
    for z in lo[2]..hi[2] {
        for y in lo[1]..hi[1] {
            cells[row(y, z)] |= bits;
        }
    }
}

/// What can be seen through of section `pos`, whose neighbours are in `world`
/// too: their bricks reach into it.
pub fn sight(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Sight {
    let Some(section) = world.section(pos) else {
        return Sight {
            joins: flooded(&mut filled(reg, world, pos)),
            ..Default::default()
        };
    };
    let mut reaches = 0;
    for (_, b) in section.iter() {
        let end = reg.get(b.kind.shape).map_or(b.pos.get(), |sh| {
            sh.placed_bounds(b.orient).translate(b.pos.get()).max
        });
        reaches |= (0..3).fold(0, |m, a| m | ((end[a] > SECTION_SIZE) as u8) << a);
    }
    Sight {
        joins: flooded(&mut filled(reg, world, pos)),
        reaches,
        strung: !section.cables().is_empty(),
    }
}

fn filled(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Cells {
    let mut cells: Cells = vec![0; HIGH * DEEP];
    let within = UnitBox::new(IVec3::ZERO, IVec3::splat(SECTION_SIZE));
    for k in 0..8 {
        // (A brick is its lowest corner's section's.)
        let off = -IVec3::new(k & 1, k >> 1 & 1, k >> 2);
        let Some(section) = world.section(SectionPos(pos.0 + off)) else {
            continue;
        };
        for (_, b) in section.iter() {
            let at = b.pos.get() + off * SECTION_SIZE;
            if (at + MAX_BRICK_EXTENT).min_element() <= 0 {
                continue;
            }
            let c = b.kind.colour;
            let clear = colour::is_glass(c) || colour::is_crystal(c) || colour::is_fluid(c);
            let Some(sh) = reg.get(b.kind.shape).filter(|_| !clear) else {
                continue;
            };
            // (What turns or swings, or looks one way or another, may be out of the way;
            // and through some shapes one sees where they aren't drawn.)
            if sh.is_door() || sh.kinetic.is_some() || sh.paint.is_some() || sh.gaps != 0 {
                continue;
            }
            for solid in sh.placed_solid(b.orient) {
                let solid = solid.translate(at);
                if solid.min.cmplt(within.max).all() && solid.max.cmpgt(within.min).all() {
                    fill(&mut cells, solid);
                }
            }
        }
    }
    cells
}

/// Flood the open cells, a pocket after the other, and see which sides each
/// touches.
fn flooded(cells: &mut Cells) -> Joins {
    if cells.iter().all(|&r| r == 0) {
        return Joins::OPEN;
    }
    let mut out = Joins::SHUT;
    let mut todo: Vec<(usize, usize, u64)> = Vec::new();
    for z in 0..DEEP {
        for y in 0..HIGH {
            // (What touches no side joins none.)
            let edge = y == 0 || y == HIGH - 1 || z == 0 || z == DEEP - 1;
            let ends = if edge { u64::MAX } else { 1 | 1 << 63 };
            loop {
                let open = !cells[row(y, z)] & ends;
                if open == 0 {
                    break;
                }
                let mut sides = 0;
                todo.push((y, z, open.isolate_lowest_one()));
                while let Some((y, z, from)) = todo.pop() {
                    let open = !cells[row(y, z)];
                    let mut got = from & open;
                    if got == 0 {
                        continue;
                    }
                    // Along the row as far as it goes.
                    loop {
                        let more = (got | got << 1 | got >> 1) & open;
                        if more == got {
                            break;
                        }
                        got = more;
                    }
                    cells[row(y, z)] |= got;
                    sides |= got & 1 | (got >> 63) << 1;
                    let mut on = |edge: bool, side: u64, y: usize, z: usize| match edge {
                        true => sides |= 1 << side,
                        false => todo.push((y, z, got)),
                    };
                    on(y == 0, 2, y.wrapping_sub(1), z);
                    on(y == HIGH - 1, 3, y + 1, z);
                    on(z == 0, 4, y, z.wrapping_sub(1));
                    on(z == DEEP - 1, 5, y, z + 1);
                }
                out.join(sides);
            }
        }
    }
    out
}

/// The way to each side.
const STEPS: [IVec3; 6] = [
    IVec3::NEG_X,
    IVec3::X,
    IVec3::NEG_Y,
    IVec3::Y,
    IVec3::NEG_Z,
    IVec3::Z,
];

/// The sections of a box that may be seen from somewhere in one of them.
pub struct Seen {
    lo: IVec3,
    size: IVec3,
    /// By which of its sides one sees into each, a bit for each side.
    by: Vec<u8>,
    /// Through which sides of the box one sees out of it.
    out: u8,
}

impl Seen {
    /// From somewhere in `eye`, of those from `lo` to `hi`, with `joins` what
    /// each can be seen through.
    pub fn from(
        eye: SectionPos,
        (lo, hi): (IVec3, IVec3),
        joins: impl Fn(SectionPos) -> Joins,
    ) -> Self {
        let (lo, hi) = (lo.min(eye.0), hi.max(eye.0));
        let size = hi - lo + 1;
        let mut out = Self {
            lo,
            size,
            by: vec![0; (size.x * size.y * size.z) as usize],
            out: 0,
        };
        let mut todo = VecDeque::from([(eye.0, 63u8)]);
        let at = out.index(eye.0).expect("it's in the box");
        out.by[at] = 63;
        while let Some((pos, by)) = todo.pop_front() {
            let to = match pos == eye.0 {
                true => 63,
                false => joins(SectionPos(pos)).from(by),
            };
            for (side, step) in STEPS.into_iter().enumerate() {
                let next = pos + step;
                // (A straight line never turns back.)
                let away = (next - eye.0).dot(step) > 0;
                if to >> side & 1 == 0 || !away {
                    continue;
                }
                let Some(i) = out.index(next) else {
                    out.out |= 1 << side;
                    continue;
                };
                let into = 1u8 << (side ^ 1);
                if out.by[i] & into == 0 {
                    out.by[i] |= into;
                    todo.push_back((next, into));
                }
            }
        }
        out
    }

    fn index(&self, pos: IVec3) -> Option<usize> {
        let p = pos - self.lo;
        let within = p.cmpge(IVec3::ZERO).all() && p.cmplt(self.size).all();
        within.then(|| (p.x + self.size.x * (p.y + self.size.y * p.z)) as usize)
    }

    /// Whether `pos` is among them, or isn't in the box.
    pub fn has(&self, pos: SectionPos) -> bool {
        self.index(pos.0).is_none_or(|i| self.by[i] != 0)
    }

    /// Whether anything may be seen of what's from section `lo` to `hi`, in
    /// the box or not.
    pub fn has_any(&self, lo: IVec3, hi: IVec3) -> bool {
        let last = self.lo + self.size - 1;
        // (A straight line that has left by one side stays past it.)
        let past = |a: usize| {
            (lo[a] < self.lo[a] && self.out >> (2 * a) & 1 != 0)
                || (hi[a] > last[a] && self.out >> (2 * a + 1) & 1 != 0)
        };
        if (0..3).any(past) {
            return true;
        }
        let (lo, hi) = (lo.max(self.lo), hi.min(last));
        (lo.z..=hi.z).any(|z| {
            (lo.y..=hi.y).any(|y| {
                let row = (lo.x..=hi.x).filter_map(|x| self.index(IVec3::new(x, y, z)));
                row.into_iter().any(|i| self.by[i] != 0)
            })
        })
    }
}

/// How far (units) far terrain may be from what it stands for.
const FAR_OFF: f64 = 40.0;
/// How many frames what's come into the way of something may go without its
/// being looked at again.
const LATER: u32 = 8;

/// Most sections in the box that's looked through: more than 250 each way, 60
/// high. A server may send some that are very far apart.
const MOST: i64 = 1 << 24;

/// What the renderer goes by: what's known of the sections shown, and which
/// of them may be seen from where the camera is.
#[derive(Default)]
pub struct Hiding {
    /// Of those that aren't open all through, reach out or have cables.
    known: Map<SectionPos, Sight>,
    seen: Option<Seen>,
    eye: Option<SectionPos>,
    /// Something's changed: frames since, or at once if it may have opened
    /// a view.
    stale: Option<u32>,
}

impl Hiding {
    /// Section `pos` is shown, and looks so.
    pub fn show(&mut self, pos: SectionPos, sight: Sight) {
        let was = match sight == Sight::default() {
            true => self.known.remove(&pos),
            false => self.known.insert(pos, sight),
        };
        let (was, is) = (was.unwrap_or_default().joins.0, sight.joins.0);
        if was != is {
            let opened = is & !was != 0;
            let now = if opened { LATER } else { 0 };
            self.stale = Some(self.stale.unwrap_or(0).max(now));
        }
    }

    /// A frame from `eye` comes; None shows all, as where one is in the midst
    /// of rock. `drawn` are the sections there are meshes of, and `solid`
    /// those that aren't sent for being so.
    pub fn look<'a>(
        &mut self,
        eye: Option<SectionPos>,
        drawn: impl Iterator<Item = &'a SectionPos>,
        solid: impl Fn(SectionPos) -> bool,
    ) {
        let due = self.stale.is_some_and(|n| n >= LATER);
        if let Some(n) = &mut self.stale {
            *n += 1;
        }
        let Some(at) = eye else {
            (self.seen, self.eye) = (None, None);
            return;
        };
        if self.eye == eye && !due {
            return;
        }
        (self.eye, self.stale) = (eye, None);
        let (lo, hi) = drawn.fold((at.0, at.0), |(lo, hi), p| (lo.min(p.0), hi.max(p.0)));
        let size = hi.as_i64vec3() - lo.as_i64vec3() + 1;
        let many = (size.x.checked_mul(size.y)).and_then(|n| n.checked_mul(size.z));
        if many.is_none_or(|n| n > MOST) {
            self.seen = None;
            return;
        }
        self.seen = Some(Seen::from(at, (lo, hi), |p| match self.known.get(&p) {
            Some(s) => s.joins,
            None if solid(p) => Joins::SHUT,
            None => Joins::OPEN,
        }));
    }

    /// Whether anything of section `pos` may be seen.
    pub fn shows(&self, pos: SectionPos) -> bool {
        let Some(seen) = &self.seen else { return true };
        if seen.has(pos) {
            return true;
        }
        let Some(sight) = self.known.get(&pos) else {
            return false;
        };
        let beside = |k: i32| {
            let off = IVec3::new(k & 1, k >> 1 & 1, k >> 2);
            k as u8 & !sight.reaches == 0 && seen.has(SectionPos(pos.0 + off))
        };
        sight.strung || (1..8).any(beside)
    }

    /// Whether anything of far terrain that fills the box from `min` to `max`
    /// (units) may be.
    pub fn shows_far(&self, min: DVec3, max: DVec3) -> bool {
        // (It's a little off from what's really there: up to a cell of its
        // finest, which is what there is of it so near.)
        let at = |p: DVec3| (p / SECTION_SIZE as f64).floor().as_ivec3();
        let lo = at(min - FAR_OFF);
        (self.seen.as_ref()).is_none_or(|seen| seen.has_any(lo, at(max + FAR_OFF)))
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests;
