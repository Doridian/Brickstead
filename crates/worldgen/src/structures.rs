//! Structures (§10.2): trees, rocks and flowers. Planned on a coarse grid
//! of cells, at most one tree or rock per cell (and a flower patch beside
//! it) wholly inside it, so a section finds the structures that reach into
//! it without generating its neighbours.
//! Structure bricks are not natural: they stand on the terrain through
//! their studs, and fall if cut loose.

use std::sync::Arc;

use glam::I64Vec3;

use super::features::Piece;
use super::kept::Kept;
use super::noise::hash2;
use super::{BEACH_HEIGHT, COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{Colour, ShapeId, ShapeRegistry};

/// Grid cell side, in units (32 studs).
pub(crate) const CELL: i64 = 32 * STUD;
/// Chance per cell of a tree, then of a rock, in percent.
const CHANCE: u64 = 35;
const ROCK_CHANCE: u64 = 10;
/// Rocks need ground this flat under them, in units.
const ROCK_SLOPE: i64 = 2 * PLATE;
/// Trunk height range, in bricks.
const MIN_TRUNK: i64 = 3;
const TRUNK_RANGE: u64 = 4;
/// The canopy: (footprint in studs, centred on the trunk) per layer.
const CANOPY: [i64; 3] = [6, 4, 2];
/// How far a tree reaches above the terrain under its trunk, in units.
const TREE_HEIGHT: i64 = (MIN_TRUNK + TRUNK_RANGE as i64 + CANOPY.len() as i64) * COURSE;
/// How far any tree or feature (the tallest: a lighthouse) reaches above
/// the terrain, in units. Towns reach higher; see `towns::top_in`.
pub const MAX_HEIGHT: i64 = if TREE_HEIGHT > 26 * COURSE {
    TREE_HEIGHT
} else {
    26 * COURSE
};
const SALT: u64 = 0x7ee5_0000_0000_0001;
/// Percent of cells with a patch of flowers, which are this many studs
/// across and hold up to this many.
const FLOWER_CHANCE: u64 = 40;
const PATCH: i64 = 7;
const PATCH_FLOWERS: u64 = 9;
const FLOWER_SALT: u64 = 0xf10e_0000_0000_0002;
const FLOWER_COLOURS: [Colour; 3] = [colour::RED, colour::YELLOW, colour::WHITE];

pub struct Shapes {
    layers: [ShapeId; 3],
    boulder: ShapeId,
    stone: ShapeId,
    pebble: ShapeId,
    flower: ShapeId,
    /// Every built-in shape by name, and each one's bounds, for features.
    by_name: std::collections::HashMap<String, ShapeId>,
    bounds: Vec<brickstead_common::lattice::UnitBox>,
    /// For each shape the plate as large as it, if it's a tile.
    studded: Vec<ShapeId>,
}

impl Shapes {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let get = |name: &str| reg.by_name(name).expect("built-in shape");
        Self {
            layers: [get("brick_6x6"), get("brick_4x4"), get("brick_2x2")],
            boulder: get("brick_4x6"),
            stone: get("brick_2x4"),
            pebble: get("plate_2x2"),
            flower: get("flower"),
            by_name: (0..reg.len() as u16)
                .filter_map(|i| Some((reg.get(ShapeId(i))?.name.clone(), ShapeId(i))))
                .collect(),
            bounds: (0..reg.len() as u16)
                .filter_map(|i| Some(reg.get(ShapeId(i))?.bounds))
                .collect(),
            studded: (0..reg.len() as u16)
                .map(|i| {
                    let name = reg.get(ShapeId(i)).map_or("", |s| &s.name);
                    let plate = match name.strip_prefix("tile_") {
                        Some("round_2x2") => "round_plate_2x2".into(),
                        Some(size) => format!("plate_{size}"),
                        None => String::new(),
                    };
                    reg.by_name(&plate).unwrap_or(ShapeId(i))
                })
                .collect(),
        }
    }

    pub(crate) fn get(&self, name: &str) -> ShapeId {
        *self
            .by_name
            .get(name)
            .unwrap_or_else(|| panic!("no built-in shape {name}"))
    }

    /// What takes `shape`'s place where something's to stand on it.
    pub(crate) fn studded(&self, shape: ShapeId) -> ShapeId {
        self.studded[shape.0 as usize]
    }

    /// The size of a shape turned by `o`, in units.
    pub(crate) fn size(&self, shape: ShapeId, o: Orientation) -> glam::IVec3 {
        o.apply_box(self.bounds[shape.0 as usize]).size()
    }

    /// Where to place a shape turned by `o` so that the part of it whose
    /// corner is at `local` (in its own frame) has its corner at `at`.
    pub(crate) fn place_part(
        &self,
        shape: ShapeId,
        o: Orientation,
        local: brickstead_common::lattice::UnitBox,
        at: I64Vec3,
    ) -> I64Vec3 {
        let offset = -o.apply_box(self.bounds[shape.0 as usize]).min;
        at - (o.apply_box(local).min + offset).as_i64vec3()
    }
}

