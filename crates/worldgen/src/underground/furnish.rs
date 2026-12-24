//! What's found down there: timbers, torches, rails and carts in mines,
//! crystals in caverns, and dripstone in the caves that have it.

use superbrick_common::orientation::Dir;
use superbrick_common::shape::TORCH_ON_WALL;

use super::*;

/// Pieces of a group, kept only if all of them fit.
struct Group<'a, 'b> {
    carver: &'a Carver<'b>,
    s: &'a Shapes,
    b: Build<'a>,
    /// Which pieces must stand on ground.
    standing: Vec<bool>,
}

impl<'a, 'b> Group<'a, 'b> {
    fn new(carver: &'a Carver<'b>, s: &'a Shapes) -> Self {
        Self {
            carver,
            s,
            b: Build::new(s),
            standing: Vec::new(),
        }
    }

    fn put(&mut self, name: &str, x: i64, y: i64, z: i64, yaw: u8, c: Colour) {
        self.b.put(name, x, y, z, yaw, c);
        self.standing.push(false);
    }

    /// A piece that must stand on ground.
    fn stand(&mut self, name: &str, x: i64, y: i64, z: i64, yaw: u8, c: Colour) {
        self.b.put(name, x, y, z, yaw, c);
        self.standing.push(true);
    }

    fn fill(&mut self, x: i64, y: i64, z: i64, w: i64, d: i64, c: Colour) {
        let before = self.b.out.len();
        self.b.fill((x, y, z), (w, d), true, c);
        self.standing.resize(self.b.out.len().max(before), false);
    }

    fn finish(self, out: &mut Vec<Piece>) {
        let ok = self
            .b
            .out
            .iter()
            .zip(&self.standing)
            .all(|(&(p, shape, o, _), &standing)| {
                self.carver.fits(p, self.s.size(shape, o), standing)
            });
        if ok {
            out.extend(self.b.out);
        }
    }
}

/// The pieces inside a mine: timbers with torches, rails, carts, chests,
/// and the crystals of its cavern.
fn mine_pieces(wg: &WorldGen, mx: i64, mz: i64) -> Arc<Vec<Piece>> {
    static KEPT: Kept<Arc<Vec<Piece>>> = Kept::new(512);
    KEPT.get((wg.seed, mx, mz), || {
        let plan = mine(wg, mx, mz);
        let furnished = plan.as_ref().as_ref().map(|m| furnish(wg, m, mx, mz));
        Arc::new(furnished.unwrap_or_default())
    })
}

fn furnish(wg: &WorldGen, m: &Mine, mx: i64, mz: i64) -> Vec<Piece> {
    let s = &wg.structures;
    let carver = Carver::new(
        wg,
        (mx * MINE - CAVE, (mx + 1) * MINE + CAVE),
        (mz * MINE - CAVE, (mz + 1) * MINE + CAVE),
    );
    let mut out = Vec::new();
    let strip = |(x0, z0, x1, z1): (i64, i64, i64, i64), along_x: bool, t: i64| {
        if along_x {
            (x0 + t * STUD, z0, x0 + (t + 1) * STUD, z1)
        } else {
            (x0, z0 + t * STUD, x1, z0 + (t + 1) * STUD)
        }
    };
    for (k, &(x0, z0, x1, z1, floor, along_x)) in m.steps.iter().enumerate() {
        if k % 4 == 2 {
            frame(
                &carver,
                &mut out,
                strip((x0, z0, x1, z1), along_x, 0),
                floor,
                k % 16 == 10,
            );
        }
    }
    for (c, &(x0, z0, x1, z1, floor, along_x)) in m.corridors.iter().enumerate() {
        let r = (x0, z0, x1, z1);
        let len = if along_x {
            (x1 - x0) / STUD
        } else {
            (z1 - z0) / STUD
        };
        let mut t = 4;
        while t < len - 1 {
            frame(
                &carver,
                &mut out,
                strip(r, along_x, t),
                floor,
                (t / 8) % 4 == 1,
            );
            t += 8;
        }
        // Rails down the middle, with now and then a cart of gold on them.
        let cart_at = cart_at(m, c);
        rails(&carver, m, c, cart_at, &mut out);
        if let Some(t) = cart_at {
            cart(&carver, &m.corridors[c], t, &mut out);
        }
    }
    for &(x, z, floor) in &m.ends {
        let mut g = Group::new(&carver, s);
        let mut b = Build::new(s);
        crate::features::treasure(&mut b, x, floor, z);
        for (i, &(p, shape, o, c)) in b.out.iter().enumerate() {
            g.b.out.push((p, shape, o, c));
            g.standing.push(i == 0);
        }
        g.finish(&mut out);
    }
    for h in &m.hollows {
        cavern_pieces(&carver, s, h, m.seed, &mut out);
    }
    out
}

