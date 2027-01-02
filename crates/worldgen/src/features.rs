//! What grows and stands in each biome besides the temperate trees and
//! rocks (those are in `structures`): pines, snowmen, igloos and ice
//! spikes in the snow; cacti, dry bushes and little pyramids in the
//! desert; palms and big flowers in the tropics; giant mushrooms, fairy
//! rings and glowing crystals in magical woods; and under the sea coral
//! reefs, seaweed, sunken chests and shipwrecks.
//!
//! One feature per structure cell at most, planned from the cell's hash
//! and the biome at its middle. A feature is only kept if no brick of it
//! would dig into the terrain, so on rough ground some cells stay empty.

use glam::{I64Vec3, IVec3};

use super::biome::{self, Biome};
use super::noise::{hash2, rnd};
use super::structures::{CELL, Shapes, column_top};
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::shape::{Colour, ShapeId};

pub type Piece = (I64Vec3, ShapeId, Orientation, Colour);

const SALT: u64 = 0xfea7_0000_0000_0021;
/// Under water deeper than this, the sea floor gets its own features.
const SEA_FLOOR: i64 = SEA_LEVEL - 4 * COURSE;

/// Footprints tried when filling a rectangle with bricks, largest first.
pub(super) const FILL: &[(i64, i64)] = &[
    (8, 8),
    (6, 6),
    (4, 8),
    (8, 4),
    (4, 6),
    (6, 4),
    (4, 4),
    (2, 8),
    (8, 2),
    (2, 6),
    (6, 2),
    (2, 4),
    (4, 2),
    (2, 3),
    (3, 2),
    (2, 2),
    (1, 8),
    (8, 1),
    (1, 6),
    (6, 1),
    (1, 4),
    (4, 1),
    (1, 3),
    (3, 1),
    (1, 2),
    (2, 1),
    (1, 1),
];

/// Pieces being put together, in world units.
pub struct Build<'a> {
    pub s: &'a Shapes,
    pub out: Vec<Piece>,
}

impl<'a> Build<'a> {
    pub fn new(s: &'a Shapes) -> Self {
        Self { s, out: Vec::new() }
    }

    /// A piece with its (turned) bounding box's corner at (x, y, z).
    pub fn put(&mut self, name: &str, x: i64, y: i64, z: i64, yaw: u8, colour: Colour) {
        let shape = self.s.get(name);
        self.out
            .push((I64Vec3::new(x, y, z), shape, Orientation::yaw(yaw), colour));
    }

    /// Fill `w` × `d` studs at (x, z) with bricks (or plates) one course
    /// (or plate) high at `y`, biggest first.
    pub fn fill(&mut self, at: (i64, i64, i64), (w, d): (i64, i64), plate: bool, colour: Colour) {
        if w <= 0 || d <= 0 {
            return;
        }
        let mut open = vec![true; (w * d) as usize];
        let kind = if plate { "plate" } else { "brick" };
        self.cover(at, (w, d), &mut open, (kind, FILL), colour);
    }

    /// Cover the set cells of a `w` × `d` stud mask at (x, y, z) with
    /// pieces named `{kind}_{a}x{b}` of the given footprints, largest
    /// first, clearing the cells as it goes.
    pub fn cover(
        &mut self,
        (x, y, z): (i64, i64, i64),
        (w, d): (i64, i64),
        open: &mut [bool],
        (kind, sizes): (&str, &[(i64, i64)]),
        colour: Colour,
    ) {
        let wu = w as usize;
        for &(sx, sz) in sizes {
            if sx > w || sz > d {
                continue;
            }
            for cz in 0..=d - sz {
                for cx in 0..=w - sx {
                    let cells =
                        || (cz..cz + sz).flat_map(move |j| (cx..cx + sx).map(move |i| (i, j)));
                    if !cells().all(|(i, j)| open[j as usize * wu + i as usize]) {
                        continue;
                    }
                    cells().for_each(|(i, j)| open[j as usize * wu + i as usize] = false);
                    let (a, b, yaw) = if sx <= sz { (sx, sz, 0) } else { (sz, sx, 1) };
                    self.put(
                        &format!("{kind}_{a}x{b}"),
                        x + cx * STUD,
                        y,
                        z + cz * STUD,
                        yaw,
                        colour,
                    );
                }
            }
        }
    }

    /// A wall ring `t` studs thick round a `w` × `d` stud rectangle at
    /// (x, z), one course at `y`, leaving a gap `gap` studs wide in the
    /// middle of the front (low z) side if asked.
    pub fn ring(
        &mut self,
        (x, y, z): (i64, i64, i64),
        (w, d): (i64, i64),
        t: i64,
        gap: i64,
        colour: Colour,
    ) {
        let side = (w - gap) / 2;
        if gap > 0 {
            self.fill((x, y, z), (side, t), false, colour);
            self.fill(
                (x + (side + gap) * STUD, y, z),
                (w - side - gap, t),
                false,
                colour,
            );
        } else {
            self.fill((x, y, z), (w, t), false, colour);
        }
        self.fill((x, y, z + (d - t) * STUD), (w, t), false, colour);
        self.fill((x, y, z + t * STUD), (t, d - 2 * t), false, colour);
        self.fill(
            (x + (w - t) * STUD, y, z + t * STUD),
            (t, d - 2 * t),
            false,
            colour,
        );
    }
}

