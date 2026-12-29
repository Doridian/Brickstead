//! Harbour towns, on land (their docks are in `harbour`).

use super::*;

/// A harbour: a paved quay with stalls and crates, a row of houses looking
/// out over it, a fish hall, and more houses behind; and the docks.
pub(super) fn harbour(wg: &WorldGen, b: &mut Build, t: &Town) {
    let Some((docks_at, docks)) = &t.docks else {
        return;
    };
    let h = t.seed;
    let (walls, roofs, stone): (&[Colour], Option<&[Colour]>, Colour) = match t.biome {
        Biome::Snowy => (
            &[colour::RED, colour::DARK_RED, colour::YELLOW, colour::WHITE],
            Some(&[colour::SNOW, colour::DARK_GREY]),
            colour::LIGHT_GREY,
        ),
        Biome::Desert => (
            &[colour::SANDSTONE, colour::WHITE, colour::TAN],
            None,
            colour::DARK_TAN,
        ),
        Biome::Tropical | Biome::Jungle | Biome::Rainforest => (
            &[colour::CREAM, colour::TEAL, colour::PINK, colour::WHITE],
            Some(&[colour::DARK_TAN, colour::GREEN]),
            colour::TAN,
        ),
        _ => (
            &[
                colour::WHITE,
                colour::CREAM,
                colour::BLUE,
                colour::RED,
                colour::YELLOW,
            ],
            Some(&[colour::RED, colour::DARK_GREY, colour::BROWN]),
            colour::LIGHT_GREY,
        ),
    };
    // Laid out with the sea at the front (low z), then turned to it.
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    plan.paint(0, 0, w, 10, Some(stone));
    plan.paint(w / 2 - 2, 10, 4, w - 10, Some(stone));
    plan.paint(0, 27, w, 4, Some(stone));
    let house = |b: &mut Build, plan: &mut Plan, x: i64, z: i64, w: i64, k: u64| {
        let hk = rnd(h, 100 + k);
        // (Neighbours differ.)
        let wall = walls[((rnd(h, 99) + k) % walls.len() as u64) as usize];
        let roof = roofs.map(|r| pick(hk, 2, r));
        plan.paint(x, z, w, 12, None);
        let mut y = y;
        // A storey more for some, of plain walls and a deck.
        if hk % 5 < 3 {
            let mut mask = vec![true; ((w - 2) * 10) as usize];
            let floor = colour::PLANKS_DARK;
            let (x, z) = (x * STUD, z * STUD);
            b.cover(
                (x + STUD, y, z + STUD),
                (w - 2, 10),
                &mut mask,
                ("tile", TILES),
                floor,
            );
            sill(b, (x, y, z), w, 2, floor);
            for c in 0..6 {
                let window = (c == 2 || c == 3).then_some(colour::GLASS);
                // (No doorway over the door.)
                let door = c < 5;
                wall_course(b, (x, y + c * COURSE, z), (w, 12), wall, window, door);
            }
            y += 6 * COURSE;
            deck(b, x, y, z, w, 12, wall);
            y += 2 * PLATE;
            for c in 0..5 {
                let window = (c == 2 || c == 3).then_some(colour::GLASS);
                wall_course(b, (x, y + c * COURSE, z), (w, 12), wall, window, false);
            }
            let top = y + 5 * COURSE;
            match roof {
                Some(r) => gable_roof(b, (x, top, z), (w, 12), r, wall),
                None => deck(b, x, top, z, w, 12, wall),
            }
            return;
        }
        cottage(
            b,
            (x * STUD, y, z * STUD),
            (w, 12),
            wall,
            roof,
            colour::PLANKS,
        );
    };
    // The front row, with the fish hall at one end of it.
    let hall = h & 512 == 0;
    let mut n = 0;
    for side in [0, 1] {
        let from = side * (w / 2 + 2);
        if (side == 0) == hall {
            let (x, z, hw) = (from + 3, 12, 24);
            plan.paint(x, z, hw, 14, None);
            let wall = colour::PLANKS_DARK;
            for c in 0..6 {
                let (x, z) = (x * STUD, z * STUD);
                wall_ring(b, (x, y + c * COURSE, z), (hw, 14), &|side, i, len| {
                    // Wide doors to the quay.
                    let open = side == 0 && (c < 5) && (len / 2 - 4..len / 2 + 4).contains(&i);
                    (!open).then_some(wall)
                });
            }
            let top = y + 6 * COURSE;
            let roof = roofs.map_or(colour::TAN, |r| pick(h, 5, r));
            gable_roof(b, (x * STUD, top, z * STUD), (hw, 14), roof, wall);
            for k in 0..4 {
                let (name, c) = pick(
                    h,
                    20 + k as u64,
                    &[
                        ("brick_2x4", colour::PLANKS),
                        ("round_brick_2x2", colour::BROWN),
                        ("brick_2x2", colour::BLUE),
                    ],
                );
                b.put(name, (x + 2 + 5 * k) * STUD, y, (z + 8) * STUD, 0, c);
            }
            continue;
        }
        let mut x = from + 1;
        while x + 8 <= from + w / 2 - 2 {
            let hw = [8, 10][(rnd(h, 60 + n) % 2) as usize];
            if x + hw > from + w / 2 - 2 {
                break;
            }
            house(b, &mut plan, x, 12, hw, n);
            n += 1;
            x += hw + 1;
        }
    }
    // Behind: houses here and there, trees between.
    for k in 0..6 {
        let hk = rnd(h, 200 + k);
        let (i, j) = ((k % 4) as i64, (k / 4) as i64);
        let x = i * 15 + if i >= 2 { 5 } else { 1 };
        let z = 33 + j * 16;
        if hk % 10 < 7 {
            house(b, &mut plan, x, z, 10, 20 + k);
        } else if t.biome != Biome::Desert {
            let c = pick(hk, 3, &[colour::LEAF, colour::LEAF_DARK]);
            park_tree(b, (x + 3) * STUD, y, (z + 4) * STUD, c);
        }
    }
    quay(b, &mut plan, h, y);
    plan.tile(
        b,
        &Town {
            x0: 0,
            z0: 0,
            ..t.clone()
        },
    );
    Frame {
        x: t.x0 / STUD,
        z: t.z0 / STUD,
        w,
        d: w,
        turn: (docks_at.turn + 2) % 4,
    }
    .turn(b);
    b.out.extend(docks.docks(wg.seed).build(wg));
}

