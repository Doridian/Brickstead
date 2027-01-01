//! A body's walls, storey by storey, and its roof.

use super::*;

/// A storey's walls: glass as the look has it, a door in the front of the
/// lowest.
pub(super) struct Wall {
    look: Look,
    door: bool,
    /// Under an awning (on the last course) or over balconies (on the
    /// first): where the front leaves out a course for them.
    awning: bool,
    balconies: bool,
}

impl Wall {
    fn course(&self, c: i64, side: usize, i: i64, len: i64) -> Option<Colour> {
        let Look {
            wall, glass, face, ..
        } = self.look;
        let front = side == 0;
        let mid = len / 2;
        if front && self.door && c < 5 && (mid - 1..mid + 1).contains(&i) {
            return None;
        }
        // The front and back have the corners.
        let corner = side < 2 && (i == 0 || i == len - 1);
        if front && self.awning {
            if c == 5 && !corner && i < 1 + (len - 2) / 2 * 2 {
                return None;
            }
            let framed = (mid - 2..mid + 2).contains(&i);
            let shown = c < 4 && !corner && !(self.door && framed);
            return Some(if shown { glass } else { wall });
        }
        if front && self.balconies && c == 0 && balcony(i, len) {
            return None;
        }
        if front && self.door && (mid - 2..mid + 2).contains(&i) {
            return Some(wall);
        }
        let shown = match face {
            Face::Pairs => {
                (1..=4).contains(&c) && i >= 2 && i < len - 2 && (i % 4 == 1 || i % 4 == 2)
            }
            Face::Wide => {
                (1..=4).contains(&c) && i >= 1 && i < len - 1 && (1..=3).contains(&(i % 6))
            }
            Face::Ribbon => (2..=4).contains(&c) && !corner,
            Face::Curtain => c <= 4 && !corner,
        };
        Some(if shown { glass } else { wall })
    }
}

/// Whether there's a balcony at stud `i` of a front `len` long: four studs
/// of every eight.
fn balcony(i: i64, len: i64) -> bool {
    i >= 2 && (i - 2) % 8 < 4 && i - (i - 2) % 8 + 4 <= len - 2
}

/// A row of plates that stick out `out` studs from the front of a wall
/// (whose outside is at `z`) in place of a course of it: two studs wide
/// each, of these colours in turn. They're on top of the course's three
/// plates if `high`, else at the bottom.
fn ledge(
    b: &mut Build,
    (x, y, z): (i64, i64, i64),
    n: i64,
    out: i64,
    c: [Colour; 2],
    wall: Colour,
    high: bool,
) {
    let own = if high { 2 * PLATE } else { 0 };
    for k in 0..n / 2 {
        let c = c[(k % 2) as usize];
        b.fill(
            (x + 2 * k * STUD, y + own, z - out * STUD),
            (2, out + 1),
            true,
            c,
        );
    }
    for up in [0, PLATE, 2 * PLATE].into_iter().filter(|&up| up != own) {
        b.fill((x, y + up, z), (n, 1), true, wall);
    }
}