/// Whether the ground under `w` × `d` studs at (x, z) is within `tol`
/// units of level; returns its highest point if so.
pub fn flat(wg: &WorldGen, x: i64, z: i64, w: i64, d: i64, tol: i64) -> Option<i64> {
    let (mut lo, mut hi) = (i64::MAX, i64::MIN);
    for j in 0..d {
        for i in 0..w {
            let t = column_top(wg, x + i * STUD, z + j * STUD);
            lo = lo.min(t);
            hi = hi.max(t);
        }
    }
    (hi - lo <= tol).then_some(hi)
}

/// Whether none of `pieces` digs into the terrain: the ground under each
/// is no higher than its bottom.
fn clear_of_ground(wg: &WorldGen, s: &Shapes, pieces: &[Piece]) -> bool {
    pieces.iter().all(|&(p, shape, orient, _)| {
        let size = s.size(shape, orient);
        (0..size.z as i64 / STUD).all(|j| {
            (0..size.x as i64 / STUD).all(|i| column_top(wg, p.x + i * STUD, p.z + j * STUD) <= p.y)
        })
    })
}

/// Whether the land at `mid`, `ground` high, is a low coast looking out over
/// open water, where lighthouses stand.
fn coast(wg: &WorldGen, mid: (i64, i64), ground: i64) -> bool {
    ground < SEA_LEVEL + 4 * COURSE
        && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            wg.surface_height(mid.0 + dx * 300, mid.1 + dz * 300) < SEA_LEVEL - 3 * COURSE
        })
}

/// Of a hundred coasts, how many may have a lighthouse: which of them do is up
/// to those around (`lighthouses`).
const LIGHTHOUSES: u64 = 12;

/// How the lighthouse of cell (cx, cz) ranks among others, if it may have one.
pub(super) fn light_rank(wg: &WorldGen, cx: i64, cz: i64) -> Option<u64> {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    ((h >> 50) % 100 < LIGHTHOUSES).then(|| rnd(h, 1))
}

/// Where the lighthouse of cell (cx, cz) is, if it has one: the middle of its
/// lamp.
pub(super) fn light_place(wg: &WorldGen, cx: i64, cz: i64) -> (i64, i64) {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    let (x, z) = spot((cx, cz), h, 8, 2);
    (x + 4 * STUD, z + 4 * STUD)
}

/// Whether a lighthouse could stand in cell (cx, cz).
pub(super) fn light_fits(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    let mid = (cx * CELL + CELL / 2, cz * CELL + CELL / 2);
    let ground = wg.surface_height(mid.0, mid.1);
    if ground < SEA_LEVEL + super::BEACH_HEIGHT
        || !coast(wg, mid, ground)
        || wg.by_river(mid.0, mid.1)
    {
        return false;
    }
    let mut b = Build::new(&wg.structures);
    let h = hash2(wg.seed ^ SALT, cx, cz);
    // (What else may have its place is asked last: for that caves, roads and
    // railways are planned a long way round.)
    lighthouse(wg, &mut b, spot((cx, cz), h, 8, 2), h).is_some()
        && clear_of_ground(wg, &wg.structures, &b.out)
        && !super::structures::taken(wg, cx, cz)
}

/// Where in cell (cx, cz) something `size` studs across is, by its hash.
fn spot((cx, cz): (i64, i64), h: u64, size: i64, k: u32) -> (i64, i64) {
    let room = (CELL / STUD - size - 2).max(1) as u64;
    (
        cx * CELL + (1 + ((h >> k) % room) as i64) * STUD,
        cz * CELL + (1 + ((h >> (k + 10)) % room) as i64) * STUD,
    )
}

