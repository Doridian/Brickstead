//! Building on a lot: the ground round the house, gardens, yards and works.

use super::*;

/// How many courses high a container is, how high up a crane's beams are,
/// and how many courses a church's tower has.
pub(super) const CRATE: i64 = 3;
pub(super) const CRANE: i64 = 14 * COURSE;
pub(super) const STEEPLE: i64 = 18;

/// A lot being built on: its pieces and what its ground is paved with.
struct Ground<'a, 'b> {
    b: &'a mut Build<'b>,
    w: i64,
    d: i64,
    y: i64,
    paint: Vec<Option<Colour>>,
}

impl Ground<'_, '_> {
    fn paint(&mut self, x: i64, z: i64, w: i64, d: i64, c: Option<Colour>) {
        for j in z.max(0)..(z + d).min(self.d) {
            for i in x.max(0)..(x + w).min(self.w) {
                self.paint[(j * self.w + i) as usize] = c;
            }
        }
    }

    fn put(&mut self, name: &str, x: i64, up: i64, z: i64, yaw: u8, c: Colour) {
        self.b.put(name, x * STUD, self.y + up, z * STUD, yaw, c);
    }

    fn fill(&mut self, at: (i64, i64, i64), (w, d): (i64, i64), plate: bool, c: Colour) {
        let (x, up, z) = at;
        self.b
            .fill((x * STUD, self.y + up, z * STUD), (w, d), plate, c);
    }

    /// A tree on a 4 × 4 spot, if that's all on the lot.
    fn tree(&mut self, x: i64, z: i64, leaves: Colour) {
        if x >= 0 && z >= 0 && x + 4 <= self.w && z + 4 <= self.d {
            self.paint(x, z, 4, 4, None);
            towns::park_tree(self.b, x * STUD, self.y, z * STUD, leaves);
        }
    }

    /// A car, four studs wide and eight long, nose to the street, on tiles
    /// but for what holds it.
    fn car(&mut self, x: i64, z: i64, h: u64, c: Colour) {
        let ground = self.paint[(z * self.w + x) as usize].unwrap_or(colour::ASPHALT);
        self.paint(x + 1, z, 2, 8, None);
        self.put("plate_2x8", x + 1, 0, z, 0, ground);
        car(self.b, (x * STUD, self.y + PLATE, z * STUD), h, c);
    }

    /// Tile all that's painted.
    fn tile(&mut self) {
        let mut colours: Vec<Colour> = self.paint.iter().flatten().copied().collect();
        colours.sort_unstable_by_key(|c| c.0);
        colours.dedup();
        for c in colours {
            let mut mask: Vec<bool> = self.paint.iter().map(|&k| k == Some(c)).collect();
            self.b.cover(
                (0, self.y, 0),
                (self.w, self.d),
                &mut mask,
                ("tile", TILES),
                c,
            );
        }
    }
}

/// A parked car at a corner, eight studs long along z, its nose at the low
/// end: a saloon, a van or a pickup, by `h`. (A stand under it holds it.)
pub fn car(b: &mut Build, (x, y, z): (i64, i64, i64), h: u64, c: Colour) {
    let mut put = |name: &str, dx: i64, up: i64, dz: i64, yaw: u8, colour| {
        b.put(name, x + dx * STUD, y + up, z + dz * STUD, yaw, colour);
    };
    let (low, mid) = (PLATE, 2 * PLATE);
    put("plate_2x6", 1, 0, 1, 0, colour::BLACK);
    for dz in [1, 5] {
        put("small_wheels", 0, 0, dz, 0, colour::BLACK);
    }
    // Between them the doors, and at the ends bumpers with lights.
    put("plate_2x4", 0, low, 3, 1, colour::DARK_GREY);
    put("brick_2x4", 0, mid, 3, 1, c);
    for (dz, light) in [(0, colour::CREAM), (7, colour::DARK_RED)] {
        put("plate_1x4", 0, low, dz, 1, colour::DARK_GREY);
        put("plate_1x4", 0, mid, dz, 1, c);
        put("plate_1x1", 0, mid + PLATE, dz, 0, light);
        put("plate_1x2", 1, mid + PLATE, dz, 1, c);
        put("plate_1x1", 3, mid + PLATE, dz, 0, light);
        put("plate_1x4", 0, mid + 2 * PLATE, dz, 1, c);
    }
    // Over the wheels, the body; then the bonnet, and what's behind it.
    let deck = mid + COURSE;
    put("plate_4x8", 0, deck, 0, 0, c);
    let top = deck + PLATE;
    let roof = top + COURSE;
    let pane = colour::BLUE_GLASS;
    put("tile_1x2", 0, top, 0, 1, c);
    put("tile_1x2", 2, top, 0, 1, c);
    put("slope_4x2", 0, top, 1, 2, pane);
    put("brick_1x4", 0, top, 3, 1, pane);
    match rnd(h, 70) % 4 {
        // A van.
        0 => {
            put("brick_4x4", 0, top, 4, 0, c);
            put("plate_4x6", 0, roof, 2, 0, c);
        }
        // A pickup, its bed open.
        1 => {
            put("tile_2x4", 0, roof, 2, 1, c);
            put("plate_1x4", 0, top, 4, 0, c);
            put("plate_1x4", 3, top, 4, 0, c);
            put("plate_1x2", 1, top, 7, 1, c);
        }
        _ => {
            put("slope_4x2", 0, top, 4, 0, pane);
            put("tile_2x4", 0, top, 6, 1, c);
            put("tile_2x4", 0, roof, 2, 1, c);
            put("tile_1x2", 0, roof, 4, 1, c);
            put("tile_1x2", 2, roof, 4, 1, c);
        }
    }
}