/// Plate-rounded terrain top of the stud column starting at (x, z): where
/// worldgen ends that column.
pub(crate) fn column_top(wg: &WorldGen, x: i64, z: i64) -> i64 {
    let h = wg.surface_height(x + STUD / 2, z + STUD / 2);
    (h + PLATE / 2).div_euclid(PLATE) * PLATE
}

/// A piece of what stands in a cell, and the heights it matters between:
/// its own, or all of the tree's or rock's it's part of.
#[derive(Clone, Copy)]
struct Standing {
    from: i64,
    to: i64,
    piece: Piece,
}

/// What stands in the cells asked about lately. (Every section over or
/// beside a cell asks, and to work out where a tree fits takes the land's
/// height at a hundred points.)
static STANDING: Kept<Arc<Vec<Standing>>> = Kept::new(1 << 13);

/// Every brick of every tree whose cell overlaps x in `x0..x1`, z in
/// `z0..z1`, and whose height range overlaps `y0..y1`.
pub fn for_each(
    wg: &WorldGen,
    (x0, x1): (i64, i64),
    (y0, y1): (i64, i64),
    (z0, z1): (i64, i64),
    mut emit: impl FnMut(Piece),
) {
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            let all = STANDING.get((wg.seed, cx, cz), || Arc::new(in_cell(wg, cx, cz)));
            for s in all.iter().filter(|s| s.from < y1 && s.to > y0) {
                emit(s.piece);
            }
        }
    }
}

/// All that stands in cell (cx, cz).
fn in_cell(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Standing> {
    let mut out = Vec::new();
    if kept_clear(wg, cx, cz) {
        return out;
    }
    let own = |piece: Piece| {
        let (p, shape, orient, _) = piece;
        Standing {
            from: p.y,
            to: p.y + wg.structures.size(shape, orient).y as i64,
            piece,
        }
    };
    // Dense woods: a grove fills the cell.
    let grove = super::groves::grove(wg, cx, cz);
    if !grove.pieces.is_empty() {
        out.extend(grove.pieces.iter().copied().map(own));
        return out;
    }
    if let Some(t) = plan(wg, cx, cz) {
        let (from, to) = (t.ground, t.ground + t.trunk + Tree::CANOPY_HEIGHT);
        let pieces = tree(wg, &t).into_iter();
        out.extend(pieces.map(|piece| Standing { from, to, piece }));
    }
    let feature = lone_feature(wg, cx, cz);
    out.extend(feature.iter().flatten().copied().map(own));
    let rock = rock_plan(wg, cx, cz);
    if let Some(rock) = rock {
        let (from, to) = (rock.ground, rock.ground + Rock::MAX_HEIGHT);
        let mut bricks = rock.bricks(&wg.structures);
        super::footing::settle(wg, &mut bricks);
        let bricks = bricks.into_iter();
        out.extend(bricks.map(|piece| Standing { from, to, piece }));
    }
    flowers(wg, cx, cz, rock, feature.as_deref(), &mut out);
    out
}

/// The feature in cell (cx, cz), if no tree or rock has the place.
fn lone_feature(wg: &WorldGen, cx: i64, cz: i64) -> Option<Vec<Piece>> {
    if plan(wg, cx, cz).is_some() || rock_plan(wg, cx, cz).is_some() {
        return None;
    }
    let mut pieces = super::features::feature(wg, cx, cz)?;
    super::footing::settle(wg, &mut pieces);
    Some(pieces)
}

/// Whether something else has the place of a feature in cell (cx, cz).
pub(crate) fn taken(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    kept_clear(wg, cx, cz)
        || !super::groves::grove(wg, cx, cz).pieces.is_empty()
        || plan(wg, cx, cz).is_some()
        || rock_plan(wg, cx, cz).is_some()
}

/// The feature that really stands in cell (cx, cz), clear of all else.
pub(crate) fn standing(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Piece> {
    if kept_clear(wg, cx, cz) || !super::groves::grove(wg, cx, cz).pieces.is_empty() {
        return Vec::new();
    }
    lone_feature(wg, cx, cz).unwrap_or_default()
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
    /// Trunk width, canopy width (centred on the trunk) and canopy
    /// height, in units, and the canopy's colour.
    pub width: i64,
    pub canopy: i64,
    pub crown: i64,
    /// Every other tier is one of these, from the lowest up.
    pub leaves: Colour,
    pub over: Colour,
    pub bark: Colour,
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
    super::city::trees(wg, (x0, x1), (z0, z1), &mut f);
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            if let Some(t) = plan(wg, cx, cz) {
                f(t);
            }
            if super::groves::wooded(wg, cx, cz).is_some() {
                super::groves::grove(wg, cx, cz)
                    .trees
                    .iter()
                    .copied()
                    .for_each(&mut f);
            }
        }
    }
}

