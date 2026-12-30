//! Hovercraft (§5.5): fans blow air down through holes in a deck, and it
//! holds the vehicle up on its way out under its rim.
//!
//! What's held up is what's over the space the rim shuts in. How hard comes
//! of the fans and of how fast the air gets out: under the rim, the more the
//! higher it is over the ground or the water, and through whatever else is
//! open. So it needs fans strong enough for its weight on that much floor,
//! and a rim that's whole, and rises only till as much gets out as they blow
//! in. Each quarter has air of its own, as the skirts of real ones have it,
//! so that where it dips it's pushed up more.

use brickstead_common::kinetic::KineticKind;
use brickstead_common::lattice::{UNITS_PER_BRICK, WorldBox};
use brickstead_common::quick::Map;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::Brick;
use brickstead_worldgen::swell::Sea;
use glam::{DQuat, DVec3, I64Vec3};
use rapier3d::prelude::*;

use super::GRAVITY;
use super::drive::PropDrive;
use super::solid::{soft, world_boxes};
use super::units::{STUD, UNITS_PER_METRE, rv, to_r};
use super::yard::{Around, Yard};

/// How far (units) over the lowest of it something may be to be part of the
/// floor the air is under.
const FLOOR: i64 = 2 * UNITS_PER_BRICK as i64;
/// Of a fan's disc, at least this much has to be over a hole.
const OPEN: f32 = 0.15;
/// The air a fan moves with nothing in its way (m³/s for each newton it would
/// push with): 3 m/s through its disc for a motor as built.
const AIR: f32 = 1.5;
/// How fast air gets out, in m/s for the root of a pascal (√(2/ρ), at 1.2
/// kg/m³), over the share of an opening it fills.
const ESCAPE: f32 = 1.29 * 0.6;
/// How far down the ground's looked for (units), and from how far over the
/// rim.
const REACH: f64 = 120.0;
const OVER: f64 = 8.0;
/// Places on each quarter's rim where that's looked, and in it where the water
/// is pressed down, at most.
const LOOKS: usize = 4;
const SPOTS: usize = 8;

/// What's under a vehicle that air could be blown into.
#[derive(Clone, Debug)]
pub struct Cushion {
    /// Every stud there: how high the lowest thing over it is, if there's
    /// anything (units, where it was built).
    studs: Map<(i64, i64), Option<i64>>,
    centre: DVec3,
    pub quarters: Vec<Quarter>,
    /// What the fans blow in together with nothing in the way (m³/s), and how
    /// much less for each pascal under it.
    air: f32,
    less: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Quarter {
    /// How much floor it has (m²), and its middle (units, the body's own
    /// frame, at the bottom of the rim).
    area: f32,
    mid: DVec3,
    /// How long its rim is (m), and what's open whatever's under it (m²).
    rim: f32,
    open: f32,
    /// Places on its rim, and in it.
    looks: Vec<DVec3>,
    pub spots: Vec<DVec3>,
    /// How hard the air pushes there now (Pa).
    pub push: f32,
}

impl Quarter {
    /// How much floor it has, in square units.
    pub fn floor(&self) -> f64 {
        self.area as f64 * UNITS_PER_METRE * UNITS_PER_METRE
    }
}

/// Whether `b` turns and has air go by it.
fn goes_round(reg: &ShapeRegistry, b: &Brick) -> bool {
    let kind = reg.get(b.kind.shape).and_then(|s| s.kinetic);
    kind.is_some_and(|k| matches!(k.kind, KineticKind::Wheel(_) | KineticKind::Propeller(_)))
}

/// Evenly some of `all`, at most `most`.
fn some(all: Vec<DVec3>, most: usize) -> Vec<DVec3> {
    let every = all.len().div_ceil(most).max(1);
    all.into_iter().step_by(every).collect()
}

const ROUND: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

impl Cushion {
    /// What `bricks` have under them, for a body whose pose is measured round
    /// `centre`, if any of the propellers `props` is over a hole into it:
    /// that's a fan.
    pub fn of(
        reg: &ShapeRegistry,
        bricks: &[Brick],
        centre: I64Vec3,
        props: &[PropDrive],
    ) -> Option<Self> {
        if !props.iter().any(|p| p.axis.y > 0.7 && p.radius > 0.0) {
            return None;
        }
        let firm = bricks
            .iter()
            .filter(|b| !goes_round(reg, b) && !soft(reg, b));
        let boxes: Vec<WorldBox> = firm.flat_map(|b| world_boxes(reg, b)).collect();
        let bottom = boxes.iter().map(|b| b.min.y).min()?;
        let mut lowest: Map<(i64, i64), i64> = Map::default();
        for b in &boxes {
            let on = |v: i64| v.div_euclid(STUD);
            for x in on(b.min.x)..=on(b.max.x - 1) {
                for z in on(b.min.z)..=on(b.max.z - 1) {
                    let y = lowest.entry((x, z)).or_insert(b.min.y);
                    *y = b.min.y.min(*y);
                }
            }
        }
        let mut out = Self {
            studs: shut_in(&lowest, bottom),
            centre: centre.as_dvec3(),
            quarters: Vec::new(),
            air: 0.0,
            less: 0.0,
        };
        let fans: Vec<&PropDrive> = props.iter().filter(|p| out.takes(p) > 0.0).collect();
        if fans.is_empty() {
            return None;
        }
        out.quarters = out.cut(bottom, &fans);
        Some(out)
    }

