//! What's in the rooms: tables and beds, barrels and shelves, hearths, and
//! here and there a chest. Each is put only where there's room for all of
//! it, on floors at `y`.

use super::look::Look;
use super::works::Works;
use super::*;

type At = (i64, i64, i64);

/// A table, `long` studs along x and two deep, with cups on it.
pub fn table(b: &mut Works, (x, y, z): At, long: i64, h: u64) -> bool {
    if !b.all_free((x, y, z), (long, 3 * COURSE, 2)) {
        return false;
    }
    for i in [0, long - 1] {
        b.put("brick_1x2", (x + i, y, z), 0, colour::PLANKS_DARK);
    }
    let top = Mask::of((x, z), (long, 2), |_, _| true);
    b.lay(&top, y + COURSE, (Of::Plate, false), |_, _| {
        Some(colour::PLANKS)
    });
    // (Over the joints in it.)
    b.lay(&top, y + COURSE + PLATE, (Of::Plate, true), |_, _| {
        Some(colour::PLANKS)
    });
    let up = y + COURSE + 2 * PLATE;
    for i in 0..long {
        match rnd(h, i as u64) % 5 {
            0 => {
                b.put("round_plate_1x1", (x + i, up, z), 0, colour::GOLD);
            }
            1 => {
                b.put(
                    "round_plate_1x1",
                    (x + i, up, z + 1),
                    0,
                    colour::REDDISH_BROWN,
                );
            }
            _ => {}
        }
    }
    if long >= 4 && chance(h, 90, 60) {
        b.try_put(
            TORCH,
            (x + long / 2, up, z + (h % 2) as i64),
            0,
            colour::FLAME,
        );
    }
    true
}

/// A bench along x.
pub fn bench(b: &mut Works, (x, y, z): At, long: i64) {
    let m = Mask::of((x, z), (long, 1), |_, _| true);
    if b.all_free((x, y, z), (long, 2 * COURSE, 1)) {
        b.lay(&m, y, (Of::Brick, false), |_, _| {
            Some(colour::REDDISH_BROWN)
        });
    }
}

/// A bed, its head to high z, or low.
pub fn bed(b: &mut Works, at: At, down: bool, c: Colour) -> bool {
    b.all_free(at, (2, 3 * COURSE, 6)) && b.put("bed_2x6", at, if down { 2 } else { 0 }, c)
}

pub fn barrel(b: &mut Works, (x, y, z): At, h: u64) {
    if !b.all_free((x, y, z), (2, 3 * COURSE, 2)) {
        return;
    }
    let c = pick(
        h,
        1,
        &[colour::REDDISH_BROWN, colour::BROWN, colour::PLANKS_DARK],
    );
    for k in 0..1 + (h % 2) as i64 {
        b.put("round_brick_2x2", (x, y + k * (COURSE + PLATE), z), 0, c);
        let lid = (x, y + k * (COURSE + PLATE) + COURSE, z);
        b.put("round_plate_2x2", lid, 0, colour::DARK_GREY);
    }
}

/// A crate, or a sack on another.
pub fn crates(b: &mut Works, (x, y, z): At, h: u64) {
    if !b.all_free((x, y, z), (2, 3 * COURSE, 2)) {
        return;
    }
    let c = pick(
        h,
        2,
        &[colour::PLANKS, colour::PLANKS, colour::TAN, colour::CREAM],
    );
    for k in 0..1 + (h >> 8) as i64 % 3 {
        b.put("brick_2x2", (x, y + k * COURSE, z), 0, c);
    }
}

/// Shelves four studs wide, their back to high z, or to low if `turned`.
pub fn shelves(b: &mut Works, (x, y, z): At, h: u64) {
    if !b.all_free((x, y, z), (4, 5 * COURSE, 1)) {
        return;
    }
    let board = |b: &mut Works, up: i64| {
        b.put("plate_1x4", (x, y + up, z), 1, colour::PLANKS_DARK);
    };
    board(b, 0);
    for s in 0..3 {
        for i in 0..4 {
            let c = pick(
                h,
                10 + (s * 4 + i) as u64,
                &[
                    colour::DARK_RED,
                    colour::DARK_BLUE,
                    colour::DARK_GREEN,
                    colour::TAN,
                    colour::REDDISH_BROWN,
                ],
            );
            let up = PLATE + s * (COURSE + PLATE);
            b.put("brick_1x1", (x + i, y + up, z), 0, c);
        }
        board(b, (s + 1) * (COURSE + PLATE));
    }
}

