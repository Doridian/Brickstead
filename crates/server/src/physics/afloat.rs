//! What water does to bodies: holds them up, drags on them and rocks them;
//! and what they do to it.

use brickstead_common::lattice::WorldBox;
use brickstead_common::water::Fluid;
use brickstead_worldgen::swell::There;
use brickstead_worldgen::waves;
use glam::{DQuat, DVec3};

use super::GRAVITY;
use super::cells::{Cells, Steps};
use super::drive::Driver;
use super::pools::{Look, Pools, find};
use super::units::{STUD, UNITS_PER_METRE, from_r, gv, rv, to_r};
use super::yard::{Around, Felt, Loose, Stirred, Yard, nearest};

/// How much of a brick floats under water at rest: water pushes up this
/// much harder than a body's weight per volume.
const FLOAT_DEPTH: f32 = 0.5;
/// Drag in water, per second, on each part by how fast it moves.
const WATER_DRAG: f32 = 8.0;
/// Going down into the water faster than this (units a second), a body
/// throws it up (`stir`).
const PLUNGE: f64 = 120.0;
/// What goes and turns slower than this (units a second) looks what water is
/// by it once a tick, as that's all but the same for all of it; what's quicker,
/// each substep.
const QUICK: f64 = 300.0;
/// How far (units) from the water a cell may be to be in it later in the
/// tick, if it's not quick.
const SOON: f64 = 12.0;
/// How dense water is (kg/m³) next to bricks, which float half under, and how
/// far (units) over it a cushion of air still presses it down.
const WATER: f32 = 1.0 / FLOAT_DEPTH;
const PRESSES: f64 = 60.0;
/// How much of that is made of it, for a wake that isn't out of scale with
/// what boats leave; and how fast (units a second) it has to go to leave one:
/// one that only drifts has no need to tell everybody so all the time.
const PRESSED: f64 = 0.2;
const DRIFTS: f64 = 60.0;
/// The drag along the way it faces on a hull that's being driven, per second:
/// `HULL`, and `BLUNT` more by how wide it is for its length (squared).
/// Sideways it's [`WATER_DRAG`] as for anything.
const HULL: f32 = 0.5;
const BLUNT: f32 = 2.0;

/// How much the water by a body is raised, over the cells of the waves it may
/// be in; dropped, it puts that with the rest.
struct Sheet<'a> {
    /// The first cell, and how many along x and z.
    lo: (i64, i64),
    n: (i64, i64),
    raised: Vec<f64>,
    all: &'a mut Stirred,
}

impl<'a> Sheet<'a> {
    fn over(b: WorldBox, all: &'a mut Stirred) -> Self {
        let on = |v: i64| v.div_euclid(waves::CELL);
        let lo = (on(b.min.x) - 2, on(b.min.z) - 2);
        let n = (on(b.max.x) + 3 - lo.0, on(b.max.z) + 3 - lo.1);
        let raised = vec![0.0; (n.0 * n.1) as usize];
        Self { lo, n, raised, all }
    }

    /// Into the four cells round (x, z), by how near their middles.
    fn spread(&mut self, x: f64, z: f64, amount: f64) {
        let c = waves::CELL as f64;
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
            let (a, b) = (i + di - self.lo.0, j + dj - self.lo.1);
            if (0..self.n.0).contains(&a) && (0..self.n.1).contains(&b) {
                self.raised[(b * self.n.0 + a) as usize] += amount * w;
            } else {
                // Where something quick was a tick ago.
                self.all.push(((i + di, j + dj), amount * w));
            }
        }
    }
}

impl Drop for Sheet<'_> {
    fn drop(&mut self) {
        let (lo, n) = (self.lo, self.n.0);
        let raised = (self.raised.iter().enumerate()).filter(|(_, dh)| **dh != 0.0);
        let at = |k: usize| (lo.0 + k as i64 % n, lo.1 + k as i64 / n);
        self.all.extend(raised.map(|(k, &dh)| (at(k), dh)));
    }
}

/// A cell of a body with water by it: where it is (units, the body's own
/// frame, from its centre), the water's bottom and top there, and how that
/// moves (as Rapier has it).
pub struct Soaked {
    part: usize,
    at: DVec3,
    bottom: f64,
    top: f64,
    flow: rapier3d::math::Vector,
}

impl Driver {
    /// Which way (its own frame) a hull goes through the water most easily,
    /// and how much less drag it has that way than any other.
    fn keel(&self) -> Option<(DVec3, f32)> {
        let corners = &self.drive.corners;
        let across = |a: DVec3| {
            let on = corners.iter().map(|c| c.dot(a));
            let (lo, hi) = on.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi - lo
        };
        let way = self.forward.with_y(0.0).try_normalize()?;
        let (long, wide) = (across(way), across(way.cross(DVec3::Y)));
        let blunt = (wide / long.max(1.0)) as f32;
        let drag = HULL + BLUNT * blunt * blunt;
        (drag < WATER_DRAG).then_some((way, WATER_DRAG - drag))
    }
}

