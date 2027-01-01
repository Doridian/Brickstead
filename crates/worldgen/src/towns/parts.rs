//! What towns are put together from: walls, roofs, lamps, trees, fountains and
//! banks.

use brickstead_common::shape::TORCH;

use super::*;
use crate::features::FILL;

/// A ground plan: what covers each stud cell of a town's square.
pub(super) struct Plan {
    pub(super) w: i64,
    cells: Vec<Option<Colour>>,
}

impl Plan {
    pub(super) fn new(w: i64) -> Self {
        Self {
            w,
            cells: vec![None; (w * w) as usize],
        }
    }

    pub(super) fn paint(&mut self, x: i64, z: i64, w: i64, d: i64, c: Option<Colour>) {
        for j in z.max(0)..(z + d).min(self.w) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.cells[(j * self.w + i) as usize] = c;
            }
        }
    }

    /// Lay tiles over every painted cell, each colour on its own.
    pub(super) fn tile(&self, b: &mut Build, t: &Town) {
        let mut colours: Vec<Colour> = Vec::new();
        for c in self.cells.iter().flatten() {
            if !colours.contains(c) {
                colours.push(*c);
            }
        }
        for c in colours {
            let mut mask: Vec<bool> = self.cells.iter().map(|&k| k == Some(c)).collect();
            b.cover(
                (t.x0, t.ground, t.z0),
                (self.w, self.w),
                &mut mask,
                ("tile", TILES),
                c,
            );
        }
    }
}

/// A two-plate deck over `w` × `d` studs, its layers' joints staggered so
/// every piece is held by the ones it overlaps.
pub(crate) fn deck(b: &mut Build, x: i64, y: i64, z: i64, w: i64, d: i64, c: Colour) {
    deck_round(b, (x, y, z), (w, d), c, &|_, _| true);
}

/// Where the joints of a deck's upper layer begin, over the lower's: the first
/// of these that holds all of it round its holes.
const JOINTS: [(i64, i64); 9] = [
    (4, 4),
    (2, 4),
    (4, 2),
    (6, 4),
    (4, 6),
    (3, 3),
    (5, 5),
    (3, 5),
    (1, 2),
];

/// Such a deck only where it's `solid`, by studs from its corner. Its edge
/// is, all round, and lies on walls.
pub(crate) fn deck_round(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    c: Colour,
    solid: &dyn Fn(i64, i64) -> bool,
) {
    let part = |b: &mut Build, up: i64, (i, j): (i64, i64), (w, d): (i64, i64)| {
        if w <= 0 || d <= 0 {
            return;
        }
        let studs = (0..d).flat_map(|q| (0..w).map(move |p| (p, q)));
        let mut open: Vec<bool> = studs.map(|(p, q)| solid(i + p, j + q)).collect();
        let at = (x + i * STUD, y + up, z + j * STUD);
        b.cover(at, (w, d), &mut open, ("plate", FILL), c);
    };
    let from = b.out.len();
    part(b, 0, (0, 0), (w, d));
    let upper = b.out.len();
    for (k, joint) in JOINTS.into_iter().enumerate() {
        let (sx, sz) = (joint.0.min(w), joint.1.min(d));
        part(b, PLATE, (0, 0), (sx, sz));
        part(b, PLATE, (sx, 0), (w - sx, sz));
        part(b, PLATE, (0, sz), (sx, d - sz));
        part(b, PLATE, (sx, sz), (w - sx, d - sz));
        if k + 1 == JOINTS.len() || is_held(b, from, (x, y, z), (w, d)) {
            return;
        }
        b.out.truncate(upper);
    }
}

