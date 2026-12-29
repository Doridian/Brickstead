//! Turning a plan about and mirroring it, and where it goes in the world.
//!
//! A piece's mirror image is the same piece turned some way, if there's any
//! way to reflect it that leaves it as it is: a slope has its left side as
//! its right one. What has no such way (a piece with something on its left
//! only) stays as it is where its image would be, and is told of.

use std::collections::{BTreeMap, HashMap};

use glam::{DVec3, I64Vec3, IVec3};

use super::Plan;
use crate::cable::{self, Cable};
use crate::craft::{around, exits};
use crate::lattice::{UNITS_PER_STUD, UnitBox};
use crate::orientation::{Dir, Orientation};
use crate::shape::{BrickShape, ShapeId, ShapeRegistry};
use crate::world::Brick;

/// How a plan's set down: mirrored first, left for right (x), then so many
/// quarter turns about the vertical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pose {
    pub mirrored: bool,
    pub quarters: u8,
}

/// A plan's bricks and cables as they are in a pose, the lowest corner of the
/// box round them at the origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Posed {
    pub bricks: Vec<Brick>,
    pub cables: Vec<Cable>,
    /// The box's size.
    pub size: I64Vec3,
    /// How far from the corner the studs' grid is, in x and z: most bricks
    /// start on a whole stud, but something on its side may stick out.
    phase: [i64; 2],
    /// Pieces with no mirror image, by shape: how many.
    pub unlike: BTreeMap<u16, u32>,
}

/// Half a turn about x: with all of space turned inside out as well, x
/// mirrored.
fn half() -> Orientation {
    let about =
        |o: &Orientation| (o.apply(IVec3::X), o.apply(IVec3::Y)) == (IVec3::X, IVec3::NEG_Y);
    Orientation::all().find(about).expect("one of the 24")
}

/// Mirrored in x.
fn flip(p: IVec3) -> IVec3 {
    p * IVec3::new(-1, 1, 1)
}

