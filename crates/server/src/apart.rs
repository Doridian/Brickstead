//! Coming apart (docs/survival.md §6): what a hard blow does to a machine,
//! to whoever's aboard or in the way, and to the world.

use std::collections::{HashMap, HashSet};

use brickstead_common::cable::{self, Mooring};
use brickstead_common::connect;
use brickstead_common::kinetic::KineticKind;
use brickstead_common::lattice::WorldBox;
use brickstead_common::power::Input;
use brickstead_common::protocol::{Crash, ServerMsg};
use brickstead_common::quick::Map;
use brickstead_common::rules::Crashes;
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::health::Harm;
use brickstead_common::survival::material;
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::constructs::Construct;
use crate::edits::Changing;
use crate::physics::{BLADES, Blow, Motion};
use crate::{Server, TICK_HZ};

/// How big a blow (newton seconds, as weights here go: a 2 × 4 brick weighs
/// 10 g) one stud holds through, with toughness 1. By it the showroom's
/// vehicles land whole from 10 m and lose a wheel or two from 14.
const STUD: f32 = 0.12;
/// How much of a blow (metres a second) tyres take when it's wheels alone
/// that hit something: a kerb, a stone or the edge of a plate at speed.
const TYRES: f32 = 4.0;
/// Bricks this near (units) to where a blow fell take it.
const STRUCK: i64 = 3;
/// All the bricks of machines whose joints are worked out in a tick, and
/// the parts one falls into at most: the smallest beyond that are lost.
const MOST_BRICKS: usize = 3000;
const MOST_PARTS: usize = 12;
/// What holds this many bricks together is looked for before they're hit.
const BIG: usize = 300;
/// Parts of up to so many bricks are cleared away after so many ticks.
const CRUMB: usize = 6;
pub(crate) const CLEARED: u64 = 120 * TICK_HZ as u64;
/// Whoever's aboard comes to no harm by a change of course up to this
/// (metres a second); then half a heart for each so much more.
const BUCKLED: f32 = 8.0;
const PER_HALF: f32 = 1.0;
/// Someone's run over by what's going this much faster than they are (metres
/// a second), and weighs at least this: then the same per half heart.
const RUN_OVER: f32 = 5.0;
const HEAVY: f32 = 0.03;
/// Ticks till that can happen to them again.
const AGAIN: u64 = TICK_HZ as u64 / 2;
/// How wide players are, from the middle (units), and how tall.
const WIDE: f64 = 8.0;
/// Blows of less than this (joules) leave the world as it is; and this many
/// break what takes a second to mine. At most so many bricks go at once.
const DENT: f32 = 4.0;
const PER_SECOND: f32 = 6.0;
const MOST_BROKEN: usize = 60;
/// How far round where it was hit the world breaks (units).
pub(crate) const SPREAD: i64 = brickstead_common::fauna::SPREAD;

/// Blows of less than this (joules) go unheard, but where something breaks;
/// how many of a tick are told of, and how far off (units).
const HEARD: f32 = 0.1;
const MOST_HEARD: usize = 8;
const EARSHOT: f64 = 4000.0;

/// Two pieces held together, by their numbers, and how big a blow the joint
/// passes on (newton seconds).
type Joint = (usize, usize, f32);

/// The same with how many studs hold them (`connect::joints`). It takes 1 µs
/// a brick to find them, so it's done once for a construct, and its parts
/// have theirs from it.
pub(crate) type Studs = Vec<(usize, usize, u32)>;