/// Whether all the pieces of a deck, those `from` there on, hold on to its edge.
fn is_held(b: &Build, from: usize, (x, y, z): (i64, i64, i64), (w, d): (i64, i64)) -> bool {
    let boxes: Vec<(I64Vec3, I64Vec3)> = (b.out[from..].iter())
        .map(|&(p, shape, o, _)| (p, p + b.s.size(shape, o).as_i64vec3()))
        .collect();
    let (hx, hz) = (x + w * STUD, z + d * STUD);
    let mut held: Vec<bool> = (boxes.iter())
        .map(|(lo, hi)| lo.y == y && (lo.x == x || lo.z == z || hi.x == hx || hi.z == hz))
        .collect();
    let mut next: Vec<usize> = (0..held.len()).filter(|&k| held[k]).collect();
    while let Some(k) = next.pop() {
        let (lo, hi) = boxes[k];
        for (j, (l, h)) in boxes.iter().enumerate() {
            let over = l.x < hi.x && h.x > lo.x && l.z < hi.z && h.z > lo.z;
            if !held[j] && l.y != lo.y && over {
                held[j] = true;
                next.push(j);
            }
        }
    }
    held.into_iter().all(|h| h)
}

/// The floor in a doorway `gate` studs wide, in the middle of a front `w`
/// long whose corner is at `x`, `z`.
pub(crate) fn sill(b: &mut Build, (x, y, z): (i64, i64, i64), w: i64, gate: i64, c: Colour) {
    let x = x + (w - gate) / 2 * STUD;
    let mut mask = vec![true; gate as usize];
    b.cover((x, y, z), (gate, 1), &mut mask, ("tile", TILES), c);
}

/// One course of a one-stud wall round `w` × `d` studs: windows (`glass`)
/// two studs wide every four, away from the corners, if asked; a doorway
/// two studs wide in the middle of the front (low z) if asked.
pub(crate) fn wall_course(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    wall: Colour,
    glass: Option<Colour>,
    door: bool,
) {
    wall_ring(b, (x, y, z), (w, d), &|side, i, len| {
        let door = side == 0 && door;
        if door && (len / 2 - 1..len / 2 + 1).contains(&i) {
            None
        } else if let Some(g) = glass
            && i >= 2
            && i < len - 2
            && (i % 4 == 1 || i % 4 == 2)
            && !(door && (len / 2 - 2..len / 2 + 2).contains(&i))
        {
            Some(g)
        } else {
            Some(wall)
        }
    });
}

/// One course of a one-stud wall round `w` × `d` studs, of what `of` says
/// for each side (0 the front at low z, 1 the back, 2 at low x, 3 at high
/// x), stud along it (the front and back have the corners) and its length.
pub(crate) fn wall_ring(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    of: &dyn Fn(usize, i64, i64) -> Option<Colour>,
) {
    let side =
        |k: usize, len: i64| -> Vec<Option<Colour>> { (0..len).map(|i| of(k, i, len)).collect() };
    let mut row = |cells: Vec<Option<Colour>>, at: &dyn Fn(i64) -> (i64, i64), along_x: bool| {
        let mut i = 0;
        while i < cells.len() {
            let Some(c) = cells[i] else {
                i += 1;
                continue;
            };
            let mut n = 1;
            while i + n < cells.len() && cells[i + n] == Some(c) && n < 8 {
                n += 1;
            }
            let n = [8, 6, 4, 3, 2, 1]
                .into_iter()
                .find(|&k| k <= n)
                .expect("1 fits");
            let (px, pz) = at(i as i64);
            let (sx, sz) = if along_x {
                (n as i64, 1)
            } else {
                (1, n as i64)
            };
            b.fill((px, y, pz), (sx, sz), false, c);
            i += n;
        }
    };
    row(side(0, w), &|i| (x + i * STUD, z), true);
    row(side(1, w), &|i| (x + i * STUD, z + (d - 1) * STUD), true);
    row(side(2, d - 2), &|j| (x, z + (j + 1) * STUD), false);
    row(
        side(3, d - 2),
        &|j| (x + (w - 1) * STUD, z + (j + 1) * STUD),
        false,
    );
}