/// The same trees brick by brick, for drawing them as they are from not so
/// far: from, to (units) and the colour. Without what's too small to see
/// there, and a trunk's bricks are one.
pub fn tree_boxes_in(
    wg: &WorldGen,
    (x0, x1): (i64, i64),
    (z0, z1): (i64, i64),
    mut f: impl FnMut(I64Vec3, I64Vec3, Colour),
) {
    let mut pieces: Vec<Piece> = Vec::new();
    super::city::tree_pieces(wg, (x0, x1), (z0, z1), &mut pieces);
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            if let Some(t) = plan(wg, cx, cz) {
                pieces.extend(tree(wg, &t));
            }
            if super::groves::wooded(wg, cx, cz).is_some() {
                pieces.extend(&super::groves::grove(wg, cx, cz).pieces);
            }
        }
    }
    let boxes = pieces.iter().map(|&(p, shape, o, c)| {
        let to = p + wg.structures.size(shape, o).as_i64vec3();
        (p, to, c)
    });
    let small = |s: I64Vec3| s.x.min(s.z) < 2 * STUD || s.y < COURSE;
    let mut boxes: Vec<_> = boxes.filter(|b| !small(b.1 - b.0)).collect();
    boxes.sort_unstable_by_key(|(a, b, c)| (a.x, a.z, b.x, b.z, a.y, c.0));
    let on = |a: &(I64Vec3, I64Vec3, Colour), b: &(I64Vec3, I64Vec3, Colour)| {
        let sides = |p: I64Vec3| (p.x, p.z);
        (sides(a.0), sides(a.1), a.2) == (sides(b.0), sides(b.1), b.2) && a.1.y == b.0.y
    };
    for run in boxes.chunk_by(on) {
        f(run[0].0, run[run.len() - 1].1, run[0].2);
    }
}

/// Whether structure cell (cx, cz) must stay empty: over a mine's way in,
/// or in or round a town.
pub(crate) fn kept_clear(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    let (x0, z0) = (cx * CELL, cz * CELL);
    super::underground::reserved(wg, cx, cz)
        || super::towns::covers(wg.seed, (x0, x0 + CELL), (z0, z0 + CELL))
        || super::roads::covers(wg.seed, (x0, x0 + CELL), (z0, z0 + CELL))
        || super::railways::covers(wg.seed, (x0, x0 + CELL), (z0, z0 + CELL))
        || super::city::covers(wg.seed, (x0, x0 + CELL), (z0, z0 + CELL))
        || super::volcano::covers(wg.seed, (x0, x0 + CELL), (z0, z0 + CELL), 0)
}

/// Whether cell (cx, cz) is in the green hills, where trees and rocks
/// are, or one in a few of open country's (by its hash `h`).
fn temperate(wg: &WorldGen, cx: i64, cz: i64, h: u64) -> bool {
    let one_in = match wg.biome(cx * CELL + CELL / 2, cz * CELL + CELL / 2) {
        super::Biome::Temperate => 1,
        super::Biome::City => 2,
        super::Biome::Meadow => 7,
        super::Biome::Steppe => 9,
        _ => return false,
    };
    (h >> 56).is_multiple_of(one_in) && !kept_clear(wg, cx, cz)
}