/// A frame across a corridor at the strip (x0, z0)-(x1, z1), one stud deep,
/// on `floor`.
fn frame(
    carver: &Carver,
    out: &mut Vec<Piece>,
    (x0, z0, x1, z1): (i64, i64, i64, i64),
    floor: i64,
    lamp: bool,
) {
    let timber = colour::PLANKS;
    let mut g = Group::new(carver, &carver.wg.structures);
    let (far_x, far_z) = (x1 - STUD, z1 - STUD);
    for k in 0..5 {
        let y = floor + k * COURSE;
        for (x, z) in [(x0, z0), (far_x, far_z)] {
            if k == 0 {
                g.stand("brick_1x1", x, y, z, 0, timber);
            } else {
                g.put("brick_1x1", x, y, z, 0, timber);
            }
        }
    }
    g.fill(
        x0,
        floor + 5 * COURSE,
        z0,
        (x1 - x0) / STUD,
        (z1 - z0) / STUD,
        timber,
    );
    if lamp {
        // A torch on one of the posts, on the side towards the other.
        let across_x = x1 - x0 > z1 - z0;
        let (side, at) = match (across_x, chance(hash2(floor as u64, x0, z0), 0, 50)) {
            (true, true) => (Dir::NegX, (x0 + STUD, z0)),
            (true, false) => (Dir::PosX, (far_x - STUD, z0)),
            (false, true) => (Dir::NegZ, (x0, z0 + STUD)),
            (false, false) => (Dir::PosZ, (x0, far_z - STUD)),
        };
        let yaw = (0..4).find(|&k| Orientation::yaw(k).apply_dir(Dir::NegZ) == side);
        let y = floor + 2 * COURSE;
        g.put(
            TORCH_ON_WALL,
            at.0,
            y,
            at.1,
            yaw.unwrap_or(0),
            colour::FLAME,
        );
    }
    g.finish(out);
}

/// How far along corridor `c` its cart is, in studs, if it has one.
fn cart_at(m: &Mine, c: usize) -> Option<i64> {
    let (x0, z0, x1, z1, _, along_x) = m.corridors[c];
    let len = if along_x { x1 - x0 } else { z1 - z0 } / STUD;
    if !rnd(m.seed, 70 + c as u64).is_multiple_of(3) {
        return None;
    }
    let cart_at = range(m.seed, 80 + c as u64, 6, (len - 6).max(7));
    // No cart where another corridor crosses (it'd sit on its rails).
    let (cx, cz) = if along_x {
        (x0 + cart_at * STUD, z0 + STUD)
    } else {
        (x0 + STUD, z0 + cart_at * STUD)
    };
    let crossed = (m.corridors.iter().enumerate()).any(|(o, &(a0, b0, a1, b1, _, _))| {
        o != c && a0 < cx + 4 * STUD && a1 > cx && b0 < cz + 4 * STUD && b1 > cz
    });
    (!crossed).then_some(cart_at)
}

