//! What's in the rooms, stud by stud: carpet, lamps, beds and racks, and
//! what somebody left behind in the dark; and the cars in the car park. (The
//! pools are in `pools.rs`, the boiler rooms in `pipes.rs`.)

use super::furnish::Core;
use super::lobby::lobby;
use super::pipes::pipes;
use super::pools::pools;
use super::*;
use crate::city::parked_car;
use crate::features::Build;
use crate::harbour::Frame;

/// What's at one stud of a room, in plates from its floor or its ceiling.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub floor: Colour,
    pub smooth: bool,
    /// How far down the floor is, with water in it to a plate under the
    /// rest.
    pub sunk: i64,
    pub ceiling: Colour,
    /// How high it's open, if less than to the ceiling, and what's over
    /// that; and whether there's a lamp in it there.
    pub lid: Option<(i64, Colour)>,
    pub glows: bool,
    /// How much higher than elsewhere (plates) the ceiling is.
    pub up: i64,
    /// What stands there, and what hangs from the ceiling: from and to.
    pub stands: [Option<(i64, i64, Colour)>; 3],
    pub hangs: [Option<(i64, i64, Colour)>; 2],
    /// A piece of its own that lies there, and how high.
    pub lies: Option<(&'static str, i64, Colour)>,
}

impl Spot {
    pub fn new(floor: Colour, ceiling: Colour) -> Self {
        Self {
            floor,
            smooth: true,
            sunk: 0,
            ceiling,
            lid: None,
            glows: false,
            up: 0,
            stands: [None; 3],
            hangs: [None; 2],
            lies: None,
        }
    }

    /// Only its floor and ceiling: for under a doorway, or on a line
    /// between two rooms.
    pub fn bare(s: &Self) -> Self {
        Self {
            smooth: s.smooth,
            lid: s.lid,
            ..Self::new(s.floor, s.ceiling)
        }
    }
}

/// A stud in a room: from the corner inside its walls, and how wide that is.
#[derive(Clone, Copy)]
pub(super) struct In {
    pub x: i64,
    pub z: i64,
    pub u: i64,
    pub v: i64,
    pub wide: i64,
    pub long: i64,
}

impl In {
    /// How far it is to the nearest wall.
    pub fn edge(&self) -> i64 {
        let u = self.u.min(self.wide - 1 - self.u);
        u.min(self.v).min(self.long - 1 - self.v)
    }
}

/// Whether there's a lamp that's lit where the ceiling has one: in the dark
/// none, near it fewer and fewer.
pub(super) fn lit(m: &Module, n: i64) -> bool {
    let dead = if m.dim { 55 } else { 8 };
    !m.dark && rnd(m.hash, 100_u64.wrapping_add_signed(n)) % 100 >= dead
}

/// The spot at stud (x, z) of a floor, in module `k`.
pub(super) fn spot(plan: &Plan, k: usize, x: i64, z: i64) -> Spot {
    let (floor, m) = (&plan.floor, &plan.modules[k]);
    let (wide, long) = m.size();
    let at = In {
        x,
        z,
        u: x - m.lo.0 - 1,
        v: z - m.lo.1 - 1,
        wide,
        long,
    };
    let mut s = match floor.kind {
        Kind::Lobby => lobby(floor, m, at),
        Kind::Pools => pools(plan, k, at),
        Kind::Garage => garage(m, at),
        Kind::Pipes => pipes(floor, m, at),
        Kind::Hotel => hotel(m, at),
        Kind::Stores => stores(m, at),
    };
    // Something worth having, now and then where it's dark.
    let middle = (at.u, at.v) == (wide / 2, long / 2);
    let clear = s.sunk == 0 && s.stands.iter().all(Option::is_none);
    if middle && clear && m.dark && !m.is_way() && rnd(m.hash, 7) % 100 < 16 {
        s.lies = Some(match rnd(m.hash, 8) % 5 {
            0 => ("gold_bar", 0, colour::GOLD),
            _ => ("coin", 0, colour::GOLD),
        });
    }
    s
}

/// A lamp let into the ceiling every so many studs, so big.
pub(super) fn panel(at: In, every: (i64, i64), size: (i64, i64)) -> bool {
    let of = |v: i64, every: i64, size: i64| {
        let k = v.rem_euclid(every);
        let from = (every - size) / 2;
        (from..from + size).contains(&k)
    };
    of(at.x, every.0, size.0) && of(at.z, every.1, size.1)
}

