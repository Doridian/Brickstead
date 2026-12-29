//! Lamps that throw a beam: any lamp that's shut in on all sides but one, by
//! whatever stops light. A lamp in the nose of a car does, or one in a wall,
//! or one in a lamp hood. A mirror behind it (metal colours) throws it much
//! further. If what's behind it turns (a hood on a motor), so does the beam.
//!
//! Where one is follows from the bricks alone, and how far round it is from
//! the clock all go by, so the server only says which there are.

use std::f64::consts::TAU;

use glam::{DQuat, DVec3, I64Vec3, Vec3};

use crate::colour;
use crate::kinetic::{self, KineticKind, Turning};
use crate::lattice::WorldBox;
use crate::orientation::Dir;
use crate::quick::Map;
use crate::shape::{Colour, ShapeRegistry};
use crate::world::{Brick, World};

/// How near a lamp's side what shuts it in is, or on the open side isn't
/// (units).
const CLOSE: i64 = 20;
/// How far a beam goes from a side of a lamp one stud wide and a brick high.
const REACH: f64 = 1300.0;
/// How much further a mirror throws it, and no beam goes further than this. A
/// lighthouse's goes 46 m: at twice that it swept over half of what one sees.
const MIRROR: f64 = 2.5;
pub const FURTHEST: u16 = 9200;

/// How a beam goes round: about a world axis (0 x, 1 y, 2 z), so many radians
/// a second by the right-hand rule.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Turn {
    pub axis: u8,
    pub speed: f32,
}

/// A beam.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Beam {
    /// Where it starts: the middle of the lamp's open side, or of the lamp if
    /// it turns.
    pub at: [f64; 3],
    /// Which way it goes, or does before it turns (unit).
    pub along: [f32; 3],
    /// How far, in units.
    pub reach: u16,
    /// Whether a mirror throws it, which keeps it narrow.
    pub mirror: bool,
    pub turn: Option<Turn>,
}

impl Beam {
    pub fn at(&self) -> DVec3 {
        DVec3::from_array(self.at)
    }

    /// Which way it goes at `secs` on the weather's clock.
    pub fn along(&self, secs: f64) -> DVec3 {
        let along = Vec3::from_array(self.along).as_dvec3();
        match self.turn {
            Some(t) => {
                let angle = turned(self.at(), t.axis, t.speed, secs);
                DQuat::from_axis_angle(axis(t.axis), angle) * along
            }
            None => along,
        }
    }

    /// Whether `other` is the same, but for rounding in how fast it turns.
    pub fn is_like(&self, other: &Beam) -> bool {
        let speed = |b: &Beam| b.turn.map_or(0.0, |t| t.speed);
        let still = |b: &Beam| Beam {
            turn: b.turn.map(|t| Turn { speed: 0.0, ..t }),
            ..*b
        };
        still(self) == still(other) && (speed(self) - speed(other)).abs() < 1e-3
    }

    /// Whether it's one that somebody can have sent: a world's file or a
    /// server may say anything.
    pub fn sane(&self) -> bool {
        let one_way = Vec3::from_array(self.along).is_normalized() && self.at().is_finite();
        let turns = (self.turn).is_none_or(|t| t.axis < 3 && t.speed.is_finite());
        one_way && turns && self.reach <= FURTHEST
    }
}

/// Lamps nearer each other than this (units) that throw the same way are one.
const TOGETHER: f64 = 60.0;

/// Beams with those that go the same way side by side as one, a stronger one.
pub fn merged(all: impl IntoIterator<Item = Beam>) -> Vec<Beam> {
    let mut out: Vec<Beam> = Vec::new();
    // Which there are in each cube `TOGETHER` wide.
    let mut cubes: Map<I64Vec3, Vec<usize>> = Map::default();
    for b in all {
        let cube = (b.at() / TOGETHER).floor().as_i64vec3();
        let round = (0..27).map(|k| cube + I64Vec3::new(k % 3, k / 3 % 3, k / 9) - 1);
        let near = round.filter_map(|c| cubes.get(&c)).flatten().copied();
        let with = near.into_iter().find(|&o| {
            let o = &out[o];
            let ways = Vec3::from_array(o.along).dot(Vec3::from_array(b.along));
            let same = o.mirror == b.mirror && o.turn == b.turn && ways > 0.999;
            same && o.at().distance_squared(b.at()) < TOGETHER * TOGETHER
        });
        let Some(o) = with else {
            cubes.entry(cube).or_default().push(out.len());
            out.push(b);
            continue;
        };
        let o = &mut out[o];
        let (m, n) = ((o.reach as f64).powi(2), (b.reach as f64).powi(2));
        o.at = o.at().lerp(b.at(), n / (m + n).max(1.0)).to_array();
        o.reach = (m + n).sqrt().min(FURTHEST as f64) as u16;
    }
    out
}

fn axis(a: u8) -> DVec3 {
    let mut v = DVec3::ZERO;
    v[a as usize % 3] = 1.0;
    v
}

/// How far round (radians) what turns at `speed` about the axis through `at`
/// is at `secs` on the weather's clock. Each starts somewhere else, or those
/// along a coast would all turn as one.
pub fn turned(at: DVec3, axis: u8, speed: f32, secs: f64) -> f64 {
    if speed == 0.0 {
        return 0.0;
    }
    let a = axis as usize;
    let from = (at[(a + 2) % 3] * 0.0137 + at[(a + 1) % 3] * 0.0311).rem_euclid(1.0);
    // (To a thousandth of a turn a minute: the clock has been going for long.)
    let turns = (speed as f64 / TAU * 60_000.0).round() / 60_000.0;
    (secs * turns + from).rem_euclid(1.0) * TAU
}

