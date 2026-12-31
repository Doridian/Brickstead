//! The buildings in a castle's wards. Each is built with its front to low
//! z on a place of its own.

use super::furnish::*;
use super::look::Look;
use super::mask::Mask;
use super::tower::{HEAD, STAIR_HEAD};
use super::works::{Of, Works};
use super::*;
use crate::harbour::Frame;

/// Four walls and what's in them.
struct Shell {
    at: (i64, i64),
    size: (i64, i64),
    /// Its walls' courses.
    up: i64,
    /// Where along its front a door is: a real one, four studs wide.
    door: Option<i64>,
    /// How many studs apart windows are, and how many courses high.
    windows: (i64, i64),
    pane: Colour,
}

/// How a wall's built.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wall {
    Stone,
    /// Timbers with plaster between, on a course of stone.
    Timber,
    Planks,
}

impl Wall {
    fn of(self, look: &Look, corner: bool, post: bool, k: i64, last: bool) -> Colour {
        match self {
            Self::Stone if corner => look.trim,
            Self::Stone => look.stone,
            Self::Timber if k == 0 => look.stone,
            Self::Timber if corner || post || last => look.timber,
            Self::Timber => look.plaster,
            Self::Planks if corner || last => look.timber,
            Self::Planks => colour::PLANKS,
        }
    }
}

impl Shell {
    /// Lay its floor and put its walls up from `y`; returns where they end.
    fn build(&self, b: &mut Works, y: i64, wall: Wall, floor: Option<Colour>, look: &Look) -> i64 {
        let ((x, z), (w, d)) = (self.at, self.size);
        let all = Mask::of((x, z), (w, d), |_, _| true);
        if let Some(c) = floor {
            b.lay(&all.shrunk(1), y, (Of::Plate, false), |_, _| Some(c));
        }
        if let Some(a) = self.door {
            b.put("door_1x4x6", (x + a, y, z), 0, look.timber);
            // (Room to come in.)
            b.keep((x + a, y + PLATE, z + 1), (4, HEAD * COURSE, 2));
            // (And, at its hinge, for the door to swing in.)
            b.keep((x + a, y + PLATE, z + 3), (1, HEAD * COURSE, 1));
        }
        let (every, high) = self.windows;
        if every > 0 {
            for (long, side) in [(w, 0), (w, 1), (d, 2), (d, 3)] {
                let n = (long - 4) / every;
                let from = (long - (n - 1).max(0) * every - 2) / 2;
                for k in 0..n.max(1) {
                    let a = from + k * every;
                    let (at, yaw, size) = match side {
                        0 => ((x + a, z), 0, (2, 1)),
                        1 => ((x + a, z + d - 1), 0, (2, 1)),
                        2 => ((x, z + a), 1, (1, 2)),
                        _ => ((x + w - 1, z + a), 1, (1, 2)),
                    };
                    let at = (at.0, y + 2 * COURSE, at.1);
                    if !b.all_free(at, (size.0, high * COURSE, size.1)) {
                        continue;
                    }
                    if self.pane == colour::GLASS {
                        b.put(&format!("window_1x2x{high}"), at, yaw, look.timber);
                    } else {
                        for k in 0..high {
                            let at = (at.0, at.1 + k * COURSE, at.2);
                            b.put("brick_1x2", at, yaw ^ 1, self.pane);
                        }
                    }
                }
            }
        }
        let ring = all.ring(1);
        for k in 0..self.up {
            b.lay(&ring, y + k * COURSE, (Of::Brick, k % 2 == 1), |i, j| {
                let ends = |a: i64, n: i64| a == 0 || a == n - 1;
                let (i, j) = (i - x, j - z);
                let corner = ends(i, w) && ends(j, d);
                let post = i % 4 == 0 && ends(j, d) || j % 4 == 0 && ends(i, w);
                Some(wall.of(look, corner, post, k, k + 1 == self.up))
            });
        }
        y + self.up * COURSE
    }
}