/// A building of `storeys` with glass windows, a door at the front (low
/// z), a tiled ground floor, decks between storeys and a parapet round
/// the roof.
pub(super) fn building(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    storeys: i64,
    (wall, glass, trim): (Colour, Colour, Colour),
    floor: Option<Colour>,
) {
    debug_assert!(colour::is_glass(glass), "windows of glass");
    if let Some(f) = floor {
        let mut mask = vec![true; ((w - 2) * (d - 2)) as usize];
        b.cover(
            (x + STUD, y, z + STUD),
            (w - 2, d - 2),
            &mut mask,
            ("tile", TILES),
            f,
        );
        sill(b, (x, y, z), w, 2, f);
    }
    for s in 0..storeys {
        let fy = y + s * STOREY;
        for c in 0..6 {
            let window = (1..=4).contains(&c);
            let door = s == 0 && c < 5;
            wall_course(
                b,
                (x, fy + c * COURSE, z),
                (w, d),
                wall,
                window.then_some(glass),
                door,
            );
        }
        deck(
            b,
            x,
            fy + 6 * COURSE,
            z,
            w,
            d,
            if s + 1 == storeys { trim } else { wall },
        );
    }
    let top = y + storeys * STOREY;
    wall_course(b, (x, top, z), (w, d), trim, None, false);
}

/// How far over its foot a street light's lamp is.
pub(crate) const LAMP_UP: i64 = 5 * COURSE;

/// A solar street light at (x, z) on y: a post, a battery, the lamp, and
/// a 3 × 3 solar panel centred over it that keeps it lit through the
/// night (§5.2).
pub(crate) fn street_lamp(b: &mut Build, x: i64, y: i64, z: i64) {
    for k in 0..4 {
        b.put(
            "round_brick_1x1",
            x,
            y + k * COURSE,
            z,
            0,
            colour::DARK_GREY,
        );
    }
    solar_lamp(b, x, y + 4 * COURSE, z);
}

/// A battery at (x, z) on y, a lamp on it and a solar panel on that: two
/// courses and a plate, enough to keep the lamp lit all night.
pub(crate) fn solar_lamp(b: &mut Build, x: i64, y: i64, z: i64) {
    b.put("battery_1x1", x, y, z, 0, colour::BLACK);
    b.put("round_brick_1x1", x, y + COURSE, z, 0, colour::LAMP);
    b.put(
        "solar_panel_3x3",
        x - STUD,
        y + 2 * COURSE,
        z - STUD,
        0,
        colour::DARK_BLUE,
    );
}

/// A small park tree on a 4 × 4 spot.
pub(crate) fn park_tree(b: &mut Build, x: i64, y: i64, z: i64, leaves: Colour) {
    for k in 0..3 {
        b.put(
            "trunk_2x2",
            x + STUD,
            y + k * COURSE,
            z + STUD,
            0,
            colour::BARK,
        );
    }
    b.put("brick_4x4", x, y + 3 * COURSE, z, 0, leaves);
    b.put("brick_2x2", x + STUD, y + 4 * COURSE, z + STUD, 0, leaves);
}

/// The bank's stairs (one course down every two studs, along x, inside
/// its walls) and the vault under it, for a bank at (x, z) on `ground`.
pub(crate) fn bank_digs(x: i64, z: i64, ground: i64) -> (Vec<Hollow>, Hollow) {
    let mut stairs = Vec::new();
    let floor = ground - 9 * COURSE;
    for k in 0..9 {
        let y = ground - (k + 1) * COURSE;
        stairs.push(Hollow::room(
            I64Vec3::new(x + (1 + 2 * k) * STUD, y, z + 12 * STUD),
            I64Vec3::new(x + (3 + 2 * k) * STUD, ground, z + 16 * STUD),
            true,
            None,
        ));
    }
    let vault = Hollow::room(
        I64Vec3::new(x + STUD, floor, z + 2 * STUD),
        I64Vec3::new(x + 19 * STUD, ground - 3 * COURSE, z + 18 * STUD),
        true,
        Some(colour::LIGHT_GREY),
    );
    (stairs, vault)
}

/// A fountain on 8 × 8 studs.
pub(crate) fn fountain(b: &mut Build, fx: i64, y: i64, fz: i64) {
    b.ring((fx, y, fz), (8, 8), 1, 0, colour::LIGHT_GREY);
    // Water round a pillar (water holds nothing up), the spout on that.
    for (i, j, w, d) in [(0, 0, 6, 2), (0, 4, 6, 2), (0, 2, 2, 2), (4, 2, 2, 2)] {
        b.fill(
            (fx + (1 + i) * STUD, y, fz + (1 + j) * STUD),
            (w, d),
            false,
            colour::WATER,
        );
    }
    b.fill(
        (fx + 3 * STUD, y, fz + 3 * STUD),
        (2, 2),
        false,
        colour::LIGHT_GREY,
    );
    b.put(
        "round_brick_2x2",
        fx + 3 * STUD,
        y + COURSE,
        fz + 3 * STUD,
        0,
        colour::LIGHT_GREY,
    );
}