/// Build a part of a building, standing on `ground`.
pub(super) fn raise(b: &mut Build, ground: i64, body: &Body, inside: &Inside) {
    let (x, y, z) = (body.x * STUD, ground + body.up, body.z * STUD);
    let (w, d) = (body.w, body.d);
    let look = body.look;
    if body.up == 0 {
        let floor = if body.gable.is_some() {
            colour::PLANKS_DARK
        } else {
            colour::LIGHT_GREY
        };
        let mut things = inside.furnish(body, 0, y);
        tiles(b, body, y, &things, floor);
        b.out.append(&mut things);
        let gate = match body.make {
            Make::Hall(_) if body.gable.is_none() => 6,
            Make::Storeys(_) if body.door == Door::None => 0,
            _ => 2,
        };
        if gate > 0 {
            towns::sill(b, (x, y, z), w, gate, floor);
        }
    }
    match body.make {
        Make::Cottage => {
            let roof = body.gable;
            for c in 0..5 {
                let window = (c == 2 || c == 3).then_some(look.glass);
                towns::wall_course(b, (x, y + c * COURSE, z), (w, d), look.wall, window, true);
            }
            let top = y + 5 * COURSE;
            towns::gable_roof(b, (x, top, z), (w, d), roof.unwrap_or(look.trim), look.wall);
            return;
        }
        Make::Hall(n) => {
            let gate = if body.gable.is_some() { 2 } else { 6 };
            let tall = if body.gable.is_some() { 5 } else { 7 };
            for c in 0..n {
                let band = if body.gable.is_some() {
                    (2..=5).contains(&c)
                } else {
                    c == n - 3 || c == n - 2
                };
                towns::wall_ring(b, (x, y + c * COURSE, z), (w, d), &|side, i, len| {
                    let mid = (len - gate) / 2;
                    if side == 0 && c < tall && (mid..mid + gate).contains(&i) {
                        None
                    } else if band
                        && i >= 1
                        && i < len - 1
                        && i % 4 != 0
                        && !(side == 0 && (mid - 1..=mid + gate).contains(&i))
                    {
                        Some(look.glass)
                    } else {
                        Some(look.wall)
                    }
                });
            }
            let top = y + n * COURSE;
            match body.gable {
                Some(roof) => {
                    towns::deck(b, x, top, z, w, d, look.wall);
                    towns::gable_roof(b, (x, top + 2 * PLATE, z), (w, d), roof, look.wall);
                }
                None => {
                    towns::deck(b, x, top, z, w, d, look.trim);
                    // A roof like a saw: slopes with glass behind.
                    let top = top + 2 * PLATE;
                    for j in (0..=d - 4).step_by(4) {
                        let z = z + j * STUD;
                        towns::slope_row(b, x, top, z, w, 2, look.trim);
                        b.fill((x, top, z + 2 * STUD), (w, 1), false, look.glass);
                    }
                }
            }
            return;
        }
        Make::Storeys(_) => {}
    }
    let Make::Storeys(n) = body.make else {
        return;
    };
    let shop = matches!(body.door, Door::Shop(_));
    let first = body.up / STOREY;
    let walls = |b: &mut Build, s: i64, wall: &Wall| {
        for c in 0..6 {
            let y = y + s * STOREY + c * COURSE;
            towns::wall_ring(b, (x, y, z), (w, d), &|side, i, len| {
                let (i, j) = match side {
                    0 => (i, 0),
                    1 => (i, d - 1),
                    2 => (0, i + 1),
                    _ => (w - 1, i + 1),
                };
                let open = c < 5 && inside.is_open(first + s, body.x + i, body.z + j);
                if open {
                    None
                } else {
                    wall.course(c, side, [i, i, j - 1, j - 1][side], len)
                }
            });
        }
    };
    // What's over storey `s`, open where the stairs come up.
    let deck = |b: &mut Build, s: i64, c: Colour| {
        let last = s + 1 == n && inside.lot.bodies().last().is_some_and(|t| t.up == body.up);
        let hole = inside.core.filter(|_| !last).map(|c| c.hole(first + s));
        let solid = |i: i64, j: i64| !hole.is_some_and(|h| h.holds(body.x + i, body.z + j));
        let at = (x, y + s * STOREY + 6 * COURSE, z);
        towns::deck_round(b, at, (w, d), c, &solid);
    };
    let wall = |ground: bool| Wall {
        look,
        door: ground && body.door != Door::None,
        awning: ground && shop,
        balconies: !ground && body.door == Door::Balconies,
    };
    let over = |s: i64| if s + 1 == n { look.trim } else { look.wall };
    walls(b, 0, &wall(true));
    deck(b, 0, over(0));
    if body.up > 0 {
        b.out.append(&mut inside.furnish(body, first, y));
    }
    if let Door::Shop(c) = body.door {
        let at = (x + STUD, y + 5 * COURSE, z);
        // (High, for people to walk under.)
        ledge(
            b,
            at,
            (w - 2) / 2 * 2,
            2,
            [c, colour::WHITE],
            look.wall,
            true,
        );
    }
    for s in 1..n {
        let wall = wall(false);
        walls(b, s, &wall);
        if wall.balconies {
            let y = y + s * STOREY;
            for i in (0..w).filter(|&i| balcony(i, w) && (i - 2) % 8 == 0) {
                ledge(
                    b,
                    (x + i * STUD, y, z),
                    4,
                    2,
                    [look.trim; 2],
                    look.wall,
                    false,
                );
                let (fx, fy) = (x + i * STUD, y + PLATE);
                b.put("fence_1x4", fx, fy, z - 2 * STUD, 0, look.trim);
            }
        }
        deck(b, s, over(s));
        b.out
            .append(&mut inside.furnish(body, first + s, y + s * STOREY));
    }
    let top = y + n * STOREY;
    match body.gable {
        Some(roof) => towns::gable_roof(b, (x, top, z), (w, d), roof, look.wall),
        None => towns::wall_course(b, (x, top, z), (w, d), look.trim, None, false),
    }
}

/// What's on a flat roof: a lift house, and on a tower a mast with a light;
/// on others tanks, or a garden.
pub(super) fn roof(b: &mut Build, ground: i64, top: &Body, tower: bool, h: u64) {
    let y = ground + top.up + top.walls();
    let (w, d) = (top.w, top.d);
    if w < 10 || d < 10 {
        return;
    }
    let at = |i: i64, j: i64| ((top.x + i) * STUD, (top.z + j) * STUD);
    let (i, j) = (w / 2 - 2, d / 2 - 2);
    let (x, z) = at(i, j);
    for k in 0..2 {
        b.put("brick_4x4", x, y + k * COURSE, z, 0, colour::LIGHT_GREY);
    }
    if tower && chance(h, 70, 45) {
        let n = range(h, 71, 6, 15);
        let (x, z) = at(i + 1, j + 1);
        for k in 0..n {
            let c = if k % 4 < 2 {
                colour::WHITE
            } else {
                colour::RED
            };
            b.put("round_brick_1x1", x, y + (2 + k) * COURSE, z, 0, c);
        }
        towns::solar_lamp(b, x, y + (2 + n) * COURSE, z);
    } else if chance(h, 72, 50) {
        // Boxes and pipes for the air.
        for (i, j) in [(2, 2), (w - 4, 2), (2, d - 4), (w - 4, d - 4)] {
            if chance(h, (73 + i + j) as u64, 60) {
                let (x, z) = at(i, j);
                b.put("brick_2x2", x, y, z, 0, colour::WHITE);
                b.put("round_plate_2x2", x, y + COURSE, z, 0, colour::DARK_GREY);
            }
        }
    } else if !tower {
        for (i, j) in [(1, 1), (w - 3, 1), (1, d - 3), (w - 3, d - 3)] {
            let (x, z) = at(i, j);
            b.put("brick_2x2", x, y, z, 0, colour::SOIL);
            b.put("brick_2x2", x, y + COURSE, z, 0, leaves(h));
        }
    }
}
