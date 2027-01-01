//! The pools: small ones in rooms of their own, halls that are one big pool
//! with slides into it, and canals under round vaults that one wades
//! through ([`Bath`]). Water goes on from room to room wherever there's no
//! wall between.

use super::things::{In, Spot, lit};
use super::*;
use crate::features::Build;

/// How far (plates) the canals' vaults start over the floor, and how high
/// they are at least before a door.
const SPRING: i64 = 12;
const BY_DOOR: i64 = 18;
/// How high (plates) one goes down a slide from.
const SLIDE_TOP: i64 = 21;
/// Where in its block the first slide's rail is, and its stairs' first step
/// (studs).
const SLIDE_AT: (i64, i64) = (26, 27);

/// What a block of the pools is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bath {
    Rooms,
    Hall,
    Canals,
}

impl Bath {
    /// That of a block with (`stairs`) or without stairs in it.
    pub fn of(floor: &Floor, (bx, bz): (i64, i64), stairs: bool) -> Self {
        match rnd(cell(floor.seed ^ 0xba7, bx, bz), 0) % 100 {
            _ if stairs => Self::Rooms,
            0..45 => Self::Hall,
            45..80 => Self::Canals,
            _ => Self::Rooms,
        }
    }
}

/// What's past one side of a module: how one gets there, and how deep its
/// water is.
#[derive(Clone, Copy)]
pub(super) struct Side {
    way: Way,
    deep: i64,
}

impl Side {
    /// Whether the water goes on there.
    fn wet(&self) -> bool {
        self.way == Way::Open && self.deep > 0
    }
}

/// How deep (plates) a module's water is at its deepest.
fn basin(m: &Module) -> i64 {
    let deep = |most: u64| 9 + 3 * (rnd(m.block, 42) % most) as i64;
    let dice = rnd(m.hash, 40) % 100;
    if m.solid || m.by_stairs {
        return 0;
    }
    match (m.bath, m.is_way()) {
        (Bath::Hall, true) => 3 * (rnd(m.block, 41) % 100 < 70) as i64,
        (Bath::Hall, false) => (deep(6) + 6).min(DEEPEST),
        (Bath::Canals, true) => 6,
        (Bath::Canals, false) if dice < 60 => deep(3),
        (Bath::Rooms, true) if dice < 34 => 3,
        (Bath::Rooms, false) if dice < 66 => deep(3),
        _ => 0,
    }
}

/// What's past `m`'s sides: towards -x, -z, +x and +z.
fn sides(plan: &Plan, m: &Module) -> [Side; 4] {
    let (x, z) = m.here;
    let to = |x: i64, z: i64, way: fn(&Module, &Module) -> Way| match plan.module(x, z) {
        Some(o) => Side {
            way: way(m, o),
            deep: basin(o),
        },
        None => Side {
            way: Way::Wall,
            deep: 0,
        },
    };
    [
        to(x - 1, z, |m, _| m.west),
        to(x, z - 1, |m, _| m.north),
        to(x + 1, z, |_, o| o.west),
        to(x, z + 1, |_, o| o.north),
    ]
}

/// How far down (plates) the floor is at (u, v) of a module, which may be on
/// its line to the one before.
fn sunk(m: &Module, sides: &[Side; 4], at: In) -> i64 {
    let mine = basin(m);
    let on_line = [(at.u < 0, sides[0]), (at.v < 0, sides[1])];
    if mine == 0 || (on_line.iter()).any(|(on, side)| *on && !side.wet()) {
        return 0;
    }
    let (u, v) = (at.u.max(0), at.v.max(0));
    let off = [u, v, at.wide - 1 - u, at.long - 1 - v];
    let shore = (sides.iter().zip(off))
        .filter(|(s, _)| !s.wet())
        .map(|(_, d)| d)
        .min()
        .unwrap_or(i64::MAX / 8);
    let deep = if mine <= 6 {
        // Shallow right up to the walls.
        mine.min(3 * (shore + 1))
    } else {
        let rim = match m.bath {
            Bath::Hall => 2,
            _ => 1 + (rnd(m.block, 43) % 2) as i64,
        };
        if shore < rim {
            return 0;
        }
        // Steps down into it from the side towards -z.
        let north = &sides[1];
        match north.wet() {
            true if north.deep >= mine => mine,
            true => mine.min(north.deep + 3 * (v + 1)),
            false => mine.min(3 * (v - rim + 1)),
        }
    };
    // (Between two a step, if they aren't alike.)
    (on_line.iter())
        .filter(|(on, side)| *on && side.deep != mine)
        .fold(deep, |deep, (_, side)| deep.min(side.deep.min(3)))
}

/// How high (plates) the vault is over the floor of a canal or a room by
/// one.
fn vault(m: &Module, sides: &[Side; 4], at: In) -> i64 {
    let over = |c: i64, wide: i64| {
        if !(0..wide).contains(&c) {
            return 0;
        }
        let half = wide as f64 / 2.0;
        let off = (c as f64 + 0.5 - half) / half;
        let rise = (2.4 * half).min(28.0);
        SPRING + (rise * (1.0 - off * off).max(0.0).sqrt()) as i64
    };
    let (along_x, along_z) = (over(at.v, at.long), over(at.u, at.wide));
    let high = match m.at {
        (0, 0) => along_x.max(along_z),
        (_, 0) => along_x,
        (0, _) => along_z,
        _ if at.wide > at.long => along_x,
        _ => along_z,
    };
    // Cut into before a door.
    let by = |side: &Side, k: i64, off: i64, wide: i64| {
        let there = match side.way {
            Way::Door(a, b) => (a..b).contains(&(k + 1)),
            Way::Open => true,
            Way::Wall => false,
        };
        there && off <= wide / 2
    };
    let door = by(&sides[0], at.v, at.u, at.wide)
        || by(&sides[1], at.u, at.v, at.long)
        || by(&sides[2], at.v, at.wide - 1 - at.u, at.wide)
        || by(&sides[3], at.u, at.long - 1 - at.v, at.long);
    if door { high.max(BY_DOOR) } else { high }
}

