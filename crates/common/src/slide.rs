//! Water slides: the way through each of their pieces (`pieces/slides.rs`),
//! for whoever slides down them, and what's put on the end of what.
//!
//! In a piece's own frame it goes from z = 0 towards +z. It ends as it
//! begins, level, its middle [`MID`] over its foot, so that any goes on into
//! any other. (Facing +z, +x is to the left.)

use std::f64::consts::FRAC_PI_2;

use glam::{DVec3, IVec3};

use crate::lattice::UNITS_PER_STUD;
use crate::shape::ShapeRegistry;
use crate::world::{Brick, World};

/// How far the middle of a pipe is from its outside, how wide its bore is
/// (half), and how far the middle of a bend is from what it goes round.
pub const MID: i32 = 30;
pub const BORE: f64 = 25.0;
pub const TURN: f64 = 110.0;
/// How long a straight piece is, and how far down the way goes in a slope
/// and in a bend.
pub const LONG: i32 = 8 * UNITS_PER_STUD;
pub const FALL: i32 = 48;
pub const BEND_FALL: i32 = 24;
/// A steep one, twice as long: how far that falls. A long one: how long it is,
/// and how far it falls. One that sways: how long, how far aside and how far
/// down it goes.
pub const STEEP_LONG: i32 = 2 * LONG;
pub const STEEP_FALL: i32 = 120;
pub const RUN_LONG: i32 = 3 * LONG;
pub const RUN_FALL: i32 = 48;
pub const SWAY_LONG: i32 = 2 * LONG;
pub const SWAY: i32 = 40;
pub const SWAY_FALL: i32 = 24;

/// A funnel: how wide it is, where its middle is, how high the way in is
/// over its foot and how far aside, and how long the pipe there is.
pub const FUNNEL: i32 = 24 * UNITS_PER_STUD;
pub const FUNNEL_MID: f64 = FUNNEL as f64 / 2.0;
pub const FUNNEL_IN: i32 = 102;
pub const FUNNEL_SIDE: i32 = 40;
pub const FUNNEL_PIPE: i32 = 40;
/// Its bowl from the hole to the rim: how far out, and how high it is there.
pub const BOWL: [(i32, i32); 6] = [(24, 4), (40, 8), (60, 18), (80, 34), (100, 56), (114, 76)];
/// How high a lip stands on that rim, but where the pipe comes in over it: what
/// comes out of a long one is fast enough to go up there.
pub const LIP: i32 = 12;

/// What piece of a slide it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slide {
    Tube,
    Slope,
    Left,
    Right,
    /// Open above: to get in by, and where it runs out.
    Chute,
    Funnel,
    /// Straight down a long way, steeply.
    Steep,
    /// Straight and long, down a little.
    Long,
    /// On the way it went, but further to the left or to the right.
    SwayLeft,
    SwayRight,
}

/// Where the way through a piece is, and which way it goes there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub at: DVec3,
    /// A unit long.
    pub along: DVec3,
}

