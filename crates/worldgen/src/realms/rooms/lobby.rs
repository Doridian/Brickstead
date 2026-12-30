//! The papered rooms: small ones, halls that are one great room, some of
//! them two floors high with a gallery round them ([`Space`]), and walls
//! that stand about for no reason at all ([`Oddity`]).

use super::things::{In, Spot, lit, panel};
use super::*;

/// Where in its block the well is that joins two floors in a tall hall
/// (studs), from and to; its rim is the first and last of them.
const VOID: (i64, i64) = (30, 58);
/// How high (plates) the wall is round it upstairs.
const PARAPET: i64 = 6;

/// What a block of the papered rooms is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Space {
    Rooms,
    Hall,
    /// A hall two floors high, and what's round it upstairs.
    Tall,
    Gallery,
}

impl Space {
    /// That of block `b` of `floor`: rooms, if it's no floor of them, or
    /// there are stairs.
    pub fn of(seed: u64, floor: &Floor, b: (i64, i64)) -> Self {
        if floor.kind != Kind::Lobby {
            return Self::Rooms;
        }
        // (Every other floor may be joined to the one over it.)
        let lower = floor.nth % 2 == 1;
        let dice = |f: &Floor| rnd(cell(f.seed ^ 0x5bace, b.0, b.1), 0) % 100;
        let is_tall = |low: &Floor, high: &Floor| {
            let free = |f: &Floor| f.has_stairs(seed, b) == (false, false);
            dice(low) < 75 && free(low) && free(high)
        };
        if lower {
            if floor.above(seed).is_some_and(|a| is_tall(floor, &a)) {
                return Self::Tall;
            }
        } else if let Some(low) = Floor::all(seed, floor.depth).nth(floor.nth + 1)
            && is_tall(&low, floor)
        {
            return Self::Gallery;
        }
        match dice(floor) {
            _ if floor.has_stairs(seed, b) != (false, false) => Self::Rooms,
            0..45 => Self::Hall,
            _ => Self::Rooms,
        }
    }
}

/// Whether stud (x, z) is in a tall hall's well, or on its rim.
pub(super) fn in_well(x: i64, z: i64) -> bool {
    [x, z]
        .iter()
        .all(|v| (VOID.0..VOID.1).contains(&v.rem_euclid(BLOCK)))
}

pub(super) fn is_rim(x: i64, z: i64) -> bool {
    let edge = |v: i64| [VOID.0, VOID.1 - 1].contains(&v.rem_euclid(BLOCK));
    in_well(x, z) && (edge(x) || edge(z))
}

/// Whether all of a module is in the well, so there's no floor to it.
#[cfg(test)]
pub(super) fn is_void(m: &Module) -> bool {
    m.space == Space::Gallery && in_well(m.lo.0 - 1, m.lo.1 - 1) && in_well(m.hi.0 + 1, m.hi.1 + 1)
}

/// Take out what's between the hall `low` and the floor over it, or build
/// the parapet on its rim.
pub(super) fn open_up(c: &mut Canvas, (x, z): (i64, i64), low: &Floor, high: &Floor) {
    if !is_rim(x, z) {
        c.clear(x, z, low.floor, high.ceiling);
        return;
    }
    c.clear(x, z, low.floor, low.ceiling);
    let top = high.floor + PARAPET * PLATE;
    c.clear(x, z, high.floor, high.ceiling);
    c.column(x, z, low.ceiling, top, |_| colour::WALLPAPER);
    c.column(x, z, top - PLATE, top, |_| colour::PLANKS_DARK);
    c.smooth(x, z, top - PLATE);
}

/// How much further up than elsewhere (plates) a ceiling may be: there's room
/// for that, and for furniture sunk into the floor over it.
pub(super) const UP: i64 = 5;

/// How a room without anything odd in it isn't as high as the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rise {
    Usual,
    /// The ceiling's down to so many plates, or further up.
    Low(i64),
    High,
    /// The floor's a step up.
    Step,
}

impl Rise {
    fn of(floor: &Floor, m: &Module) -> Self {
        if m.space != Space::Rooms || m.is_way() || m.by_stairs || m.solid {
            return Self::Usual;
        }
        match rnd(m.hash, 116) % 100 {
            0..18 => Self::Low(15),
            18..30 => Self::Low(18),
            // (Over the highest floor there's no room.)
            30..60 if floor.nth > 0 => Self::High,
            60..85 if !super::furnish::is_furnished(floor, m) => Self::Step,
            _ => Self::Usual,
        }
    }

    fn at(self, s: &mut Spot) {
        match self {
            Self::Usual => {}
            Self::Low(high) => {
                s.glows = s.ceiling == colour::TUBE;
                s.lid = Some((high, colour::CREAM));
            }
            Self::High => s.up = UP,
            Self::Step => s.stands[0] = Some((0, 3, colour::CARPET)),
        }
    }
}