/// The feature in structure cell (cx, cz), if one stands there.
pub fn feature(wg: &WorldGen, cx: i64, cz: i64) -> Option<Vec<Piece>> {
    let h = hash2(wg.seed ^ SALT, cx, cz);
    let s = &wg.structures;
    let mid = (cx * CELL + CELL / 2, cz * CELL + CELL / 2);
    let spot = |size: i64, k: u32| spot((cx, cz), h, size, k);
    let roll = (h >> 50) % 100;
    let pick = |list: &[Colour], k: u32| list[((h >> k) % list.len() as u64) as usize];
    let ground_mid = wg.surface_height(mid.0, mid.1);
    let mut b = Build::new(s);
    let underwater = ground_mid < SEA_FLOOR;
    if roll >= 86
        && ground_mid < SEA_LEVEL - 40 * COURSE
        && biome::Ocean::at(wg.seed, mid.0 as f64, mid.1 as f64) == Some(biome::Ocean::Cold)
    {
        drifting(&mut b, spot(16, 2), h);
        return Some(b.out);
    }
    if underwater {
        if biome::warm_water(wg.seed, mid.0 as f64, mid.1 as f64)
            && ground_mid > SEA_LEVEL - 30 * COURSE
        {
            match roll {
                0..45 => reef(wg, &mut b, spot(12, 2), h),
                45..60 => weeds(wg, &mut b, spot(10, 2), h),
                60..63 => chest(wg, &mut b, spot(4, 2))?,
                63..66 => wreck(wg, &mut b, spot(8, 2), h)?,
                _ => return None,
            }
        } else {
            match roll {
                0..35 => weeds(wg, &mut b, spot(10, 2), h),
                35..37 => chest(wg, &mut b, spot(4, 2))?,
                37..40 => wreck(wg, &mut b, spot(8, 2), h)?,
                _ => return None,
            }
        }
        let top_ok = b
            .out
            .iter()
            .all(|&(p, shape, o, _)| p.y + s.size(shape, o).y as i64 <= SEA_LEVEL - PLATE);
        return (top_ok && clear_of_ground(wg, s, &b.out)).then_some(b.out);
    }
    if !(SEA_LEVEL + super::BEACH_HEIGHT..super::relief::ROCK_LINE).contains(&ground_mid)
        || wg.by_river(mid.0, mid.1)
    {
        return None;
    }
    if super::lighthouses::on_coast(wg, cx, cz) {
        lighthouse(wg, &mut b, spot(8, 2), h)?;
        return clear_of_ground(wg, s, &b.out).then_some(b.out);
    }
    match wg.biome(mid.0, mid.1) {
        Biome::Snowy => match roll {
            0..40 => pine(wg, &mut b, spot(6, 2), h)?,
            40..46 => snowman(wg, &mut b, spot(2, 2))?,
            46..50 => igloo(wg, &mut b, spot(14, 2))?,
            50..60 => spikes(wg, &mut b, spot(4, 2), h, colour::ICE)?,
            _ => return None,
        },
        Biome::Desert => match roll {
            0..25 => cactus(wg, &mut b, spot(2, 2), h)?,
            25..40 => {
                let (x, z) = spot(1, 2);
                b.put(
                    "plant",
                    x,
                    column_top(wg, x, z),
                    z,
                    0,
                    pick(&[colour::DARK_TAN, colour::REDDISH_BROWN], 30),
                );
            }
            40..48 => {
                let (x, z) = spot(4, 2);
                let g = flat(wg, x, z, 4, 2, PLATE)?;
                b.put("brick_2x4", x, g, z, 1, colour::SANDSTONE);
                b.put("plate_2x2", x + STUD, g + COURSE, z, 0, colour::DARK_TAN);
            }
            48..52 => pyramid(wg, &mut b, spot(12, 2))?,
            _ => return None,
        },
        Biome::Tropical => match roll {
            0..40 => palm(wg, &mut b, spot(8, 2), h)?,
            40..60 => blooms(wg, &mut b, spot(8, 2), h),
            _ => return None,
        },
        Biome::Magical => match roll {
            0..30 => mushroom(wg, &mut b, spot(4, 2), h)?,
            30..45 => spikes(wg, &mut b, spot(4, 2), h, pick(&colour::CRYSTALS, 33))?,
            45..55 => fairy_ring(wg, &mut b, spot(9, 2), h),
            _ => return None,
        },
        Biome::Temperate | Biome::City => match roll {
            // Trees and rocks are planned in `structures`; a few bushes.
            0..8 => {
                let (x, z) = spot(2, 2);
                let g = flat(wg, x, z, 2, 2, PLATE)?;
                b.put("brick_2x2", x, g, z, 0, colour::LEAF_DARK);
                b.put("plant", x, g + COURSE, z, 0, colour::GREEN);
                b.put("plant", x + STUD, g + COURSE, z + STUD, 0, colour::GREEN);
            }
            _ => return None,
        },
        Biome::Arctic => match roll {
            0..22 => spikes(wg, &mut b, spot(4, 2), h, colour::ICE)?,
            22..30 => iceberg(wg, &mut b, spot(8, 2), h)?,
            30..34 => igloo(wg, &mut b, spot(14, 2))?,
            34..36 => snowman(wg, &mut b, spot(2, 2))?,
            _ => return None,
        },
        Biome::Badlands => match roll {
            0..26 => pillar(wg, &mut b, spot(6, 2), h)?,
            26..38 => {
                let (x, z) = spot(1, 2);
                b.put("plant", x, column_top(wg, x, z), z, 0, colour::DARK_TAN);
            }
            38..46 => cactus(wg, &mut b, spot(2, 2), h)?,
            _ => return None,
        },
        Biome::Steppe => match roll {
            // Boulders, and dry bushes.
            0..6 => {
                let (x, z) = spot(4, 2);
                let g = flat(wg, x, z, 4, 4, PLATE)?;
                b.put("brick_4x4", x, g, z, 0, colour::ROCK);
                b.put("brick_2x2", x + STUD, g + COURSE, z, 0, colour::ROCK_LIGHT);
            }
            6..26 => {
                let (x, z) = spot(2, 2);
                let g = flat(wg, x, z, 2, 2, PLATE)?;
                b.put("brick_2x2", x, g, z, 0, colour::DARK_TAN);
                b.put("plant", x + STUD, g + COURSE, z, 0, colour::DARK_TAN);
            }
            _ => return None,
        },
        // Flowers are most of it (`structures`, `cover`).
        Biome::Meadow => return None,
        // Groves fill these (`groves`).
        Biome::Forest | Biome::Jungle | Biome::Rainforest | Biome::Taiga | Biome::Autumn => {
            return None;
        }
    }
    clear_of_ground(wg, s, &b.out).then_some(b.out)
}