/// The tree in cell (cx, cz), if one grows there.
fn plan(wg: &WorldGen, cx: i64, cz: i64) -> Option<Tree> {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    if h % 100 >= CHANCE || !temperate(wg, cx, cz, h) {
        return None;
    }
    // Trunk corner, in studs from the cell corner, so the widest canopy
    // layer (two studs out from the trunk) stays a stud inside the cell.
    let room = (CELL / STUD - CANOPY[0] - 2) as u64;
    let tx = cx * CELL + (3 + (h >> 8) as i64 % room as i64) * STUD;
    let tz = cz * CELL + (3 + (h >> 24) as i64 % room as i64) * STUD;
    let trunk = MIN_TRUNK + ((h >> 40) % TRUNK_RANGE) as i64;

    // Stand on the highest of the trunk's four columns.
    let ground = super::features::flat(wg, tx, tz, 2, 2, super::footing::DROP)?;
    // Nothing grows under water, up on bare rock, or in a river.
    if !(SEA_LEVEL..super::relief::ROCK_LINE).contains(&ground) || wg.by_river_any(tx, tz, 2) {
        return None;
    }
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
        width: Tree::TRUNK_WIDTH,
        canopy: Tree::CANOPY_WIDTH,
        crown: Tree::CANOPY_HEIGHT,
        leaves: colour::LEAF_DARK,
        over: colour::LEAF,
        bark: colour::BARK,
    })
}

/// A tree's bricks.
fn tree(wg: &WorldGen, t: &Tree) -> Vec<Piece> {
    let shapes = &wg.structures;
    let mut b = super::features::Build::new(shapes);
    let rooted = super::groves::rootable(wg, t.x, t.z);
    let courses = t.trunk / COURSE;
    super::groves::trunk(&mut b, (t.x, t.ground, t.z), courses, rooted, |_| {
        colour::BARK
    });
    super::footing::settle(wg, &mut b.out);
    let canopy_y = t.ground + t.trunk;
    for (layer, (&size, &shape)) in CANOPY.iter().zip(&shapes.layers).enumerate() {
        let inset = (size - 2) / 2 * STUD;
        let colour = if layer % 2 == 0 {
            colour::LEAF_DARK
        } else {
            colour::LEAF
        };
        b.out.push((
            I64Vec3::new(t.x - inset, canopy_y + layer as i64 * COURSE, t.z - inset),
            shape,
            Orientation::IDENTITY,
            colour,
        ));
    }
    b.out
}

/// A rock: a big or small stack of grey bricks on flat ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rock {
    /// The bottom brick's corner and the terrain top under it, in units.
    pub x: i64,
    pub z: i64,
    pub ground: i64,
    pub big: bool,
    /// The bottom brick turned a quarter.
    turned: bool,
    /// Where the top piece sits on the one below, in studs.
    nudge: (i64, i64),
}

impl Rock {
    pub const MAX_HEIGHT: i64 = 2 * COURSE + PLATE;

    /// The bottom brick's footprint, in units.
    pub fn footprint(&self) -> (i64, i64) {
        let (a, b) = if self.big { (4, 6) } else { (2, 4) };
        let (x, z) = if self.turned { (b, a) } else { (a, b) };
        (x * STUD, z * STUD)
    }

    fn bricks(&self, s: &Shapes) -> Vec<Piece> {
        let turn = if self.turned {
            Orientation::yaw(1)
        } else {
            Orientation::IDENTITY
        };
        let at = |x: i64, y: i64, z: i64| {
            I64Vec3::new(self.x + x * STUD, self.ground + y, self.z + z * STUD)
        };
        let (n0, n1) = self.nudge;
        if self.big {
            // 2x4 on top, along the long side, then a 2x2 plate.
            let (sx, sz) = if self.turned {
                (1 + n0, 1)
            } else {
                (1, 1 + n0)
            };
            vec![
                (at(0, 0, 0), s.boulder, turn, colour::ROCK),
                (at(sx, COURSE, sz), s.stone, turn, colour::ROCK_LIGHT),
                (
                    at(sx, 2 * COURSE, sz),
                    s.pebble,
                    Orientation::IDENTITY,
                    colour::ROCK,
                ),
            ]
        } else {
            let (px, pz) = if self.turned {
                (n1 * 2, 0)
            } else {
                (0, n1 * 2)
            };
            vec![
                (at(0, 0, 0), s.stone, turn, colour::ROCK),
                (
                    at(px, COURSE, pz),
                    s.pebble,
                    Orientation::IDENTITY,
                    colour::ROCK_LIGHT,
                ),
            ]
        }
    }
}

/// Every rock whose cell overlaps x in `x0..x1`, z in `z0..z1`.
pub fn rocks_in(
    wg: &WorldGen,
    (x0, x1): (i64, i64),
    (z0, z1): (i64, i64),
    mut f: impl FnMut(Rock),
) {
    for cz in z0.div_euclid(CELL)..=(z1 - 1).div_euclid(CELL) {
        for cx in x0.div_euclid(CELL)..=(x1 - 1).div_euclid(CELL) {
            if let Some(r) = rock_plan(wg, cx, cz) {
                f(r);
            }
        }
    }
}