/// Which of `joints` give way when the pieces `struck` are thrown off their
/// course and those behind them have to follow, which takes `load` for each
/// (newton seconds).
///
/// The pieces furthest from the blow each hand what it takes to turn them
/// round to those nearer, and these theirs with it, shared out by how well
/// each joint holds. So a long arm on one plate goes first.
fn give_way(mut load: Vec<f32>, joints: &[Joint], struck: &[usize]) -> Vec<bool> {
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); load.len()];
    for (k, j) in joints.iter().enumerate() {
        of[j.0].push(k);
        of[j.1].push(k);
    }
    let mut far = vec![usize::MAX; load.len()];
    let mut order = Vec::with_capacity(load.len());
    for &s in struck {
        if far[s] != 0 {
            far[s] = 0;
            order.push(s);
        }
    }
    let other = |k: usize, i: usize| {
        if joints[k].0 == i {
            joints[k].1
        } else {
            joints[k].0
        }
    };
    let mut next = 0;
    while next < order.len() {
        let i = order[next];
        next += 1;
        for &k in &of[i] {
            let o = other(k, i);
            if far[o] == usize::MAX {
                far[o] = far[i] + 1;
                order.push(o);
            }
        }
    }
    let mut broken = vec![false; joints.len()];
    for &i in order.iter().rev().filter(|i| far[**i] > 0) {
        let nearer = |k: &usize| far[other(*k, i)] < far[i];
        let holds: f32 = of[i]
            .iter()
            .filter(|k| nearer(k))
            .map(|&k| joints[k].2)
            .sum();
        let gives = load[i] > holds;
        // (What gives way passes on no more than it held.)
        let passed = load[i].min(holds);
        for &k in of[i].iter().filter(|k| nearer(k)) {
            broken[k] = gives;
            load[other(k, i)] += passed * joints[k].2 / holds.max(f32::MIN_POSITIVE);
        }
    }
    broken
}

/// The pieces (of `n`) still held together by the joints not `broken`,
/// the most first.
fn parts(n: usize, joints: &[Joint], broken: &[bool]) -> Vec<Vec<usize>> {
    let mut of: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (j, _) in joints.iter().zip(broken).filter(|j| !j.1) {
        of[j.0].push(j.1);
        of[j.1].push(j.0);
    }
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    for first in 0..n {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut part = vec![first];
        let mut k = 0;
        while k < part.len() {
            for &o in &of[part[k]] {
                if !std::mem::replace(&mut seen[o], true) {
                    part.push(o);
                }
            }
            k += 1;
        }
        out.push(part);
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.len()));
    out
}

/// How many parts `n` pieces are in, held together by `joints`.
fn how_many(n: usize, joints: &[Joint]) -> usize {
    // Each piece's link towards the first of its part.
    let mut link: Vec<usize> = (0..n).collect();
    fn first(link: &mut [usize], mut k: usize) -> usize {
        while link[k] != k {
            link[k] = link[link[k]];
            k = link[k];
        }
        k
    }
    let mut left = n;
    for &(a, b, _) in joints {
        let (a, b) = (first(&mut link, a), first(&mut link, b));
        if a != b {
            link[a.max(b)] = a.min(b);
            left -= 1;
        }
    }
    left
}

/// What of `studs` is within each of `parts`, by each piece's number there.
fn shared_out(studs: &Studs, n: usize, parts: &[Vec<usize>]) -> Vec<Studs> {
    let mut at = vec![(0, 0); n];
    for (p, part) in parts.iter().enumerate() {
        for (k, &i) in part.iter().enumerate() {
            at[i] = (p, k);
        }
    }
    let mut out = vec![Studs::new(); parts.len()];
    for &(a, b, held) in studs {
        let ((p, a), (q, b)) = (at[a], at[b]);
        if p == q {
            out[p].push((a.min(b), a.max(b), held));
        }
    }
    out.iter_mut().for_each(|s| s.sort_unstable());
    out
}

/// Half hearts lost by a change of course of `force`, `free` of it for
/// nothing.
fn halves(force: f32, free: f32) -> u8 {
    ((force - free) / PER_HALF).clamp(0.0, 20.0) as u8
}

impl Server {
    /// What the blows of a tick do.
    pub(crate) fn take_blows(&mut self) {
        let mut blows = std::mem::take(&mut self.physics.blows);
        blows.sort_by(|a, b| b.force.total_cmp(&a.force));
        let mut left = MOST_BRICKS;
        let mut heard = Vec::new();
        for blow in blows {
            let Some(k) = self.constructs.iter().position(|c| c.body == blow.body) else {
                continue;
            };
            let c = &self.constructs[k];
            // (Those the world turns are held by it.)
            if c.rotor.is_some() {
                continue;
            }
            if let Some(ride) = &c.ride {
                let id = ride.client;
                let force = (blow.after.speed - blow.before.speed).length();
                if let Some(i) = self.clients.iter().position(|c| c.id == id) {
                    self.hurt(i, Harm::Crash, halves(force, BUCKLED));
                }
            }
            let colour = self.constructs[k].bricks[0].kind.colour.0;
            let mut broke = self.dent(&blow);
            let n = self.constructs[k].bricks.len();
            // (What's cleared away soon stays in one: a storm has it hit things
            // all the time.)
            let bit = self.constructs[k].crumb.is_some();
            if self.rules.breaking && n > 1 && n <= left && !bit {
                left -= n;
                broke |= self.come_apart(k, &blow);
            }
            if blow.lost() >= HEARD || broke {
                heard.push(Crash {
                    at: blow.after.at.to_array(),
                    lost: blow.lost(),
                    bits: broke.then_some(colour),
                });
            }
        }
        heard.sort_by(|a, b| b.lost.total_cmp(&a.lost));
        for c in heard.into_iter().take(MOST_HEARD) {
            self.tell_crash(c);
        }
        self.run_over();
    }

