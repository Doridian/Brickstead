//! Stations and resorts.

use super::*;

pub(super) fn station(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    plan.paint(0, 0, w, w, Some(colour::LIGHT_GREY));
    let at = |i: i64, j: i64| (t.x0 + i * STUD, t.z0 + j * STUD);
    // The main dome.
    plan.paint(4, 4, 16, 16, None);
    let (dx, dz) = at(4, 4);
    // Six courses, so its doorway (five) is tall enough to walk through.
    for c in 0..6 {
        let window = (1..=4).contains(&c);
        wall_course(
            b,
            (dx, y + c * COURSE, dz),
            (16, 16),
            colour::WHITE,
            window.then_some(colour::BLUE_GLASS),
            c < 5,
        );
    }
    let mut top = y + 6 * COURSE;
    deck(b, dx, top, dz, 16, 16, colour::WHITE);
    top += 2 * PLATE;
    let (mut cx, mut cz, mut wb) = (dx, dz, 16);
    while wb > 4 {
        wb -= 2;
        cx += STUD;
        cz += STUD;
        // Two studs thick, so each ring sits on the one below.
        b.ring(cx, top, cz, wb, wb, 2, 0, colour::WHITE);
        top += COURSE;
    }
    b.fill(cx, top, cz, 4, 4, true, colour::WHITE);
    b.put("dome_4x4", cx, top + PLATE, cz, 0, colour::GLASS);
    // Labs.
    for (k, (i, j)) in [(28, 4), (28, 20), (4, 28)].into_iter().enumerate() {
        let hk = rnd(h, 400 + k as u64);
        plan.paint(i, j, 16, 10, None);
        let (x, z) = at(i, j);
        let trim = pick(hk, 1, &[colour::ORANGE, colour::RED, colour::DARK_BLUE]);
        building(
            b,
            (x, y, z),
            (16, 10),
            range(hk, 2, 1, 3),
            colour::WHITE,
            colour::BLUE_GLASS,
            trim,
            Some(colour::WHITE),
        );
    }
    // A satellite dish and a radio mast with a light on top.
    plan.paint(50, 6, 4, 4, None);
    let (sx, sz) = at(50, 6);
    b.put(
        "round_brick_2x2",
        sx + STUD,
        y,
        sz + STUD,
        0,
        colour::LIGHT_GREY,
    );
    b.put(
        "round_brick_2x2",
        sx + STUD,
        y + COURSE,
        sz + STUD,
        0,
        colour::LIGHT_GREY,
    );
    b.put("dish_4x4", sx, y + 2 * COURSE, sz, 0, colour::WHITE);
    plan.paint(56, 16, 1, 1, None);
    let (mx, mz) = at(56, 16);
    for k in 0..14 {
        let c = if k % 4 < 2 {
            colour::RED
        } else {
            colour::WHITE
        };
        b.put("round_brick_1x1", mx, y + k * COURSE, mz, 0, c);
    }
    solar_lamp(b, mx, y + 14 * COURSE, mz);
    // Solar panels in rows.
    for row in 0..3 {
        for k in 0..4 {
            let (i, j) = (26 + 6 * k, 38 + 6 * row);
            plan.paint(i, j, 4, 2, None);
            let (x, z) = at(i, j);
            b.put("brick_2x4", x, y, z, 1, colour::LIGHT_GREY);
            for k in 0..2 {
                b.put(
                    "solar_panel_2x2",
                    x + 2 * k * STUD,
                    y + COURSE,
                    z,
                    0,
                    colour::DARK_BLUE,
                );
            }
        }
    }
    // Fuel tanks.
    for k in 0..3 {
        plan.paint(6 + 4 * k, 44, 2, 2, None);
        let (x, z) = at(6 + 4 * k, 44);
        for c in 0..4 {
            let col = if c % 2 == 0 {
                colour::ORANGE
            } else {
                colour::WHITE
            };
            b.put("round_brick_2x2", x, y + c * COURSE, z, 0, col);
        }
    }
    plan.tile(b, t);
}

pub(super) fn resort(wg: &WorldGen, b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    let at = |i: i64, j: i64| (t.x0 + i * STUD, t.z0 + j * STUD);
    plan.paint(0, 0, w, w, Some(colour::WHITE));
    // The hotel along the back.
    plan.paint(8, 58, 32, 14, None);
    let (hx, hz) = at(8, 58);
    let glass = pick(
        h,
        1,
        &[colour::TEAL_GLASS, colour::BLUE_GLASS, colour::GLASS],
    );
    building(
        b,
        (hx, y, hz),
        (32, 14),
        range(h, 2, 3, 6),
        colour::WHITE,
        glass,
        colour::CORAL,
        Some(colour::CREAM),
    );
    // A pool with a rim.
    plan.paint(10, 14, 28, 16, None);
    let (px, pz) = at(10, 14);
    b.ring(px, y, pz, 28, 16, 1, 0, colour::TEAL);
    b.fill(px + STUD, y, pz + STUD, 26, 14, false, colour::WATER);
    // Palms, umbrellas and towels.
    for k in 0..6 {
        let (i, j) = (48 + 10 * (k % 3), 8 + 22 * (k / 3));
        plan.paint(i, j, 8, 8, None);
        let mut p = Build::new(&wg.structures);
        if palm(wg, &mut p, at(i, j), rnd(h, 600 + k as u64)).is_some() {
            b.out.extend(p.out);
        }
    }
    for k in 0..8 {
        let (i, j) = (6 + 8 * (k % 4), 36 + 10 * (k / 4));
        let colourful = [
            colour::RED,
            colour::YELLOW,
            colour::ORANGE,
            colour::MAGENTA,
            colour::TEAL,
            colour::BLUE,
        ];
        let c = pick(h, 700 + k as u64, &colourful);
        plan.paint(i + 1, j + 1, 1, 1, None);
        let (x, z) = at(i, j);
        for s in 0..4 {
            b.put(
                "round_brick_1x1",
                x + STUD,
                y + s * COURSE,
                z + STUD,
                0,
                colour::WHITE,
            );
        }
        b.put("dome_4x4", x, y + 4 * COURSE, z, 0, c);
        plan.paint(i + 3, j, 2, 4, Some(pick(h, 800 + k as u64, &colourful)));
    }
    plan.tile(b, t);
}