/// A pitched roof along x, with a chimney if it's said where.
fn gable(
    b: &mut Works,
    (at, size): ((i64, i64), (i64, i64)),
    y: i64,
    (roof, wall): (Colour, Colour),
    chimney: Option<i64>,
) {
    b.with(|b| gable_roof(b, (at.0 * STUD, y, at.1 * STUD), size, roof, wall));
    let up = y + (size.1 - 2) / 2 * COURSE + PLATE;
    if let Some(x) = chimney {
        for k in 0..2 {
            let at = (at.0 + x, up + k * COURSE, at.1 + size.1 / 2 - 1);
            b.put("brick_2x2", at, 0, colour::DARK_GREY);
        }
    }
}

/// The great hall: long tables before a high seat, windows all along.
pub fn hall(b: &mut Works, look: &Look, h: u64) {
    let size = (b.w, b.d);
    let shell = Shell {
        at: (0, 0),
        size,
        up: 9,
        door: Some(b.w / 2 - 2),
        windows: (5, 3),
        pane: colour::GLASS,
    };
    let y = shell.build(b, 0, Wall::Stone, Some(colour::PLANKS), look);
    gable(b, ((0, 0), size), y, (look.roof, look.stone), Some(3));
    let y = PLATE;
    let (w, d) = size;
    throne(b, (w / 2 - 3, y, d - 5), look);
    for (x, long) in [(3, w / 2 - 8), (w / 2 + 5, w / 2 - 8)] {
        for z in [4, 9] {
            if table(b, (x, y, z), long, rnd(h, (x + z) as u64)) {
                bench(b, (x, y, z - 1), long);
                bench(b, (x, y, z + 2), long);
            }
        }
    }
    hearth(b, (1, y, d - 3));
    for (x, z, side) in [(1, 2, 2), (w - 2, 2, 3), (1, d - 6, 2), (w - 2, d - 6, 3)] {
        sconce(b, (x, 5 * COURSE, z), side);
    }
}

/// A chapel, its gable to the front with a little belfry on it.
pub fn chapel(b: &mut Works, look: &Look, h: u64) {
    let (wide, long) = (b.w, b.d);
    // Built along x, the way its roof goes, and turned.
    let mut n = b.apart((long, wide));
    let y = 7 * COURSE;
    let door = (0, 0, wide / 2 - 2);
    n.put("door_1x4x6", door, 1, look.timber);
    n.keep((1, PLATE, wide / 2 - 2), (2, HEAD * COURSE, 4));
    let pane = pick(
        h,
        5,
        &[colour::BLUE_GLASS, colour::TEAL_GLASS, colour::BLUE_GLASS],
    );
    let shell = Shell {
        at: (0, 0),
        size: (long, wide),
        up: 7,
        door: None,
        windows: (4, 4),
        pane,
    };
    shell.build(&mut n, 0, Wall::Stone, Some(look.paving), look);
    gable(
        &mut n,
        ((0, 0), (long, wide)),
        y,
        (look.roof, look.stone),
        None,
    );
    // The belfry, astride the ridge over the door.
    let (x, z, y) = (1, wide / 2 - 1, y + (wide - 2) / 2 * COURSE + PLATE);
    n.put("brick_2x2", (x, y, z), 0, look.stone);
    n.put("round_brick_2x2", (x, y + COURSE, z), 0, colour::GOLD);
    n.put("plate_2x2", (x, y + 2 * COURSE, z), 0, look.trim);
    n.put("cone_2x2", (x, y + 2 * COURSE + PLATE, z), 0, look.roof);
    // Pews either side of the aisle, and an altar.
    let y = PLATE;
    for x in (4..long - 8).step_by(3) {
        for z in [1, wide / 2 + 1] {
            let m = Mask::of((x, z), (1, wide / 2 - 2), |_, _| true);
            n.lay(&m, y, (Of::Brick, false), |_, _| Some(colour::PLANKS_DARK));
        }
    }
    let altar = (long - 4, y, wide / 2 - 2);
    n.put("brick_2x4", altar, 0, colour::WHITE);
    n.put(
        "tile_2x2",
        (altar.0, y + COURSE, altar.2 + 1),
        0,
        look.banner,
    );
    for z in [altar.2, altar.2 + 3] {
        n.put(TORCH, (altar.0, y + COURSE, z), 0, colour::FLAME);
    }
    for z in [2, wide - 3] {
        n.put("round_brick_1x1", (long - 2, y, z), 0, colour::GOLD);
    }
    if chance(h, 6, 35) {
        coins(&mut n, (long - 6, y, 1), (4, 3), h);
    }
    let turned = Frame {
        x: 0,
        z: 0,
        w: long,
        d: wide,
        turn: 3,
    };
    b.adopt(n, turned, 0);
}