/// Every piece of what's on `lot`, where it stands in the world. It's the `k`th
/// of its block's, which has these `bridges`.
pub fn build(wg: &WorldGen, (k, lot): (usize, &Lot), bridges: &[Bridge]) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    let (w, d) = lot.size();
    let h = lot.hash;
    let mut g = Ground {
        b: &mut b,
        w,
        d,
        y: lot.y,
        paint: vec![None; (w * d) as usize],
    };
    let paved = match lot.what {
        What::Tower => Some(pick(
            h,
            40,
            &[colour::LIGHT_GREY, colour::TAN, colour::WHITE],
        )),
        What::Offices | What::Shop => Some(colour::LIGHT_GREY),
        What::Works | What::Yard | What::Bank => Some(colour::LIGHT_GREY),
        What::Parking => Some(colour::ASPHALT),
        _ => None,
    };
    g.paint(0, 0, w, d, paved);
    let bodies = lot.bodies();
    for b in &bodies {
        if b.up == 0 {
            g.paint(b.x, b.z, b.w, b.d, None);
        }
    }
    let own = bodies.first().copied();
    match (lot.what, own) {
        (What::House, Some(own)) => garden(&mut g, own, h),
        (What::Terrace, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::LIGHT_GREY));
            // Hedges or flowers by the door.
            if chance(h, 41, 50) {
                g.fill((0, 0, 0), (door, 1), false, colour::LEAF_DARK);
                g.fill(
                    (door + 2, 0, 0),
                    (w - door - 2, 1),
                    false,
                    colour::LEAF_DARK,
                );
            } else {
                for x in (0..w).filter(|x| !(door..door + 2).contains(x)) {
                    let c = pick(h, 42 + x as u64 % 3, FLOWERS);
                    g.put("flower", x, 0, 1, 0, c);
                }
            }
            let back = own.z + own.d;
            if d - back >= 6 {
                g.fill((0, 0, d - 1), (w, 1), false, colour::LEAF_DARK);
                if chance(h, 43, 40) {
                    g.tree(range(h, 44, 0, w - 3), back + 1, leaves(h));
                }
            }
        }
        (What::Flats, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::LIGHT_GREY));
            for x in (1..w - 4).step_by(10) {
                if d - own.z - own.d >= 6 && chance(h, 50 + x as u64, 60) {
                    g.tree(x, own.z + own.d + 1, leaves(rnd(h, x as u64)));
                }
            }
        }
        (What::Works, Some(_)) => works(&mut g, lot),
        (What::Yard, _) => yard(&mut g, lot),
        (What::Parking, _) => {
            for z in (1..d - 8).step_by(12) {
                for (k, x) in (1..w - 5).step_by(5).enumerate() {
                    g.paint(x - 1, z, 1, 8, Some(colour::WHITE));
                    let hc = rnd(h, 60 + (z * 16) as u64 + k as u64);
                    if chance(hc, 0, 55) {
                        g.car(x, z, hc, pick(hc, 1, LOUD));
                    }
                }
            }
        }
        (What::Church, Some(own)) => {
            let door = own.x + own.w / 2 - 1;
            g.paint(door, 0, 2, own.z, Some(colour::TAN));
            let stone = own.look.wall;
            let (x, z) = (STUD, 7 * STUD);
            let roof = own.gable.unwrap_or(colour::DARK_GREY);
            towns::tower(g.b, (x, g.y, z), (8, STEEPLE - 5), stone, roof, h);
            if d - own.z - own.d >= 5 {
                g.tree(2, d - 5, leaves(h));
                g.tree(w - 6, d - 5, leaves(rnd(h, 9)));
            }
        }
        (What::Bank, Some(own)) => {
            for k in 0..4 {
                let x = own.x + 1 + 5 * k - (k == 3) as i64;
                g.paint(x, own.z - 1, 1, 1, None);
            }
        }
        _ => {
            // Something green in the yard behind.
            let back = own.map_or(0, |b| b.z + b.d);
            if d - back >= 6 && lot.what == What::Offices {
                g.paint(0, back + 1, w, d - back - 1, None);
                g.tree(range(h, 44, 0, w - 3), back + 1, leaves(h));
            }
        }
    }
    g.tile();
    if lot.what == What::Bank {
        // (The way down to its vault goes by the world's x, as does it all.)
        let at = lot.vault().expect("it's a bank");
        turn(&mut b, lot);
        towns::bank(wg, &mut b, at.y, at.x, at.z);
        return b.out;
    }
    let inside = Inside {
        wg,
        lot,
        core: if lot.below { None } else { Core::of(&bodies) },
        gaps: bridges.iter().filter_map(|b| b.gap(k, lot)).collect(),
    };
    for body in &bodies {
        raise(&mut b, lot.y, body, &inside);
    }
    if let (What::Tower | What::Offices, Some(top)) = (lot.what, bodies.last()) {
        roof(&mut b, lot.y, top, lot.what == What::Tower, h);
    }
    turn(&mut b, lot);
    b.out
}