fn pine(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let (tx, tz) = (x + 2 * STUD, z + 2 * STUD);
    let g = flat(wg, tx, tz, 2, 2, PLATE)?;
    let trunk = 1 + (h >> 20) as i64 % 2;
    let rooted = super::groves::rootable(wg, tx, tz);
    super::groves::trunk(b, (tx, g, tz), trunk, rooted, |_| colour::BARK_DARK);
    let mut y = g + trunk * COURSE;
    for (size, brick, snow) in [(6, "brick_6x6", "plate_6x6"), (4, "brick_4x4", "plate_4x4")] {
        let inset = (size - 2) / 2 * STUD;
        b.put(brick, tx - inset, y, tz - inset, 0, colour::LEAF_DARK);
        b.put(snow, tx - inset, y + COURSE, tz - inset, 0, colour::SNOW);
        y += COURSE + PLATE;
    }
    b.put("brick_2x2", tx, y, tz, 0, colour::LEAF_DARK);
    b.put("cone_2x2", tx, y + COURSE, tz, 0, colour::SNOW);
    Some(())
}

/// A tower in red and white bands on a stone plinth, with a gallery round the
/// top and a lamp behind glass, under a copper cap with solar panels.
fn lighthouse(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let g = flat(wg, x, z, 8, 8, COURSE)?;
    light_tower(b, (x, g, z), h);
    Some(())
}

/// How high over its foot a lighthouse's gallery is.
fn gallery(h: u64) -> i64 {
    (1 + 14 + (h >> 20) as i64 % 5) * COURSE + PLATE
}

/// How high over its foot the middle of a lighthouse's lamp is, and its top.
pub(super) fn light_tower_lamp(h: u64) -> i64 {
    gallery(h) + LAMP + COURSE / 2
}

pub(super) fn light_tower_top(h: u64) -> i64 {
    gallery(h) + ROOM + 2 * PLATE + 2 * COURSE
}

/// How high the lamp room is, and over its floor the lamp.
const ROOM: i64 = 3 * COURSE + PLATE;
const LAMP: i64 = COURSE + PLATE;