/// Beds in rows, and what the guards have at hand.
pub fn barracks(b: &mut Works, look: &Look, h: u64) {
    let size = (b.w, b.d);
    let shell = Shell {
        at: (0, 0),
        size,
        up: 6,
        door: Some(b.w / 2 - 2),
        windows: (4, 2),
        pane: colour::GLASS,
    };
    let y = shell.build(b, 0, Wall::Stone, Some(colour::PLANKS), look);
    gable(
        b,
        ((0, 0), size),
        y,
        (look.thatch, look.stone),
        Some(b.w - 5),
    );
    let y = PLATE;
    let (w, d) = size;
    rack(b, (w / 2 - 2, y, d - 2), look);
    let mut x = 1;
    while x + 2 < w {
        bed(b, (x, y, d - 7), false, look.banner);
        x += 3;
    }
    table(b, (2, y, 1), 4, h);
    barrel(b, (w - 3, y, 1), h);
    sconce(b, (1, 4 * COURSE, d / 2 - 1), 2);
    sconce(b, (w - 2, 4 * COURSE, d / 2 - 1), 3);
}

/// Stalls open to the front, a rack of hay in each.
pub fn stables(b: &mut Works, look: &Look, h: u64) {
    let (w, d) = (b.w, b.d);
    let all = Mask::of((0, 0), (w, d), |_, _| true);
    // Posts along the front, five studs apart, and walls on the rest.
    let ring = Mask::of((0, 0), (w, d), |x, z| z > 0 || x % 5 == 0 || x == w - 1).ring(1);
    let ring = Mask::of((0, 0), (w, d), |x, z| {
        ring.has(x, z) && (x == 0 || x == w - 1 || z == d - 1 || z == 0 && x % 5 == 0)
    });
    for k in 0..5 {
        b.lay(&ring, k * COURSE, (Of::Brick, k % 2 == 1), |x, z| {
            let post = z == 0 || (x == 0 || x == w - 1) && z == d - 1;
            let c = if k == 0 { look.stone } else { colour::PLANKS };
            Some(if post { look.timber } else { c })
        });
    }
    let front = Mask::of((0, 0), (w, 1), |_, _| true);
    // (Beams from post to post: two, their joints over different ones.)
    let y = 5 * COURSE;
    for x in (0..w - 1).step_by(5) {
        let long = if x + 5 < w - 1 { 6 } else { w - x };
        let m = Mask::of(
            (x + (x > 0) as i64, 0),
            (long - (x > 0) as i64, 1),
            |_, _| true,
        );
        b.lay(&m, y, (Of::Plate, false), |_, _| Some(look.timber));
    }
    b.lay(&front, y + PLATE, (Of::Plate, true), |_, _| {
        Some(look.timber)
    });
    b.lay(&front, y + 2 * PLATE, (Of::Plate, false), |_, _| {
        Some(look.timber)
    });
    b.lay(&all.ring(1), y, (Of::Brick, true), |_, _| Some(look.timber));
    gable(
        b,
        ((0, 0), (w, d)),
        y + COURSE,
        (look.thatch, colour::PLANKS),
        None,
    );
    for x in (5..w - 1).step_by(5) {
        let m = Mask::of((x, 2), (1, d - 3), |_, _| true);
        for k in 0..2 {
            b.lay(&m, k * COURSE, (Of::Brick, k == 1), |_, _| {
                Some(colour::PLANKS_DARK)
            });
        }
    }
    for x in (1..w - 4).step_by(5) {
        let hx = rnd(h, x as u64);
        if chance(hx, 1, 70) {
            b.try_put("brick_2x4", (x, 0, d - 3), 1, colour::YELLOW);
            if chance(hx, 2, 50) {
                b.try_put("brick_2x2", (x + 1, COURSE, d - 3), 0, colour::YELLOW);
            }
        } else {
            // A trough.
            b.try_put("brick_2x4", (x, 0, d - 3), 1, look.timber);
            b.try_put("tile_2x4", (x, COURSE, d - 3), 1, colour::BLUE);
        }
    }
}