impl Slide {
    pub const ALL: [(Slide, &'static str); 10] = [
        (Slide::Tube, "slide_tube"),
        (Slide::Slope, "slide_slope"),
        (Slide::Left, "slide_left"),
        (Slide::Right, "slide_right"),
        (Slide::Chute, "slide_chute"),
        (Slide::Funnel, "slide_funnel"),
        (Slide::Steep, "slide_steep"),
        (Slide::Long, "slide_long"),
        (Slide::SwayLeft, "slide_sway_left"),
        (Slide::SwayRight, "slide_sway_right"),
    ];

    pub fn of(name: &str) -> Option<Self> {
        let rest = Self::ALL.iter().find(|(_, n)| *n == name);
        rest.map(|(s, _)| *s)
    }

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    /// Which way it turns, by a quarter: 1 to the left, -1 to the right, or 0.
    pub fn turns(self) -> f64 {
        match self {
            Slide::Left => 1.0,
            Slide::Right => -1.0,
            _ => 0.0,
        }
    }

    /// How long the way through it is, seen from above. (A funnel's: to where
    /// its pipe lets go of whoever's in it.)
    pub fn long(self) -> f64 {
        match self {
            Slide::Left | Slide::Right => TURN * FRAC_PI_2,
            Slide::Funnel => FUNNEL_PIPE as f64,
            Slide::Steep => STEEP_LONG as f64,
            Slide::Long => RUN_LONG as f64,
            Slide::SwayLeft | Slide::SwayRight => SWAY_LONG as f64,
            _ => LONG as f64,
        }
    }

    fn fall(self) -> f64 {
        match self {
            Slide::Slope => FALL as f64,
            Slide::Left | Slide::Right => BEND_FALL as f64,
            Slide::Steep => STEEP_FALL as f64,
            Slide::Long => RUN_FALL as f64,
            Slide::SwayLeft | Slide::SwayRight => SWAY_FALL as f64,
            _ => 0.0,
        }
    }

    /// How much of its fall is behind one after `t` (0 to 1) of it, and how
    /// fast that grows there. It's level at both ends, so there's no kink where
    /// pieces join.
    fn fallen(self, t: f64) -> (f64, f64) {
        // (Long ones go down evenly but for so much of them at either end.)
        let ease = match self {
            Slide::Steep => 1.0 / 4.0,
            Slide::Long => 1.0 / 6.0,
            _ => return smooth(t),
        };
        let most = 1.0 / (1.0 - ease);
        if t < ease {
            (most * t * t / (2.0 * ease), most * t / ease)
        } else if t > 1.0 - ease {
            let left = 1.0 - t;
            (1.0 - most * left * left / (2.0 * ease), most * left / ease)
        } else {
            (most * (t - ease / 2.0), most)
        }
    }

    /// How far aside (to the left) a swaying one is after `t` of it, and how
    /// fast that grows.
    fn aside(self, t: f64) -> (f64, f64) {
        let (at, fast) = smooth(t);
        let wide = SWAY as f64;
        match self {
            Slide::SwayLeft => (wide * at, wide * fast),
            Slide::SwayRight => (wide * (1.0 - at), -wide * fast),
            _ => (0.0, 0.0),
        }
    }

    /// How sharply it bends after `s` of it, to the left: 1 over how far off
    /// the middle of that bend is.
    pub fn bends(self, s: f64) -> f64 {
        let long = self.long();
        let t = (s / long).clamp(0.0, 1.0);
        let sway = SWAY as f64 * (6.0 - 12.0 * t) / (long * long);
        match self {
            Slide::SwayLeft => sway,
            Slide::SwayRight => -sway,
            _ => self.turns() / TURN,
        }
    }

    /// The way after `s` of [`Slide::long`].
    pub fn way(self, s: f64) -> Way {
        let long = self.long();
        let t = (s / long).clamp(0.0, 1.0);
        let (fallen, falls) = self.fallen(t);
        let down = self.fall() * (1.0 - fallen);
        let steep = -self.fall() * falls / long;
        let mid = MID as f64;
        let (at, ahead) = match self {
            Slide::Left | Slide::Right => {
                let (sin, cos) = (t * FRAC_PI_2).sin_cos();
                let x = mid + TURN * (1.0 - cos);
                if self == Slide::Left {
                    (DVec3::new(x, 0.0, TURN * sin), DVec3::new(sin, 0.0, cos))
                } else {
                    let x = TURN + mid - x;
                    (DVec3::new(x, 0.0, TURN * sin), DVec3::new(-sin, 0.0, cos))
                }
            }
            Slide::Funnel => (
                DVec3::new(FUNNEL_SIDE as f64, (FUNNEL_IN - MID) as f64, t * long),
                DVec3::Z,
            ),
            _ => {
                let (aside, goes) = self.aside(t);
                let ahead = DVec3::new(goes / long, 0.0, 1.0).normalize();
                (DVec3::new(mid + aside, 0.0, t * long), ahead)
            }
        };
        Way {
            at: at + DVec3::Y * (mid + down),
            along: (ahead + DVec3::Y * steep).normalize(),
        }
    }

    /// How far along the way is beside `p`, past its ends as well.
    pub fn beside(self, p: DVec3) -> f64 {
        match self {
            Slide::Left | Slide::Right => {
                let out = if self == Slide::Left {
                    TURN + MID as f64 - p.x
                } else {
                    p.x
                };
                if p.z < 0.0 {
                    p.z
                } else if out < 0.0 {
                    self.long() - out
                } else {
                    TURN * p.z.atan2(out)
                }
            }
            Slide::SwayLeft | Slide::SwayRight => {
                let long = self.long();
                let mut s = p.z;
                // (It bends so little that this is within a hair by then.)
                for _ in 0..3 {
                    let (aside, goes) = self.aside((s / long).clamp(0.0, 1.0));
                    let goes = goes / long;
                    let off = p.x - MID as f64 - aside;
                    s += (p.z - s + off * goes) / (1.0 + goes * goes);
                }
                s
            }
            _ => p.z,
        }
    }

    /// Where it's gone into and come out of at the other end, if there is
    /// one.
    pub fn ends(self) -> (Way, Option<Way>) {
        let out = (self != Slide::Funnel).then(|| self.way(self.long()));
        (self.way(0.0), out)
    }
}

/// From 0 to 1, slowly at both ends: how far after `t`, and how fast there.
fn smooth(t: f64) -> (f64, f64) {
    (t * t * (3.0 - 2.0 * t), 6.0 * t * (1.0 - t))
}

/// How high a funnel's bowl is `r` from its middle, and how steep.
pub fn bowl(r: f64) -> (f64, f64) {
    let k = (BOWL.iter())
        .position(|b| (b.0 as f64) > r)
        .unwrap_or(BOWL.len() - 1)
        .max(1);
    let (a, b) = (BOWL[k - 1], BOWL[k]);
    let steep = (b.1 - a.1) as f64 / (b.0 - a.0) as f64;
    (a.1 as f64 + (r - a.0 as f64) * steep, steep)
}

/// A piece of a slide where it's been put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub slide: Slide,
    pub brick: Brick,
    /// Where its own frame's corner is.
    corner: DVec3,
}