/// A lighthouse on 8 × 8 studs at `g`. Its light is nothing but a lamp hung
/// from the cap into a hood that a motor turns (`beam` in common): the motor
/// stands in the top of the tower on a wire connector and a battery, and
/// copper takes the power there from the panels on the cap: down the lamp
/// room's corners, the gallery, and the inside of the tower's wall.
pub(super) fn light_tower(b: &mut Build, (x, g, z): (i64, i64, i64), h: u64) {
    b.fill((x, g, z), (8, 8), false, colour::DARK_GREY);
    let (tx, tz) = (x + STUD, z + STUD);
    let mut y = g + COURSE;
    let up = (gallery(h) - PLATE) / COURSE - 1;
    for c in 0..up {
        let band = if (c / 2) % 2 == 0 {
            colour::WHITE
        } else {
            colour::RED
        };
        match c - (up - 6) {
            // What the battery stands on, and the copper round it all.
            0 => b.fill((tx, y, tz), (6, 6), false, band),
            1.. => {
                b.ring((tx, y, tz), (6, 6), 1, 0, band);
                b.ring((tx + STUD, y, tz + STUD), (4, 4), 1, 0, colour::COPPER);
            }
            _ => b.ring((tx, y, tz), (6, 6), 2, 0, band),
        }
        y += COURSE;
    }
    let (lx, lz) = (tx + 2 * STUD, tz + 2 * STUD);
    let works = y - 5 * COURSE;
    b.put("plate_2x2", lx, works, lz, 0, colour::COPPER);
    b.put("battery_2x2", lx, works + PLATE, lz, 0, colour::BLACK);
    let on = works + PLATE + COURSE;
    b.put("wire_connector", lx, on, lz, 0, colour::DARK_GREY);
    // Stood on end, its front up; and what it turns open to high z.
    let stood = |front: Dir| {
        let is = |o: &Orientation| {
            o.apply_dir(front) == Dir::PosY && o.apply_dir(Dir::PosY) == Dir::PosZ
        };
        Orientation::all().find(is).expect("it can be turned so")
    };
    let mut stand = |name: &str, x: i64, y: i64, z: i64, front: Dir, colour: Colour| {
        let shape = b.s.get(name);
        b.out
            .push((I64Vec3::new(x, y, z), shape, stood(front), colour));
    };
    stand(
        "motor",
        lx,
        on + 2 * PLATE,
        lz,
        Dir::NegZ,
        colour::DARK_GREY,
    );
    let floor = y + PLATE;
    let hood = (lx - STUD, lz - STUD);
    stand("lamp_hood", hood.0, floor, hood.1, Dir::PosZ, colour::METAL);
    // The gallery, as wide as the plinth, round the motor's top, with a
    // railing round it.
    // (Its outer plates reach in over the wall, which holds them.)
    let plates = [
        (0, 0, 8, 2),
        (0, 2, 8, 1),
        (0, 5, 8, 1),
        (0, 6, 8, 2),
        (0, 3, 2, 2),
        (2, 3, 1, 2),
        (5, 3, 1, 2),
        (6, 3, 2, 2),
    ];
    for (i, j, w, d) in plates {
        let at = (x + i * STUD, y, z + j * STUD);
        b.fill(at, (w, d), true, colour::COPPER);
    }
    y = floor;
    for far in [0, 7] {
        let edge = (x + far * STUD, z + far * STUD);
        for i in [0, 4] {
            b.put("fence_1x4", x + i * STUD, y, edge.1, 0, colour::WHITE);
        }
        b.put("fence_1x4", edge.0, y, z + 2 * STUD, 1, colour::WHITE);
        for (j, k) in [(1, 0), (1, 1), (6, 0), (6, 1)] {
            let at = (y + k * COURSE, z + j * STUD);
            b.put("round_brick_1x1", edge.0, at.0, at.1, 0, colour::WHITE);
        }
    }
    // The lamp room: glass between copper corners, on a red sill.
    for k in 0..4 {
        let (plate, c) = match k {
            0 => (true, colour::RED),
            _ => (false, colour::GLASS),
        };
        for far in [0, 5] {
            b.fill((tx + STUD, y, tz + far * STUD), (4, 1), plate, c);
            b.fill((tx + far * STUD, y, tz + STUD), (1, 4), plate, c);
            for near in [0, 5] {
                let at = (tx + near * STUD, y, tz + far * STUD);
                b.fill(at, (1, 1), plate, colour::COPPER);
            }
        }
        y += if plate { PLATE } else { COURSE };
    }
    // The lamp, hung from the cap by some copper.
    let lamp = floor + LAMP;
    b.put("round_brick_2x2", lx, lamp, lz, 0, colour::LAMP);
    b.put("brick_2x2", lx, lamp + COURSE, lz, 0, colour::COPPER);
    b.fill((tx, y, tz), (6, 6), true, colour::COPPER);
    y += PLATE;
    for (i, j) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
        let (x, z) = (tx + i * STUD, tz + j * STUD);
        b.put("solar_panel_2x2", x, y, z, 0, colour::DARK_BLUE);
    }
    b.put("round_brick_2x2", lx, y, lz, 0, colour::RED);
    b.put("cone_2x2", lx, y + COURSE, lz, 0, colour::RED);
}

fn snowman(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64)) -> Option<()> {
    let g = flat(wg, x, z, 2, 2, PLATE)?;
    b.put("round_brick_2x2", x, g, z, 0, colour::SNOW);
    b.put("round_brick_2x2", x, g + COURSE, z, 0, colour::SNOW);
    b.put("round_plate_2x2", x, g + 2 * COURSE, z, 0, colour::BLACK);
    b.put(
        "round_brick_2x2",
        x,
        g + 2 * COURSE + PLATE,
        z,
        0,
        colour::SNOW,
    );
    b.put(
        "round_plate_2x2",
        x,
        g + 3 * COURSE + PLATE,
        z,
        0,
        colour::BLACK,
    );
    b.put(
        "round_brick_1x1",
        x,
        g + 3 * COURSE + 2 * PLATE,
        z,
        0,
        colour::BLACK,
    );
    b.put(
        "cone_1x1",
        x + STUD,
        g + 3 * COURSE + 2 * PLATE,
        z + STUD,
        0,
        colour::ORANGE,
    );
    Some(())
}

fn igloo(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64)) -> Option<()> {
    let g = flat(wg, x, z, 14, 14, COURSE)?;
    for k in 0..5 {
        b.ring((x, g + k * COURSE, z), (14, 14), 2, 2, colour::SNOW);
    }
    let mut y = g + 5 * COURSE;
    for inset in 1..=3 {
        let w = 14 - 2 * inset;
        b.ring(
            (x + inset * STUD, y, z + inset * STUD),
            (w, w),
            2,
            0,
            colour::SNOW,
        );
        y += COURSE;
    }
    b.fill((x + 3 * STUD, y, z + 3 * STUD), (8, 8), true, colour::SNOW);
    Some(())
}

fn spikes(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64, colour: Colour) -> Option<()> {
    let g = flat(wg, x, z, 4, 4, 2 * PLATE)?;
    b.fill((x, g, z), (4, 4), true, colour::DARK_GREY);
    b.put("crystal_2x2", x + STUD, g + PLATE, z + STUD, 0, colour);
    for (k, (dx, dz)) in [(0, 0), (3, 0), (0, 3), (3, 3)].into_iter().enumerate() {
        if (h >> (20 + k)) & 1 == 1 {
            b.put(
                "crystal_1x1",
                x + dx * STUD,
                g + PLATE,
                z + dz * STUD,
                0,
                colour,
            );
        }
    }
    Some(())
}