/// A forge under a roof on posts, with a wall behind it.
pub fn smithy(b: &mut Works, look: &Look, h: u64) {
    let (w, d) = (b.w, b.d);
    let shed = Mask::of((0, 0), (w, d), |x, z| {
        z == d - 1 || x == w - 1 || z == 0 && (x == 0 || x == w / 2) || x == 0 && z > d / 2
    });
    let paved = Mask::of((1, 1), (w - 2, d - 2), |_, _| true);
    b.lay(&paved, 0, (Of::Plate, false), |_, _| {
        Some(colour::DARK_GREY)
    });
    for k in 0..5 {
        b.lay(&shed, k * COURSE, (Of::Brick, k % 2 == 1), |x, z| {
            Some(if z == 0 && x < w - 1 {
                look.timber
            } else {
                look.stone
            })
        });
    }
    let rim = Mask::of((0, 0), (w, d), |_, _| true).ring(1);
    let y = 5 * COURSE;
    b.lay(&rim, y, (Of::Brick, true), |_, _| Some(look.timber));
    gable(
        b,
        ((0, 0), (w, d)),
        y + COURSE,
        (look.thatch, look.stone),
        Some(w - 4),
    );
    let y = PLATE;
    hearth(b, (w - 6, y, d - 3));
    // The anvil on its block, a trough, tools and iron.
    b.put("round_brick_2x2", (w / 2 - 1, y, 4), 0, colour::PLANKS_DARK);
    b.put("brick_1x2", (w / 2 - 1, y + COURSE, 4), 1, colour::METAL);
    b.put("tile_1x2", (w / 2 - 1, y + 2 * COURSE, 4), 1, colour::METAL);
    barrel(b, (w - 3, y, 2), h);
    rack(b, (2, y, d - 2), look);
    crates(b, (1, y, d - 5), h);
}

/// Barrels, crates and sacks up to the roof.
pub fn store(b: &mut Works, look: &Look, h: u64) {
    let size = (b.w, b.d);
    let shell = Shell {
        at: (0, 0),
        size,
        up: 6,
        door: Some(b.w / 2 - 2),
        windows: (0, 0),
        pane: colour::GLASS,
    };
    let wall = pick(h, 1, &[Wall::Planks, Wall::Stone]);
    let y = shell.build(b, 0, wall, Some(colour::PLANKS_DARK), look);
    let gables = if wall == Wall::Stone {
        look.stone
    } else {
        colour::PLANKS
    };
    gable(b, ((0, 0), size), y, (look.thatch, gables), None);
    let y = PLATE;
    let (w, d) = size;
    if chance(h, 2, 25) {
        chest(b, (w / 2 - 2, y, d - 3));
    }
    for (x, z) in [
        (1, d - 3),
        (3, d - 3),
        (w - 3, d - 3),
        (w - 5, d - 3),
        (1, d - 5),
        (w - 3, d - 5),
        (1, 1),
        (w - 3, 1),
    ] {
        let hx = rnd(h, (x * 16 + z) as u64);
        if chance(hx, 3, 55) {
            barrel(b, (x, y, z), hx);
        } else {
            crates(b, (x, y, z), hx);
        }
    }
    sconce(b, (1, 4 * COURSE, d / 2 - 1), 2);
}