    /// Those near enough hear `c`.
    pub(crate) fn tell_crash(&mut self, c: Crash) {
        let at = DVec3::from_array(c.at);
        for client in &mut self.clients {
            if client.pos.is_some_and(|p| p.distance(at) < EARSHOT) {
                client.send(ServerMsg::Crash(c));
            }
        }
    }

    /// Find what holds construct `k` together, if it's not known.
    pub(crate) fn know_joints(&mut self, k: usize) {
        let c = &mut self.constructs[k];
        if c.joints.is_none() {
            c.joints = Some(connect::joints(&self.reg, &c.bricks));
        }
    }

    /// The same for one that's big, falls and hasn't hit anything yet, if
    /// there is one: 3000 bricks take 3 ms, which the tick it does hasn't.
    pub(crate) fn know_joints_ahead(&mut self) {
        if !self.rules.breaking {
            return;
        }
        let k = self.constructs.iter().position(|c| {
            c.joints.is_none()
                && (BIG..=MOST_BRICKS).contains(&c.bricks.len())
                && c.rotor.is_none()
                && !self.physics.asleep(c.body)
        });
        if let Some(k) = k {
            self.know_joints(k);
        }
    }

    /// Construct `k` was hit: what doesn't hold comes off it.
    /// Whether anything did.
    pub(crate) fn come_apart(&mut self, k: usize, blow: &Blow) -> bool {
        self.know_joints(k);
        let c = &self.constructs[k];
        let bounds: Vec<WorldBox> = c.bricks.iter().map(|b| self.reach(b)).collect();
        let at: Vec<I64Vec3> = (blow.points.iter())
            .map(|p| c.centre + p.round().as_i64vec3())
            .collect();
        let struck: Vec<usize> = (bounds.iter().enumerate())
            .filter(|(_, b)| {
                let hit =
                    |p: &I64Vec3| p.cmpge(b.min - STRUCK).all() && p.cmple(b.max + STRUCK).all();
                at.iter().any(hit)
            })
            .map(|(i, _)| i)
            .collect();
        if struck.is_empty() {
            return false;
        }
        let mass: Vec<f32> = (c.bricks.iter())
            .map(|b| {
                let volume = |w: WorldBox| (w.max - w.min).element_product() as f32;
                let kind = self
                    .reg
                    .get(b.kind.shape)
                    .and_then(|s| Some(s.kinetic?.kind));
                let dense = match kind {
                    Some(KineticKind::Propeller(_)) => BLADES,
                    _ => 1.0,
                };
                dense * self.boxes_of(b).into_iter().map(volume).sum::<f32>() / 1e6
            })
            .collect();
        let hold = STUD * self.rules.toughness;
        let joints: Vec<Joint> = (c.joints.iter().flatten())
            .map(|&(a, b, studs)| (a, b, studs as f32 * hold))
            .collect();
        // (Each by how it changed course itself: a knock at a wing's tip turns
        // the rest a little, and that's all the rest has to hold.)
        let wheel = |&i: &usize| {
            let shape = self.reg.get(c.bricks[i].kind.shape);
            shape.is_some_and(|s| {
                (s.kinetic.as_ref()).is_some_and(|k| matches!(k.kind, KineticKind::Wheel(_)))
            })
        };
        let passed = if struck.iter().all(wheel) {
            (1.0 - TYRES / blow.force.max(TYRES)).max(0.0)
        } else {
            1.0
        };
        let load = (mass.iter().zip(&bounds))
            .map(|(m, b)| {
                passed * m * blow.change_at((b.min + b.max).as_dvec3() / 2.0 - c.centre.as_dvec3())
            })
            .collect();
        let broken = give_way(load, &joints, &struck);
        if !broken.contains(&true) {
            return false;
        }
        // (It may have been in parts before, as what's lifted out by its
        // cables is: those stay together.)
        let whole = how_many(mass.len(), &joints);
        let parts = parts(mass.len(), &joints, &broken);
        let breaks = parts.len() > whole;
        if breaks {
            self.break_up(k, parts, &struck, blow);
        }
        breaks
    }

