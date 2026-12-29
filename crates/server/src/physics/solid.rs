//! The boxes things are made of, few and big: most of a step's time goes on
//! how many colliders there are, and what slides over the ground catches on
//! the seams between them.

use std::ops::Range;

use brickstead_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3, Vec3};

use super::units::extents;

/// Whether `b` is a plant that gives way.
pub fn soft(reg: &ShapeRegistry, b: &Brick) -> bool {
    reg.get(b.kind.shape).is_some_and(|s| s.is_soft())
}

/// Each occupancy box of `b`.
pub fn world_boxes<'a>(reg: &'a ShapeRegistry, b: &Brick) -> impl Iterator<Item = WorldBox> + 'a {
    let (pos, orient) = (b.pos, b.orient);
    reg.get(b.kind.shape)
        .into_iter()
        .flat_map(move |s| s.placed_boxes(orient))
        .map(move |bx| bx.to_world(pos))
}

/// The same of each occupancy box of `b`.
pub fn boxes<'a>(reg: &'a ShapeRegistry, b: &Brick) -> impl Iterator<Item = (Vec3, DVec3)> + 'a {
    world_boxes(reg, b).map(extents)
}

/// What `boxes` (which don't overlap) fill, in as few boxes as a quick look
/// finds: how bricks are laid doesn't matter, only what they fill.
pub fn merged(boxes: Vec<WorldBox>) -> Vec<WorldBox> {
    // On the grid bricks are laid on, cell by cell; what isn't on it (the
    // steps of slopes and the like) as it is.
    let (on, off): (Vec<_>, Vec<_>) = boxes.iter().partition(|b| on_grid(b));
    let mut out = joined(off);
    match filled(&on) {
        Some(big) => out.extend(big),
        None => out.extend(joined(on)),
    }
    // (Which may cut a build up worse than its bricks did.)
    let other = joined(boxes);
    if other.len() < out.len() { other } else { out }
}

/// What bricks are laid on: a stud across and a plate high.
pub const CELL: I64Vec3 = I64Vec3::new(
    UNITS_PER_STUD as i64,
    UNITS_PER_PLATE as i64,
    UNITS_PER_STUD as i64,
);

/// Most cells looked through for one thing (`filled`).
const MOST_CELLS: i64 = 1 << 18;

fn on_grid(b: &WorldBox) -> bool {
    b.min.rem_euclid(CELL) == I64Vec3::ZERO && b.max.rem_euclid(CELL) == I64Vec3::ZERO
}

/// Which cells of the grid some boxes fill.
#[derive(Clone)]
struct Cells {
    /// The corner of the first, and how many there are each way.
    lo: I64Vec3,
    n: I64Vec3,
    full: Vec<bool>,
}

impl Cells {
    /// Those within `bounds` that `boxes` fill, all on the grid.
    fn new(bounds: WorldBox, boxes: &[WorldBox]) -> Self {
        let (lo, n) = (bounds.min, (bounds.max - bounds.min) / CELL);
        let mut cells = Self {
            lo,
            n,
            full: vec![false; n.element_product() as usize],
        };
        for b in boxes {
            let (min, max) = (b.min.max(bounds.min), b.max.min(bounds.max));
            if min.cmplt(max).all() {
                cells.set(WorldBox { min, max }, true);
            }
        }
        cells
    }

    /// The rows of cells `b` is made of.
    fn rows(&self, b: WorldBox) -> impl Iterator<Item = Range<usize>> + use<> {
        let (a, b, n) = ((b.min - self.lo) / CELL, (b.max - self.lo) / CELL, self.n);
        (a.y..b.y).flat_map(move |y| {
            (a.z..b.z).map(move |z| {
                let row = (y * n.z + z) * n.x;
                (row + a.x) as usize..(row + b.x) as usize
            })
        })
    }

    fn set(&mut self, b: WorldBox, full: bool) {
        for row in self.rows(b) {
            self.full[row].fill(full);
        }
    }

    /// Whether all of `b` is full, as far as is known.
    fn is_full(&self, b: WorldBox) -> bool {
        self.rows(b).all(|row| self.full[row].iter().all(|&f| f))
    }

    /// What of `within` is full, cut into the longest, then widest, then
    /// highest boxes from the bottom up.
    fn boxes(mut self, within: WorldBox) -> Vec<WorldBox> {
        let mut out = Vec::new();
        for y in (within.min.y..within.max.y).step_by(CELL.y as usize) {
            for z in (within.min.z..within.max.z).step_by(CELL.z as usize) {
                let mut x = within.min.x;
                while x < within.max.x {
                    let min = I64Vec3::new(x, y, z);
                    let mut b = WorldBox {
                        min,
                        max: min + CELL,
                    };
                    x += CELL.x;
                    if !self.is_full(b) {
                        continue;
                    }
                    for along in [0, 2, 1] {
                        let mut next = b;
                        loop {
                            next.min[along] = b.max[along];
                            next.max[along] = b.max[along] + CELL[along];
                            if next.max[along] > within.max[along] || !self.is_full(next) {
                                break;
                            }
                            b.max[along] = next.max[along];
                        }
                    }
                    self.set(b, false);
                    x = b.max.x;
                    out.push(b);
                }
            }
        }
        out
    }
}