    /// Its quarters.
    fn cut(&self, bottom: i64, fans: &[&PropDrive]) -> Vec<Quarter> {
        let stud = STUD as f32 / UNITS_PER_METRE as f32;
        let at = |(x, z): (i64, i64), dx: f64, dz: f64| {
            let p = DVec3::new(x as f64 + 0.5 + dx, 0.0, z as f64 + 0.5 + dz) * STUD as f64;
            p.with_y(bottom as f64) - self.centre
        };
        let mut quarters = vec![Quarter::default(); 4];
        let mut studs: Vec<_> = self.studs.iter().map(|(&at, &low)| (at, low)).collect();
        studs.sort_unstable();
        for (stud_at, low) in studs {
            let p = at(stud_at, 0.0, 0.0);
            let q = &mut quarters[(p.x > 0.0) as usize + 2 * (p.z > 0.0) as usize];
            q.area += stud * stud;
            q.mid += p;
            q.spots.push(p);
            let under_fan = |f: &&&PropDrive| (f.at - p).with_y(0.0).length() < f.radius;
            if low.is_none() && !fans.iter().any(|f| under_fan(&f)) {
                q.open += stud * stud;
            }
            for (dx, dz) in ROUND {
                if self.studs.contains_key(&(stud_at.0 + dx, stud_at.1 + dz)) {
                    continue;
                }
                let up = low.map_or(FLOOR, |y| (y - bottom).min(FLOOR));
                q.rim += stud;
                q.open += stud * up as f32 / UNITS_PER_METRE as f32;
                q.looks.push(at(stud_at, dx as f64 * 0.4, dz as f64 * 0.4));
            }
        }
        quarters.retain(|q| q.area > 0.0);
        for q in &mut quarters {
            q.mid /= q.spots.len() as f64;
            q.spots = some(std::mem::take(&mut q.spots), SPOTS);
            q.looks = some(std::mem::take(&mut q.looks), LOOKS);
        }
        quarters
    }

    /// How much of propeller `p`'s disc blows into it, 0 to 1: none if it's no
    /// fan.
    fn takes(&self, p: &PropDrive) -> f32 {
        if p.axis.y < 0.7 || p.radius <= 0.0 {
            return 0.0;
        }
        let at = p.at + self.centre;
        let (mut all, mut open) = (0, 0);
        let n = (p.radius / STUD as f64).ceil() as i64;
        let on = |v: f64| (v / STUD as f64).floor() as i64;
        for x in on(at.x) - n..=on(at.x) + n {
            for z in on(at.z) - n..=on(at.z) + n {
                let mid = DVec3::new(x as f64 + 0.5, 0.0, z as f64 + 0.5) * STUD as f64;
                if (mid - at).with_y(0.0).length() >= p.radius {
                    continue;
                }
                all += 1;
                let free = |low: &Option<i64>| low.is_none_or(|y| y as f64 > at.y);
                open += self.studs.get(&(x, z)).is_some_and(free) as i32;
            }
        }
        let share = open as f32 / all.max(1) as f32;
        if share < OPEN { 0.0 } else { share }
    }

    /// Take the fans out of `props`, which are to run as those do now.
    pub fn take_fans(&mut self, props: &mut Vec<PropDrive>) {
        let (mut air, mut less) = (0.0, 0.0);
        props.retain(|p| {
            let share = self.takes(p);
            let push = p.push * p.level.max(0.0);
            if share > 0.0 && push > 0.0 {
                let disc = std::f64::consts::PI * (p.radius / UNITS_PER_METRE).powi(2);
                air += AIR * push * share;
                less += AIR * share * disc as f32;
            }
            share == 0.0
        });
        (self.air, self.less) = (air, less);
    }

    /// The most it could carry (newtons), its rim on the ground.
    pub fn carries(&self) -> f32 {
        let one = |q: &Quarter| q.area * self.pressure(q, 0.0, 0.0);
        self.quarters.iter().map(one).sum()
    }

