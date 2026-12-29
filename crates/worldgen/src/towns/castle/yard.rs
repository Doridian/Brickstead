//! What stands in the open in a castle's wards.

use super::furnish::{barrel, crates};
use super::look::Look;
use super::mask::Mask;
use super::works::{Of, Works};
use super::*;

/// A well under a little roof.
pub fn well(b: &mut Works, look: &Look) {
    let all = Mask::of((1, 1), (4, 4), |_, _| true);
    b.courses(&all.ring(1), 0, 2, look.stone);
    b.with(|b| b.fill((2 * STUD, 0, 2 * STUD), (2, 2), false, colour::WATER));
    for z in [1, 4] {
        for k in 2..6 {
            b.put("round_brick_1x1", (2, k * COURSE, z), 0, look.timber);
        }
    }
    // (Beams across it for the roof to rest on.)
    b.put("brick_1x4", (2, 6 * COURSE, 1), 0, look.timber);
    b.put("brick_1x4", (3, 6 * COURSE, 1), 0, look.timber);
    b.put("plate_2x4", (2, 7 * COURSE, 1), 0, look.timber);
    let y = 7 * COURSE + PLATE;
    for z in [1, 3] {
        b.put("slope_2x2", (3, y, z), 1, look.thatch);
        b.put("slope_2x2", (1, y, z), 3, look.thatch);
    }
    b.put("plate_2x4", (2, y + COURSE, 1), 0, look.thatch);
}

/// A market stall: a counter with goods, under stripes.
pub fn stall(b: &mut Works, look: &Look, h: u64) {
    let c = pick(
        h,
        1,
        &[
            look.banner,
            colour::RED,
            colour::BLUE,
            colour::GREEN,
            colour::ORANGE,
        ],
    );
    for (x, z) in [(0, 1), (5, 1), (0, 4), (5, 4)] {
        for k in 0..5 {
            b.put("round_brick_1x1", (x, k * COURSE, z), 0, look.timber);
        }
    }
    for x in 1..5 {
        b.put("brick_1x1", (x, 0, 1), 0, colour::PLANKS);
    }
    let goods = [
        colour::RED,
        colour::ORANGE,
        colour::GREEN,
        colour::TAN,
        colour::YELLOW,
        colour::GOLD,
    ];
    b.put("plate_1x4", (1, COURSE, 1), 1, colour::PLANKS_DARK);
    for x in 1..5 {
        let name = pick(h, 20 + x as u64, &["round_plate_1x1", "round_brick_1x1"]);
        let c = pick(h, 10 + x as u64, &goods);
        b.put(name, (x, COURSE + PLATE, 1), 0, c);
    }
    let y = 5 * COURSE;
    for z in [1, 4] {
        b.put("plate_1x6", (0, y, z), 1, look.timber);
    }
    for x in 0..6 {
        let c = if x % 2 == 0 { c } else { colour::WHITE };
        b.put("plate_1x4", (x, y + PLATE, 1), 0, c);
        b.put("slope_small_1x1", (x, y + 2 * PLATE, 1), 2, c);
    }
    crates(b, (1, 0, 3), h);
}

/// Beds of flowers and herbs in a hedge.
pub fn garden(b: &mut Works, look: &Look, h: u64) {
    let (w, d) = (b.w, b.d);
    let gate = (w / 2 - 1)..(w / 2 + 1);
    let hedge = Mask::of((0, 0), (w, d), |x, z| z > 0 || !gate.contains(&x));
    let hedge = Mask::of((0, 0), (w, d), |x, z| {
        hedge.has(x, z) && (x == 0 || z == 0 || x == w - 1 || z == d - 1)
    });
    b.lay(&hedge, 0, (Of::Brick, false), |_, _| Some(look.leaves));
    for (k, (x, z)) in [(2, 2), (w - 6, 2), (2, d - 5), (w - 6, d - 5)]
        .into_iter()
        .enumerate()
    {
        let hk = rnd(h, k as u64);
        let bed = Mask::of((x, z), (4, 3), |_, _| true);
        b.lay(&bed, 0, (Of::Plate, false), |_, _| Some(colour::SOIL));
        let (name, c) = pick(
            hk,
            1,
            &[
                ("flower", colour::RED),
                ("tulip", colour::YELLOW),
                ("flower_tall", colour::LAVENDER),
                ("plant", colour::GREEN),
                ("tulip", colour::PINK),
                ("fern", colour::LEAF),
            ],
        );
        for (x, z) in bed.iter() {
            if (x + z) % 2 == 0 {
                b.try_put(name, (x, PLATE, z), 0, c);
            }
        }
    }
}