/// What's on the quay: lamps, stalls, crates and a boat hauled out.
fn quay(b: &mut Build, plan: &mut Plan, h: u64, y: i64) {
    let w = plan.w;
    for x in [6, w / 2 - 8, w / 2 + 8, w - 7] {
        plan.paint(x, 2, 1, 1, None);
        street_lamp(b, x * STUD, y, 2 * STUD);
    }
    for (k, x) in [10, 17, 43, 50].into_iter().enumerate() {
        let hk = rnd(h, 300 + k as u64);
        let (sx, sz) = (x * STUD, 3 * STUD);
        match hk % 4 {
            0 => {
                // A stall: four posts and a bright roof, a table under.
                plan.paint(x, 3, 4, 4, None);
                for (i, j) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
                    for c in 0..4 {
                        let (x, z) = (sx + i * STUD, sz + j * STUD);
                        b.put("round_brick_1x1", x, y + c * COURSE, z, 0, colour::WHITE);
                    }
                }
                let c = pick(hk, 1, &[colour::RED, colour::BLUE, colour::YELLOW]);
                b.put("plate_4x4", sx, y + 4 * COURSE, sz, 0, c);
                b.put("brick_2x2", sx + STUD, y, sz + STUD, 0, colour::PLANKS);
            }
            1 => {
                plan.paint(x, 3, 4, 4, None);
                b.put("brick_2x4", sx, y, sz, 0, colour::PLANKS_DARK);
                b.put("brick_2x2", sx, y + COURSE, sz + STUD, 0, colour::PLANKS);
                b.put("round_brick_2x2", sx + 2 * STUD, y, sz, 0, colour::BROWN);
            }
            2 => {
                // Upside down on the quay, keel up.
                plan.paint(x, 2, 4, 8, None);
                let c = pick(hk, 1, &[colour::BLUE, colour::DARK_GREEN, colour::RED]);
                b.fill((sx, y, 2 * STUD), (4, 8), false, c);
                b.fill(
                    (sx + STUD, y + COURSE, 3 * STUD),
                    (2, 6),
                    false,
                    colour::PLANKS,
                );
            }
            _ => {}
        }
    }
}