impl Placed {
    pub fn of(reg: &ShapeRegistry, brick: &Brick) -> Option<Self> {
        let shape = reg.get(brick.kind.shape)?;
        let slide = Slide::of(&shape.name)?;
        let corner = brick.pos + shape.placement_offset(brick.orient).as_i64vec3();
        Some(Self {
            slide,
            brick: *brick,
            corner: corner.as_dvec3(),
        })
    }

    /// A direction of its own frame, in the world's.
    pub fn turned(&self, v: DVec3) -> DVec3 {
        let axis = |a: IVec3| self.brick.orient.apply(a).as_dvec3();
        axis(IVec3::X) * v.x + axis(IVec3::Y) * v.y + axis(IVec3::Z) * v.z
    }

    pub fn to_world(&self, p: DVec3) -> DVec3 {
        self.corner + self.turned(p)
    }

    /// A direction of the world's, in its own frame.
    pub fn turned_back(&self, v: DVec3) -> DVec3 {
        let axis = |a: IVec3| self.brick.orient.apply(a).as_dvec3().dot(v);
        DVec3::new(axis(IVec3::X), axis(IVec3::Y), axis(IVec3::Z))
    }

    pub fn to_own(&self, p: DVec3) -> DVec3 {
        self.turned_back(p - self.corner)
    }

    /// Whether its foot is down. Only such a piece carries anyone.
    pub fn is_upright(&self) -> bool {
        self.brick.orient.apply(IVec3::Y) == IVec3::Y
    }

    /// The way through it after `s`, in the world.
    pub fn way(&self, s: f64) -> Way {
        let w = self.slide.way(s);
        Way {
            at: self.to_world(w.at),
            along: self.turned(w.along),
        }
    }
}

/// The pieces of slides, feet down, in reach of `p`.
pub fn near(reg: &ShapeRegistry, world: &World, p: DVec3, reach: f64) -> Vec<Placed> {
    let b = crate::lattice::WorldBox {
        min: (p - reach).floor().as_i64vec3(),
        max: (p + reach).ceil().as_i64vec3(),
    };
    let mut out = Vec::new();
    world.query(reg, b, |_, brick| {
        out.extend(Placed::of(reg, &brick).filter(Placed::is_upright));
    });
    out
}