fn gcd(a: i32, b: i32) -> i32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// All that a shape is and does, after `to` was done to every point of it, in
/// some order of its own: to see whether it's the same as before.
fn seen(shape: &BrickShape, to: impl Fn(IVec3) -> IVec3) -> Vec<[i32; 14]> {
    let moved = |b: &UnitBox| {
        let (a, b) = (to(b.min), to(b.max));
        (a.min(b), a.max(b))
    };
    let low = moved(&shape.bounds).0;
    let colour = |c: Option<crate::shape::Colour>| c.map_or(-1, |c| c.0 as i32);
    let mut out = Vec::new();
    let mut put = |kind: i32, points: &[IVec3], more: i32| {
        let mut row = [0; 14];
        (row[0], row[13]) = (kind, more);
        for (k, p) in points.iter().enumerate() {
            row[1 + 3 * k..4 + 3 * k].copy_from_slice(&p.to_array());
        }
        out.push(row);
    };
    let mut corners: BTreeMap<(i32, [i32; 3], i32), i32> = BTreeMap::new();
    for (kind, boxes) in [(0, &shape.boxes), (1, &shape.solid)] {
        for (i, b) in boxes.iter().enumerate() {
            let (a, b) = moved(b);
            // What's drawn has colours, and may show what the part does.
            let more = match (&shape.paint, kind) {
                (Some(p), 1) => {
                    let lit = p.gauge.iter().position(|&g| g == i);
                    let look = p.looks.iter().find(|l| l.0 == i).map_or(0, |l| match l.1 {
                        crate::shape::Look::Glow(s) => 1 + s as i32,
                        crate::shape::Look::Show(cue, on) => {
                            let cue = match cue {
                                crate::shape::Cue::On(s) => 2 + s as i32,
                                crate::shape::Cue::Power => 0,
                                crate::shape::Cue::Active => 1,
                                crate::shape::Cue::Joint(k) => 6 + k as i32,
                            };
                            10 + 2 * cue + on as i32
                        }
                        crate::shape::Look::Led => 5,
                        crate::shape::Look::Level => 6,
                    });
                    colour(p.boxes.get(i).copied())
                        + 1000 * (1 + lit.map_or(-1, |l| l as i32))
                        + 100_000 * look
                }
                _ => 0,
            };
            // As its corners, each in or out: where two boxes lie against each
            // other theirs cancel out, so it's one however it's made of them.
            for k in 0..8 {
                let far = IVec3::new(k & 1, k >> 1 & 1, k >> 2);
                let sign = 1 - 2 * (far.element_sum() & 1);
                let at = a + (b - a) * far - low;
                *corners.entry((kind, at.to_array(), more)).or_default() += sign;
            }
        }
    }
    for ((kind, at, more), n) in corners {
        if n != 0 {
            put(kind, &[at.into(), IVec3::splat(n)], more);
        }
    }
    let mut edges: BTreeMap<([[i32; 3]; 3], i32), i32> = BTreeMap::new();
    for (i, f) in shape.faces.iter().enumerate() {
        let corners = f.corners.map(|c| to(c) - low);
        let paint = shape.face_paint.get(i).map_or(-1, |&p| p as i32);
        let own = colour(shape.face_own.get(i).copied().flatten());
        let more = paint + 1000 * own;
        // A round top is drawn in strips, that may run another way in its
        // image: what tells are its real edges, and which way it's facing.
        let [a, b, c, d] = corners;
        let across = (c - a).cross(d - b).abs();
        let part = across.to_array().into_iter().fold(0, gcd).max(1);
        for k in (0..4).filter(|k| f.edges >> k & 1 == 1) {
            let mut ends = [corners[k], corners[(k + 1) % 4]].map(|p| p.to_array());
            ends.sort_unstable();
            if ends[0] != ends[1] {
                // By its ends, too: strips that go on from each other are one.
                let along = IVec3::from_array(ends[1]) - IVec3::from_array(ends[0]);
                let along = along / along.to_array().into_iter().fold(0, gcd).max(1);
                for (end, n) in ends.into_iter().zip([1, -1]) {
                    let key = [end, along.to_array(), (across / part).to_array()];
                    *edges.entry((key, more)).or_default() += n;
                }
            }
        }
        if f.edges == 0 {
            let mut corners = corners.map(|c| c.to_array()).to_vec();
            corners.sort_unstable();
            // (A triangle says one of its corners twice, whichever.)
            corners.dedup();
            let corners: Vec<_> = corners.into_iter().map(IVec3::from_array).collect();
            put(8, &corners, more);
        }
    }
    for ((key, more), n) in edges {
        if n != 0 {
            let [end, along, across] = key.map(IVec3::from_array);
            put(2, &[end, along, across, IVec3::splat(n)], more);
        }
    }
    // Which way something points, as a point.
    let way = |d: Dir| to(d.vec()) - to(IVec3::ZERO);
    for c in &shape.connectors {
        put(3, &[to(c.pos) - low, way(c.dir)], c.kind as i32);
    }
    for (k, (set, _)) in cable::exit_sets(&shape.name).into_iter().enumerate() {
        for &(p, d) in set {
            put(4 + k as i32, &[to(p) - low, way(d)], 0);
        }
    }
    if let Some(k) = shape.kinetic {
        // Its axis is a line along z: two points of it, whichever's first.
        let mut ends = [0, 1].map(|z| (to(k.pivot.with_z(z)) - to(k.pivot.with_z(0))).abs());
        ends.sort_by_key(|e| e.to_array());
        let across = IVec3::ONE - ends[1];
        put(9, &[(to(k.pivot) - low) * across, ends[1]], 0);
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The shape that's a mirror image of this one, and how that's to be turned
/// once it's been turned inside out. For most it's the shape itself, else the
/// one named left for its right; None if neither is.
pub fn image(reg: &ShapeRegistry, id: ShapeId) -> Option<(ShapeId, Orientation)> {
    let shape = reg.get(id)?;
    let sides = [("_left", "_right"), ("_right", "_left")];
    let twin = sides.iter().find_map(|(a, b)| {
        let stem = shape.name.strip_suffix(a)?;
        reg.by_name(&format!("{stem}{b}"))
    });
    let own = seen(shape, |p| p);
    [Some(id), twin].into_iter().flatten().find_map(|id| {
        let other = reg.get(id)?;
        // (Left for right first, which is what it is for most.)
        std::iter::once(half())
            .chain(Orientation::all())
            .find(|q| seen(other, |p| -q.apply(p)) == own)
            .map(|q| (id, q))
    })
}

/// How a piece with [`image`] `q` that's turned by `o` is turned in a world
/// that's mirrored in x.
pub fn mirrored(o: Orientation, q: Orientation) -> Orientation {
    q.then(o).then(half())
}

impl Plan {
    /// It as `pose` has it.
    pub fn posed(&self, reg: &ShapeRegistry, pose: Pose) -> Posed {
        let turn = Orientation::yaw(pose.quarters);
        let mut images: HashMap<ShapeId, Option<(ShapeId, Orientation)>> = HashMap::new();
        let mut unlike: BTreeMap<u16, u32> = BTreeMap::new();
        let whole = |p: IVec3| {
            let p = if pose.mirrored { flip(p) } else { p };
            turn.apply(p)
        };
        let mut bricks: Vec<Brick> = Vec::with_capacity(self.bricks.len());
        for b in self.placed(reg) {
            let Some(shape) = reg.get(b.kind.shape) else {
                continue;
            };
            let size = shape.placed_bounds(b.orient).max;
            // (No plan reaches further than this.)
            let (lo, hi) = (whole(b.pos.as_ivec3()), whole(b.pos.as_ivec3() + size));
            let (mut orient, mut kind) = (b.orient, b.kind);
            if pose.mirrored {
                let image = *images
                    .entry(b.kind.shape)
                    .or_insert_with(|| image(reg, b.kind.shape));
                // (Nobody minds how grass grows.)
                if image.is_none() && !shape.is_soft() {
                    *unlike.entry(b.kind.shape.0).or_default() += 1;
                }
                let (like, q) = image.unwrap_or((b.kind.shape, half()));
                kind.shape = like;
                orient = mirrored(orient, q);
            }
            bricks.push(Brick {
                pos: lo.min(hi).as_i64vec3(),
                orient: orient.then(turn),
                kind,
                ..b
            });
        }
        let Some(round) = around(reg, &bricks) else {
            return Posed::default();
        };
        for b in &mut bricks {
            b.pos -= round.min;
        }
        let to = |p: I64Vec3| whole(p.as_ivec3()).as_i64vec3() - round.min;
        let way = |d: Dir| Dir::from_vec(whole(d.vec())).expect("an axis is an axis still");
        let mut cables: Vec<_> = self.cables.iter().map(|c| c.moved(to, way)).collect();
        if !unlike.is_empty() {
            // One may have been plugged in where its piece has nothing now.
            let there = exits(reg, &bricks);
            cables.retain(|c| there.contains(&c.a()) && there.contains(&c.b()));
        }
        Posed {
            size: round.max - round.min,
            phase: phase(&bricks),
            bricks,
            cables,
            unlike,
        }
    }
}

/// Where in a stud most of the bricks that stand upright start.
fn phase(bricks: &[Brick]) -> [i64; 2] {
    let stud = UNITS_PER_STUD as i64;
    let upright = |b: &&Brick| b.orient.apply(IVec3::Y).y != 0;
    let mut most: HashMap<[i64; 2], u32> = HashMap::new();
    for b in bricks.iter().filter(upright) {
        let at = [b.pos.x.rem_euclid(stud), b.pos.z.rem_euclid(stud)];
        *most.entry(at).or_default() += 1;
    }
    let most = most.into_iter().max_by_key(|&(at, n)| (n, at));
    most.map_or([0; 2], |m| m.0)
}

impl Posed {
    /// Where its lowest corner goes for the middle of its bottom to be at
    /// `at`, or as near to that as the studs have it. (Its height is just as
    /// it's said: what it stands on is anywhere.)
    pub fn corner(&self, at: DVec3) -> I64Vec3 {
        let half = self.size.as_dvec3() / 2.0;
        let on = |v: f64, phase: i64| {
            let stud = UNITS_PER_STUD as f64;
            ((v + phase as f64) / stud).round() as i64 * UNITS_PER_STUD as i64 - phase
        };
        I64Vec3::new(
            on(at.x - half.x, self.phase[0]),
            at.y.round() as i64,
            on(at.z - half.z, self.phase[1]),
        )
    }

    /// Its bricks and cables with the lowest corner at `corner`.
    pub fn at(&self, corner: I64Vec3) -> (Vec<Brick>, Vec<Cable>) {
        let there = |b: &Brick| Brick {
            pos: b.pos + corner,
            ..*b
        };
        let cables = self.cables.iter().map(|c| c.moved(|p| p + corner, |d| d));
        (self.bricks.iter().map(there).collect(), cables.collect())
    }
}

#[cfg(test)]
mod tests;