/// A fire on stones, four studs by two.
pub fn hearth(b: &mut Works, (x, y, z): At) {
    if !b.all_free((x, y, z), (4, 4 * COURSE, 2)) {
        return;
    }
    b.put("brick_2x4", (x, y, z), 1, colour::DARK_GREY);
    b.put("plate_2x2", (x + 1, y + COURSE, z), 0, colour::MAGMA);
    for (i, j) in [(1, 0), (2, 1)] {
        b.put(
            "cone_1x1",
            (x + i, y + COURSE + PLATE, z + j),
            0,
            colour::FLAME,
        );
    }
    for i in [0, 3] {
        b.put("brick_1x2", (x + i, y + COURSE, z), 0, colour::DARK_GREY);
    }
}

/// A chest of gold and coins.
pub fn chest(b: &mut Works, (x, y, z): At) -> bool {
    let room = b.all_free((x, y, z), (4, 3 * COURSE, 2));
    if room {
        b.with(|b| treasure(b, x * STUD, y, z * STUD));
    }
    room
}

/// A few coins lying about.
pub fn coins(b: &mut Works, (x, y, z): At, (w, d): (i64, i64), h: u64) {
    for k in 0..4 {
        let at = (x + range(h, 2 * k, 0, w), y, z + range(h, 2 * k + 1, 0, d));
        b.try_put("coin", at, 0, colour::GOLD);
    }
}

/// A high seat on a dais, six studs by four, looking to low z.
pub fn throne(b: &mut Works, (x, y, z): At, look: &Look) {
    if !b.all_free((x, y, z), (6, 5 * COURSE, 4)) {
        return;
    }
    let dais = Mask::of((x, z), (6, 4), |_, _| true);
    b.courses(&dais, y, 1, look.paving);
    let y = y + COURSE;
    b.put("seat_2x2", (x + 2, y, z + 1), 0, look.banner);
    b.put("brick_1x4", (x + 1, y, z + 3), 1, colour::GOLD);
    b.put("brick_1x2", (x + 2, y + COURSE, z + 3), 1, look.banner);
    b.put("brick_1x2", (x + 2, y + 2 * COURSE, z + 3), 1, look.banner);
    b.put("cone_1x1", (x + 2, y + 3 * COURSE, z + 3), 0, colour::GOLD);
    b.put("cone_1x1", (x + 3, y + 3 * COURSE, z + 3), 0, colour::GOLD);
    for i in [0, 5] {
        b.put(TORCH, (x + i, y, z + 3), 0, colour::FLAME);
    }
}

/// Spears and shields on a stand along x.
pub fn rack(b: &mut Works, (x, y, z): At, look: &Look) {
    if !b.all_free((x, y, z), (4, 4 * COURSE, 1)) {
        return;
    }
    b.put("brick_1x4", (x, y, z), 1, colour::PLANKS_DARK);
    for i in [0, 3] {
        b.put("round_brick_1x1", (x + i, y + COURSE, z), 0, colour::PLANKS);
        b.put(
            "round_brick_1x1",
            (x + i, y + 2 * COURSE, z),
            0,
            colour::PLANKS,
        );
        b.put("cone_1x1", (x + i, y + 3 * COURSE, z), 0, colour::METAL);
    }
    b.put("brick_1x2", (x + 1, y + COURSE, z), 1, look.banner);
    b.put("brick_1x2", (x + 1, y + 2 * COURSE, z), 1, look.second);
}

/// A torch on the wall that's to `side` of (x, z) (see `mask::SIDES`).
pub fn sconce(b: &mut Works, (x, y, z): At, side: usize) {
    // (It leans out from what's towards its own low z.)
    let yaw = [0, 2, 1, 3][side];
    b.try_put(TORCH_ON_WALL, (x, y, z), yaw, colour::FLAME);
}