/// A block of ice left lying, as tall as a house, stepped and lopsided.
fn iceberg(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let g = flat(wg, x, z, 8, 8, 2 * PLATE)?;
    let n = 2 + (h >> 20) as i64 % 3;
    for k in 0..n {
        b.put("brick_8x8", x, g + k * COURSE, z, 0, colour::ICE);
    }
    let (i, j) = ((h >> 24) as i64 % 5, (h >> 28) as i64 % 5);
    let mut y = g + n * COURSE;
    for _ in 0..1 + (h >> 32) as i64 % 3 {
        b.put("brick_4x4", x + i * STUD, y, z + j * STUD, 0, colour::ICE);
        y += COURSE;
    }
    b.put("plate_4x4", x + i * STUD, y, z + j * STUD, 0, colour::SNOW);
    Some(())
}

/// An iceberg adrift on a cold ocean, most of it under water.
fn drifting(b: &mut Build, (x, z): (i64, i64), h: u64) {
    let slab = |b: &mut Build, inset: i64, y: i64, colour| {
        // (Joined across by each course lying half over the last.)
        let n = 2 - 2 * inset / 8;
        for j in 0..n {
            for i in 0..n {
                let at = |k: i64| (inset + 8 * k) * STUD;
                b.put("brick_8x8", x + at(i), y, z + at(j), 0, colour);
            }
        }
    };
    let deep = 4 + (h >> 20) as i64 % 4;
    for k in 0..deep {
        // The middle one ties the four round it together.
        slab(
            b,
            if k % 2 == 0 { 0 } else { 4 },
            SEA_LEVEL - (deep - k) * COURSE,
            colour::ICE,
        );
    }
    let mut y = SEA_LEVEL;
    let tall = 1 + (h >> 24) as i64 % 3;
    for k in 0..tall {
        slab(b, if (deep + k) % 2 == 0 { 0 } else { 4 }, y, colour::ICE);
        y += COURSE;
    }
    slab(b, 4, y, colour::ICE);
    y += COURSE;
    let (i, j) = (4 + (h >> 28) as i64 % 5, 4 + (h >> 32) as i64 % 5);
    for _ in 0..(h >> 36) % 4 {
        b.put("brick_4x4", x + i * STUD, y, z + j * STUD, 0, colour::ICE);
        y += COURSE;
    }
    b.put("plate_4x4", x + i * STUD, y, z + j * STUD, 0, colour::SNOW);
}

/// A pillar the wind has left standing, in the bands of the rock around,
/// with a harder cap wider than its neck.
fn pillar(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let g = flat(wg, x, z, 6, 6, 2 * PLATE)?;
    let band = |y: i64| super::relief::strata(Biome::Badlands, x, y, z);
    b.put("brick_6x6", x, g, z, 0, band(g));
    let mut y = g + COURSE;
    for _ in 0..4 + (h >> 20) as i64 % 9 {
        b.put("brick_4x4", x + STUD, y, z + STUD, 0, band(y));
        y += COURSE;
    }
    if h >> 30 & 1 == 0 {
        b.put("brick_2x2", x + 2 * STUD, y, z + 2 * STUD, 0, band(y));
        y += COURSE;
    }
    b.put("brick_6x6", x, y, z, 0, colour::REDDISH_BROWN);
    b.put(
        "plate_4x4",
        x + STUD,
        y + COURSE,
        z + STUD,
        0,
        colour::RED_SAND,
    );
    Some(())
}

fn cactus(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let g = flat(wg, x, z, 2, 2, PLATE)?;
    let n = 2 + (h >> 20) as i64 % 4;
    for k in 0..n {
        b.put("cactus_2x2", x, g + k * COURSE, z, 0, colour::CACTUS);
    }
    let bloom = [colour::MAGENTA, colour::YELLOW, colour::PINK][((h >> 24) % 3) as usize];
    b.put("flower", x + STUD, g + n * COURSE, z, 0, bloom);
    Some(())
}

fn pyramid(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64)) -> Option<()> {
    let g = flat(wg, x, z, 12, 12, 2 * PLATE)?;
    for k in 0..6 {
        let w = 12 - 2 * k;
        b.fill(
            (x + k * STUD, g + k * COURSE, z + k * STUD),
            (w, w),
            false,
            colour::SANDSTONE,
        );
    }
    b.put(
        "cone_2x2",
        x + 5 * STUD,
        g + 6 * COURSE,
        z + 5 * STUD,
        0,
        colour::GOLD,
    );
    Some(())
}

