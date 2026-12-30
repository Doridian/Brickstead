//! What's in the rooms, stud by stud: carpet, pools and lamps, cars, pipes,
//! beds and racks, and what somebody left behind in the dark.

use super::*;

/// What's at one stud of a room, in plates from its floor or its ceiling.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spot {
    pub floor: Colour,
    pub smooth: bool,
    /// How far down the floor is, with water in it to a plate under the
    /// rest.
    pub sunk: i64,
    pub ceiling: Colour,
    /// What stands there, and what hangs from the ceiling: from and to.
    pub stands: [Option<(i64, i64, Colour)>; 3],
    pub hangs: [Option<(i64, i64, Colour)>; 2],
    /// A piece of its own that lies there, and how high.
    pub lies: Option<(&'static str, i64, Colour)>,
}

impl Spot {
    fn new(floor: Colour, ceiling: Colour) -> Self {
        Self {
            floor,
            smooth: true,
            sunk: 0,
            ceiling,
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
            ..Self::new(s.floor, s.ceiling)
        }
    }
}

/// A stud in a room: from the corner inside its walls, and how wide that is.
#[derive(Clone, Copy)]
struct In {
    x: i64,
    z: i64,
    u: i64,
    v: i64,
    wide: i64,
    long: i64,
}

impl In {
    /// How far it is to the nearest wall.
    fn edge(&self) -> i64 {
        let u = self.u.min(self.wide - 1 - self.u);
        u.min(self.v).min(self.long - 1 - self.v)
    }
}

/// Whether there's a lamp that's lit where the ceiling has one: in the dark
/// none, near it fewer and fewer.
fn lit(m: &Module, n: i64) -> bool {
    let dead = if m.dim { 55 } else { 8 };
    !m.dark && rnd(m.hash, 100_u64.wrapping_add_signed(n)) % 100 >= dead
}

/// The spot at stud (x, z) of `floor`, in module `m`.
pub(super) fn spot(floor: &Floor, m: &Module, x: i64, z: i64) -> Spot {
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
        Kind::Pools => pools(floor, m, at),
        Kind::Garage => garage(m, at),
        Kind::Pipes => pipes(m, at),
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
fn panel(at: In, every: (i64, i64), size: (i64, i64)) -> bool {
    let of = |v: i64, every: i64, size: i64| {
        let k = v.rem_euclid(every);
        let from = (every - size) / 2;
        (from..from + size).contains(&k)
    };
    of(at.x, every.0, size.0) && of(at.z, every.1, size.1)
}

fn lobby(floor: &Floor, m: &Module, at: In) -> Spot {
    let damp = gradient2(floor.seed ^ 3, at.x as f64 / 26.0, at.z as f64 / 26.0) > 0.38;
    let carpet = if damp {
        colour::DARK_TAN
    } else {
        colour::CARPET
    };
    let mut s = Spot::new(carpet, colour::CREAM);
    if panel(at, (8, 8), (4, 2)) && lit(m, at.x.div_euclid(8) * 7 + at.z.div_euclid(8)) {
        s.ceiling = colour::TUBE;
    }
    // A box or two that nobody came back for.
    if !m.is_way() && !m.by_stairs && rnd(m.hash, 30).is_multiple_of(11) {
        let (u, v) = (at.wide - 1 - at.u, at.long - 1 - at.v);
        if u < 3 && v < 3 {
            s.stands[0] = Some((0, 6, colour::PLANKS));
        } else if u < 2 && v < 6 && v > 3 {
            s.stands[0] = Some((0, 3, colour::PLANKS));
        }
    }
    s
}

fn pools(floor: &Floor, m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::POOL_TILE, colour::WHITE);
    if m.by_stairs {
        return s;
    }
    let edge = at.edge();
    let dice = rnd(m.hash, 40) % 100;
    if m.is_way() {
        // Some of the ways through are under a little water.
        if dice < 34 && edge >= 0 {
            s.sunk = 3;
        }
        return s;
    }
    let rim = 1 + (rnd(m.hash, 41) % 2) as i64;
    if dice >= 66 || at.wide < 7 || at.long < 7 || edge < rim {
        return s;
    }
    let deep = 3 * (3 + (rnd(m.hash, 42) % 6) as i64);
    // Steps down into it along one side.
    let step = 3 * (at.v - rim + 1);
    s.sunk = deep.min(step).min(DEEPEST);
    let lamps = rnd(m.hash, 43).is_multiple_of(3);
    if lamps && s.sunk == deep && at.u % 5 == 2 && at.v % 5 == 2 {
        s.floor = colour::TUBE;
    }
    // An island of a pillar in some.
    if rnd(m.hash, 44).is_multiple_of(4) && at.wide > 9 && at.long > 9 {
        let off = (at.u - at.wide / 2).abs().max((at.v - at.long / 2).abs());
        if off < 2 {
            s.sunk = 0;
            s.stands[0] = Some((0, (floor.ceiling - floor.floor) / PLATE, colour::POOL_TILE));
        }
    }
    s
}

