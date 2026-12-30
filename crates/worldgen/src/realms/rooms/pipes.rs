//! The boiler rooms: corridors under a low lid, with pipes that run on and
//! on along them and leak, and tall rooms off them with boilers, tanks and
//! machines in.
//!
//! Where steam comes out there's a small metal cone, set in a wall or on a
//! boiler's back. The client looks for those (`terrain/look.rs`), so one
//! that's taken away is quiet.

use super::things::{In, Spot, lit, panel};
use super::*;
use crate::features::Build;

/// How high (plates) the corridors are.
const LID: i64 = 27;
/// How high (units over the floor) the lowest pipes along z are, and those
/// along x, which go over them.
const ALONG_Z: i64 = 64;
const ALONG_X: i64 = 84;
/// How long (units) each piece of a pipe is.
const PIECE: i64 = COURSE;

/// What's in a room off the corridors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Plant {
    Boilers(Drums),
    Tanks,
    Machine,
}

/// Boilers lying side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drums {
    /// They lie along x, or else along z.
    along_x: bool,
    /// How wide each one's part of the room is, half as wide as one, where
    /// it starts and how long it is (studs).
    lane: i64,
    r: i64,
    from: i64,
    long: i64,
    /// How high (plates) its middle is.
    mid: i64,
}

impl Drums {
    fn of(wide: i64, long: i64) -> Self {
        let along_x = wide > long;
        let (across, along) = if along_x { (long, wide) } else { (wide, long) };
        let lane = if across >= 20 { across / 2 } else { across };
        let r = match lane {
            13.. => 4,
            9.. => 3,
            _ => 2,
        };
        Self {
            along_x,
            lane,
            r,
            from: 3,
            long: (along - 5).min(14),
            mid: 3 + (5 * r + 1) / 2,
        }
    }

    /// Where stud (u, v) is along the one it's by, and how far from its
    /// middle in half studs.
    fn place(&self, u: i64, v: i64) -> (i64, i64) {
        let (c, a) = if self.along_x { (v, u) } else { (u, v) };
        let c = if c >= 2 * self.lane {
            -9
        } else {
            c % self.lane
        };
        (a - self.from, 2 * c + 1 - self.lane)
    }

    /// From where to where (plates) it is, `q` half studs from its middle.
    fn span(&self, q: i64) -> Option<(i64, i64)> {
        let left = 100 * self.r * self.r - 25 * q * q;
        let half = ((left.max(0) as f64).sqrt() / PLATE as f64) as i64;
        (left > 0 && half > 0).then_some((self.mid - half, self.mid + half))
    }
}

/// What's in module `m`, if there's anything.
pub(super) fn plant(m: &Module) -> Option<Plant> {
    let (wide, long) = m.size();
    if m.is_way() || m.by_stairs || m.solid || wide < 7 || long < 7 {
        return None;
    }
    Some(match rnd(m.hash, 70) % 8 {
        0..5 => Plant::Boilers(Drums::of(wide, long)),
        5..7 => Plant::Tanks,
        _ => Plant::Machine,
    })
}

/// What paint is on what's in `m`.
fn paint(m: &Module) -> Colour {
    const PAINT: [Colour; 5] = [
        colour::RUST,
        colour::SAND_GREEN,
        colour::DARK_RED,
        colour::RUST_DARK,
        colour::DARK_BLUE,
    ];
    PAINT[(rnd(m.hash, 71) % 5) as usize]
}

/// Yellow and black, for the floor round what's hot.
fn hazard(at: In) -> Colour {
    if (at.x + at.z).rem_euclid(4) < 2 {
        colour::YELLOW
    } else {
        colour::ASPHALT
    }
}

pub(super) fn pipes(floor: &Floor, m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::DARK_GREY, colour::DARK_GREY);
    if m.is_way() {
        s.lid = Some((LID, colour::DARK_GREY));
        let lamp = panel(at, (9, 9), (2, 2));
        s.glows = lamp && lit(m, at.x.div_euclid(9) * 7 + at.z.div_euclid(9));
        return s;
    }
    if at.edge() < 0 {
        return s;
    }
    match plant(m) {
        Some(Plant::Boilers(d)) => boiler(floor, m, &d, at, &mut s),
        Some(Plant::Tanks) => tank(floor, m, at, &mut s),
        Some(Plant::Machine) => machine(floor, m, at, &mut s),
        None => {}
    }
    // Lamps on wires, where there's room for them.
    let lamp = panel(at, (9, 9), (2, 2));
    if s.stands == [None; 3] && lamp && lit(m, at.x.div_euclid(9) * 7 + at.z.div_euclid(9)) {
        s.hangs[0] = Some((12, 13, colour::TUBE));
        if at.x.rem_euclid(9) == 3 && at.z.rem_euclid(9) == 3 {
            s.hangs[1] = Some((0, 12, colour::METAL));
        }
    }
    s
}