/// Where the guards practise: posts to hit and butts to shoot at, in a
/// fence.
pub fn training(b: &mut Works, look: &Look) {
    let (w, d) = (b.w, b.d);
    for x in (0..w).step_by(4) {
        b.put("fence_1x4", (x, 0, d - 1), 0, look.timber);
        if x != w / 2 - 4 && x != w / 2 {
            b.put("fence_1x4", (x, 0, 0), 0, look.timber);
        }
    }
    for z in [1, 5] {
        for x in [0, w - 1] {
            b.put("fence_1x4", (x, 0, z), 1, look.timber);
        }
    }
    let ground = Mask::of((1, 1), (w - 2, d - 2), |_, _| true);
    let dummies = [(3, 3), (3, 7), (6, 5)];
    // Butts of straw, with rings on.
    for z in [2, 6] {
        let butt = Mask::of((w - 4, z), (1, 3), |_, _| true);
        for k in 0..3 {
            b.lay(&butt, k * COURSE, (Of::Brick, false), |_, j| {
                let ring = if k == 1 && j == z + 1 {
                    colour::RED
                } else {
                    colour::WHITE
                };
                Some(ring)
            });
        }
    }
    for (x, z) in dummies {
        b.put("round_brick_1x1", (x, 0, z), 0, look.timber);
        b.put("brick_1x3", (x, COURSE, z - 1), 0, colour::YELLOW);
        b.put("round_brick_1x1", (x, 2 * COURSE, z), 0, colour::TAN);
        b.put("cone_1x1", (x, 3 * COURSE, z), 0, colour::METAL);
    }
    b.lay(&ground, 0, (Of::Tile, false), |_, _| Some(colour::DARK_TAN));
}

/// A cart with a load.
pub fn cart(b: &mut Works, h: u64) {
    for (x, z) in [(1, 0), (4, 0), (1, 3), (4, 3)] {
        b.put("round_brick_1x1", (x, 0, z), 0, colour::BLACK);
    }
    for x in [1, 4] {
        b.put("plate_1x4", (x, COURSE, 0), 0, colour::PLANKS_DARK);
    }
    b.put("plate_4x6", (0, COURSE + PLATE, 0), 1, colour::PLANKS);
    let y = COURSE + 2 * PLATE;
    for z in [0, 3] {
        b.put("fence_1x4x1", (1, y, z), 0, colour::PLANKS_DARK);
    }
    let c = pick(
        h,
        1,
        &[colour::YELLOW, colour::PLANKS, colour::ORANGE, colour::TAN],
    );
    b.put("brick_2x4", (1, y, 1), 1, c);
    b.put("brick_2x2", (2, y + COURSE, 1), 0, c);
}

pub fn hay(b: &mut Works, h: u64) {
    b.put("brick_4x4", (0, 0, 0), 0, colour::YELLOW);
    if chance(h, 1, 70) {
        b.put("brick_2x4", (0, COURSE, 1), 1, colour::YELLOW);
    }
}

pub fn logs(b: &mut Works, h: u64) {
    for x in 0..4 {
        for k in 0..3 - (x % 3 == 0) as i64 {
            let c = pick(h, (x * 4 + k) as u64, &[colour::BARK, colour::BARK_DARK]);
            for z in [0, 2] {
                b.put("brick_log_1x2", (x, k * COURSE, z), 1, c);
            }
        }
    }
}

/// Something lying about by a wall.
pub fn clutter(b: &mut Works, at: (i64, i64, i64), h: u64) {
    if chance(h, 1, 50) {
        barrel(b, at, h);
    } else {
        crates(b, at, h);
    }
}

/// A fire basket on a post.
pub fn beacon(b: &mut Works, (x, y, z): (i64, i64, i64), look: &Look) {
    if !b.all_free((x, y, z), (1, 5 * COURSE, 1)) {
        return;
    }
    b.put("brick_1x1", (x, y, z), 0, look.trim);
    for k in 1..3 {
        b.put("round_brick_1x1", (x, y + k * COURSE, z), 0, look.timber);
    }
    b.put(TORCH, (x, y + 3 * COURSE, z), 0, colour::FLAME);
}
