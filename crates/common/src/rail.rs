//! Rails: the ways along each of their pieces (`pieces/rails.rs`), for the
//! wheels that hold to them, and which pieces lie about.
//!
//! In a piece's own frame its ways go from z = 0 towards +z, their middle
//! [`MID`] from the side it begins at. (Facing +z, +x is to the left.) A way
//! can be gone along from either end, so a bend to the left is one to the
//! right as well.

use std::f64::consts::FRAC_PI_2;

use glam::{DMat3, DVec3, I64Vec3, IVec3};

use crate::lattice::WorldBox;
use crate::orientation::Orientation;
use crate::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use crate::world::{Brick, World};

/// How far the middle of the way is from the side of its bed, each rail's
/// middle from that of the way, and how high the rails' tops are.
pub const MID: i32 = 50;
pub const GAUGE: i32 = 40;
pub const TOP: i32 = 8;
/// The radius of a wheel for rails where it rolls on them: no other wheel has
/// it ([`crate::kinetic::KineticKind::Wheel`]).
pub const WHEEL: i32 = 17;
/// How long straight pieces are, and how far from what they go round the
/// middles of bends are.
pub const LONG: i32 = 160;
/// (Straight on over points: as far as their bend's bed reaches.)
pub const OVER: i32 = 200;
pub const SHORT: i32 = 40;
pub const TURN: i32 = 150;
pub const WIDE: i32 = 270;
/// How steep a ramp is, how high it climbs, and how high a piece that leads
/// on to one or off it does.
pub const GRADE: f64 = 0.3;
pub const CLIMB: i32 = 48;
pub const EASE: i32 = 24;

/// What piece of a railway it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rail {
    Straight,
    Short,
    Curve,
    Wide,
    /// From level up on to a ramp.
    Foot,
    Ramp,
    /// Off a ramp on to what's level up there.
    Head,
    /// Points: one goes straight on over them, or off to the left or right.
    LeftOn,
    LeftOff,
    RightOn,
    RightOff,
}

/// A way along a piece.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// So long, `mid` from the side of its piece.
    Straight {
        long: i32,
        mid: i32,
    },
    /// A quarter round of this radius: to the left, or (beginning that far
    /// from its piece's side) to the right.
    Bend {
        radius: i32,
        left: bool,
    },
    Foot,
    Ramp,
    Head,
}

/// Where the middle of a way is, between the tops of its rails, and which way
/// it goes there (a unit long).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub at: DVec3,
    pub along: DVec3,
}

impl Way {
    /// To the left of it, level.
    pub fn left(&self) -> DVec3 {
        DVec3::new(self.along.z, 0.0, -self.along.x).normalize()
    }
}

/// The two states of points each way, as they're built first.
pub const POINTS: [[&str; 2]; 2] = [
    ["rail_points_left", "rail_points_left_set"],
    ["rail_points_right", "rail_points_right_set"],
];

const STRAIGHT: Line = Line::Straight {
    long: LONG,
    mid: MID,
};
const LEFT: Line = Line::Bend {
    radius: TURN,
    left: true,
};
const OVER_LEFT: Line = Line::Straight {
    long: OVER,
    mid: MID,
};
/// Points to the right begin as far over as they turn.
const OVER_RIGHT: Line = Line::Straight {
    long: OVER,
    mid: TURN,
};
const RIGHT: Line = Line::Bend {
    radius: TURN,
    left: false,
};

impl Rail {
    pub const ALL: [(Rail, &'static str); 11] = [
        (Rail::Straight, "rail_straight"),
        (Rail::Short, "rail_short"),
        (Rail::Curve, "rail_curve"),
        (Rail::Wide, "rail_curve_wide"),
        (Rail::Foot, "rail_ramp_foot"),
        (Rail::Ramp, "rail_ramp"),
        (Rail::Head, "rail_ramp_top"),
        (Rail::LeftOn, POINTS[0][0]),
        (Rail::LeftOff, POINTS[0][1]),
        (Rail::RightOn, POINTS[1][0]),
        (Rail::RightOff, POINTS[1][1]),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    /// Its ways, the one that's set first.
    pub fn lines(self) -> &'static [Line] {
        match self {
            Rail::Straight => &[STRAIGHT],
            Rail::Short => &[Line::Straight {
                long: SHORT,
                mid: MID,
            }],
            Rail::Curve => &[LEFT],
            Rail::Wide => &[Line::Bend {
                radius: WIDE,
                left: true,
            }],
            Rail::Foot => &[Line::Foot],
            Rail::Ramp => &[Line::Ramp],
            Rail::Head => &[Line::Head],
            Rail::LeftOn => &[OVER_LEFT, LEFT],
            Rail::LeftOff => &[LEFT, OVER_LEFT],
            Rail::RightOn => &[OVER_RIGHT, RIGHT],
            Rail::RightOff => &[RIGHT, OVER_RIGHT],
        }
    }

    pub fn is_points(self) -> bool {
        self.lines().len() > 1
    }
}

impl Line {
    /// How long it is, seen from above.
    pub fn long(self) -> f64 {
        match self {
            Line::Straight { long, .. } => long as f64,
            Line::Bend { radius, .. } => radius as f64 * FRAC_PI_2,
            _ => LONG as f64,
        }
    }