    /// How hard the air pushes (Pa) in quarter `q` with its rim `gap` metres
    /// up, and `more` air (m³/s) squeezed out as it comes down.
    fn pressure(&self, q: &Quarter, gap: f32, more: f32) -> f32 {
        let n = self.quarters.len().max(1) as f32;
        let (air, less) = (self.air / n + more, self.less / n);
        if self.air <= 0.0 || air <= 0.0 {
            return 0.0;
        }
        // What's blown in gets out: air - less p = out √p.
        let out = ESCAPE * (q.open + q.rim * gap);
        let root = (-out + (out * out + 4.0 * less * air).sqrt()) / (2.0 * less);
        root * root
    }
}

/// The studs that are under the floor of what has its `lowest` parts there,
/// or shut in by that.
fn shut_in(lowest: &Map<(i64, i64), i64>, bottom: i64) -> Map<(i64, i64), Option<i64>> {
    let floor = |at: &(i64, i64)| lowest.get(at).is_some_and(|y| y - bottom <= FLOOR);
    let is: Vec<(i64, i64)> = lowest.keys().copied().filter(|at| floor(at)).collect();
    let fold = |f: fn(i64, i64) -> i64, of: fn(&(i64, i64)) -> i64| is.iter().map(of).reduce(f);
    let (Some(x0), Some(x1), Some(z0), Some(z1)) = (
        fold(i64::min, |at| at.0 - 1),
        fold(i64::max, |at| at.0 + 1),
        fold(i64::min, |at| at.1 - 1),
        fold(i64::max, |at| at.1 + 1),
    ) else {
        return Map::default();
    };
    // From outside, all that can be got at.
    let mut outside = brickstead_common::quick::Set::default();
    let mut todo = vec![(x0, z0)];
    while let Some(at) = todo.pop() {
        let there = (x0..=x1).contains(&at.0) && (z0..=z1).contains(&at.1);
        if there && !floor(&at) && outside.insert(at) {
            todo.extend(ROUND.map(|(x, z)| (at.0 + x, at.1 + z)));
        }
    }
    let all = (x0..=x1).flat_map(|x| (z0..=z1).map(move |z| (x, z)));
    all.filter(|at| !outside.contains(at))
        .map(|at| (at, lowest.get(&at).copied()))
        .collect()
}

impl Yard {
    /// The air under body `h` pushes it up, quarter by quarter. Whether that
    /// carries much of it.
    pub(super) fn cushion(
        &mut self,
        h: RigidBodyHandle,
        c: &mut Cushion,
        (sea, around): (&Sea, &Around),
    ) -> bool {
        let b = &self.rapier.bodies[h];
        let (pos, rot) = self.origin.pose_of(b);
        let up = rot * DVec3::Y;
        if up.y < 0.3 || c.air <= 0.0 {
            c.quarters.iter_mut().for_each(|q| q.push = 0.0);
            return false;
        }
        // (Where things weigh less there's less air to blow, by as much: it
        // rises as high on it, and in space there's none.)
        let air = self.weighs(h);
        let mass = b.mass();
        let n = c.quarters.len() as f32;
        // Coming down on it squeezes the air: no harder than a step of the
        // physics can bear.
        let dt = self.rapier.integration_parameters.dt;
        let mut pushes = Vec::new();
        for k in 0..c.quarters.len() {
            let q = &c.quarters[k];
            let gaps = q
                .looks
                .iter()
                .map(|&p| self.gap(h, (pos, rot), p, (sea, around)));
            let gap = gaps.sum::<f64>() / q.looks.len().max(1) as f64 / UNITS_PER_METRE;
            let at = b.translation() + to_r(rot * q.mid);
            let sinks = -b.velocity_at_point(at).dot(rv(up.as_vec3()));
            let bears = 0.3 * mass / n / dt * (c.less / n) / q.area.max(1e-3);
            let push = air * c.pressure(q, gap as f32, sinks * q.area.min(bears));
            pushes.push((at, push * q.area));
            c.quarters[k].push = push;
        }
        let b = &mut self.rapier.bodies[h];
        for &(at, push) in &pushes {
            b.add_force_at_point(rv(up.as_vec3()) * push, at, true);
        }
        pushes.iter().map(|p| p.1).sum::<f32>() > 0.3 * mass * GRAVITY * air
    }

    /// How far (units) under point `p` of body `h` the ground or water is.
    fn gap(
        &self,
        h: RigidBodyHandle,
        (pos, rot): (DVec3, DQuat),
        p: DVec3,
        (sea, around): (&Sea, &Around),
    ) -> f64 {
        let p = pos + rot * p;
        let down = rapier3d::math::Vector::new(0.0, -1.0, 0.0);
        let ray = Ray::new(self.origin.to(p + DVec3::Y * OVER), down);
        let far = ((REACH + OVER) / UNITS_PER_METRE) as f32;
        let filter = QueryFilter::default().exclude_rigid_body(h);
        let ground = (self.rapier.cast_ray(&ray, far, true, filter))
            .map_or(REACH, |(_, toi)| toi as f64 * UNITS_PER_METRE - OVER);
        let water = self.over_water(p, sea, around).unwrap_or(REACH);
        ground.min(water).clamp(0.0, REACH)
    }
}