/// An oven, a long table and what's to be cooked.
pub fn kitchen(b: &mut Works, look: &Look, h: u64) {
    let size = (b.w, b.d);
    let shell = Shell {
        at: (0, 0),
        size,
        up: 6,
        door: Some(b.w / 2 - 2),
        windows: (4, 2),
        pane: colour::GLASS,
    };
    let y = shell.build(b, 0, Wall::Timber, Some(look.paving), look);
    gable(b, ((0, 0), size), y, (look.thatch, look.plaster), Some(2));
    let y = PLATE;
    let (w, d) = size;
    hearth(b, (1, y, d - 3));
    table(b, (w / 2 - 2, y, d / 2 - 1), 4, h);
    shelves(b, (w - 5, y, d - 2), h);
    barrel(b, (w - 3, y, 1), h);
    crates(b, (1, y, 1), h >> 3);
}

/// Where somebody lives; some with a room upstairs.
pub fn house(b: &mut Works, look: &Look, h: u64) {
    let (w, d) = (b.w, b.d);
    let two = w >= 10 && d >= 10 && chance(h, 2, 60);
    let wall = pick(
        h,
        3,
        &[Wall::Timber, Wall::Timber, Wall::Stone, Wall::Planks],
    );
    let shell = |up, door| Shell {
        at: (0, 0),
        size: (w, d),
        up,
        door,
        windows: (4, 2),
        pane: colour::GLASS,
    };
    if two {
        // Steep ones along the back, a stud for each course.
        for k in 0..6 {
            let step = Mask::of((1 + k, d - 3), (6 - k, 2), |_, _| true);
            b.courses(&step, k * COURSE, 1, colour::PLANKS_DARK);
        }
        for k in 0..6 {
            b.keep(
                (1 + k, (k + 1) * COURSE, d - 3),
                (1, STAIR_HEAD * COURSE, 2),
            );
        }
        b.keep((7, 7 * COURSE, d - 3), (2, HEAD * COURSE, 2));
    }
    let mut y = shell(6, Some(w / 2 - 2)).build(b, 0, wall, Some(colour::PLANKS), look);
    if two {
        let all = Mask::of((0, 0), (w, d), |_, _| true);
        b.floor(&all, y, look.timber, |_, _| colour::PLANKS);
        y += COURSE;
        let upper = if wall == Wall::Stone {
            Wall::Timber
        } else {
            wall
        };
        y = shell(5, None).build(b, y, upper, None, look);
    }
    let gables = match (wall, two) {
        (Wall::Stone, false) => look.stone,
        (Wall::Planks, _) => colour::PLANKS,
        _ => look.plaster,
    };
    let roof = pick(h, 4, &[look.thatch, look.thatch, look.roof]);
    gable(b, ((0, 0), (w, d)), y, (roof, gables), Some(w - 4));
    let cover = pick(
        h,
        5,
        &[colour::RED, colour::DARK_BLUE, colour::GREEN, colour::TAN],
    );
    let up = if two { 7 * COURSE } else { PLATE };
    if two {
        bed(b, (1, up, 1), true, cover);
        bed(b, (w - 3, up, 1), true, cover);
        shelves(b, (w / 2 - 2, up, 1), h);
        if chance(h, 7, 12) {
            chest(b, (3, up, 4));
        }
    } else {
        bed(b, (1, up, d - 7), false, cover);
        shelves(b, (4, up, d - 2), h);
    }
    table(b, (w - 5, PLATE, d / 2), 3, h);
    hearth(b, (w - 5, PLATE, 1));
    barrel(b, (1, PLATE, 1), h);
}