    /// Make constructs of their own of the `parts` of construct `k`: what
    /// was struck goes as it does now, the rest as it went before.
    fn break_up(&mut self, k: usize, parts: Vec<Vec<usize>>, struck: &[usize], blow: &Blow) {
        self.take_berth(k);
        let driver = self.constructs[k].ride.as_ref().map(|r| (r.client, r.seat));
        let input = self.constructs[k].input;
        if let Some((client, _)) = driver {
            self.release(client);
        }
        let c = self.constructs.remove(k);
        let (at, rot) = self.physics.pose(c.body);
        self.physics.remove_body(c.body);
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone {
                id: c.id,
                landed: None,
            });
        }
        log::debug!("construct {} breaks into {}", c.id, parts.len());
        let seat = driver.map(|(_, seat)| seat);
        let joints = c.joints.as_ref().expect("looked for to break it");
        let joints = shared_out(joints, c.bricks.len(), &parts);
        for (n, (part, joints)) in parts.into_iter().zip(joints).enumerate() {
            let bricks: Vec<Brick> = part.iter().map(|&i| c.bricks[i]).collect();
            let aboard = seat.filter(|s| bricks.contains(s));
            if n >= MOST_PARTS && aboard.is_none() {
                continue;
            }
            let hit = part.iter().any(|i| struck.contains(i));
            let motion = if hit { blow.after } else { blow.before };
            let new = self.split_off(&c, bricks, (at, rot), motion);
            self.constructs[new].joints = Some(joints);
            if let (Some((client, _)), Some(seat)) = (driver, aboard) {
                self.drive_on(new, client, seat, input);
            }
        }
        self.constructs_unsaved = true;
    }

    /// A construct of the `bricks` of `c`, which was at `pose`, moving by
    /// `motion`. Returns its index.
    fn split_off(
        &mut self,
        c: &Construct,
        bricks: Vec<Brick>,
        (at, rot): (DVec3, glam::DQuat),
        motion: Motion,
    ) -> usize {
        let exits: HashSet<I64Vec3> = (bricks.iter())
            .flat_map(|b| cable::all_exits(&self.reg, b))
            .map(|e| e.0)
            .collect();
        let cables = (c.cables.iter())
            .filter(|k| exits.contains(&k.a()) && exits.contains(&k.b()))
            .copied()
            .collect();
        // (Tied up, a boat's part stays so.)
        let ropes: Vec<Mooring> = (c.ropes.iter())
            .filter(|m| exits.contains(&m.rope.b()))
            .copied()
            .collect();
        let held = c.fills_now();
        let fills: HashMap<I64Vec3, f32> = (bricks.iter())
            .filter_map(|b| Some((b.pos, *held.get(&b.pos)?)))
            .collect();
        let crumb = bricks.len() <= CRUMB;
        let k = self.add_construct(bricks, cables, fills, None);
        let new = &mut self.constructs[k];
        new.crumb = crumb.then_some(self.ticks + CLEARED);
        if !ropes.is_empty() {
            self.moor(k, ropes);
        }
        let new = &self.constructs[k];
        let there = at + rot * (new.centre - c.centre).as_dvec3();
        self.physics.go_on(new.body, there, rot, motion);
        let moved = self.physics.motion(new.id, new.body, new.centre);
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructsMove(vec![moved]));
        }
        k
    }

    /// `client` stays in their `seat`, on what's left of what they drove.
    fn drive_on(&mut self, k: usize, client: u32, seat: Brick, input: Input) {
        let Some(i) = self.clients.iter().position(|c| c.id == client) else {
            return;
        };
        if self.alive(i) {
            self.drive(i, k, seat);
            self.constructs[k].input = input;
        }
    }

    /// The world breaks where something hit it, as the rules have it.
    /// Whether it did.
    fn dent(&mut self, blow: &Blow) -> bool {
        let lost = blow.lost();
        if self.rules.crashes == Crashes::Nothing || lost < DENT || blow.ground.is_empty() {
            return false;
        }
        let strength = lost / PER_SECOND;
        let gone = self.within_strength(&blow.ground, strength, MOST_BROKEN, self.rules.crashes);
        self.break_bricks(&gone);
        !gone.is_empty()
    }

    /// The bricks that go when something with `strength` (seconds of mining)
    /// comes down on `points_at`: the nearest first, at most `most` of them,
    /// and only `what` may break. Bedrock never does.
    pub(crate) fn within_strength(
        &mut self,
        points_at: &[DVec3],
        strength: f32,
        most: usize,
        what: Crashes,
    ) -> Vec<Brick> {
        let round = |p: &DVec3| p.round().as_i64vec3();
        let region = (points_at.iter().map(round))
            .map(|p| WorldBox {
                min: p - SPREAD,
                max: p + SPREAD,
            })
            .reduce(|a, b| WorldBox {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            })
            .expect("somewhere");
        self.load_around(region);
        // By squares as wide as it spreads: a big building comes down on
        // hundreds of points at once, by thousands of bricks.
        let square = |v: DVec3| (v / SPREAD as f64).floor().as_i64vec3();
        let mut points: Map<I64Vec3, Vec<DVec3>> = Map::default();
        for p in points_at {
            points.entry(square(*p)).or_default().push(*p);
        }
        let land = what == Crashes::Everything;
        let mut near: Vec<(f64, Brick, f32)> = Vec::new();
        self.world.query(&self.reg, region, |_, b| {
            let natural = b.flags.contains(BrickFlags::NATURAL);
            let Some(shape) = self.reg.get(b.kind.shape).filter(|_| land || !natural) else {
                return;
            };
            // (None for bedrock.)
            let Some(secs) = material::seconds(shape, &b) else {
                return;
            };
            let w = shape.placed_bounds(b.orient).to_world(b.pos);
            let (lo, hi) = (w.min.as_dvec3(), w.max.as_dvec3());
            let far = |p: &DVec3| p.clamp(lo, hi).distance(*p);
            let spread = DVec3::splat(SPREAD as f64);
            let (from, to) = (square(lo - spread), square(hi + spread));
            let near_by = (from.x..=to.x)
                .flat_map(|x| (from.y..=to.y).map(move |y| (x, y)))
                .flat_map(|(x, y)| (from.z..=to.z).map(move |z| I64Vec3::new(x, y, z)))
                .filter_map(|at| points.get(&at));
            let far = near_by.flatten().map(far).fold(f64::MAX, f64::min);
            if far <= SPREAD as f64 {
                near.push((far, b, secs));
            }
        });
        near.sort_by(|a, b| {
            (a.0.total_cmp(&b.0)).then(a.1.pos.to_array().cmp(&b.1.pos.to_array()))
        });
        let mut left = strength;
        let mut gone = Vec::new();
        for (_, b, takes) in near {
            if takes > left || gone.len() >= most {
                break;
            }
            left -= takes;
            gone.push(b);
        }
        gone
    }

    /// `gone` are broken: what they held falls.
    pub(crate) fn break_bricks(&mut self, gone: &[Brick]) {
        let freed = self.break_off(gone);
        self.strain(&freed);
        self.detach_unsupported(freed, None);
    }

    /// Break `gone`. Returns what may have nothing to hold it now.
    pub(crate) fn break_off(&mut self, gone: &[Brick]) -> Vec<Brick> {
        let mut freed = Vec::new();
        let mut at = Changing::default();
        for b in gone {
            let reach = self.reach(b);
            self.load_around(reach);
            self.unplug(b);
            freed.extend(connect::connected(&self.reg, &self.world, b));
            self.take_one_out(b, &mut at);
            self.unrest_above(b, &mut freed);
            self.wake_near(reach);
        }
        self.all_changed(at);
        for b in gone {
            self.grid.broke(b.pos);
        }
        freed
    }

    /// Whoever's in the way of something heavy and fast is hit by it.
    fn run_over(&mut self) {
        let minds: Vec<bool> = (0..self.clients.len()).map(|i| self.survives(i)).collect();
        if !minds.contains(&true) {
            return;
        }
        for k in 0..self.constructs.len() {
            let c = &self.constructs[k];
            let body = c.body;
            if self.physics.asleep(body) || self.physics.mass(body) < HEAVY {
                continue;
            }
            let motion = self.physics.motion_of(body);
            let bounds = self.physics.bounds(body);
            let driver = c.ride.as_ref().map(|r| r.client);
            for i in 0..self.clients.len() {
                let client = &self.clients[i];
                let Some(eye) = client.pos.filter(|_| minds[i] && driver != Some(client.id)) else {
                    continue;
                };
                let tall = client.posture.eye();
                let near = eye.cmpge(bounds.min.as_dvec3() - WIDE).all()
                    && (eye - DVec3::Y * tall)
                        .cmple(bounds.max.as_dvec3() + WIDE)
                        .all();
                if !near
                    || self.ticks < client.at_work.run_over + AGAIN
                    || self.is_riding(client.id)
                {
                    continue;
                }
                let theirs = (client.at_work.speed / 100.0).as_vec3();
                let mid = eye - DVec3::Y * tall / 2.0;
                let force = (motion.speed_at(mid) - theirs).length();
                let hit = halves(force, RUN_OVER);
                // At their head, middle and knees.
                let touches = |down: f64| {
                    let p = eye - DVec3::Y * tall * down;
                    self.physics.is_by(body, p, WIDE)
                };
                if hit > 0 && [0.0, 0.5, 0.8].into_iter().any(touches) {
                    let push = (motion.speed - theirs).with_y(0.0) * 60.0;
                    let push = push.clamp_length_max(700.0) + glam::Vec3::Y * 200.0;
                    self.clients[i].at_work.run_over = self.ticks;
                    self.clients[i].send(ServerMsg::Shove(push.to_array()));
                    self.hurt(i, Harm::Crash, hit);
                }
            }
        }
    }

    pub(crate) fn is_riding(&self, client: u32) -> bool {
        (self.constructs.iter()).any(|c| c.ride.as_ref().is_some_and(|r| r.client == client))
    }

    /// Clear away the crumbs whose time it is, but not one somebody's in.
    pub(crate) fn clear_crumbs(&mut self) {
        let now = self.ticks;
        let due = |c: &Construct| c.crumb.is_some_and(|t| t <= now) && c.ride.is_none();
        for k in (0..self.constructs.len()).rev() {
            if !due(&self.constructs[k]) {
                continue;
            }
            let c = self.constructs.remove(k);
            self.take_away(&c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten pieces in a row, held by one joint each, hit at one end.
    #[test]
    fn a_long_arm_breaks_near_where_it_is_hit() {
        let joints: Vec<Joint> = (0..9).map(|i| (i, i + 1, 0.5)).collect();
        assert!(!give_way(vec![0.05; 10], &joints, &[0]).contains(&true));
        let broken = give_way(vec![0.1; 10], &joints, &[0]);
        assert!(broken[0] && !broken[8]);
        let parts = parts(10, &joints, &broken);
        assert!(parts.len() > 1 && parts[0].len() >= 5, "{parts:?}");
    }

    /// What a part's joints are known to be is what they'd be found to be.
    #[test]
    fn parts_keep_the_joints_they_had() {
        let reg = brickstead_common::shape::ShapeRegistry::builtin();
        let bricks: Vec<Brick> = (0..60)
            .map(|k| {
                let at = I64Vec3::new(k % 5 * 20 + k / 5 % 2 * 10, k / 5 * 12, 0);
                let (red, up) = (brickstead_common::colour::RED, Default::default());
                crate::tests::piece(&reg, "brick_2x2", red, up, at)
            })
            .collect();
        let studs = connect::joints(&reg, &bricks);
        // (In no order.)
        let which = |p: usize| (0..60).rev().filter(move |i| (i / 10 + i % 5 / 3) % 3 == p);
        let parts: Vec<Vec<usize>> = (0..3).map(|p| which(p).collect()).collect();
        for (part, studs) in parts.iter().zip(shared_out(&studs, 60, &parts)) {
            let bricks: Vec<Brick> = part.iter().map(|&i| bricks[i]).collect();
            assert!(!studs.is_empty());
            assert_eq!(studs, connect::joints(&reg, &bricks));
        }
        let joints: Vec<Joint> = studs.iter().map(|&(a, b, _)| (a, b, 1.0)).collect();
        assert_eq!(how_many(60, &joints), 1);
        assert_eq!(how_many(60, &joints[..0]), 60);
    }

    #[test]
    fn what_is_held_twice_as_well_takes_twice_the_blow() {
        let hit = |load, joints| give_way(vec![0.0, load], joints, &[0]);
        let twice = [(0, 1, 1.0), (0, 1, 1.0)];
        assert!(hit(1.5, &twice[..1])[0]);
        assert_eq!(hit(1.5, &twice), [false, false]);
        assert_eq!(hit(2.5, &twice), [true, true]);
    }
}