fn garage(m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::ASPHALT, colour::LIGHT_GREY);
    if panel(at, (16, 10), (6, 1)) && lit(m, at.x.div_euclid(16) * 7 + at.z.div_euclid(10)) {
        s.ceiling = colour::TUBE;
    }
    if m.is_way() || m.by_stairs || at.edge() < 0 {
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
    if rnd(m.hash, 50 + bay as u64) % 100 < 30 {
        s.stands = car(rnd(m.hash, 60 + bay as u64), u - 1, at.v - 1);
    }
    s
}

/// A car, 6 studs wide and 10 long, at (u, v) from its corner.
fn car(h: u64, u: i64, v: i64) -> [Option<(i64, i64, Colour)>; 3] {
    const PAINT: [Colour; 6] = [
        colour::DARK_RED,
        colour::DARK_BLUE,
        colour::SAND_GREEN,
        colour::TAN,
        colour::WHITE,
        colour::TEAL,
    ];
    let paint = PAINT[(h % 6) as usize];
    if !(0..6).contains(&u) || !(0..10).contains(&v) {
        return [None; 3];
    }
    let side = u == 0 || u == 5;
    let wheel = side && matches!(v, 1 | 2 | 7 | 8);
    let low = if wheel {
        Some((0, 3, colour::ASPHALT))
    } else {
        Some((2, 3, colour::DARK_GREY))
    };
    let body = Some((3, 6, paint));
    let cabin = (2..8).contains(&v).then(|| {
        let post = side && matches!(v, 2 | 7);
        (6, 9, if post { paint } else { colour::BLUE_GLASS })
    });
    [low, body, cabin]
}

fn pipes(m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::DARK_GREY, colour::DARK_GREY);
    if at.edge() < 0 {
        return s;
    }
    // Pipes along the ways through, up by the ceiling.
    let across = match m.at {
        (_, 0) => Some((at.v, at.long)),
        (0, _) => Some((at.u, at.wide)),
        _ => None,
    };
    if let Some((k, wide)) = across {
        s.hangs[0] = match wide - 1 - k {
            0 => Some((1, 4, colour::RUST)),
            1 => Some((1, 3, colour::SAND_GREEN)),
            _ if k == 0 => Some((1, 3, colour::DARK_RED)),
            _ if k == 1 => Some((2, 4, colour::METAL)),
            _ => None,
        };
    }
    if panel(at, (9, 9), (2, 2)) && lit(m, at.x.div_euclid(9) * 7 + at.z.div_euclid(9)) {
        s.ceiling = colour::TUBE;
        s.hangs = [None; 2];
    }
    if across.is_none() && !m.by_stairs && at.wide > 6 && at.long > 6 {
        boiler(m, at, &mut s);
    }
    s
}

/// A boiler in the middle of a room, with its fire.
fn boiler(m: &Module, at: In, s: &mut Spot) {
    let (u, v) = (at.u - at.wide / 2, at.v - at.long / 2);
    if rnd(m.hash, 70).is_multiple_of(3) || u.abs() > 2 || v.abs() > 1 {
        return;
    }
    let of = if u.abs() == 2 {
        colour::METAL
    } else {
        colour::RUST
    };
    s.stands[0] = Some((0, 12, of));
    if u == 0 && v == 1 && !m.dark {
        s.stands = [
            Some((0, 3, of)),
            Some((3, 5, colour::FLAME)),
            Some((5, 12, of)),
        ];
    }
    if u == 0 && v == 0 {
        s.hangs[0] = Some((0, 18, of));
    }
}

fn hotel(m: &Module, at: In) -> Spot {
    // Squares of two reds, set out in fours.
    let odd = (at.x.div_euclid(4) + at.z.div_euclid(4)).rem_euclid(2) == 0;
    let carpet = if odd {
        colour::DARK_RED
    } else {
        colour::REDDISH_BROWN
    };
    let mut s = Spot::new(carpet, colour::CREAM);
    if panel(at, (10, 10), (2, 2)) && lit(m, at.x.div_euclid(10) * 7 + at.z.div_euclid(10)) {
        s.ceiling = colour::TUBE;
    }
    if m.is_way() || m.by_stairs || at.edge() < 0 || at.wide < 9 || at.long < 9 {
        return s;
    }
    // A bed with its head to a wall without a door, and a table by it.
    let (u, v) = match (m.north, m.west) {
        (Way::Wall, _) => (at.u - 2, at.v),
        (_, Way::Wall) => (at.v - 2, at.u),
        _ => return s,
    };
    s.stands[0] = match (u, v) {
        (0..4, 0) => Some((0, 7, colour::PLANKS_DARK)),
        (0..4, 1) => Some((0, 5, colour::WHITE)),
        (0..4, 2..7) => Some((0, 4, colour::DARK_RED)),
        (4, 0..2) => Some((0, 4, colour::PLANKS_DARK)),
        _ => None,
    };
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
