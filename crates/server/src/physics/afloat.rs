//! What water does to bodies: holds them up, drags on them and rocks them;
//! and what they do to it.

use glam::{DQuat, DVec3};
use rapier3d::prelude::*;
use superbrick_common::quick::Map;
use superbrick_common::water::Fluid;
use superbrick_worldgen::waves;

use super::GRAVITY;
use super::units::{STUD, UNITS_PER_METRE, from_r, pose_of, to_r};
use super::yard::{Around, Stirred, Yard};

/// How much of a brick floats under water at rest: water pushes up this
/// much harder than a body's weight per volume.
const FLOAT_DEPTH: f32 = 0.5;
/// Drag in water, per second, on each part by how fast it moves.
const WATER_DRAG: f32 = 8.0;
/// Going down into the water faster than this (units a second), a body
/// throws it up (`stir`).
const PLUNGE: f64 = 120.0;
/// How deep (units) a hovercraft right down on the water presses it.
const CUSHION: f64 = 6.0;

/// A part of a body, cut into cells for floating.
pub struct Part {
    /// The middle of each cell (units, the body's own frame, from its
    /// centre).
    pub cells: Vec<DVec3>,
    /// How far a cell reaches from there along each axis; one that's round
    /// about its axis, by that, its radius and half its width.
    half: DVec3,
    round: Option<(DVec3, f64, f64)>,
    /// What each cell weighs (as `Collider::mass`) and its volume (units³).
    mass: f32,
    volume: f64,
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
                cells: vec![centre],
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
        let mut cells = Vec::with_capacity(n.element_product() as usize);
        for i in 0..n.x {
            for j in 0..n.y {
                for k in 0..n.z {
                    let along = DVec3::new(i as f64, j as f64, k as f64) + 0.5;
                    cells.push(centre - half + cell * along);
                }
            }
        }
        let share = 1.0 / cells.len() as f64;
        Self {
            cells,
            half: cell / 2.0,
            round: None,
            mass: collider.mass() * share as f32,
            volume: volume * share,
        }
    }

    /// How far a cell reaches up and down, turned by `rot`.
    fn half_y(&self, rot: DQuat) -> f64 {
        if let Some((axis, radius, width)) = self.round {
            let up = (rot * axis).y.abs().min(1.0);
            return up * width + (1.0 - up * up).sqrt() * radius;
        }
        let axes = [rot * DVec3::X, rot * DVec3::Y, rot * DVec3::Z];
        (0..3).map(|k| axes[k].y.abs() * self.half[k]).sum()
    }
}

