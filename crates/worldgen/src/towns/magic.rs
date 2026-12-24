//! Towns of the magical land: towers and mushroom houses.

use super::*;

pub(super) fn magic(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let mut plan = Plan::new(w);
    // Paths: a cross and a ring round the middle.
    plan.paint(w / 2 - 2, 0, 4, w, Some(colour::TAN));
    plan.paint(0, w / 2 - 2, w, 4, Some(colour::TAN));
    plan.paint(w / 2 - 14, w / 2 - 14, 28, 28, Some(colour::TAN));
    plan.paint(w / 2 - 10, w / 2 - 10, 20, 20, None);
    // The wizard's tower in the middle.
    let (cx, cz) = (t.x0 + (w / 2 - 5) * STUD, t.z0 + (w / 2 - 5) * STUD);
    tower(
        b,
        (cx, y, cz),
        (10, 20),
        colour::LAVENDER,
        colour::DARK_BLUE,
        h,
    );
    // Crystal lamps along the paths.
    for k in 0..(w / 8) {
        let s = k * 8 + 2;
        if (w / 2 - 14..w / 2 + 14).contains(&s) {
            continue;
        }
        // On alternate sides of each path.
        let side = if k % 2 == 0 { w / 2 - 3 } else { w / 2 + 2 };
        for (px, pz) in [(side, s), (s, side)] {
            plan.paint(px, pz, 1, 1, None);
            let (x, z) = (t.x0 + px * STUD, t.z0 + pz * STUD);
            b.put("round_brick_1x1", x, y, z, 0, colour::WHITE);
            b.put("round_brick_1x1", x, y + COURSE, z, 0, colour::WHITE);
            let c = if k % 2 == 0 {
                colour::CRYSTAL_PINK
            } else {
                colour::CRYSTAL_BLUE
            };
            b.put("crystal_1x1", x, y + 2 * COURSE, z, 0, c);
        }
    }
    // Mushroom houses and towers in the four quarters.
    let quarter = w / 2 - 2;
    for (qi, (qx, qz)) in [
        (0, 0),
        (w / 2 + 2, 0),
        (0, w / 2 + 2),
        (w / 2 + 2, w / 2 + 2),
    ]
    .into_iter()
    .enumerate()
    {
        for k in 0..2 {
            let hk = rnd(h, 300 + (qi * 2 + k) as u64);
            let (hx, hz) = (
                qx + 3 + k as i64 * (quarter / 2),
                qz + 3 + ((hk % 2) as i64) * (quarter / 2 - 2),
            );
            if hx + 12 > qx + quarter || hz + 12 > qz + quarter {
                continue;
            }
            let near_ring = |a: i64| (w / 2 - 16..w / 2 + 16).contains(&a);
            if near_ring(hx) && near_ring(hz) || near_ring(hx + 10) && near_ring(hz + 10) {
                continue;
            }
            let (x, z) = (t.x0 + hx * STUD, t.z0 + hz * STUD);
            if hk >> 20 & 3 == 0 {
                let stone = pick(
                    hk,
                    1,
                    &[colour::WHITE, colour::LIGHT_GREY, colour::LAVENDER],
                );
                let roof = pick(
                    hk,
                    2,
                    &[
                        colour::PURPLE,
                        colour::DARK_BLUE,
                        colour::MAGENTA,
                        colour::TEAL,
                    ],
                );
                tower(
                    b,
                    (x + 2 * STUD, y, z + 2 * STUD),
                    (6, range(hk, 3, 10, 18)),
                    stone,
                    roof,
                    hk,
                );
            } else {
                mushroom_house(b, x, y, z, hk);
            }
            // A garden of lavender and plants round it.
            for f in 0..6 {
                let g = rnd(hk, 50 + f);
                let (i, j) = ((g % 12) as i64, ((g >> 8) % 12) as i64);
                if (1..11).contains(&i) && (1..11).contains(&j) {
                    continue;
                }
                let c = pick(g, 1, &[colour::LAVENDER, colour::MAGENTA, colour::PINK]);
                b.put("flower", x + i * STUD, y, z + j * STUD, 0, c);
            }
        }
    }
    plan.tile(b, t);
}

/// The floor of a house `w` studs square, out to the front of its door.
fn floor(b: &mut Build, (x, y, z): (i64, i64, i64), w: i64, c: Colour) {
    let mut mask = vec![true; ((w - 2) * (w - 2)) as usize];
    b.cover(
        (x + STUD, y, z + STUD),
        (w - 2, w - 2),
        &mut mask,
        ("tile", TILES),
        c,
    );
    sill(b, (x, y, z), w, 2, c);
}

/// A square tower `w` studs wide and `courses` tall, with slit windows,
/// a door, and a cone roof.
pub(crate) fn tower(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, courses): (i64, i64),
    stone: Colour,
    roof: Colour,
    h: u64,
) {
    floor(b, (x, y, z), w, stone);
    for c in 0..courses {
        let window = c % 6 == 2 || c % 6 == 3;
        wall_course(
            b,
            (x, y + c * COURSE, z),
            (w, w),
            stone,
            window.then_some(colour::GLASS),
            c < 5,
        );
    }
    let top = y + courses * COURSE;
    deck(b, x, top, z, w, w, stone);
    let top = top + 2 * PLATE;
    let mut wb = w;
    let (mut cx, mut cz, mut cy) = (x, z, top);
    // Step in to a 4 × 4 top, then the cone.
    while wb > 4 {
        let next = wb - 2;
        cx += STUD;
        cz += STUD;
        b.fill((cx, cy, cz), (next, next), false, roof);
        cy += COURSE;
        wb = next;
    }
    b.put("cone_4x4", cx, cy, cz, 0, roof);
    let _ = h;
}

/// A round-ish house with a door, windows and a spotted mushroom cap.
fn mushroom_house(b: &mut Build, x: i64, y: i64, z: i64, h: u64) {
    let (wx, wz) = (x + 2 * STUD, z + 2 * STUD);
    floor(b, (wx, y, wz), 8, colour::TAN);
    for c in 0..6 {
        let window = c == 2 || c == 3;
        wall_course(
            b,
            (wx, y + c * COURSE, wz),
            (8, 8),
            colour::CREAM,
            window.then_some(colour::GLASS),
            c < 5,
        );
    }
    let cap = pick(
        h,
        1,
        &[
            colour::RED,
            colour::PURPLE,
            colour::MAGENTA,
            colour::ORANGE,
            colour::TEAL,
        ],
    );
    let top = y + 6 * COURSE;
    deck(b, x, top, z, 12, 12, cap);
    let top = top + 2 * PLATE;
    b.fill((x + STUD, top, z + STUD), (10, 10), false, cap);
    b.fill(
        (x + 2 * STUD, top + COURSE, z + 2 * STUD),
        (8, 8),
        false,
        cap,
    );
    b.put(
        "dome_4x4",
        x + 4 * STUD,
        top + 2 * COURSE,
        z + 4 * STUD,
        0,
        cap,
    );
    // White spots, on the ring of the lower layer the upper one leaves
    // bare.
    for (i, j) in [(1, 4), (10, 6), (4, 1), (6, 10)] {
        b.put(
            "round_plate_1x1",
            x + i * STUD,
            top + COURSE,
            z + j * STUD,
            0,
            colour::WHITE,
        );
    }
}