impl Loose {
    /// Look what water is by each cell of it, `felt` round it, with it at
    /// `pose` at `now`. (Most of what floating costs.)
    fn soak(
        &mut self,
        pools: &Pools,
        around: &Around,
        felt: &Felt,
        (centre, rot): (DVec3, DQuat),
        now: f64,
    ) {
        self.cells.clear();
        let sea = &felt.sea;
        let current = DVec3::new(felt.current.x, 0.0, felt.current.y);
        let highest = pools.top as f64 + sea.most() + waves::MOST + SOON;
        let patches = around.patches_by(self.bounds);
        let mut look = Look::new(pools);
        let mut steps = Steps::default();
        let back = rot.inverse();
        for (k, part) in self.parts.iter().enumerate() {
            let half_y = part.half_y(rot);
            let start = centre + rot * part.first;
            let ways = steps.along(part, sea, |v| rot * v);
            // (Masts and cabins, mostly.)
            let lowest: f64 = ways.iter().map(|w| w.far.y.min(0.0)).sum();
            if start.y + lowest - half_y > highest {
                continue;
            }
            let there = sea.there(start.x, start.z, now);
            for (mid, there) in Cells::new(part, start, there, ways) {
                let (lo, hi) = (mid.y - half_y, mid.y + half_y);
                let column = look.at(
                    (mid.x as i64).div_euclid(STUD),
                    (mid.z as i64).div_euclid(STUD),
                );
                for pool in column {
                    let (bottom, mut top) = (pool.bottom as f64, pool.top as f64);
                    if lo > top + sea.most() + waves::MOST + SOON {
                        continue;
                    }
                    let swell = look.swell_part(*pool, sea, mid.x, mid.z);
                    // Only water has swell and waves.
                    if pool.fluid == Fluid::Water {
                        top += swell * there.height
                            + nearest(patches.iter().copied(), mid.x, mid.z)
                                .map_or(0.0, |p| p.height(mid.x, mid.z));
                    }
                    if lo > top + SOON || hi < bottom - SOON {
                        continue;
                    }
                    // The sea's own motion under its waves, by the middle of
                    // what's under.
                    let mut flow = current;
                    if swell > 0.0 {
                        let deep = (top - (lo.max(bottom) + hi.min(top)) / 2.0).max(0.0);
                        flow += swell * (there.motion(deep).with_y(0.0) + there.roller(deep));
                    }
                    self.cells.push(Soaked {
                        part: k,
                        at: back * (mid - centre),
                        bottom,
                        top,
                        flow: to_r(flow),
                    });
                }
            }
        }
    }
}