fn garage(m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::ASPHALT, colour::LIGHT_GREY);
    if panel(at, (16, 10), (6, 1)) && lit(m, at.x.div_euclid(16) * 7 + at.z.div_euclid(10)) {
        s.ceiling = colour::TUBE;
    }
    if m.is_way() || m.by_stairs || at.edge() < 0 {
        return s;
    }
    if let Some(core) = Core::of(m) {
        core.draw(m, at, &mut s);
        return s;
    }
    // Bays along one side, each eight studs with its line.
    let (bay, u) = (at.u.div_euclid(8), at.u.rem_euclid(8));
    if at.long < 12 || bay * 8 + 8 > at.wide || at.v >= 12 {
        return s;
    }
    if u == 0 {
        s.floor = colour::WHITE;
        return s;
    }
    s
}

/// Put cars in some of the bays, like those in cities.
pub(super) fn put_cars(c: &mut Canvas, wg: &WorldGen, plan: &Plan) {
    const PAINT: [Colour; 8] = [
        colour::DARK_RED,
        colour::DARK_BLUE,
        colour::SAND_GREEN,
        colour::TAN,
        colour::WHITE,
        colour::TEAL,
        colour::BLACK,
        colour::RUST,
    ];
    for m in &plan.modules {
        let (wide, long) = m.size();
        if m.is_way() || m.by_stairs || long < 12 || Core::of(m).is_some() {
            continue;
        }
        for bay in 0..wide / 8 {
            let h = rnd(m.hash, 60 + bay as u64);
            if rnd(m.hash, 50 + bay as u64) % 100 >= 34 {
                continue;
            }
            let mut b = Build::new(&wg.structures);
            let paint = PAINT[(h % 8) as usize];
            parked_car(&mut b, (0, plan.floor.floor, 0), h, paint);
            // Nose in, or backed in.
            Frame {
                x: m.lo.0 + 1 + bay * 8 + 2 + (h >> 20 & 1) as i64,
                z: m.lo.1 + 2 + (h >> 24 & 1) as i64,
                w: 4,
                d: 8,
                turn: 2 * (h >> 16 & 1) as u8,
            }
            .turn(&mut b);
            for p in b.out {
                c.set(wg, p);
            }
        }
    }
}

fn hotel(m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::CARPET_RED, colour::CREAM);
    if panel(at, (10, 10), (2, 2)) && lit(m, at.x.div_euclid(10) * 7 + at.z.div_euclid(10)) {
        s.ceiling = colour::TUBE;
    }
    s
}

fn stores(m: &Module, at: In) -> Spot {
    /// How high (plates) its shelves are.
    const SHELVES: [i64; 3] = [9, 24, 39];
    let mut s = Spot::new(colour::ASPHALT, colour::DARK_GREY);
    if at.edge() < 0 {
        return s;
    }
    // Lamps on long wires.
    if panel(at, (18, 18), (2, 4)) && lit(m, at.x.div_euclid(18) * 7 + at.z.div_euclid(18)) {
        s.hangs[0] = Some((15, 16, colour::TUBE));
        if at.x.rem_euclid(18) == 8 && at.z.rem_euclid(18) == 8 {
            s.hangs[1] = Some((0, 15, colour::METAL));
        }
        return s;
    }
    let u = (at.u - 2).rem_euclid(7);
    if m.is_way() || m.by_stairs || u > 2 || at.edge() < 2 {
        return s;
    }
    let row = (at.u - 2).div_euclid(7);
    if (at.v - 2) % 8 == 0 {
        s.stands[0] = Some((0, 45, colour::DARK_BLUE));
        return s;
    }
    let slot = (at.v - 2).div_euclid(4);
    // (Three things to a stud: a shelf is part of what's on it.)
    for (k, up) in SHELVES.into_iter().enumerate() {
        let h = rnd(m.hash, 80 + (row * 64 + slot * 8) as u64 + k as u64);
        let full = h % 100 < 62 && (at.v - 2) % 4 != 3;
        const OF: [Colour; 4] = [colour::PLANKS, colour::TAN, colour::PLANKS, colour::CREAM];
        s.stands[k] = Some(if full {
            let high = 4 + (h >> 8) as i64 % 7;
            (up, up + high, OF[(h >> 16) as usize % 4])
        } else {
            (up, up + 1, colour::ORANGE)
        });
        if !full && u == 1 && (at.v - 2) % 4 == 1 && h % 100 > 95 {
            s.lies = Some(("gold_bar", up + 1, colour::GOLD));
        }
    }
    s
}