/// Rails all along corridor `c`, but for under its cart and chests.
fn rails(carver: &Carver, m: &Mine, c: usize, cart_at: Option<i64>, out: &mut Vec<Piece>) {
    let (x0, z0, x1, z1, floor, along_x) = m.corridors[c];
    let len = if along_x { x1 - x0 } else { z1 - z0 } / STUD;
    let mut t = 0;
    while t + 2 <= len {
        // Rails are two studs long: none that reach under the cart.
        if cart_at.is_some_and(|at| t + 2 > at && t < at + 4) {
            t += 2;
            continue;
        }
        // Not under a chest.
        let (rx, rz) = if along_x {
            (x0 + t * STUD, z0)
        } else {
            (x0, z0 + t * STUD)
        };
        let (rw, rd) = if along_x {
            (2 * STUD, z1 - z0)
        } else {
            (x1 - x0, 2 * STUD)
        };
        let chest = m.ends.iter().any(|&(cx, cz, _)| {
            cx < rx + rw && cx + 4 * STUD > rx && cz < rz + rd && cz + 2 * STUD > rz
        });
        if chest {
            t += 2;
            continue;
        }
        let mut g = Group::new(carver, &carver.wg.structures);
        for rail in [WIDE / 2 - 1, WIDE / 2] {
            let (x, z, yaw) = if along_x {
                (x0 + t * STUD, z0 + rail * STUD, 1)
            } else {
                (x0 + rail * STUD, z0 + t * STUD, 0)
            };
            g.stand("tile_1x2", x, floor, z, yaw, colour::DARK_GREY);
        }
        g.finish(out);
        t += 2;
    }
}

/// A cart of gold, `at` studs along a corridor.
fn cart(
    carver: &Carver,
    &(x0, z0, _, _, floor, along_x): &(i64, i64, i64, i64, i64, bool),
    at: i64,
    out: &mut Vec<Piece>,
) {
    let mut g = Group::new(carver, &carver.wg.structures);
    let (x, z) = if along_x {
        (x0 + at * STUD, z0 + STUD)
    } else {
        (x0 + STUD, z0 + at * STUD)
    };
    g.stand("plate_4x4", x, floor, z, 0, colour::DARK_GREY);
    let y = floor + PLATE;
    if along_x {
        g.put("brick_1x4", x, y, z, 1, colour::PLANKS_DARK);
        g.put("brick_1x4", x, y, z + 3 * STUD, 1, colour::PLANKS_DARK);
        g.put("brick_1x2", x, y, z + STUD, 0, colour::PLANKS_DARK);
        g.put(
            "brick_1x2",
            x + 3 * STUD,
            y,
            z + STUD,
            0,
            colour::PLANKS_DARK,
        );
    } else {
        g.put("brick_1x4", x, y, z, 0, colour::PLANKS_DARK);
        g.put("brick_1x4", x + 3 * STUD, y, z, 0, colour::PLANKS_DARK);
        g.put("brick_1x2", x + STUD, y, z, 1, colour::REDDISH_BROWN);
        g.put(
            "brick_1x2",
            x + STUD,
            y,
            z + 3 * STUD,
            1,
            colour::REDDISH_BROWN,
        );
    }
    g.put("gold_bar", x + STUD, y, z + STUD, 0, colour::GOLD);
    g.put("gold_bar", x + 2 * STUD, y, z + STUD, 0, colour::GOLD);
    g.finish(out);
}