impl Yard {
    /// Push up on (and drag) each part of each awake body by how much of
    /// it is under water, and towards the water's current.
    pub fn float(&mut self, around: &Around) {
        let density_ratio = 1.0 / FLOAT_DEPTH;
        let (pools, rapier, now) = (&self.pools, &mut self.rapier, self.now);
        // How much of what's where is under, and how the water moves there.
        let mut pushes: Vec<(DVec3, f32, DVec3)> = Vec::new();
        for loose in self.bodies.values_mut() {
            loose.afloat = false;
            let b = &mut rapier.bodies[loose.handle];
            let Some(felt) = loose.felt.filter(|_| b.is_dynamic()) else {
                continue;
            };
            let moves = felt.moves();
            if b.is_sleeping() && !moves {
                continue;
            }
            loose.wet = false;
            if !pools.may_reach(loose.bounds) {
                continue;
            }
            let (centre, rot) = pose_of(b);
            let sea = &felt.sea;
            let most = sea.most() + waves::MOST;
            pushes.clear();
            // Each cell of it, about a stud across, held up by as much
            // of it as is under water there: so a hull is pushed up
            // where it dips and is righted.
            for part in &loose.parts {
                let half_y = part.half_y(rot);
                for &at in &part.cells {
                    let mid = centre + rot * at;
                    let (lo, hi) = (mid.y - half_y, mid.y + half_y);
                    let column = pools.at(
                        (mid.x as i64).div_euclid(STUD),
                        (mid.z as i64).div_euclid(STUD),
                    );
                    for pool in column {
                        let mut top = pool.top as f64;
                        if lo > top + most {
                            continue;
                        }
                        let swell = pools.swell_part(*pool, sea, mid.x, mid.z);
                        let there = (swell > 0.0).then(|| sea.there(mid.x, mid.z, now));
                        // Only water has swell and waves.
                        if pool.fluid == Fluid::Water {
                            top += swell * there.map_or(0.0, |s| s.height)
                                + around.wave_height(mid.x, mid.z);
                        }
                        let (wet_lo, wet_hi) = (lo.max(pool.bottom as f64), hi.min(top));
                        if wet_hi <= wet_lo {
                            continue;
                        }
                        let share = ((wet_hi - wet_lo) / (hi - lo).max(1e-6)) as f32;
                        let at = DVec3::new(mid.x, (wet_lo + wet_hi) / 2.0, mid.z);
                        // The sea's own motion under its waves.
                        let deep = top - at.y;
                        let v = there.map_or(DVec3::ZERO, |s| {
                            swell * (s.motion(deep).with_y(0.0) + s.roller(deep))
                        });
                        pushes.push((at, part.mass * share, v));
                    }
                }
            }
            if pushes.is_empty() {
                continue;
            }
            loose.wet = true;
            if moves {
                loose.afloat = true;
                b.wake_up(true);
            }
            let flow = to_r(DVec3::new(felt.current.x, 0.0, felt.current.y));
            for &(at, wet_mass, waves) in &pushes {
                let point = to_r(at);
                // Dragged towards the water's own speed.
                let v = b.velocity_at_point(point) - flow - to_r(waves);
                let lift =
                    rapier3d::math::Vector::new(0.0, wet_mass * density_ratio * GRAVITY, 0.0);
                let drag = -v * (wet_mass * density_ratio * WATER_DRAG);
                b.add_force_at_point(lift + drag, point, false);
            }
        }
    }

