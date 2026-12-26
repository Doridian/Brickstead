//! Bodies cut into cells about a stud across, for floating, and going over
//! those with the sea there.

use brickstead_worldgen::swell::{Sea, There, Turn};
use glam::{DQuat, DVec3, UVec3};
use rapier3d::prelude::*;

use super::units::{STUD, UNITS_PER_METRE, from_r};

/// A part of a body, cut into cells for floating.
pub struct Part {
    /// How many cells it's cut into along each axis, the middle of the first
    /// (units, the body's own frame, from its centre) and how far it is
    /// from one to the next.
    n: UVec3,
    pub first: DVec3,
    step: DVec3,
    /// How far a cell reaches from its middle along each axis; one that's round
    /// about its axis, by that, its radius and half its width.
    half: DVec3,
    round: Option<(DVec3, f64, f64)>,
    /// What each cell weighs (as `Collider::mass`) and its volume (units³).
    pub mass: f32,
    pub volume: f64,
}

impl Part {
    /// Of a collider not yet put on its body. A box is cut into cells about
    /// a stud across (at most 16 along a side); anything else counts as its
    /// bounding box.
    pub fn new(collider: &Collider) -> Self {
        let pos = collider.position();
        let centre = from_r(pos.translation);
        // Units³.
        let volume =
            (collider.mass() / collider.density().max(1e-9)) as f64 * UNITS_PER_METRE.powi(3);
        if let Some(c) = collider.shape().as_cylinder() {
            let r = pos.rotation;
            let rot = DQuat::from_xyzw(r.x as f64, r.y as f64, r.z as f64, r.w as f64);
            return Self {
                n: UVec3::ONE,
                first: centre,
                step: DVec3::ZERO,
                half: DVec3::ZERO,
                round: Some((
                    rot * DVec3::Y,
                    c.radius as f64 * UNITS_PER_METRE,
                    c.half_height as f64 * UNITS_PER_METRE,
                )),
                mass: collider.mass(),
                volume,
            };
        }
        let cuboid = collider.shape().as_cuboid().expect("a box or a cylinder");
        let half = from_r(cuboid.half_extents);
        let n = (half * 2.0 / STUD as f64)
            .round()
            .clamp(DVec3::ONE, DVec3::splat(16.0))
            .as_uvec3();
        let cell = half * 2.0 / n.as_dvec3();
        let share = 1.0 / n.element_product() as f64;
        Self {
            n,
            first: centre - half + cell * 0.5,
            step: cell,
            half: cell / 2.0,
            round: None,
            mass: collider.mass() * share as f32,
            volume: volume * share,
        }
    }

    /// How far a cell reaches up and down, turned by `rot`.
    pub fn half_y(&self, rot: DQuat) -> f64 {
        if let Some((axis, radius, width)) = self.round {
            let up = (rot * axis).y.abs().min(1.0);
            return up * width + (1.0 - up * up).sqrt() * radius;
        }
        let axes = [rot * DVec3::X, rot * DVec3::Y, rot * DVec3::Z];
        (0..3).map(|k| axes[k].y.abs() * self.half[k]).sum()
    }
}

/// From one cell of a part to the next along one of its axes: how far it is
/// (world axes), how the waves turn over that, and how far it is to the last.
#[derive(Clone, Copy)]
pub struct Way {
    step: DVec3,
    turn: Option<Turn>,
    pub far: DVec3,
}

/// The ways of a body's parts. Nearly all its cells are a stud across, so
/// they're worked out once for most of them.
#[derive(Default)]
pub struct Steps([Option<(f64, Turn)>; 3]);

impl Steps {
    /// Turned as `turned` says.
    pub fn along(&mut self, part: &Part, sea: &Sea, turned: impl Fn(DVec3) -> DVec3) -> [Way; 3] {
        std::array::from_fn(|k| {
            let (n, size) = (part.n[k], part.step[k]);
            let step = turned(DVec3::AXES[k] * size);
            let turn = (n > 1).then(|| match self.0[k] {
                Some((of, turn)) if of == size => turn,
                _ => {
                    let turn = sea.step(step.x, step.z);
                    self.0[k] = Some((size, turn));
                    turn
                }
            });
            let far = step * n.saturating_sub(1) as f64;
            Way { step, turn, far }
        })
    }
}

/// The middle of each cell of a part and the sea there, from the first's on.
pub struct Cells<'a> {
    n: UVec3,
    ways: [Way; 3],
    /// How far along each axis the next one is.
    at: UVec3,
    /// The next one, and the first of its row and of its rows, to go on to
    /// the next of those from.
    here: [(DVec3, There<'a>); 3],
}

impl<'a> Cells<'a> {
    pub fn new(part: &Part, start: DVec3, there: There<'a>, ways: [Way; 3]) -> Self {
        Self {
            n: part.n,
            ways,
            at: UVec3::ZERO,
            here: [(start, there); 3],
        }
    }
}

impl<'a> Iterator for Cells<'a> {
    type Item = (DVec3, There<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.at.x >= self.n.x {
            return None;
        }
        let now = self.here[2];
        let axis = (0..3).rev().find(|&k| self.at[k] + 1 < self.n[k]);
        let Some(axis) = axis else {
            self.at.x = self.n.x;
            return Some(now);
        };
        self.at[axis] += 1;
        let next = &mut self.here[axis];
        next.0 += self.ways[axis].step;
        if let Some(turn) = &self.ways[axis].turn {
            next.1.go(turn);
        }
        for k in axis + 1..3 {
            self.at[k] = 0;
            self.here[k] = self.here[axis];
        }
        Some(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Going over a turned box, every cell of it comes once, with the sea as
    /// it is there.
    #[test]
    fn each_cell_comes_once_with_the_sea_that_is_there() {
        // 3 × 2 × 5 studs.
        let part = Part::new(&ColliderBuilder::cuboid(0.15, 0.1, 0.25).build());
        let sea = Sea::rough(11.0, 90.0);
        let rot = DQuat::from_euler(glam::EulerRot::YXZ, 1.0, 0.3, -0.2);
        let at = DVec3::new(-123456.0, 3.0, 98765.0);
        let start = at + rot * part.first;
        let ways = Steps::default().along(&part, &sea, |v| rot * v);
        let there = sea.there(start.x, start.z, 5000.0);
        let mut seen = std::collections::HashSet::new();
        for (p, there) in Cells::new(&part, start, there, ways) {
            let own = rot.inverse() * (p - at);
            seen.insert((own / 5.0).round().as_ivec3());
            let is = sea.there(p.x, p.z, 5000.0);
            assert!((there.height - is.height).abs() < 1e-6);
            assert!(there.motion(20.0).distance(is.motion(20.0)) < 1e-6);
        }
        assert_eq!(seen.len(), 30);
        let most = seen.iter().fold(glam::IVec3::MIN, |a, &b| a.max(b));
        assert_eq!(most, glam::IVec3::new(2, 1, 4));
    }
}