/// Whether bricks of colour `c` stop light, as they do in the light of
/// sections.
fn stops(c: Colour) -> bool {
    !(colour::is_clear(c) || colour::is_crystal(c))
}

/// The beam that the lamp `lamp` (a brick in the lamp colour) throws as it's
/// built into `world`, if it does, and which turning part it turns with (its
/// speed is still 0).
pub fn thrown(reg: &ShapeRegistry, world: &World, lamp: &Brick) -> Option<(Beam, Option<I64Vec3>)> {
    let shape = reg.get(lamp.kind.shape)?;
    let own = shape.placed_bounds(lamp.orient).to_world(lamp.pos);
    let about = WorldBox {
        min: own.min - CLOSE,
        max: own.max + CLOSE,
    };
    // What stops light about it.
    let mut near: Vec<Near> = Vec::new();
    world.query(reg, about, |_, b| {
        if b.key() == lamp.key() {
            return;
        }
        let Some(shape) = reg.get(b.kind.shape) else {
            return;
        };
        let base = shape.paint.as_ref().map_or(b.kind.colour, |p| p.base());
        if !stops(base) || shape.is_soft() {
            return;
        }
        let hood = shape.kinetic.filter(|k| k.kind == KineticKind::Hood);
        let turns = hood
            .and_then(|_| kinetic::turning(reg, &b))
            .map(|t| (b.pos, t));
        near.extend(
            shape
                .placed_solid(b.orient)
                .map(|s| (s.to_world(b.pos), base, turns)),
        );
    });
    let mut open = None;
    for dir in Dir::ALL {
        let shut = covered(&near, &own, dir);
        if shut >= 0.8 {
            continue;
        }
        if open.is_some() || shut > 0.25 {
            return None;
        }
        open = Some(dir);
    }
    let open = open?;
    let v = open.vec().as_i64vec3();
    let a = (0..3).find(|&a| v[a] != 0)?;
    // What's behind it.
    let middle = (own.min + own.max).div_euclid(I64Vec3::splat(2));
    let behind = first(&near, &own, middle, Dir::from_vec(-open.vec())?);
    let mirror = behind.is_some_and(|b| b.1 == colour::METAL);
    let turner = behind.and_then(|b| b.2).filter(|t| t.1.axis as usize != a);
    let size = own.max - own.min;
    let area = (size[(a + 1) % 3] * size[(a + 2) % 3]) as f64;
    let reach = REACH * (area / 120.0).sqrt() * if mirror { MIRROR } else { 1.0 };
    let at = match turner {
        // (On its axis, so that its phase is the hood's.)
        Some((_, t)) => {
            let mut on = middle;
            let of = t.axis as usize;
            on[(of + 1) % 3] = t.line[0];
            on[(of + 2) % 3] = t.line[1];
            on
        }
        None => middle + v * (size[a] / 2),
    };
    let beam = Beam {
        at: at.as_dvec3().to_array(),
        along: v.as_vec3().to_array(),
        reach: reach.min(FURTHEST as f64) as u16,
        mirror,
        turn: turner.map(|t| Turn {
            axis: t.1.axis,
            speed: 0.0,
        }),
    };
    Some((beam, turner.map(|t| t.0)))
}

type Near = (WorldBox, Colour, Option<(I64Vec3, Turning)>);

/// How much of the side `dir` of `own` has something of `near` close
/// before it: looked at in a few places, one for each half stud and
/// plate.
fn covered(near: &[Near], own: &WorldBox, dir: Dir) -> f64 {
    let v = dir.vec().as_i64vec3();
    let Some(a) = (0..3).find(|&a| v[a] != 0) else {
        return 0.0;
    };
    let (b, c) = ((a + 1) % 3, (a + 2) % 3);
    let (lo, hi) = if v[a] > 0 {
        (own.max[a], own.max[a] + CLOSE)
    } else {
        (own.min[a] - CLOSE, own.min[a])
    };
    let there: Vec<_> = (near.iter().map(|n| &n.0))
        .filter(|n| n.min[a] < hi && n.max[a] > lo)
        .collect();
    let places = |a: usize| {
        let step = if a == 1 { 4 } else { 5 };
        (own.min[a] + step / 2..own.max[a]).step_by(step as usize)
    };
    let (mut all, mut hit) = (0, 0);
    for p in places(b) {
        for q in places(c) {
            all += 1;
            let in_way = |n: &&WorldBox| {
                (n.min[b]..n.max[b]).contains(&p) && (n.min[c]..n.max[c]).contains(&q)
            };
            hit += u32::from(there.iter().any(in_way));
        }
    }
    hit as f64 / all.max(1) as f64
}

/// The nearest of `near` straight out from `middle` through the side `dir`.
fn first(near: &[Near], own: &WorldBox, middle: I64Vec3, dir: Dir) -> Option<Near> {
    let v = dir.vec().as_i64vec3();
    let a = (0..3).find(|&a| v[a] != 0)?;
    let off = |n: &WorldBox| match v[a] > 0 {
        true => n.max[a] - own.max[a],
        false => own.min[a] - n.min[a],
    };
    (near.iter())
        .filter(|n| {
            let within = |b: usize| (n.0.min[b]..n.0.max[b]).contains(&middle[b]);
            off(&n.0) > 0 && within((a + 1) % 3) && within((a + 2) % 3)
        })
        .min_by_key(|n| off(&n.0))
        .copied()
}

#[cfg(test)]
mod tests;