    /// Wakes and splashes: each part of each awake body in the water
    /// raises the water where it is now by as much of it as is under, and
    /// lets it down where it was a tick ago by as much as was there (over
    /// a wave cell, shared between the four cells round it); then the
    /// waves run on (`Physics::ripple`). So a boat moving along pushes the water
    /// up ahead and lets it down behind, and something plunging in throws
    /// it up. Only plunging counts, not bobbing: up and down, a part is
    /// taken to have been where it was only if it's going down faster than
    /// `PLUNGE` (a body riding the swell or the waves would stir them up
    /// more and more). How deep a part is, is taken against the swell's
    /// surface alone.
    pub fn stir(&self, around: &Around, dt: f64) -> Stirred {
        let mut stirs: Map<(i64, i64), f64> = Map::default();
        if around.waves.is_empty() || self.pools.is_empty() {
            return Vec::new();
        }
        let c = waves::CELL as f64;
        // Into the four cells round (x, z), by how near their middles.
        let mut spread = |x: f64, z: f64, amount: f64| {
            let (fx, fz) = (x / c - 0.5, z / c - 0.5);
            let (i, j) = (fx.floor(), fz.floor());
            let (tx, tz) = (fx - i, fz - j);
            let (i, j) = (i as i64, j as i64);
            for (di, dj, w) in [
                (0, 0, (1.0 - tx) * (1.0 - tz)),
                (1, 0, tx * (1.0 - tz)),
                (0, 1, (1.0 - tx) * tz),
                (1, 1, tx * tz),
            ] {
                *stirs.entry((i + di, j + dj)).or_default() += amount * w;
            }
        };
        for loose in self.bodies.values() {
            let b = &self.rapier.bodies[loose.handle];
            let Some(felt) = loose.felt.filter(|_| b.is_dynamic() && !b.is_sleeping()) else {
                continue;
            };
            let (centre, rot) = pose_of(b);
            let Some(patch) = around.patch_at(centre.x, centre.z) else {
                continue;
            };
            let gain = waves::GAIN * patch.strength / (c * c);
            let sea = felt.sea;
            // Moving along with a river's current stirs nothing.
            let flow = DVec3::new(felt.current.x, 0.0, felt.current.y);
            // Nor does what's in the sea, with its waves.
            let mut waves = flow;
            if let Some(q) = self.pools.pool_at(centre) {
                let share = self.pools.swell_part(q, &sea, centre.x, centre.z);
                let sea = sea.there(centre.x, centre.z, self.now);
                waves += share * (sea.motion(0.0) + sea.roller(0.0)).with_y(0.0);
            }
            if !loose.wet && !self.pools.may_reach(loose.bounds) {
                continue;
            }
            for part in &loose.parts {
                let half_y = part.half_y(rot);
                for &at in &part.cells {
                    let mid = centre + rot * at;
                    // How much of it would be under water at `p`.
                    let wet = |p: DVec3| {
                        let pool = self.pools.pool_at(p).filter(|q| q.fluid == Fluid::Water)?;
                        let (bottom, top) = (pool.bottom, pool.top);
                        let top = top as f64
                            + self.pools.swell_part(pool, &sea, p.x, p.z)
                                * sea.height(p.x, p.z, self.now);
                        let (lo, hi) = (p.y - half_y, p.y + half_y);
                        let (wet_lo, wet_hi) = (lo.max(bottom as f64), hi.min(top));
                        (wet_hi > wet_lo)
                            .then(|| part.volume * (wet_hi - wet_lo) / (hi - lo).max(1e-6))
                    };
                    let mut v = from_r(b.velocity_at_point(to_r(mid))) - waves;
                    if v.y > -PLUNGE {
                        v.y = 0.0;
                    }
                    let was = mid - v * dt;
                    let (now, then) = (wet(mid), wet(was));
                    if now.is_none() && then.is_none() {
                        continue;
                    }
                    spread(mid.x, mid.z, now.unwrap_or(0.0) * gain);
                    spread(was.x, was.z, -then.unwrap_or(0.0) * gain);
                }
            }
            // A hovercraft over water presses it down under itself, as
            // deep as `CUSHION` where it's right down on it, none at the
            // springs' reach: over its bottom's footprint, in a grid of
            // points, each lowering the water where it is now and letting
            // it up where it was a tick ago.
            let Some(d) = &loose.driver else {
                continue;
            };
            if d.drive.flies() || !d.drive.wheels.is_empty() || d.drive.corners.is_empty() {
                continue;
            }
            let pos = centre;
            let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
            for &k in &d.drive.corners {
                (lo, hi) = (lo.min(k), hi.max(k));
            }
            const N: usize = 4;
            let area = (hi.x - lo.x) * (hi.z - lo.z) / (N * N) as f64;
            let v = from_r(b.linvel()).with_y(0.0) - flow;
            for i in 0..N {
                for j in 0..N {
                    let (fx, fz) = ((i as f64 + 0.5) / N as f64, (j as f64 + 0.5) / N as f64);
                    let p = pos
                        + rot
                            * DVec3::new(
                                lo.x + (hi.x - lo.x) * fx,
                                lo.y,
                                lo.z + (hi.z - lo.z) * fz,
                            );
                    let Some(pool) = self.pools.pool_at(p).filter(|q| q.fluid == Fluid::Water)
                    else {
                        continue;
                    };
                    let top = pool.top as f64
                        + self.pools.swell_part(pool, &sea, p.x, p.z)
                            * sea.height(p.x, p.z, self.now);
                    let squeeze = (1.0 - (p.y - top) / d.drive.reach).clamp(0.0, 1.0);
                    let pressed = CUSHION * squeeze * area * gain;
                    let was = p - v * dt;
                    spread(p.x, p.z, -pressed);
                    spread(was.x, was.z, pressed);
                }
            }
        }
        // (In order, so what they add up to is the same every time.)
        let mut stirs: Stirred = stirs.into_iter().collect();
        stirs.sort_unstable_by_key(|s| s.0);
        stirs
    }
}