/// A paved square: a fountain or a clock tower in the middle, trees in the
/// corners, and stalls with bright roofs.
pub fn square(wg: &WorldGen, at: Rect, y: i64, h: u64) -> Vec<Piece> {
    let mut b = Build::new(&wg.structures);
    let (w, d) = (at.w, at.d);
    let mut g = Ground {
        b: &mut b,
        w,
        d,
        y,
        paint: vec![None; (w * d) as usize],
    };
    let two = pick(
        h,
        1,
        &[
            [colour::LIGHT_GREY, colour::TAN],
            [colour::LIGHT_GREY, colour::WHITE],
            [colour::TAN, colour::DARK_TAN],
        ],
    );
    for j in 0..d / 4 {
        for i in 0..w / 4 {
            let c = two[((i + j) % 2) as usize];
            g.paint(4 * i, 4 * j, 4, 4, Some(c));
        }
    }
    for (x, z) in [(2, 2), (w - 6, 2), (2, d - 6), (w - 6, d - 6)] {
        g.tree(x, z, leaves(h));
    }
    let (cx, cz) = (w / 2 - 4, d / 2 - 4);
    g.paint(cx, cz, 8, 8, None);
    let fountain = chance(h, 2, 70);
    if fountain {
        towns::fountain(g.b, cx * STUD, y, cz * STUD);
    } else {
        let stone = pick(h, 3, &[colour::TAN, colour::WHITE, colour::DARK_RED]);
        towns::tower(
            g.b,
            (cx * STUD, y, cz * STUD),
            (8, 14),
            stone,
            colour::DARK_GREEN,
            h,
        );
    }
    // Stalls down two sides, clear of the trees, the middle and the way to
    // the tower's door, at the low z side.
    for x in (8..=w - 12).step_by(8) {
        for z in [3, d - 7] {
            if z + 5 > cz && z < cz + 9 || !chance(h, (10 + x * 2 + (z > 3) as i64) as u64, 60) {
                continue;
            }
            if !fountain && z < cz && x < cx + 6 && x + 4 > cx + 2 {
                continue;
            }
            for (i, j) in [(0, 0), (3, 0), (0, 3), (3, 3)] {
                g.paint(x + i, z + j, 1, 1, None);
                for k in 0..4 {
                    g.put(
                        "round_brick_1x1",
                        x + i,
                        k * COURSE,
                        z + j,
                        0,
                        colour::WHITE,
                    );
                }
            }
            let c = pick(h, (40 + x + z) as u64, LOUD);
            g.put("plate_4x4", x, 4 * COURSE, z, 0, c);
            g.put("plate_2x4", x + 1, 4 * COURSE + PLATE, z, 0, colour::WHITE);
        }
    }
    g.tile();
    let to = I64Vec3::new(at.x * STUD, 0, at.z * STUD);
    b.out.iter_mut().for_each(|p| p.0 += to);
    b.out
}

const FLOWERS: &[Colour] = &[colour::RED, colour::YELLOW, colour::WHITE, colour::PINK];

pub(super) fn leaves(h: u64) -> Colour {
    pick(
        h,
        90,
        &[
            colour::LEAF,
            colour::LEAF_DARK,
            colour::LEAF,
            colour::LEAF_LIGHT,
        ],
    )
}

/// Turn all in `b`, built facing low z, to face its street, and put it
/// there.
pub(super) fn turn(b: &mut Build, lot: &Lot) {
    let (w, d) = lot.size();
    let (x, z, turn) = (lot.at.x, lot.at.z, lot.turn);
    Frame { x, z, w, d, turn }.turn(b);
}

