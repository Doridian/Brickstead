//! Villages: cottages and fields round a green.

use super::*;

/// A cottage: five courses of wall with windows and a door at the front
/// (low z), a tiled floor, and a pitched roof (or a flat one with a
/// parapet, where `roof` is none).
#[allow(clippy::too_many_arguments)]
pub(super) fn cottage(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    wall: Colour,
    roof: Option<Colour>,
    floor: Colour,
) {
    let mut mask = vec![true; ((w - 2) * (d - 2)) as usize];
    b.cover(
        x + STUD,
        y,
        z + STUD,
        w - 2,
        d - 2,
        &mut mask,
        "tile",
        TILES,
        floor,
    );
    sill(b, (x, y, z), w, 2, floor);
    for c in 0..5 {
        let window = (c == 2 || c == 3).then_some(colour::GLASS);
        wall_course(b, (x, y + c * COURSE, z), (w, d), wall, window, true);
    }
    let top = y + 5 * COURSE;
    match roof {
        Some(r) => gable_roof(b, x, top, z, w, d, r, wall),
        None => {
            deck(b, x, top, z, w, d, wall);
            wall_course(b, (x, top + 2 * PLATE, z), (w, d), wall, None, false);
        }
    }
}

/// A fenced field of crops on `w` × `d` studs (w a multiple of 4, d too).
fn field(b: &mut Build, x: i64, y: i64, z: i64, w: i64, d: i64, crop: Colour) {
    b.fill(x, y, z, w, d, true, colour::SOIL);
    for j in (0..d).step_by(2) {
        for i in (0..w).step_by(2) {
            b.put("plant", x + i * STUD, y + PLATE, z + j * STUD, 0, crop);
        }
    }
    for i in (0..w).step_by(4) {
        b.put(
            "fence_1x4",
            x + i * STUD,
            y,
            z - STUD,
            0,
            colour::PLANKS_DARK,
        );
        b.put(
            "fence_1x4",
            x + i * STUD,
            y,
            z + d * STUD,
            0,
            colour::PLANKS_DARK,
        );
    }
    for j in (0..d).step_by(4) {
        b.put(
            "fence_1x4",
            x - STUD,
            y,
            z + j * STUD,
            1,
            colour::PLANKS_DARK,
        );
        b.put(
            "fence_1x4",
            x + w * STUD,
            y,
            z + j * STUD,
            1,
            colour::PLANKS_DARK,
        );
    }
}

/// A village: paths in a cross round a well, and in each quarter a
/// cottage or two, or a field. Its look follows the biome.
pub(super) fn village(b: &mut Build, t: &Town) {
    let h = t.seed;
    let w = t.size / STUD;
    let y = t.ground;
    let (walls, roof, path): (&[Colour], Option<&[Colour]>, Colour) = match t.biome {
        Biome::Snowy => (
            &[colour::PLANKS, colour::PLANKS_DARK],
            Some(&[colour::SNOW]),
            colour::LIGHT_GREY,
        ),
        Biome::Desert => (&[colour::SANDSTONE, colour::TAN], None, colour::DARK_TAN),
        Biome::Tropical | Biome::Jungle | Biome::Rainforest => (
            &[colour::TAN, colour::CREAM],
            Some(&[colour::DARK_TAN, colour::GREEN]),
            colour::TAN,
        ),
        _ => (
            &[colour::WHITE, colour::CREAM, colour::TAN],
            Some(&[colour::RED, colour::DARK_GREY, colour::BROWN]),
            colour::TAN,
        ),
    };
    let mut plan = Plan::new(w);
    plan.paint(w / 2 - 2, 0, 4, w, Some(path));
    plan.paint(0, w / 2 - 2, w, 4, Some(path));
    plan.paint(w / 2 - 4, w / 2 - 4, 8, 8, Some(path));
    // The well.
    let (wx, wz) = (t.x0 + (w / 2 - 2) * STUD, t.z0 + (w / 2 - 2) * STUD);
    plan.paint(w / 2 - 2, w / 2 - 2, 4, 4, None);
    for c in 0..2 {
        b.ring(wx, y + c * COURSE, wz, 4, 4, 1, 0, colour::LIGHT_GREY);
    }
    b.fill(wx + STUD, y, wz + STUD, 2, 2, false, colour::WATER);
    let quarter = w / 2 - 2;
    let mut fields = 0;
    for q in 0..4 {
        let hq = rnd(h, 300 + q);
        let (qx, qz) = ((q % 2) as i64 * (w / 2 + 2), (q / 2) as i64 * (w / 2 + 2));
        let (ox, oz) = (t.x0 + qx * STUD, t.z0 + qz * STUD);
        // Towards the paths: the inner corner of the quarter.
        let left = q % 2 == 0;
        let near = q / 2 == 0;
        if hq.is_multiple_of(4) && fields < 2 {
            fields += 1;
            let (fw, fd) = (16, 20);
            let fx = if left { quarter - 3 - fw } else { 3 };
            let fz = if near { quarter - 3 - fd } else { 3 };
            let crop = pick(hq, 3, &[colour::GREEN, colour::YELLOW, colour::LIME]);
            field(b, ox + fx * STUD, y, oz + fz * STUD, fw, fd, crop);
            continue;
        }
        let houses = 1 + (hq >> 8) % 2;
        for k in 0..houses as i64 {
            let hk = rnd(hq, 10 + k as u64);
            let hw = [8, 10, 12][(hk % 3) as usize];
            let hd = [8, 10][((hk >> 4) % 2) as usize];
            // Along the path, one after the other.
            let along = 2 + k * 16;
            let hx = if left {
                quarter - 2 - hw - along + 2
            } else {
                along
            };
            let hz = if near { quarter - 2 - hd } else { 2 };
            let wall = pick(hk, 8, walls);
            let r = roof.map(|r| pick(hk, 12, r));
            cottage(
                b,
                (ox + hx * STUD, y, oz + hz * STUD),
                (hw, hd),
                wall,
                r,
                colour::PLANKS_DARK,
            );
        }
        if houses == 1 {
            let tx = if left { 2 } else { quarter - 6 };
            let tz = if near { 2 } else { quarter - 6 };
            park_tree(b, ox + tx * STUD, y, oz + tz * STUD, colour::LEAF_DARK);
        }
    }
    plan.tile(b, t);
}
