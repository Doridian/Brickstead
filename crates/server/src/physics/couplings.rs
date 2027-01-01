//! Couplers (§5.5): two that come to face each other hold on, and keep what
//! they're on as far apart as their arms are long, till something pulls them
//! apart.

use brickstead_common::pieces::rails::{ARM, COUPLER, MAGNET};
use brickstead_common::quick::Map;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3, IVec3};

use super::BodyId;
use super::units::{UNITS_PER_METRE, gv, rv};
use super::yard::Yard;

/// How far the magnets reach (units).
const REACH: f64 = 10.0;
/// How far the middles of two plates coupled are from each other (units), and
/// how much further or nearer they can be pulled or pushed before they part.
const APART: f64 = 2.0 * (ARM + 10) as f64 + 2.0;
const GIVES: f64 = 16.0;
/// How stiffly they're kept there (the natural frequency of the lighter of
/// the two, rad/s), and how damped that is (of critically).
const STIFF: f32 = 25.0;
const DAMPING: f32 = 0.6;
/// How much (units) has to be between where they are and where they'd be for
/// that to wake one.
const STIRS: f64 = 0.1;

/// A coupler on a body: its magnet, and the middle of its plate, in the
/// body's own frame.
#[derive(Clone, Copy, Debug)]
pub struct Hook {
    magnet: DVec3,
    plate: DVec3,
}

/// The couplers among `bricks`.
pub fn hooks(reg: &ShapeRegistry, bricks: &[Brick], centre: I64Vec3) -> Vec<Hook> {
    let Some(shape) = reg.by_name(COUPLER) else {
        return Vec::new();
    };
    let of = bricks.iter().filter(|b| b.kind.shape == shape);
    of.filter_map(|b| {
        let corner = b.pos + reg.get(shape)?.placement_offset(b.orient).as_i64vec3();
        let at = |p: IVec3| (corner + b.orient.apply(p).as_i64vec3() - centre).as_dvec3();
        Some(Hook {
            magnet: at(MAGNET),
            plate: at(MAGNET + IVec3::Z * (ARM + 10)),
        })
    })
    .collect()
}

/// One of the couplers of a body.
type End = (BodyId, usize);

impl Yard {
    /// Where coupler `e` is: its magnet and its plate. None if it's gone.
    fn hook(&self, e: End) -> Option<(DVec3, DVec3)> {
        let b = self.bodies.get(&e.0)?;
        let h = b.hooks.get(e.1)?;
        let (pos, rot) = self.origin.pose_of(&self.rapier.bodies[b.handle]);
        Some((pos + rot * h.magnet, pos + rot * h.plate))
    }

    /// Part couplers pulled too far apart, and join those that have come
    /// together.
    pub(super) fn couple(&mut self) {
        if self.coupled.is_empty()
            && self.bodies.values().filter(|b| !b.hooks.is_empty()).count() < 2
        {
            return;
        }
        let mut coupled = std::mem::take(&mut self.coupled);
        coupled.retain(|&(a, b)| {
            let (Some(a), Some(b)) = (self.hook(a), self.hook(b)) else {
                return false;
            };
            (a.1.distance(b.1) - APART).abs() < GIVES
        });
        let taken = |e: End| coupled.iter().any(|c| c.0 == e || c.1 == e);
        // (By where they are: in a yard full of wagons not each with each.)
        let cell = |p: DVec3| (p / REACH).floor().as_ivec3();
        let mut free: Map<IVec3, Vec<End>> = Map::default();
        let mut ends = Vec::new();
        for (&id, b) in &self.bodies {
            for k in 0..b.hooks.len() {
                let e = (id, k);
                if let Some(h) = self.hook(e).filter(|_| !taken(e)) {
                    free.entry(cell(h.0)).or_default().push(e);
                    ends.push((e, h));
                }
            }
        }
        let mut met: Vec<(End, End)> = Vec::new();
        for (e, (magnet, plate)) in ends {
            if met.iter().any(|m| m.1 == e) {
                continue;
            }
            let (c, out) = (cell(magnet), (magnet - plate).normalize());
            let round = (0..27).map(|k| c + IVec3::new(k % 3, k / 3 % 3, k / 9) - 1);
            let near = round.filter_map(|c| free.get(&c)).flatten().copied();
            let other = near.filter(|o| o.0 > e.0).find(|&o| {
                self.hook(o).is_some_and(|(m, p)| {
                    m.distance(magnet) < REACH
                        && (m - p).normalize().dot(out) < -0.7
                        && !met.iter().any(|t| t.1 == o)
                })
            });
            met.extend(other.map(|o| (e, o)));
        }
        coupled.extend(met);
        self.coupled = coupled;
    }

    /// What couplers do to what they're on, for the next substep.
    pub(super) fn hold_together(&mut self) {
        for &(a, b) in &self.coupled {
            let (Some(p), Some(q)) = (self.hook(a), self.hook(b)) else {
                continue;
            };
            let [ha, hb] = [a, b].map(|e| self.bodies[&e.0].handle);
            let bodies = &mut self.rapier.bodies;
            if bodies[ha].is_sleeping() && bodies[hb].is_sleeping() {
                continue;
            }
            let (pa, qb) = (self.origin.to(p.1), self.origin.to(q.1));
            let line = q.1 - p.1;
            let way = line.normalize_or_zero().as_vec3();
            let over = line.length() - APART;
            let parts = gv(bodies[hb].velocity_at_point(qb) - bodies[ha].velocity_at_point(pa));
            // (What can't be moved counts as heavy.)
            let mass = |h| {
                let b: &rapier3d::prelude::RigidBody = &bodies[h];
                if b.is_dynamic() { b.mass() } else { f32::MAX }
            };
            let light = mass(ha).min(mass(hb));
            let pull = STIFF * STIFF * (over / UNITS_PER_METRE) as f32
                + 2.0 * DAMPING * STIFF * parts.dot(way);
            let force = rv(way * pull * light);
            let wake = over.abs() > STIRS;
            bodies[ha].add_force_at_point(force, pa, wake);
            bodies[hb].add_force_at_point(-force, qb, wake);
        }
    }
}