/// A house's garden: a path to the door, a hedge or a fence, a tree and
/// flowers, a drive with a car, or a pool behind.
fn garden(g: &mut Ground, own: Body, h: u64) {
    let (w, d) = (g.w, g.d);
    let door = own.x + own.w / 2 - 1;
    g.paint(door, 0, 2, own.z, Some(colour::TAN));
    let drive = own.x + own.w + 1;
    let has_drive = drive + 4 <= w && chance(h, 45, 75);
    if has_drive {
        g.paint(drive, 0, 4, own.z + 8, Some(colour::DARK_GREY));
        if chance(h, 46, 65) {
            g.car(drive, own.z - 2, h, pick(h, 47, LOUD));
        }
    }
    let gap =
        |x: i64| (door..door + 2).contains(&x) || has_drive && (drive..drive + 4).contains(&x);
    match rnd(h, 48) % 3 {
        0 => {
            let mut x = 0;
            while x < w {
                let n = (x..w).take_while(|&x| !gap(x)).count() as i64;
                g.fill((x, 0, 0), (n, 1), false, colour::LEAF_DARK);
                x += n + 1;
            }
        }
        1 => {
            for x in (0..=w - 4).step_by(4).filter(|&x| !(x..x + 4).any(gap)) {
                g.put("fence_1x4", x, 0, 0, 0, colour::WHITE);
            }
        }
        _ => {
            for x in (0..w).filter(|&x| !gap(x) && rnd(h, 100 + x as u64).is_multiple_of(3)) {
                g.put("flower", x, 0, 1, 0, pick(h, 49 + x as u64 % 2, FLOWERS));
            }
        }
    }
    let back = own.z + own.d;
    if d - back >= 12 && w >= 14 && chance(h, 51, 22) {
        // A pool.
        let (x, z) = (range(h, 52, 1, w - 11), back + 2);
        g.b.ring((x * STUD, g.y, z * STUD), (10, 8), 1, 0, colour::WHITE);
        g.fill((x + 1, 0, z + 1), (8, 6), false, colour::WATER);
    } else if d - back >= 5 {
        g.tree(
            range(h, 53, 0, w - 3),
            range(h, 54, back + 1, d - 3),
            leaves(h),
        );
    }
}

/// What's beside a works' hall.
fn works(g: &mut Ground, lot: &Lot) {
    if let Some((x, z, n)) = lot.chimney() {
        g.paint(x, z, 2, 2, None);
        for k in 0..n {
            let c = if k >= n - 6 && (n - k) % 4 < 2 {
                colour::WHITE
            } else {
                colour::REDDISH_BROWN
            };
            g.put("round_brick_2x2", x, k * COURSE, z, 0, c);
        }
    }
    if g.w >= 26 {
        for (k, z) in (12..g.d - 3).step_by(4).enumerate().take(3) {
            let x = g.w - 4;
            g.paint(x, z, 2, 2, None);
            for c in 0..4 {
                let tint = if (c + k as i64) % 2 == 0 {
                    colour::ORANGE
                } else {
                    colour::WHITE
                };
                g.put("round_brick_2x2", x, c * COURSE, z, 0, tint);
            }
        }
    }
}

/// Containers, and the crane over the road between them.
fn yard(g: &mut Ground, lot: &Lot) {
    for (x, z, colours) in lot.stacks() {
        g.paint(x, z, 4, 8, None);
        for (n, c) in colours.into_iter().enumerate() {
            for k in 0..CRATE {
                g.put("brick_4x8", x, (n as i64 * CRATE + k) * COURSE, z, 0, c);
            }
        }
    }
    let Some((x, z, c)) = lot.crane() else {
        return;
    };
    // Four legs, two long beams on them, and the cabin across.
    for (i, j) in [(0, 2), (10, 2), (0, 16), (10, 16)] {
        g.paint(x + i, z + j, 2, 2, None);
        for k in 0..CRANE / COURSE {
            g.put("brick_2x2", x + i, k * COURSE, z + j, 0, c);
        }
    }
    for i in [0, 10] {
        for j in 0..3 {
            g.put("brick_2x8", x + i, CRANE, z + 8 * j, 0, c);
        }
        // (Its joints covered.)
        g.put("brick_2x4", x + i, CRANE + COURSE, z, 0, c);
        for j in 0..2 {
            g.put("brick_2x8", x + i, CRANE + COURSE, z + 4 + 8 * j, 0, c);
        }
        g.put("brick_2x4", x + i, CRANE + COURSE, z + 20, 0, c);
    }
    let up = CRANE + 2 * COURSE;
    for i in [0, 6] {
        g.put("plate_4x6", x + i, up, z + 8, 1, colour::DARK_GREY);
    }
    // (Held together from over the joint.)
    g.put("brick_4x4", x + 4, up + PLATE, z + 8, 0, colour::WHITE);
    g.put("plate_4x4", x + 4, up + PLATE + COURSE, z + 8, 0, c);
}