/// Crystals in a tinted cavern, and spikes of basalt round a lake of lava.
fn cavern_pieces(carver: &Carver, s: &Shapes, h: &Hollow, seed: u64, out: &mut Vec<Piece>) {
    let Kind::Cavern(cav) = &h.kind else {
        return;
    };
    if h.tint.is_none() && h.lava.is_none() {
        return;
    }
    let c = cav.c;
    // One colour to a cavern, that goes with its walls.
    let crystals = h.tint.map(|t| {
        let suited = if t == colour::PURPLE {
            [
                colour::CRYSTAL_PINK,
                colour::CRYSTAL_AMETHYST,
                colour::CRYSTAL_RUBY,
                colour::CRYSTAL_AMBER,
            ]
        } else {
            [
                colour::CRYSTAL_BLUE,
                colour::CRYSTAL_EMERALD,
                colour::CRYSTAL_SAPPHIRE,
                colour::CRYSTAL_CLEAR,
            ]
        };
        suited[(hash2(seed ^ 0xc7a2, c.x as i64, c.z as i64) % 4) as usize]
    });
    let snap = |v: f64| (v.floor() as i64).div_euclid(3 * STUD) * 3 * STUD;
    let (x0, x1) = (snap(h.lo.x), snap(h.hi.x));
    let (z0, z1) = (snap(h.lo.z), snap(h.hi.z));
    let mut z = z0;
    while z <= z1 {
        let mut x = x0;
        while x <= x1 {
            let k = hash2(seed ^ 0xc7a1, x, z);
            let roll = k % 100;
            let want = match crystals {
                Some(_) => roll < 14,
                None => roll < 5,
            };
            if want {
                // Down from the middle to the floor.
                let mut y = (c.y as i64).div_euclid(PLATE) * PLATE;
                let lowest = h.lo.y as i64 - PLATE;
                while y > lowest && carver.open(x, y - PLATE, z) {
                    y -= PLATE;
                }
                let on_lava = h.lava.is_some_and(|l| y as f64 <= l);

                if y > lowest && carver.open(x, y, z) && !on_lava {
                    let mut g = Group::new(carver, s);
                    let big = k >> 20 & 3 == 0;
                    match crystals {
                        Some(c) => g.stand(
                            if big { "crystal_2x2" } else { "crystal_1x1" },
                            x,
                            y,
                            z,
                            0,
                            c,
                        ),
                        None => g.stand(
                            if big {
                                "stalagmite_2x2"
                            } else {
                                "stalagmite_1x1"
                            },
                            x,
                            y,
                            z,
                            0,
                            colour::BASALT,
                        ),
                    }
                    g.finish(out);
                }
            }
            x += 3 * STUD;
        }
        z += 3 * STUD;
    }
}

/// Call `emit` with every underground piece overlapping the region.
pub fn for_each(
    wg: &WorldGen,
    x: (i64, i64),
    y: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(Piece),
) {
    let s = &wg.structures;
    let mut each = |pieces: &[Piece]| {
        for &(p, shape, o, c) in pieces {
            let size = s.size(shape, o);
            let hits = p.x < x.1
                && p.x + size.x as i64 > x.0
                && p.z < z.1
                && p.z + size.z as i64 > z.0
                && p.y < y.1
                && p.y + size.y as i64 > y.0;
            if hits {
                emit((p, shape, o, c));
            }
        }
    };
    for (mx, mz) in mine_cells(x, z) {
        if may_have_mine(wg, mx, mz) {
            each(&mine_pieces(wg, mx, mz));
        }
    }
    // Caverns' own pieces, by the cave cell that plans them.
    let (cx0, cx1) = ((x.0 - CAVE).div_euclid(CAVE), (x.1 + CAVE).div_euclid(CAVE));
    let (cz0, cz1) = ((z.0 - CAVE).div_euclid(CAVE), (z.1 + CAVE).div_euclid(CAVE));
    for cz in cz0..=cz1 {
        for cx in cx0..=cx1 {
            if caves(wg, cx, cz)
                .iter()
                .any(|h| matches!(h.kind, Kind::Cavern(_)) && h.overlaps(x, z))
            {
                each(&cavern_furnishings(wg, cx, cz));
            }
        }
    }
    for cz in z.0.div_euclid(CAVE)..=(z.1 - 1).div_euclid(CAVE) {
        for cx in x.0.div_euclid(CAVE)..=(x.1 - 1).div_euclid(CAVE) {
            each(&drip::pieces(wg, cx, cz));
        }
    }
}

/// The pieces in cave cell (cx, cz)'s caverns.
fn cavern_furnishings(wg: &WorldGen, cx: i64, cz: i64) -> Arc<Vec<Piece>> {
    static KEPT: Kept<Arc<Vec<Piece>>> = Kept::new(2048);
    KEPT.get((wg.seed, cx, cz), || {
        let mut out = Vec::new();
        let caves = caves(wg, cx, cz);
        for h in (caves.iter()).filter(|h| matches!(h.kind, Kind::Cavern(_))) {
            let carver = Carver::new(
                wg,
                (h.lo.x as i64 - STUD, h.hi.x as i64 + STUD),
                (h.lo.z as i64 - STUD, h.hi.z as i64 + STUD),
            );
            cavern_pieces(&carver, &wg.structures, h, hash2(wg.seed, cx, cz), &mut out);
        }
        Arc::new(out)
    })
}