/// The patch of flowers in cell (cx, cz), if it has one: flowers of
/// one kind on grass, kept off the cell's tree trunk and rock.
fn flowers(
    wg: &WorldGen,
    cx: i64,
    cz: i64,
    rock: Option<Rock>,
    feature: Option<&[Piece]>,
    out: &mut Vec<Standing>,
) {
    // Flowers grow in green woods; elsewhere biomes have their own.
    let mid = (cx * CELL + CELL / 2, cz * CELL + CELL / 2);
    let biome = wg.biome(mid.0, mid.1);
    if !matches!(
        biome,
        super::Biome::Temperate | super::Biome::Meadow | super::Biome::Magical
    ) {
        return;
    }
    let h = hash2(wg.seed ^ FLOWER_SALT, cx, cz);
    if h % 100 >= FLOWER_CHANCE && biome != super::Biome::Meadow {
        return;
    }
    let colour = if biome == super::Biome::Magical {
        colour::LAVENDER
    } else {
        FLOWER_COLOURS[((h >> 8) % FLOWER_COLOURS.len() as u64) as usize]
    };
    let room = (CELL / STUD - PATCH) as u64;
    let px = cx * CELL + ((h >> 12) % room) as i64 * STUD;
    let pz = cz * CELL + ((h >> 28) % room) as i64 * STUD;
    // What else stands in the cell, as [x0, x1) × [z0, z1) in units.
    let mut taken = Vec::new();
    if let Some(t) = plan(wg, cx, cz) {
        // (And its roots.)
        let far = Tree::TRUNK_WIDTH + STUD;
        taken.push((t.x - STUD, t.x + far, t.z - STUD, t.z + far));
    }
    if let Some(r) = rock {
        let (w, d) = r.footprint();
        taken.push((r.x, r.x + w, r.z, r.z + d));
    }
    for &(p, shape, orient, _) in feature.into_iter().flatten() {
        let size = wg.structures.size(shape, orient);
        taken.push((p.x, p.x + size.x as i64, p.z, p.z + size.z as i64));
    }
    let mut seen = Vec::new();
    for k in 0..PATCH_FLOWERS {
        let f = hash2(h, k as i64, 0);
        let x = px + (f % PATCH as u64) as i64 * STUD;
        let z = pz + ((f >> 16) % PATCH as u64) as i64 * STUD;
        if seen.contains(&(x, z))
            || taken
                .iter()
                .any(|&(x0, x1, z0, z1)| (x0..x1).contains(&x) && (z0..z1).contains(&z))
        {
            continue;
        }
        seen.push((x, z));
        let ground = column_top(wg, x, z);
        // On grass only: not sand, not under water.
        if wg.surface_height(x + STUD / 2, z + STUD / 2) < SEA_LEVEL + BEACH_HEIGHT {
            continue;
        }
        let shape = match (h >> 44) % 3 {
            0 => wg.structures.flower,
            1 => wg.structures.get("flower_tall"),
            _ => wg.structures.get("tulip"),
        };
        out.push(Standing {
            from: ground,
            to: ground + 2 * COURSE,
            piece: (
                I64Vec3::new(x, ground, z),
                shape,
                Orientation::IDENTITY,
                colour,
            ),
        });
    }
}

/// The rock in cell (cx, cz), if there is one: cells without a tree.
fn rock_plan(wg: &WorldGen, cx: i64, cz: i64) -> Option<Rock> {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    if !(CHANCE..CHANCE + ROCK_CHANCE).contains(&(h % 100)) || !temperate(wg, cx, cz, h) {
        return None;
    }
    let big = (h >> 8).is_multiple_of(3);
    let turned = (h >> 10).is_multiple_of(2);
    let room = (CELL / STUD - 8) as u64;
    let x = cx * CELL + (1 + ((h >> 12) % room) as i64) * STUD;
    let z = cz * CELL + (1 + ((h >> 28) % room) as i64) * STUD;
    let nudge = (((h >> 44) % 2) as i64, ((h >> 46) % 2) as i64);
    let mut rock = Rock {
        x,
        z,
        ground: 0,
        big,
        turned,
        nudge,
    };
    let (w, d) = rock.footprint();
    let tops: Vec<i64> = (0..d / STUD)
        .flat_map(|j| (0..w / STUD).map(move |i| (i, j)))
        .map(|(i, j)| column_top(wg, x + i * STUD, z + j * STUD))
        .collect();
    let (lo, hi) = (*tops.iter().min()?, *tops.iter().max()?);
    if hi - lo > ROCK_SLOPE || hi < SEA_LEVEL {
        return None;
    }
    rock.ground = hi;
    Some(rock)
}