/// What `boxes`, all on the grid, fill, in few boxes. None if they're spread
/// too far.
fn filled(boxes: &[WorldBox]) -> Option<Vec<WorldBox>> {
    let bounds = boxes.iter().copied().reduce(|a, b| WorldBox {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    });
    let Some(bounds) = bounds else {
        return Some(Vec::new());
    };
    let size = (bounds.max - bounds.min) / CELL;
    (size.element_product() <= MOST_CELLS).then(|| Cells::new(bounds, boxes).boxes(bounds))
}

/// Which faces of a box have something solid all over them: a bit each, for
/// its low and high ends along x, y and z.
pub type Covered = u8;

/// The bit of the face towards the low or `high` end along `axis`.
pub fn face(axis: usize, high: bool) -> Covered {
    1 << (2 * axis + high as usize)
}

/// The bits of all its faces.
const ALL_FACES: Covered = 0b11_1111;

/// The bit of a box that's slippery.
pub const ICY: Covered = 1 << 6;

/// A block of the world's ground, `within`, of which `firm` boxes and `icy`
/// ones are all that's in it or beside it: in few boxes, which of their faces
/// are covered, and whether they're `ICY`. What's covered all round can't be
/// touched, and is left out.
pub fn ground(
    within: WorldBox,
    firm: Vec<WorldBox>,
    icy: Vec<WorldBox>,
) -> Vec<(WorldBox, Covered)> {
    let split = |boxes: Vec<WorldBox>| -> (Vec<WorldBox>, Vec<WorldBox>) {
        boxes.into_iter().partition(on_grid)
    };
    let ((firm, firm_off), (icy, icy_off)) = (split(firm), split(icy));
    let round = WorldBox {
        min: within.min - CELL,
        max: within.max + CELL,
    };
    let cells = Cells::new(round, &firm);
    let mut beside = cells.clone();
    let mut cut: Vec<(WorldBox, Covered)> = Vec::new();
    if !icy.is_empty() {
        let ice = Cells::new(round, &icy);
        for (full, &ice) in beside.full.iter_mut().zip(&ice.full) {
            *full |= ice;
        }
        cut.extend(ice.boxes(within).into_iter().map(|b| (b, ICY)));
    }
    cut.extend(cells.boxes(within).into_iter().map(|b| (b, 0)));
    let mut out: Vec<(WorldBox, Covered)> = (cut.into_iter())
        .map(|(b, mut covered)| {
            for axis in 0..3 {
                for high in [false, true] {
                    let mut next = b;
                    if high {
                        next.min[axis] = b.max[axis];
                        next.max[axis] = b.max[axis] + CELL[axis];
                    } else {
                        next.max[axis] = b.min[axis];
                        next.min[axis] = b.min[axis] - CELL[axis];
                    }
                    if beside.is_full(next) {
                        covered |= face(axis, high);
                    }
                }
            }
            (b, covered)
        })
        .filter(|(_, covered)| covered & ALL_FACES != ALL_FACES)
        .collect();
    // (What sticks out of the block is the next one's.)
    for (off, bits) in [(firm_off, 0), (icy_off, ICY)] {
        let off = off.into_iter().filter_map(|b| {
            let (min, max) = (b.min.max(within.min), b.max.min(within.max));
            min.cmplt(max).all().then_some(WorldBox { min, max })
        });
        out.extend(joined(off.collect()).into_iter().map(|b| (b, bits)));
    }
    out
}

/// `boxes` with those that make up a bigger one together made one, along
/// each way in turn until none are: they fill just the same.
fn joined(mut boxes: Vec<WorldBox>) -> Vec<WorldBox> {
    loop {
        let before = boxes.len();
        // (Layers first, as walls and floors are laid, then up.)
        for along in [0, 2, 1] {
            let (u, v) = ((along + 1) % 3, (along + 2) % 3);
            let face = |b: &WorldBox| (b.min[u], b.max[u], b.min[v], b.max[v]);
            boxes.sort_unstable_by_key(|b| (face(b), b.min[along]));
            boxes.dedup_by(|b, a| {
                let one = face(a) == face(b) && a.max[along] == b.min[along];
                if one {
                    a.max[along] = b.max[along];
                }
                one
            });
        }
        if boxes.len() == before {
            return boxes;
        }
    }
}