/// A boiler on its saddles: a drum with bands round it, a fire in its front
/// and a flue up from its back.
fn boiler(floor: &Floor, m: &Module, d: &Drums, at: In, s: &mut Spot) {
    let (a, q) = d.place(at.u, at.v);
    let half = 2 * d.r;
    if (-1..=d.long).contains(&a) && q.abs() <= half + 1 {
        s.floor = hazard(at);
    }
    let Some((lo, hi)) = d.span(q).filter(|_| (0..d.long).contains(&a)) else {
        return;
    };
    let band = a == 0 || a == d.long - 1 || a % 4 == 2;
    let of = if band { colour::DARK_GREY } else { paint(m) };
    let door = d.mid - 4;
    if a == 0 && q.abs() <= 2 {
        // (In the dark the fires are out: nothing there lights anything.)
        let fire = if m.dark {
            colour::ASPHALT
        } else {
            colour::FLAME
        };
        s.stands = [
            Some((lo, door, of)),
            Some((door, d.mid, fire)),
            Some((d.mid, hi, of)),
        ];
        return;
    }
    s.stands[0] = Some((lo, hi, of));
    if (a == 1 || a == d.long - 2) && q.abs() < half - 1 {
        s.stands[1] = Some((0, lo, colour::DARK_GREY));
    }
    if (d.long - 3..d.long - 1).contains(&a) && q.abs() <= 1 {
        s.stands[2] = Some((hi, floor.high(), colour::RUST_DARK));
    }
}

/// Tanks standing in rows.
fn tank(floor: &Floor, m: &Module, at: In, s: &mut Spot) {
    /// How far apart they are (studs), and how wide.
    const EVERY: i64 = 9;
    const WIDE: i64 = 6;
    // (As many as there's room for, in the middle.)
    let place = |k: i64, room: i64| {
        let n = ((room - 2 + EVERY - WIDE) / EVERY).max(0);
        let k = k - (room - (n * EVERY - (EVERY - WIDE))) / 2;
        let there = k >= 0 && k < n * EVERY && k % EVERY < WIDE;
        there.then_some((2 * (k % EVERY) + 1 - WIDE, k / EVERY))
    };
    let (Some((p, i)), Some((q, j))) = (place(at.u, at.wide), place(at.v, at.long)) else {
        return;
    };
    if p * p + q * q > WIDE * WIDE {
        return;
    }
    let high = 21 + 3 * (rnd(m.hash, 80 + (i * 8 + j) as u64) % 4) as i64;
    s.stands = [
        Some((0, 3, colour::DARK_GREY)),
        Some((3, high - 2, paint(m))),
        Some((high - 2, high, colour::DARK_GREY)),
    ];
    if p.abs() <= 1 && q.abs() <= 1 {
        s.hangs[0] = Some((0, floor.high() - high, colour::METAL));
    }
}

/// A great machine, and pipes up the wall behind it.
fn machine(floor: &Floor, m: &Module, at: In, s: &mut Spot) {
    let (u, v) = (at.u - at.wide / 2 + 3, at.v - at.long / 2 + 2);
    if (0..6).contains(&u) && (0..4).contains(&v) {
        s.stands[0] = Some((0, 3, colour::DARK_GREY));
        s.stands[1] = Some((3, 12, paint(m)));
        let top = (1..5).contains(&u) && (1..3).contains(&v);
        s.stands[2] = top.then_some((12, 17, colour::DARK_GREY));
        return;
    }
    if (-1..7).contains(&u) && (-1..5).contains(&v) {
        s.floor = hazard(at);
    }
    if m.north == Way::Wall && at.v == 0 && at.u % 3 == 1 {
        let of = [colour::RUST, colour::COPPER, colour::DARK_RED][(at.u / 3 % 3) as usize];
        s.stands[0] = Some((0, floor.high(), of));
    }
}

/// The way a piece has to be turned for its top to be towards `dir`.
fn facing(dir: Dir) -> Orientation {
    let turned = Orientation::all().find(|o| o.apply_dir(Dir::PosY) == dir);
    turned.expect("one of them does")
}