/// What's at a stud of module `k`, or of the open line to the one before.
pub(super) fn pools(plan: &Plan, k: usize, at: In) -> Spot {
    let (floor, m) = (&plan.floor, &plan.modules[k]);
    let mut s = Spot::new(colour::POOL_TILE, colour::WHITE);
    let sides = &plan.sides[k];
    s.sunk = sunk(m, sides, at);
    if m.bath == Bath::Canals && !m.solid {
        let high = vault(m, sides, at);
        s.lid = Some((high, colour::POOL_TILE));
        let (c, wide, along) = match m.at {
            (0, 0) => (0, 8, 0),
            (_, 0) => (at.v, at.long, at.x),
            (0, _) => (at.u, at.wide, at.z),
            _ if at.wide > at.long => (at.v, at.long, at.x),
            _ => (at.u, at.wide, at.z),
        };
        let mid = (2 * c + 1 - wide).abs() < 2;
        s.glows = mid && along.rem_euclid(9) < 3 && lit(m, along.div_euclid(9));
    }
    if m.shaft
        && SHAFT_AT.contains(&at.x.rem_euclid(BLOCK))
        && SHAFT_AT.contains(&at.z.rem_euclid(BLOCK))
    {
        s.sunk = SHAFT;
        return s;
    }
    if s.sunk == 0 {
        return s;
    }
    let deep = basin(m);
    let lamps = !m.dark && rnd(m.block, 44) % 100 < 45;
    if lamps && deep > 6 && s.sunk == deep && at.x.rem_euclid(6) == 2 && at.z.rem_euclid(6) == 2 {
        s.floor = colour::TUBE;
    }
    // An island of a pillar in some.
    let island = m.bath == Bath::Rooms && at.wide > 9 && at.long > 9 && deep > 6;
    if island && rnd(m.hash, 44).is_multiple_of(4) {
        let off = (at.u - at.wide / 2).abs().max((at.v - at.long / 2).abs());
        if off < 2 {
            s.sunk = 0;
            s.stands[0] = Some((0, floor.high(), colour::POOL_TILE));
        }
    }
    s
}

impl Plan {
    /// What's past the sides of each of its modules, for the pools.
    pub(super) fn find_sides(&mut self) {
        self.sides = (self.modules.iter()).map(|m| sides(self, m)).collect();
    }
}

/// How the slides of a block are painted, if it's a hall: what their rails
/// are.
fn slides(floor: &Floor, block: (i64, i64), stairs: bool) -> Option<Colour> {
    let h = cell(floor.seed ^ 0x511d, block.0, block.1);
    let hall = Bath::of(floor, block, stairs) == Bath::Hall;
    let paint = [colour::RED, colour::BLUE, colour::TEAL, colour::WHITE];
    (hall && rnd(h, 1) % 100 < 75).then(|| paint[(rnd(h, 2) % 4) as usize])
}

/// Put slides into the big pool of `block`: stairs up along -z, a landing,
/// and two of them side by side down towards +z.
pub(super) fn put_slides(
    c: &mut Canvas,
    wg: &WorldGen,
    floor: &Floor,
    block: (i64, i64),
    stairs: bool,
) {
    let Some(rail) = slides(floor, block, stairs) else {
        return;
    };
    let (x0, z0) = (block.0 * BLOCK + SLIDE_AT.0, block.1 * BLOCK + SLIDE_AT.1);
    let up = |plates: i64| floor.floor + plates * PLATE;
    let bottom = up(-DEEPEST - 1);
    let steps = SLIDE_TOP / 3;
    let (land, from) = (z0 + steps, z0 + steps + 3);
    // The stairs, and the landing, with a rail round it.
    for (x, z) in (z0..from).flat_map(|z| (x0..x0 + 12).map(move |x| (x, z))) {
        let side = x == x0 || x == x0 + 11;
        let top = if z < land {
            3 * (z - z0 + 1)
        } else {
            SLIDE_TOP
        };
        c.column(x, z, bottom, up(top), |_| colour::POOL_TILE);
        c.smooth(x, z, up(top - 1));
        if side {
            c.column(x, z, up(top), up(top + 6), |_| rail);
        }
    }
    // Down a course every three studs, on legs.
    let mut b = Build::new(&wg.structures);
    for k in 0..steps {
        let (z, y) = (from + 3 * k, up(SLIDE_TOP - 3 * (k + 1)));
        for x in [x0 + 1, x0 + 7] {
            b.put("slope_33_4x3", x * STUD, y, z * STUD, 0, colour::SLIDE);
        }
        for v in z..z + 3 {
            for x in [x0, x0 + 5, x0 + 6, x0 + 11] {
                c.column(x, v, y - PLATE, y + 5 * PLATE, |_| rail);
                if k % 3 == 1 && v == z + 1 {
                    c.column(x, v, bottom, y - PLATE, |_| colour::WHITE);
                }
            }
        }
    }
    for p in b.out {
        c.set(wg, p);
    }
}
