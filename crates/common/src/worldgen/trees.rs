//! Trees: the first structures (§10.2). Planned on a coarse grid, so a
//! section finds the trees that reach into it without generating its
//! neighbours. Tree bricks are not natural: they stand on the terrain
//! through their studs, and fall if their trunk is cut.

use glam::I64Vec3;

use super::noise::hash2;
use super::{COURSE, PLATE, STUD, WorldGen};
use crate::colour;
use crate::orientation::Orientation;
use crate::shape::{Colour, ShapeId, ShapeRegistry};

/// Grid cell side, in units (32 studs). At most one tree per cell.
const CELL: i64 = 32 * STUD;
/// Chance per cell, in percent.
const CHANCE: u64 = 35;
/// Trunk height range, in bricks.
const MIN_TRUNK: i64 = 3;
const TRUNK_RANGE: u64 = 4;
/// The canopy: (footprint in studs, centred on the trunk) per layer.
const CANOPY: [i64; 3] = [6, 4, 2];
/// How far a tree reaches above the terrain under its trunk, in units.
pub const MAX_HEIGHT: i64 = (MIN_TRUNK + TRUNK_RANGE as i64 + CANOPY.len() as i64) * COURSE;
const SALT: u64 = 0x7ee5_0000_0000_0001;

pub struct Shapes {
    trunk: ShapeId,
    layers: [ShapeId; 3],
}

impl Shapes {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let get = |name: &str| reg.by_name(name).expect("built-in shape");
        Self {
            trunk: get("brick_2x2"),
            layers: [get("brick_6x6"), get("brick_4x4"), get("brick_2x2")],
        }
    }
}

/// Plate-rounded terrain top of the stud column starting at (x, z): where
/// worldgen ends that column.
fn column_top(wg: &WorldGen, x: i64, z: i64) -> i64 {
    let h = wg.surface_height(x + STUD / 2, z + STUD / 2);
    (h + PLATE / 2).div_euclid(PLATE) * PLATE
}

/// Every brick of every tree whose cell overlaps x in `x0..x1`, z in
/// `z0..z1`, and whose height range overlaps `y0..y1`.
pub fn for_each(
    wg: &WorldGen,
    (x0, x1): (i64, i64),
    (y0, y1): (i64, i64),
    (z0, z1): (i64, i64),
    mut emit: impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
) {
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            tree(wg, cx, cz, (y0, y1), &mut emit);
        }
    }
}

/// Where a tree stands, for drawing it simplified far away.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    /// The trunk's corner and the terrain top it stands on, in units.
    pub x: i64,
    pub z: i64,
    pub ground: i64,
    /// Trunk height in units; the canopy sits on top.
    pub trunk: i64,
}

impl Tree {
    /// Trunk width, canopy width (centred on the trunk) and canopy
    /// height, in units.
    pub const TRUNK_WIDTH: i64 = 2 * STUD;
    pub const CANOPY_WIDTH: i64 = CANOPY[0] * STUD;
    pub const CANOPY_HEIGHT: i64 = CANOPY.len() as i64 * COURSE;
}

/// Every tree whose cell overlaps x in `x0..x1`, z in `z0..z1`. A tree
/// lies wholly inside its cell, and cells tile sections exactly.
pub fn trees_in(
    wg: &WorldGen,
    (x0, x1): (i64, i64),
    (z0, z1): (i64, i64),
    mut f: impl FnMut(Tree),
) {
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            if let Some(t) = plan(wg, cx, cz) {
                f(t);
            }
        }
    }
}

/// The tree in cell (cx, cz), if one grows there.
fn plan(wg: &WorldGen, cx: i64, cz: i64) -> Option<Tree> {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    if h % 100 >= CHANCE {
        return None;
    }
    // Trunk corner, in studs from the cell corner, so the widest canopy
    // layer (two studs out from the trunk) stays a stud inside the cell.
    let room = (CELL / STUD - CANOPY[0] - 2) as u64;
    let tx = cx * CELL + (3 + (h >> 8) as i64 % room as i64) * STUD;
    let tz = cz * CELL + (3 + (h >> 24) as i64 % room as i64) * STUD;
    let trunk = MIN_TRUNK + ((h >> 40) % TRUNK_RANGE) as i64;

    // Stand on the highest of the trunk's four columns.
    let ground = (0..2)
        .flat_map(|j| (0..2).map(move |i| (i, j)))
        .map(|(i, j)| column_top(wg, tx + i * STUD, tz + j * STUD))
        .max()
        .expect("four columns");
    // No tree where the slope would push terrain into the canopy.
    let canopy_y = ground + trunk * COURSE;
    let half = CANOPY[0] / 2 - 1;
    let clear = (-half..CANOPY[0] - half).all(|j| {
        (-half..CANOPY[0] - half)
            .all(|i| column_top(wg, tx + i * STUD, tz + j * STUD) + COURSE <= canopy_y)
    });
    clear.then_some(Tree {
        x: tx,
        z: tz,
        ground,
        trunk: trunk * COURSE,
    })
}

fn tree(
    wg: &WorldGen,
    cx: i64,
    cz: i64,
    (y0, y1): (i64, i64),
    emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
) {
    let Some(Tree {
        x: tx,
        z: tz,
        ground,
        trunk,
    }) = plan(wg, cx, cz)
    else {
        return;
    };
    let canopy_y = ground + trunk;
    if canopy_y + Tree::CANOPY_HEIGHT <= y0 || ground >= y1 {
        return;
    }
    let trunk = trunk / COURSE;
    let shapes = &wg.trees;
    for k in 0..trunk {
        emit(
            I64Vec3::new(tx, ground + k * COURSE, tz),
            shapes.trunk,
            Orientation::IDENTITY,
            colour::BROWN,
        );
    }
    for (layer, (&size, &shape)) in CANOPY.iter().zip(&shapes.layers).enumerate() {
        let inset = (size - 2) / 2 * STUD;
        let colour = if layer % 2 == 0 {
            colour::DARK_GREEN
        } else {
            colour::GREEN
        };
        emit(
            I64Vec3::new(tx - inset, canopy_y + layer as i64 * COURSE, tz - inset),
            shape,
            Orientation::IDENTITY,
            colour,
        );
    }
}