    /// The way after `s` of [`Self::long`].
    pub fn way(self, s: f64) -> Way {
        let top = TOP as f64;
        let at = |x: i32, y: f64| DVec3::new(x as f64, top + y, s);
        let (at, along) = match self {
            Line::Straight { mid, .. } => (at(mid, 0.0), DVec3::Z),
            Line::Bend { radius, left } => {
                let r = radius as f64;
                let (sin, cos) = (s / r).sin_cos();
                let out = r * (1.0 - cos);
                let (x, side) = if left {
                    (MID as f64 + out, 1.0)
                } else {
                    (r - out, -1.0)
                };
                let along = DVec3::new(side * sin, 0.0, cos);
                (DVec3::new(x, top, r * sin), along)
            }
            _ => {
                let (up, steep) = self.rise(s);
                (at(MID, up), DVec3::new(0.0, steep, 1.0).normalize())
            }
        };
        Way { at, along }
    }

    /// How far up it is after `s`, and how steep.
    pub fn rise(self, s: f64) -> (f64, f64) {
        let long = LONG as f64;
        match self {
            Line::Foot => (GRADE * s * s / (2.0 * long), GRADE * s / long),
            Line::Ramp => (GRADE * s, GRADE),
            Line::Head => (GRADE * (s - s * s / (2.0 * long)), GRADE * (1.0 - s / long)),
            _ => (0.0, 0.0),
        }
    }

    /// How far along it is beside `p`, past its ends as well.
    pub fn beside(self, p: DVec3) -> f64 {
        let Line::Bend { radius, left } = self else {
            return p.z;
        };
        let r = radius as f64;
        let out = if left { r + MID as f64 - p.x } else { p.x };
        if p.z < 0.0 {
            p.z
        } else if out < 0.0 {
            self.long() - out
        } else {
            r * p.z.atan2(out)
        }
    }
}

/// Which shapes are rails.
#[derive(Clone, Debug)]
pub struct Rails(Vec<(ShapeId, Rail)>);

impl Rails {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let all = Rail::ALL.iter();
        Self(
            all.filter_map(|(r, name)| Some((reg.by_name(name)?, *r)))
                .collect(),
        )
    }

    pub fn of(&self, shape: ShapeId) -> Option<Rail> {
        // (They're next to each other, and nearly everything asked about is
        // no rail.)
        let (first, last) = (self.0.first()?.0, self.0.last()?.0);
        if !(first.0..=last.0).contains(&shape.0) {
            return None;
        }
        self.0.iter().find(|r| r.0 == shape).map(|r| r.1)
    }

    /// The rails in `world` in reach of `near` that lie with their feet down:
    /// no others carry anything.
    pub fn near(&self, reg: &ShapeRegistry, world: &World, near: WorldBox) -> Vec<Track> {
        let mut out = Vec::new();
        world.query(reg, near, |_, brick| {
            if let Some(rail) = self.of(brick.kind.shape) {
                out.extend(Track::of(reg, rail, &brick));
            }
        });
        out
    }
}

/// A piece of track where it's been put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub rail: Rail,
    pub pos: I64Vec3,
    /// Where its own frame's corner is, and how that's turned.
    corner: DVec3,
    turned: DMat3,
}