/// A bank on ground at `y`, with what's in its vault (`bank_digs`).
pub(crate) fn bank(wg: &WorldGen, b: &mut Build, y: i64, x: i64, z: i64) {
    // Its floor is tiled round the stairwell.
    let mut mask = vec![true; 18 * 18];
    for j in 10..14 {
        for i in 0..18 {
            mask[j * 18 + i] = false;
        }
    }
    b.cover(
        (x + STUD, y, z + STUD),
        (18, 18),
        &mut mask,
        ("tile", TILES),
        colour::WHITE,
    );
    sill(b, (x, y, z), 20, 2, colour::WHITE);
    building(
        b,
        (x, y, z),
        (20, 20),
        2,
        (colour::WHITE, colour::GLASS, colour::GOLD),
        None,
    );
    // Columns along the front.
    for k in 0..4 {
        let cx = x + (1 + 5 * k) * STUD - if k == 3 { STUD } else { 0 };
        for c in 0..5 {
            b.put(
                "round_brick_1x1",
                cx,
                y + c * COURSE,
                z - STUD,
                0,
                colour::WHITE,
            );
        }
    }
    // The vault: gold on steel plates, chests, coins, lamps.
    let floor = y - 9 * COURSE;
    let mut v = Build::new(&wg.structures);
    for row in 0..3 {
        let rz = z + (3 + 4 * row) * STUD;
        v.fill((x + 3 * STUD, floor, rz), (8, 2), true, colour::LIGHT_GREY);
        for k in 0..8 {
            v.put(
                "gold_bar",
                x + (3 + k) * STUD,
                floor + PLATE,
                rz,
                0,
                colour::GOLD,
            );
        }
    }
    treasure(&mut v, x + 13 * STUD, floor, z + 3 * STUD);
    treasure(&mut v, x + 13 * STUD, floor, z + 7 * STUD);
    for (cx, cz) in [(2, 3), (18, 3), (2, 16), (18, 16)] {
        v.put(
            TORCH,
            x + (cx - 1) * STUD,
            floor,
            z + cz * STUD,
            0,
            colour::FLAME,
        );
    }
    for k in 0..6 {
        v.put(
            "coin",
            x + (12 + k) * STUD,
            floor,
            z + 11 * STUD,
            0,
            colour::GOLD,
        );
    }
    b.out.extend(v.out);
}

/// A row of slopes `w` studs long at (x, y, z), facing +z (yaw 0) or -z
/// (yaw 2), longest pieces first.
pub(crate) fn slope_row(b: &mut Build, x: i64, y: i64, z: i64, w: i64, yaw: u8, c: Colour) {
    let mut i = 0;
    while i < w {
        let n = [4, 2, 1].into_iter().find(|&k| k <= w - i).expect("1 fits");
        b.put(&format!("slope_{n}x2"), x + i * STUD, y, z, yaw, c);
        i += n;
    }
}

/// A pitched roof over `w` × `d` studs (d even) on walls topped at `y`:
/// rows of slopes stepping in a stud a course from the front and back to a
/// ridge along x, with the side walls built up into gables.
pub(crate) fn gable_roof(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    (w, d): (i64, i64),
    roof: Colour,
    wall: Colour,
) {
    let courses = (d - 2) / 2;
    for k in 0..courses {
        let yy = y + k * COURSE;
        slope_row(b, x, yy, z + k * STUD, w, 2, roof);
        slope_row(b, x, yy, z + (d - 2 - k) * STUD, w, 0, roof);
        let (g0, g1) = (k + 2, d - 2 - k);
        if g1 > g0 {
            b.fill((x, yy, z + g0 * STUD), (1, g1 - g0), false, wall);
            b.fill(
                (x + (w - 1) * STUD, yy, z + g0 * STUD),
                (1, g1 - g0),
                false,
                wall,
            );
        }
    }
    b.fill(
        (x, y + courses * COURSE, z + courses * STUD),
        (w, 2),
        true,
        roof,
    );
}