impl Yard {
    /// Push up on (and drag) each part of each awake body by how much of
    /// it is under water, and towards the water's current; `left` more
    /// substeps come after this one in the tick.
    pub fn float(&mut self, around: &Around, left: usize) {
        let (pools, rapier, origin) = (&self.pools, &mut self.rapier, self.origin);
        let dt = rapier.integration_parameters.dt as f64;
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
            let speed = b.linvel().length() as f64 * UNITS_PER_METRE
                + b.angvel().length() as f64 * loose.reach;
            let quick = speed > QUICK;
            if quick || !loose.soaked {
                // (Or as it is half way through what's left of the tick.)
                let ahead = if quick { 0.0 } else { left as f64 / 2.0 };
                let pose = origin.pose_of(b);
                loose.soak(pools, around, &felt, pose, self.now + ahead * dt);
                loose.soaked = !quick;
            }
            let (centre, rot) = origin.pose_of(b);
            let density_ratio = 1.0 / FLOAT_DEPTH;
            // Along its keel, if it has one and is driven.
            let keel = (loose.driver.as_ref()).and_then(|d| d.keel());
            let keel = keel.map(|(way, eased)| (rv((rot * way).as_vec3()), eased));
            // Each cell of it, about a stud across, held up by as much
            // of it as is under water there: so a hull is pushed up
            // where it dips and is righted.
            let (mut of, mut half_y) = (usize::MAX, 0.0);
            for cell in &loose.cells {
                if cell.part != of {
                    of = cell.part;
                    half_y = loose.parts[of].half_y(rot);
                }
                let mid = centre + rot * cell.at;
                let (lo, hi) = (mid.y - half_y, mid.y + half_y);
                let (wet_lo, wet_hi) = (lo.max(cell.bottom), hi.min(cell.top));
                if wet_hi <= wet_lo {
                    continue;
                }
                if !loose.wet {
                    loose.wet = true;
                    if moves {
                        loose.afloat = true;
                        b.wake_up(true);
                    }
                }
                let share = ((wet_hi - wet_lo) / (hi - lo).max(1e-6)) as f32;
                let pushed = loose.parts[of].mass * share * density_ratio;
                let point = origin.to(DVec3::new(mid.x, (wet_lo + wet_hi) / 2.0, mid.z));
                // Dragged towards the water's own speed.
                let v = b.velocity_at_point(point) - cell.flow;
                let weight = GRAVITY * super::adrift::weight(mid.y);
                let lift = rapier3d::math::Vector::new(0.0, pushed * weight, 0.0);
                let mut drag = v * WATER_DRAG;
                if let Some((way, eased)) = keel {
                    drag -= way * (v.dot(way) * eased);
                }
                b.add_force_at_point(lift - drag * pushed, point, false);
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
        let mut stirs = Stirred::new();
        if around.waves.is_empty() || self.pools.is_empty() {
            return stirs;
        }
        let c = waves::CELL as f64;
        for loose in self.bodies.values() {
            let b = &self.rapier.bodies[loose.handle];
            let Some(felt) = loose.felt.filter(|_| b.is_dynamic() && !b.is_sleeping()) else {
                continue;
            };
            let (centre, rot) = self.origin.pose_of(b);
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
            let mut look = Look::new(&self.pools);
            let mut sheet = Sheet::over(loose.bounds, &mut stirs);
            // How fast (units a second) each of it goes through the water, and
            // how much faster what's further on.
            let speed = |p: DVec3| from_r(b.velocity_at_point(self.origin.to(p))) - waves;
            let spin = gv(b.angvel()).as_dvec3();
            let (mut steps, mut before) = (Steps::default(), Steps::default());
            for part in &loose.parts {
                let half_y = part.half_y(rot);
                // How much of it would be under water at `p`, the sea as it
                // is `there`.
                let mut wet = |p: DVec3, there: &There| {
                    let pools =
                        look.at((p.x as i64).div_euclid(STUD), (p.z as i64).div_euclid(STUD));
                    let pool = find(pools, p).filter(|q| q.fluid == Fluid::Water)?;
                    let top =
                        pool.top as f64 + look.swell_part(pool, &sea, p.x, p.z) * there.height;
                    let (lo, hi) = (p.y - half_y, p.y + half_y);
                    let (wet_lo, wet_hi) = (lo.max(pool.bottom as f64), hi.min(top));
                    (wet_hi > wet_lo).then(|| part.volume * (wet_hi - wet_lo) / (hi - lo).max(1e-6))
                };
                let start = centre + rot * part.first;
                let was = start - speed(start) * dt;
                let ways = steps.along(part, &sea, |v| rot * v);
                let ways_was = before.along(part, &sea, |v| {
                    let v = rot * v;
                    v - spin.cross(v) * dt
                });
                let there = |p: DVec3| sea.there(p.x, p.z, self.now);
                let now = Cells::new(part, start, there(start), ways);
                let then = Cells::new(part, was, there(was), ways_was);
                for ((mid, there), (mut was, there_was)) in now.zip(then) {
                    if mid.y - was.y > -PLUNGE * dt {
                        was.y = mid.y;
                    }
                    let (now, then) = (wet(mid, &there), wet(was, &there_was));
                    if let Some(now) = now {
                        sheet.spread(mid.x, mid.z, now * gain);
                    }
                    if let Some(then) = then {
                        sheet.spread(was.x, was.z, -then * gain);
                    }
                }
            }
            // What's on a cushion of air presses the water down under it, as
            // deep as that air pushes: where it is now, and lets it up where
            // it was a tick ago.
            let cushion = loose.driver.as_ref().and_then(|d| d.drive.cushion.as_ref());
            let v = from_r(b.linvel()).with_y(0.0) - flow;
            let cushion = cushion.filter(|_| v.length() > DRIFTS);
            for q in cushion.into_iter().flat_map(|c| &c.quarters) {
                let deep = PRESSED * (q.push / (WATER * GRAVITY)) as f64 * UNITS_PER_METRE;
                let pressed = deep * q.floor() / q.spots.len().max(1) as f64 * gain;
                for &p in q.spots.iter().filter(|_| pressed > 0.0) {
                    let p = centre + rot * p;
                    let near = (self.pools.pool_at(p))
                        .filter(|w| w.fluid == Fluid::Water && p.y - (w.top as f64) < PRESSES);
                    if near.is_none() {
                        continue;
                    }
                    let was = p - v * dt;
                    sheet.spread(p.x, p.z, -pressed);
                    sheet.spread(was.x, was.z, pressed);
                }
            }
        }
        stirs
    }
}