impl Track {
    pub fn of(reg: &ShapeRegistry, rail: Rail, brick: &Brick) -> Option<Self> {
        let axis = |v: IVec3| brick.orient.apply(v);
        if axis(IVec3::Y) != IVec3::Y {
            return None;
        }
        let corner = brick.pos
            + reg
                .get(brick.kind.shape)?
                .placement_offset(brick.orient)
                .as_i64vec3();
        Some(Self {
            rail,
            pos: brick.pos,
            corner: corner.as_dvec3(),
            turned: DMat3::from_cols(
                axis(IVec3::X).as_dvec3(),
                DVec3::Y,
                axis(IVec3::Z).as_dvec3(),
            ),
        })
    }

    pub fn to_own(&self, p: DVec3) -> DVec3 {
        self.turned.transpose() * (p - self.corner)
    }

    /// The way along `line` of it after `s`, in the world.
    pub fn way(&self, line: Line, s: f64) -> Way {
        let w = line.way(s);
        Way {
            at: self.corner + self.turned * w.at,
            along: self.turned * w.along,
        }
    }
}

/// `rail` put where it goes on from `from`, along its way `line`, or back
/// along it from its end: that, and where it ends. None if it's steeper or
/// less steep there, or `from` isn't at whole units.
pub fn laid(
    reg: &ShapeRegistry,
    (rail, line, back): (Rail, Line, bool),
    colour: Colour,
    from: Way,
) -> Option<(Brick, Way)> {
    let (s, end, sign) = if back {
        (line.long(), 0.0, -1.0)
    } else {
        (0.0, line.long(), 1.0)
    };
    let shape = reg.by_name(rail.name())?;
    let mut brick = Brick {
        kind: BrickKind { shape, colour },
        pos: I64Vec3::ZERO,
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    (0..4).find_map(|turn| {
        brick.orient = Orientation::yaw(turn);
        brick.pos = I64Vec3::ZERO;
        let start = Track::of(reg, rail, &brick)?.way(line, s);
        let off = from.at - start.at;
        if (start.along * sign).dot(from.along) < 0.9999 || (off - off.round()).length() > 1e-6 {
            return None;
        }
        brick.pos = off.round().as_i64vec3();
        let mut to = Track::of(reg, rail, &brick)?.way(line, end);
        to.along *= sign;
        Some((brick, to))
    })
}

/// `brick`, a piece of track, put on to the end of `target` that's nearest to
/// `hit`: turned as it is if that goes on from there, else the next way round
/// that does. None if `target` isn't track, or nothing of it does.
pub fn onto_end(reg: &ShapeRegistry, target: &Brick, brick: &Brick, hit: DVec3) -> Option<Brick> {
    let rail = |b: &Brick| {
        let name = &reg.get(b.kind.shape)?.name;
        Some(Rail::ALL.iter().find(|r| r.1 == name)?.0)
    };
    let (theirs, mine) = (rail(target)?, rail(brick)?);
    let track = Track::of(reg, theirs, target)?;
    Track::of(reg, mine, brick)?;
    let ends = theirs.lines().iter().flat_map(|&line| {
        let (mut first, last) = (track.way(line, 0.0), track.way(line, line.long()));
        first.along = -first.along;
        [first, last]
    });
    let far = |w: &Way| w.at.distance_squared(hit);
    let end = ends.min_by(|a, b| far(a).total_cmp(&far(b)))?;
    let turns = |b: &Brick| {
        let same = |q: &u8| brick.orient.then(Orientation::yaw(*q)) == b.orient;
        (0..4).find(same).unwrap_or(4)
    };
    let ways = mine.lines().iter().flat_map(|&l| [(l, false), (l, true)]);
    ways.filter_map(|(l, back)| laid(reg, (mine, l, back), brick.kind.colour, end))
        .map(|(b, _)| b)
        .min_by_key(turns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect;

    #[test]
    fn any_piece_goes_on_from_any_other_as_steep_without_a_kink_and_holds_on_to_it() {
        let reg = ShapeRegistry::builtin();
        let steep = |l: Line, s: f64| l.rise(s).1;
        for (a, _) in Rail::ALL {
            for &line in a.lines() {
                let begins = steep(line, 0.0);
                let from = Way {
                    at: DVec3::new(1000.0, 408.0, -720.0),
                    along: DVec3::new(1.0, begins, 0.0).normalize(),
                };
                let first = laid(&reg, (a, line, false), crate::colour::RED, from);
                let (first, end) = first.expect("it goes on from there");
                let ways = Rail::ALL
                    .iter()
                    .flat_map(|(r, _)| r.lines().iter().map(|l| (*r, *l)));
                for ((b, next), back) in ways.flat_map(|w| [(w, false), (w, true)]) {
                    let on = if back {
                        -steep(next, next.long())
                    } else {
                        steep(next, 0.0)
                    };
                    let then = laid(&reg, (b, next, back), crate::colour::RED, end);
                    let goes = steep(line, line.long()) == on;
                    assert_eq!(then.is_some(), goes, "{a:?} {b:?} {back}");
                    let Some((brick, _)) = then else {
                        continue;
                    };
                    let mut world = World::new();
                    world.place(&reg, first).unwrap();
                    world.place(&reg, brick).expect("it's out of the way");
                    let held = connect::connected(&reg, &world, &brick);
                    assert_eq!(held, [first], "{a:?} holds {b:?}");
                }
            }
        }
    }

    /// Wherever it's pointed at near its end, and however what's put on to it
    /// was turned; a bend goes either way, by how that was.
    #[test]
    fn track_is_put_on_to_the_end_pointed_at() {
        let reg = ShapeRegistry::builtin();
        let from = Way {
            at: DVec3::new(0.0, 8.0, 0.0),
            along: DVec3::Z,
        };
        let piece = |rail: Rail| {
            let first = (rail, rail.lines()[0], false);
            laid(&reg, first, crate::colour::RED, from).unwrap().0
        };
        let (straight, bend) = (piece(Rail::Straight), piece(Rail::Curve));
        let put = |brick: &Brick, turn, hit| {
            let orient = Orientation::yaw(turn);
            onto_end(&reg, &straight, &Brick { orient, ..*brick }, hit).unwrap()
        };
        for (z, at) in [(150.0, 160), (20.0, -160)] {
            for turn in 0..4 {
                let on = put(&straight, turn, DVec3::new(30.0, 8.0, z));
                let b = reg.get(on.kind.shape).unwrap().placed_bounds(on.orient);
                assert_eq!(
                    b.to_world(on.pos).min,
                    I64Vec3::new(-50, 0, at),
                    "{z} {turn}"
                );
            }
        }
        let sides: std::collections::BTreeSet<i64> = (0..4)
            .map(|turn| {
                let on = put(&bend, turn, DVec3::new(0.0, 8.0, 150.0));
                let b = reg.get(on.kind.shape).unwrap().placed_bounds(on.orient);
                b.to_world(on.pos).min.x
            })
            .collect();
        assert_eq!(sides.into_iter().collect::<Vec<_>>(), [-150, -50]);
        // (It's level there.)
        assert!(onto_end(&reg, &straight, &piece(Rail::Foot), DVec3::ZERO).is_some());
        let steep = Brick {
            kind: BrickKind {
                shape: reg.by_name(Rail::Ramp.name()).unwrap(),
                ..straight.kind
            },
            ..straight
        };
        assert!(onto_end(&reg, &straight, &steep, DVec3::ZERO).is_none());
    }

    #[test]
    fn whats_beside_a_way_is_found_along_it() {
        for (rail, _) in Rail::ALL {
            for &line in rail.lines() {
                for k in 0..=20 {
                    let s = line.long() * k as f64 / 20.0;
                    let w = line.way(s);
                    for off in [-40.0, 0.0, 40.0] {
                        let p = w.at + w.left() * off;
                        assert!((line.beside(p) - s).abs() < 1e-6, "{rail:?} {s}");
                    }
                }
            }
        }
    }

    /// Two of its points a step apart are in the direction it says.
    #[test]
    fn ways_go_where_they_say() {
        for (rail, _) in Rail::ALL {
            for &line in rail.lines() {
                for k in 0..20 {
                    let s = line.long() * (k as f64 + 0.5) / 20.0;
                    let (a, b) = (line.way(s - 0.01).at, line.way(s + 0.01).at);
                    let along = line.way(s).along;
                    assert!((b - a).normalize().dot(along) > 0.999_99, "{rail:?}");
                }
            }
        }
    }

    #[test]
    fn rails_are_known_by_their_shapes() {
        let reg = ShapeRegistry::builtin();
        let rails = Rails::new(&reg);
        for (rail, name) in Rail::ALL {
            assert_eq!(rails.of(reg.by_name(name).unwrap()), Some(rail));
            assert_eq!(rail.name(), name);
        }
        for other in ["brick_2x4", "slide_funnel", "rail_wheel", "coupler"] {
            assert_eq!(rails.of(reg.by_name(other).unwrap()), None, "{other}");
        }
    }
}