/// What stands about in a room, or hangs from its ceiling, for no reason.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Oddity {
    /// Walls that don't get to the ones round them: one, two at an angle or
    /// crossed, two side by side, three round a corner of nothing.
    Wall,
    Angle,
    Cross,
    Pair,
    Pocket,
    /// A wall one can look over.
    Low,
    /// A doorway with no more wall to it than it needs.
    Doorway,
    Pillar,
    /// The ceiling's lower for a bit.
    Soffit,
}

impl Oddity {
    const ALL: [Self; 9] = [
        Self::Wall,
        Self::Angle,
        Self::Cross,
        Self::Pair,
        Self::Pocket,
        Self::Low,
        Self::Doorway,
        Self::Pillar,
        Self::Soffit,
    ];

    /// What's in a module, if anything is: more often in halls.
    fn of(m: &Module) -> Option<Self> {
        let few = match m.space {
            Space::Rooms => 40,
            Space::Hall => 62,
            Space::Tall => 45,
            Space::Gallery => 0,
        };
        let (wide, long) = m.size();
        let there = !m.is_way() && !m.by_stairs && !m.solid && wide.min(long) >= 7;
        (there && rnd(m.hash, 110) % 100 < few)
            .then(|| Self::ALL[(rnd(m.hash, 111) % Self::ALL.len() as u64) as usize])
    }

    /// What there is of it at a stud: from and to (plates), or if it hangs.
    fn at(self, m: &Module, at: In) -> Option<(i64, i64)> {
        const ALL: Option<(i64, i64)> = Some((0, 1000));
        // (Two studs or more to walk round it, whatever it is.)
        if at.edge() < 2 {
            return None;
        }
        let turned = rnd(m.hash, 112).is_multiple_of(2);
        let (u, v, wide, long) = match turned {
            true => (at.v, at.u, at.long, at.wide),
            false => (at.u, at.v, at.wide, at.long),
        };
        let some =
            |k: u64, lo: i64, hi: i64| lo + (rnd(m.hash, k) % (hi - lo).max(1) as u64) as i64;
        // A wall along v at `a`, and one along u at `b`.
        let (a, b) = (some(113, 2, wide - 2), some(114, 2, long - 2));
        let (along, over) = (u == a, v == b);
        let is = match self {
            // (Not always all the way.)
            Self::Wall => along && v < long - 2 - some(115, 0, long / 3),
            Self::Angle => (along && v <= b) || (over && u <= a),
            Self::Cross => along || (over && (u - a).abs() <= 4),
            Self::Pair => {
                let a = some(113, 2, (wide - 6).max(3));
                u == a && v < long - 3 || u == a + 4 && v > 2
            }
            Self::Pocket => {
                let (a, b) = (wide / 2, long / 2);
                let (p, q) = ((u - a).abs(), (v - b).abs());
                p.max(q) == 3 && v - b != 3
            }
            Self::Low => return along.then_some((0, 9)),
            Self::Doorway => {
                let off = (v - long / 2).abs();
                let door = off < 2;
                return (u == wide / 2 && off < 4).then_some((if door { 15 } else { 0 }, 1000));
            }
            Self::Pillar => (a..a + 3).contains(&u) && (b..b + 2).contains(&v),
            Self::Soffit => return None,
        };
        is.then_some(ALL).flatten()
    }
}

/// Whether there's anything in a module that furniture would be in the way
/// of.
pub(super) fn is_odd(m: &Module) -> bool {
    Oddity::of(m).is_some()
}

pub(super) fn lobby(floor: &Floor, m: &Module, at: In) -> Spot {
    let mut s = Spot::new(colour::CARPET, colour::CREAM);
    let n = at.x.div_euclid(8) * 7 + at.z.div_euclid(8);
    if panel(at, (8, 8), (4, 2)) && lit(m, n) {
        s.ceiling = colour::TUBE;
        // (From a ceiling that high too little gets down.)
        if m.space == Space::Tall && in_well(at.x, at.z) && !is_rim(at.x, at.z) {
            s.ceiling = colour::CREAM;
            s.hangs[0] = Some((26, 27, colour::TUBE));
            if (at.x.rem_euclid(8), at.z.rem_euclid(8)) == (3, 3) {
                s.hangs[1] = Some((0, 26, colour::METAL));
            }
        }
    }
    if at.edge() < 0 {
        return s;
    }
    let Some(odd) = Oddity::of(m) else {
        Rise::of(floor, m).at(&mut s);
        return s;
    };
    if odd == Oddity::Soffit && at.edge() >= 2 && !(m.space == Space::Tall) {
        s.hangs[0] = Some((0, 5, colour::WALLPAPER));
        s.ceiling = colour::CREAM;
    }
    if let Some((from, to)) = odd.at(m, at) {
        s.hangs = [None; 2];
        s.stands[0] = Some((from, to, colour::WALLPAPER));
        if from == 0 {
            s.stands[1] = Some((0, 1, colour::DARK_TAN));
        }
        if odd == Oddity::Low {
            s.stands[2] = Some((to - 1, to, colour::PLANKS_DARK));
        }
    }
    s
}