pub(crate) fn palm(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let (tx, tz) = (x + 3 * STUD, z + 3 * STUD);
    let g = flat(wg, tx, tz, 2, 2, PLATE)?;
    let n = 4 + (h >> 20) as i64 % 4;
    for k in 0..n {
        b.put(
            "palm_trunk_2x2",
            tx,
            g + k * COURSE,
            tz,
            0,
            colour::PALM_BARK,
        );
    }
    let top = g + n * COURSE;
    b.put("plate_2x2", tx, top, tz, 0, colour::LEAF);
    // A leaf from each stud, out from the middle: its base sits on the
    // stud, its frond reaches three studs beyond.
    let leaf = b.s.get("palm_leaf");
    let base = brickstead_common::lattice::UnitBox::new(
        IVec3::new(0, 2 * PLATE as i32, 0),
        IVec3::new(STUD as i32, 3 * PLATE as i32, STUD as i32),
    );
    for (k, ((i, j), out)) in [
        ((0, 0), IVec3::NEG_Z),
        ((1, 0), IVec3::X),
        ((1, 1), IVec3::Z),
        ((0, 1), IVec3::NEG_X),
    ]
    .into_iter()
    .enumerate()
    {
        let yaw = (0..4)
            .find(|&y| Orientation::yaw(y).apply(IVec3::Z) == out)
            .expect("a yaw faces each way");
        let at = I64Vec3::new(tx + i * STUD, top + PLATE, tz + j * STUD);
        let pos = b.s.place_part(leaf, Orientation::yaw(yaw), base, at);
        let c = if k % 2 == 0 {
            colour::LEAF
        } else {
            colour::LEAF_DARK
        };
        b.out.push((pos, leaf, Orientation::yaw(yaw), c));
    }
    Some(())
}

fn blooms(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) {
    let colours = [
        colour::RED,
        colour::YELLOW,
        colour::MAGENTA,
        colour::ORANGE,
        colour::PINK,
    ];
    let mut seen = Vec::new();
    for k in 0..10 {
        let f = hash2(h, k, 1);
        let (i, j) = ((f % 8) as i64, ((f >> 8) % 8) as i64);
        if seen.contains(&(i, j)) {
            continue;
        }
        seen.push((i, j));
        let (px, pz) = (x + i * STUD, z + j * STUD);
        let g = column_top(wg, px, pz);
        if f >> 20 & 1 == 0 {
            let kind = ["flower", "flower_tall", "tulip"][(f >> 32) as usize % 3];
            b.put(kind, px, g, pz, 0, colours[((f >> 24) % 5) as usize]);
        } else {
            b.put(
                "plant",
                px,
                g,
                pz,
                0,
                if f >> 28 & 1 == 0 {
                    colour::GREEN
                } else {
                    colour::LIME
                },
            );
        }
    }
}

fn mushroom(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let (sx, sz) = (x + STUD, z + STUD);
    let g = flat(wg, sx, sz, 2, 2, PLATE)?;
    let n = 2 + (h >> 20) as i64 % 4;
    for k in 0..n {
        b.put("round_brick_2x2", sx, g + k * COURSE, sz, 0, colour::CREAM);
    }
    let caps = [
        colour::RED,
        colour::PURPLE,
        colour::MAGENTA,
        colour::TEAL,
        colour::ORANGE,
    ];
    b.put(
        "dome_4x4",
        x,
        g + n * COURSE,
        z,
        0,
        caps[((h >> 24) % 5) as usize],
    );
    Some(())
}

fn fairy_ring(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) {
    let caps = [colour::RED, colour::LAVENDER, colour::MAGENTA];
    let ring = [
        (4, 0),
        (7, 1),
        (8, 4),
        (7, 7),
        (4, 8),
        (1, 7),
        (0, 4),
        (1, 1),
    ];
    for (k, (i, j)) in ring.into_iter().enumerate() {
        let (px, pz) = (x + i * STUD, z + j * STUD);
        let g = column_top(wg, px, pz);
        b.put("round_brick_1x1", px, g, pz, 0, colour::WHITE);
        b.put(
            "dome_2x2",
            px - if i > 4 { 0 } else { STUD },
            g + COURSE,
            pz - if j > 4 { 0 } else { STUD },
            0,
            caps[((h >> (k * 2)) % 3) as usize],
        );
    }
    let g = column_top(wg, x + 4 * STUD, z + 4 * STUD);
    b.put(
        "crystal_1x1",
        x + 4 * STUD,
        g,
        z + 4 * STUD,
        0,
        colour::CRYSTAL_PINK,
    );
}

fn reef(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) {
    let colours = [
        colour::CORAL,
        colour::PINK,
        colour::MAGENTA,
        colour::ORANGE,
        colour::YELLOW,
        colour::PURPLE,
        colour::LAVENDER,
    ];
    let mut taken: Vec<(i64, i64)> = Vec::new();
    for k in 0..18 {
        let f = hash2(h, k, 2);
        let (i, j) = ((f % 11) as i64, ((f >> 8) % 11) as i64);
        let kind = (f >> 16) % 5;
        let size = if matches!(kind, 0 | 1) {
            (2, if kind == 0 { 1 } else { 2 })
        } else {
            (1, 1)
        };
        let cells: Vec<(i64, i64)> = (0..size.1)
            .flat_map(|dj| (0..size.0).map(move |di| (i + di, j + dj)))
            .collect();
        if cells.iter().any(|c| taken.contains(c)) {
            continue;
        }
        taken.extend(&cells);
        let (px, pz) = (x + i * STUD, z + j * STUD);
        let g = cells
            .iter()
            .map(|&(a, c)| column_top(wg, x + a * STUD, z + c * STUD))
            .max()
            .expect("cells");
        let c = colours[((f >> 24) % colours.len() as u64) as usize];
        match kind {
            0 => b.put("coral_fan", px, g, pz, 0, c),
            1 => b.put("dome_2x2", px, g, pz, 0, c),
            2 => {
                for n in 0..1 + (f >> 32) as i64 % 3 {
                    b.put("round_brick_1x1", px, g + n * COURSE, pz, 0, c);
                }
            }
            _ => b.put(
                "seaweed",
                px,
                g,
                pz,
                0,
                if f >> 40 & 1 == 0 {
                    colour::GREEN
                } else {
                    colour::SAND_GREEN
                },
            ),
        }
    }
}