/// Pipes high along those walls of a room that have no way through, with a
/// red wheel on one to shut it by.
fn put_along_walls(
    m: &Module,
    floor: &Floor,
    put: &mut impl FnMut(&str, I64Vec3, Orientation, Colour),
    (to_x, to_z): (Orientation, Orientation),
) {
    const PAINT: [Colour; 3] = [colour::RUST, colour::DARK_RED, colour::SAND_GREEN];
    let (wide, long) = m.size();
    let (x, z) = ((m.lo.0 + 1) * STUD, (m.lo.1 + 1) * STUD);
    for (k, wall, along, o) in [(0, m.north, wide, to_x), (1, m.west, long, to_z)] {
        if wall != Way::Wall {
            continue;
        }
        // (One wall's over the other's, where they meet.)
        let up = floor.floor + (18 + 11 * k) * PLATE;
        let of = |i: i64| PAINT[((rnd(m.hash, 95) + (i + k) as u64) % 3) as usize];
        let n = along * STUD / PIECE;
        let valve = 1 + (rnd(m.hash, 96 + k as u64) % (n - 2).max(1) as u64) as i64;
        for i in 0..n {
            let at = |out: i64, up: i64| match k {
                0 => I64Vec3::new(x + i * PIECE, up, z + out),
                _ => I64Vec3::new(x + out, up, z + i * PIECE),
            };
            let collar = i % 5 == 2;
            let paint = |c: Colour| if collar { colour::DARK_GREY } else { c };
            put("round_brick_2x2", at(0, up), o, paint(of(0)));
            put("round_brick_1x1", at(0, up + 6 * PLATE), o, paint(of(1)));
            if i == valve {
                let out = if k == 0 { to_z } else { to_x };
                put("round_plate_2x2", at(2 * STUD, up), out, colour::RED);
            }
        }
    }
}

/// Put in what's round, in pieces of its own: the pipes along the corridors,
/// and what lets off steam.
pub(super) fn put_pipes(c: &mut Canvas, wg: &WorldGen, plan: &Plan, block: (i64, i64)) {
    let floor = &plan.floor;
    let mut b = Build::new(&wg.structures);
    let s = b.s;
    let mut put = |name: &str, at: I64Vec3, o: Orientation, of: Colour| {
        b.out.push((at, s.get(name), o, of));
    };
    // The corridors' first and last studs, inside their walls.
    let (x0, z0) = (
        lines(floor.seed, 0, block.0)[0],
        lines(floor.seed, 1, block.1)[0],
    );
    let (x1, z1) = (block.0 * BLOCK + WELL.0, block.1 * BLOCK + WELL.0);
    let h = |axis: i64, at: i64| cell(floor.seed ^ 0x919e, axis, at);
    let (to_x, to_z) = (facing(Dir::PosX), facing(Dir::PosZ));
    for (along_x, o, up, from, (first, last), h) in [
        (true, to_x, ALONG_X, block.0, (z0, z1), h(0, block.1)),
        (false, to_z, ALONG_Z, block.1, (x0, x1), h(1, block.0)),
    ] {
        const PAINT: [Colour; 4] = [
            colour::RUST,
            colour::SAND_GREEN,
            colour::DARK_RED,
            colour::LIGHT_GREY,
        ];
        let of = |k: u64| PAINT[((h >> 8) + k) as usize % 4];
        let runs = [
            ("round_brick_2x2", last - 3, up, of(0), 7),
            ("round_brick_1x1", first + 1, up, of(1), 9),
            ("round_brick_1x1", first + 1, up + STUD, of(2), 11),
        ];
        let start = from * SIZE;
        for k in (start - PIECE).div_euclid(PIECE)..=(start + SIZE - 1).div_euclid(PIECE) {
            for (name, across, up, of, collar) in runs {
                let (a, b) = (k * PIECE, across * STUD);
                let (x, z) = if along_x { (a, b) } else { (b, a) };
                let of = if k.rem_euclid(collar) == 0 {
                    colour::DARK_GREY
                } else {
                    of
                };
                put(name, I64Vec3::new(x, floor.floor + up, z), o, of);
            }
        }
    }
    for m in plan.modules.iter().filter(|m| plant(m).is_some()) {
        put_along_walls(m, floor, &mut put, (to_x, to_z));
    }
    let steam = "cone_1x1";
    for m in plan.modules.iter().filter(|m| !m.solid) {
        let (wide, long) = m.size();
        let (x, z) = (m.lo.0 + 1, m.lo.1 + 1);
        let at = |u: i64, up: i64, v: i64| {
            I64Vec3::new((x + u) * STUD, floor.floor + up * PLATE, (z + v) * STUD)
        };
        let some = |k: u64, room: i64| 1 + (rnd(m.hash, k) % (room - 2).max(1) as u64) as i64;
        let leaks = rnd(m.hash, 90) % 100 < 55;
        let up = 6 + (rnd(m.hash, 91) % 5) as i64;
        match (m.at, plant(m)) {
            ((1.., 0), _) if leaks && m.north == Way::Wall => {
                put(steam, at(some(92, wide), up, 0), to_z, colour::METAL);
            }
            ((0, 1..), _) if leaks && m.west == Way::Wall => {
                put(steam, at(0, up, some(92, long)), to_x, colour::METAL);
            }
            // A boiler's safety valve.
            (_, Some(Plant::Boilers(d))) => {
                let (a, c) = (d.from + d.long / 2, d.lane / 2);
                let (u, v) = if d.along_x { (a, c) } else { (c, a) };
                if let Some((_, top)) = d.span(d.place(u, v).1) {
                    put(steam, at(u, top, v), Orientation::yaw(0), colour::METAL);
                }
            }
            _ => {}
        }
    }
    for p in b.out {
        c.set(wg, p);
    }
}