/// The piece that goes on where `from` ends (or, if `back`, before it
/// begins), and whether one comes into it at its own beginning.
pub fn next(
    reg: &ShapeRegistry,
    world: &World,
    from: &Placed,
    back: bool,
) -> Option<(Placed, bool)> {
    let end = match (back, from.slide.ends()) {
        (true, (begin, _)) => begin,
        (false, (_, out)) => out?,
    };
    let at = from.to_world(end.at);
    let ahead = from.turned(end.along) * if back { -1.0 } else { 1.0 };
    let same = |p: &Placed, w: Way, way: f64| {
        p.to_world(w.at).distance(at) < 1.0 && p.turned(w.along).dot(ahead) * way > 0.99
    };
    near(reg, world, at, MID as f64)
        .into_iter()
        .filter(|p| p.brick != from.brick)
        .find_map(|p| {
            let (begin, out) = p.slide.ends();
            if same(&p, begin, 1.0) {
                return Some((p, true));
            }
            out.filter(|o| same(&p, *o, -1.0)).map(|_| (p, false))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect;
    use crate::lattice::WorldBox;
    use crate::orientation::Orientation;
    use crate::section::BrickFlags;
    use crate::shape::{BrickKind, Colour};
    use glam::I64Vec3;

    /// A piece put on the end of `to`.
    fn joined(reg: &ShapeRegistry, to: &Placed, slide: Slide) -> Placed {
        let out = to.slide.ends().1.unwrap();
        let (at, along) = (to.to_world(out.at), to.turned(out.along));
        (0..4)
            .map(|q| placed(reg, slide, Orientation::yaw(q), I64Vec3::ZERO))
            .find(|p| p.turned(DVec3::Z).dot(along) > 0.99)
            .map(|p| {
                let off = at - p.to_world(slide.way(0.0).at);
                let pos = p.brick.pos + off.round().as_i64vec3();
                Placed::of(reg, &Brick { pos, ..p.brick }).unwrap()
            })
            .unwrap()
    }

    fn placed(reg: &ShapeRegistry, slide: Slide, orient: Orientation, pos: I64Vec3) -> Placed {
        let brick = Brick {
            kind: BrickKind {
                shape: reg.by_name(slide.name()).unwrap(),
                colour: Colour(3),
            },
            pos,
            orient,
            flags: BrickFlags::default(),
            state: 0,
        };
        Placed::of(reg, &brick).unwrap()
    }

    #[test]
    fn any_piece_goes_on_the_end_of_any_other_and_holds_there() {
        let reg = ShapeRegistry::builtin();
        for (a, name) in Slide::ALL.iter().filter(|s| s.0 != Slide::Funnel) {
            for (b, other) in Slide::ALL {
                for q in 0..4 {
                    let first = placed(&reg, *a, Orientation::yaw(q), I64Vec3::splat(400));
                    let second = joined(&reg, &first, b);
                    let mut world = World::new();
                    assert!(world.place(&reg, first.brick).is_ok());
                    let held = connect::connected(&reg, &world, &second.brick);
                    assert_eq!(held, [first.brick], "{other} on {name}");
                    let put = world.place(&reg, second.brick);
                    assert!(put.is_ok(), "{other} on {name}: {put:?}");
                    let on = next(&reg, &world, &first, false);
                    assert_eq!(on, Some((second, true)), "{other} on {name}");
                    let back = next(&reg, &world, &second, true);
                    assert_eq!(back, Some((first, false)), "{other} on {name}");
                }
            }
        }
    }

    #[test]
    fn four_bends_go_round_over_one_another() {
        let reg = ShapeRegistry::builtin();
        for way in [Slide::Left, Slide::Right] {
            let mut world = World::new();
            let at = I64Vec3::new(400, 3000, 400);
            let mut p = placed(&reg, way, Orientation::yaw(1), at);
            for k in 0..12 {
                assert!(world.place(&reg, p.brick).is_ok(), "{k}");
                p = joined(&reg, &p, way);
            }
            let down = at.y - p.brick.pos.y;
            assert_eq!(down, 12 * BEND_FALL as i64);
        }
    }

    /// Nothing solid within reach of whoever lies in it.
    #[test]
    fn the_way_through_is_clear_and_its_boxes_are_few() {
        let reg = ShapeRegistry::builtin();
        for (slide, name) in Slide::ALL {
            let p = placed(&reg, slide, Orientation::yaw(0), I64Vec3::ZERO);
            let shape = reg.get(p.brick.kind.shape).unwrap();
            // (A funnel is as big as sixteen of the others.)
            let most = match slide {
                Slide::Funnel => 300,
                Slide::Long | Slide::Steep => 280,
                _ => 140,
            };
            assert!(shape.boxes.len() <= most, "{name}: {}", shape.boxes.len());
            for k in 0..=40 {
                let at = slide.way(slide.long() * k as f64 / 40.0).at;
                let at = at.round().as_i64vec3();
                let body = WorldBox {
                    min: at - I64Vec3::new(5, 10, 5),
                    max: at + I64Vec3::new(5, 10, 5),
                };
                let hit = |b: &&crate::lattice::UnitBox| {
                    let b = b.to_world(I64Vec3::ZERO);
                    b.min.cmplt(body.max).all() && b.max.cmpgt(body.min).all()
                };
                assert_eq!(shape.boxes.iter().find(hit), None, "{name} at {k}");
            }
        }
    }

    /// As it runs cell by cell, down and, where it stands on something, aside:
    /// there's no hole between the boxes, one a step down from the other.
    #[test]
    fn water_let_in_at_the_top_only_gets_out_at_the_end() {
        let reg = ShapeRegistry::builtin();
        for (slide, name) in Slide::ALL {
            let shape = reg
                .by_name(slide.name())
                .and_then(|id| reg.get(id))
                .unwrap();
            let shut = |c: IVec3| {
                let lo = c * IVec3::new(10, 4, 10);
                let hi = lo + IVec3::new(10, 4, 10);
                (shape.boxes.iter()).any(|b| b.min.cmplt(hi).all() && b.max.cmpgt(lo).all())
            };
            let mid =
                |c: IVec3| c.as_dvec3() * DVec3::new(10.0, 4.0, 10.0) + DVec3::new(5.0, 2.0, 5.0);
            let begin = slide.way(5.0).at;
            let mut all = vec![IVec3::new(
                begin.x as i32 / 10,
                (begin.y as i32 - 14) / 4,
                0,
            )];
            let mut seen: std::collections::HashSet<IVec3> = all.iter().copied().collect();
            let mut out = false;
            while let Some(c) = all.pop() {
                let p = mid(c);
                let along = slide.beside(p);
                if c.z < 0 {
                    // (Back out of where it came in.)
                    continue;
                } else if slide == Slide::Funnel {
                    let off = DVec3::new(p.x - FUNNEL_MID, 0.0, p.z - FUNNEL_MID).length();
                    if p.y < 4.0 {
                        assert!(off < 30.0, "{name}: {p} is under the bowl, {off} out");
                        out = true;
                        continue;
                    }
                    assert!(c.min_element() >= 0 && c.x < 24 && c.z < 24, "{name}: {p}");
                } else if along > slide.long() {
                    out = true;
                    continue;
                } else if along < 0.0 {
                    continue;
                } else {
                    let middle = slide.way(along).at;
                    if p.y > middle.y - 5.0 {
                        // (It's never half full.)
                        continue;
                    }
                    let far = p.distance(middle);
                    assert!(far < BORE + 4.0, "{name}: {p} is {far} from the middle");
                }
                // (In a pipe it may stand as deep as four plates.)
                let most = if slide == Slide::Funnel { 1 } else { 4 };
                let deep = (1..=most).find(|&k| shut(c - IVec3::Y * k));
                let mut next = vec![c - IVec3::Y];
                if let Some(k) = deep {
                    next.extend([IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z].map(|d| c + d));
                    next.extend((k < most).then_some(c + IVec3::Y));
                }
                all.extend(next.into_iter().filter(|&n| !shut(n) && seen.insert(n)));
            }
            assert!(out, "{name} lets it through");
        }
    }

    #[test]
    fn a_slide_goes_on_without_a_kink_or_a_gap() {
        for (s, name) in Slide::ALL {
            assert_eq!((Slide::of(name), s.name()), (Some(s), name));
            let step = 0.5;
            let mut last = s.way(0.0);
            assert!(last.along.distance(DVec3::Z) < 1e-9, "{name}");
            for k in 1..=(s.long() / step) as i32 {
                let w = s.way(k as f64 * step);
                let moved = w.at - last.at;
                assert!(moved.length() < 2.0 * step, "{name}");
                assert!(moved.normalize().dot(w.along) > 0.999, "{name} at {k}");
                assert!((s.beside(w.at) - k as f64 * step).abs() < 1e-6, "{name}");
                last = w;
            }
        }
    }

    #[test]
    fn a_funnel_is_steeper_the_further_out_one_is() {
        let steep: Vec<f64> = (25..114).map(|r| bowl(r as f64).1).collect();
        assert!(steep.windows(2).all(|w| w[0] <= w[1]) && steep[0] > 0.0);
        assert_eq!(bowl(60.0).0, 18.0);
    }
}