fn weeds(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) {
    let mut seen = Vec::new();
    for k in 0..9 {
        let f = hash2(h, k, 3);
        let (i, j) = ((f % 9) as i64, ((f >> 8) % 9) as i64);
        if seen.contains(&(i, j)) {
            continue;
        }
        seen.push((i, j));
        let (px, pz) = (x + i * STUD, z + j * STUD);
        let c = [colour::GREEN, colour::DARK_GREEN, colour::SAND_GREEN][((f >> 16) % 3) as usize];
        b.put("seaweed", px, column_top(wg, px, pz), pz, 0, c);
    }
}

/// A treasure chest: gold bars and coins on a reddish brown box.
fn chest(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64)) -> Option<()> {
    let g = flat(wg, x, z, 4, 2, PLATE)?;
    treasure(b, x, g, z);
    Some(())
}

/// A chest at (x, y, z), 4 × 2 studs.
pub fn treasure(b: &mut Build, x: i64, y: i64, z: i64) {
    b.put("brick_2x4", x, y, z, 1, colour::PLANKS_DARK);
    b.put("plate_2x4", x, y + COURSE, z, 1, colour::GOLD);
    b.put("gold_bar", x, y + COURSE + PLATE, z, 0, colour::GOLD);
    b.put("gold_bar", x + STUD, y + COURSE + PLATE, z, 0, colour::GOLD);
    b.put("coin", x + 2 * STUD, y + COURSE + PLATE, z, 0, colour::GOLD);
    b.put(
        "coin",
        x + 3 * STUD,
        y + COURSE + PLATE,
        z + STUD,
        0,
        colour::GOLD,
    );
}

/// A shipwreck on the sea floor: a hull six studs wide and sixteen long,
/// its mast snapped, a chest in the hold.
fn wreck(wg: &WorldGen, b: &mut Build, (x, z): (i64, i64), h: u64) -> Option<()> {
    let (w, l) = (6, 16);
    let g = flat(wg, x, z, w, l, COURSE)?;
    let turned = h >> 40 & 1 == 1;
    // Lay it out along z, or along x if turned.
    let at = |i: i64, j: i64| {
        if turned {
            (x + j * STUD, z + i * STUD)
        } else {
            (x + i * STUD, z + j * STUD)
        }
    };
    let fill = |b: &mut Build, i: i64, y: i64, j: i64, wi: i64, lj: i64, c: Colour| {
        let (px, pz) = at(i, j);
        let (ww, ll) = if turned { (lj, wi) } else { (wi, lj) };
        b.fill((px, y, pz), (ww, ll), false, c);
    };
    if turned && flat(wg, x, z, l, w, COURSE).is_none() {
        return None;
    }
    let g = if turned {
        flat(wg, x, z, l, w, COURSE)?
    } else {
        g
    };
    fill(b, 0, g, 0, w, l, colour::PLANKS_DARK);
    for k in 1..3 {
        let y = g + k * COURSE;
        fill(b, 0, y, 0, 1, l, colour::PLANKS);
        // The far side is broken off halfway.
        fill(
            b,
            w - 1,
            y,
            0,
            1,
            if k == 1 { l } else { l / 2 },
            colour::PLANKS,
        );
        fill(b, 1, y, 0, w - 2, 1, colour::PLANKS);
        if k == 1 {
            fill(b, 1, y, l - 1, w - 2, 1, colour::PLANKS);
        }
    }
    let (mx, mz) = at(2, 6);
    for k in 1..4 {
        b.put(
            "round_brick_2x2",
            mx,
            g + k * COURSE,
            mz,
            0,
            colour::DARK_TAN,
        );
    }
    let (cx, cz) = at(1, 10);
    if turned {
        b.put("brick_2x4", cx, g + COURSE, cz, 0, colour::PLANKS_DARK);
        b.put("plate_2x4", cx, g + 2 * COURSE, cz, 0, colour::GOLD);
        b.put("coin", cx, g + 2 * COURSE + PLATE, cz, 0, colour::GOLD);
        b.put(
            "coin",
            cx + STUD,
            g + 2 * COURSE + PLATE,
            cz + 2 * STUD,
            0,
            colour::GOLD,
        );
    } else {
        treasure(b, cx, g + COURSE, cz);
    }
    Some(())
}
