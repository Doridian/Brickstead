//! Wheels on rails (§5.5): each wheel for them, of anything loose, driven or
//! not, is held to the way of the piece of track under it (`common::rail`)
//! by springs of its own, and motors push it along that. Nothing looks at
//! the rails' boxes, so there's nothing to catch on at a joint. What comes
//! off them rolls (`drive.rs`) or lies like anything else.

use brickstead_common::kinetic::{self, KineticKind};
use brickstead_common::lattice::WorldBox;
use brickstead_common::rail::{self, GAUGE, Line, Rails, Track, Way};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3, Vec3};
use rapier3d::prelude::*;

use super::GRAVITY;
use super::units::{UNITS_PER_METRE, gv, rv};
use super::yard::{Loose, Yard};

/// How stiffly a wheel is held to its rail (its natural frequency, rad/s), and
/// how damped that is (of critically).
const STIFF: f32 = 25.0;
const DAMPING: f32 = 0.7;
/// How much speed the springs may take off in a substep at most, of what
/// there is: with more they'd throw it about.
const TAKES: f32 = 1.3;
/// How hard flanges push sideways at most before the wheel climbs over the
/// rail, and how hard they hold it down, in times what it carries.
const FLANGES: f32 = 2.5;
const HOLDS: f32 = 3.0;
/// How near to its rail a wheel has to be to get on to it (units: to the
/// side, and up or down), and how far from it it's off.
const ON: (f64, f64) = (5.0, 6.0);
const OFF: f64 = 8.0;
/// How well they grip, rolling or braked: the steepest ramp takes half of
/// that, if all of them are driven.
const GRIP: f32 = 0.8;
/// How well such a wheel grips what isn't a rail, of how any other does.
pub(super) const ASTRAY: f32 = 0.3;
/// What they roll against: always (m/s²), and for each m/s.
const ROLLS: f32 = 0.06;
const DRAG: f32 = 0.1;
/// How quickly motors bring them to their speed (per second).
const PULL: f32 = 15.0;
/// How far round a body it's looked for track (units), and how often (ticks):
/// what's built or taken away is felt that much later.
const ROUND: i64 = 80;
const EVERY: u32 = 4;

/// A wheel for rails on a body.
#[derive(Clone, Debug)]
struct Truck {
    /// Its middle and axis, in the body's own frame.
    at: DVec3,
    axis: DVec3,
    /// What it's on, if it's on rails.
    on: Option<On>,
}

/// The way a wheel is on.
#[derive(Clone, Copy, Debug)]
struct On {
    track: Track,
    line: Line,
    /// To which side of its middle: 1 to the left, -1 to the right.
    side: f64,
    /// How far it has crept since its brakes were put on (metres).
    crept: f32,
}

/// What a body has for rails.
#[derive(Clone, Debug)]
pub struct Railed {
    trucks: Vec<Truck>,
    /// Whether it has a motor: that holds its wheels while nobody drives.
    motor: bool,
    /// The track about it.
    tracks: Vec<Track>,
    /// Where that was looked for.
    seen: Option<WorldBox>,
}

impl Railed {
    pub fn of(reg: &ShapeRegistry, bricks: &[Brick], centre: I64Vec3) -> Option<Self> {
        let kind = |b: &Brick| reg.get(b.kind.shape)?.kinetic.map(|k| k.kind);
        let trucks: Vec<Truck> = (bricks.iter())
            .filter(|b| kind(b) == Some(KineticKind::Wheel(rail::WHEEL)))
            .filter_map(|b| {
                let t = kinetic::turning(reg, b)?;
                Some(Truck {
                    at: (kinetic::centre(&t) - centre).as_dvec3(),
                    axis: kinetic::pivot(reg, b)?.1,
                    on: None,
                })
            })
            .collect();
        (!trucks.is_empty()).then(|| Self {
            trucks,
            motor: bricks.iter().any(|b| kind(b) == Some(KineticKind::Motor)),
            tracks: Vec::new(),
            seen: None,
        })
    }

    /// Whether the wheel at `at` (the body's own frame) is on rails.
    pub fn holds(&self, at: DVec3) -> bool {
        (self.trucks.iter()).any(|t| t.on.is_some() && t.at.distance_squared(at) < 1.0)
    }

    pub fn on(&self) -> usize {
        self.trucks.iter().filter(|t| t.on.is_some()).count()
    }

    /// Look which track is about a body with these `bounds`, if it's time to.
    fn look(&mut self, rails: &Rails, reg: &ShapeRegistry, world: &World, b: WorldBox, due: bool) {
        let fits = |s: WorldBox| b.min.cmpge(s.min).all() && b.max.cmple(s.max).all();
        if !due && self.seen.is_some_and(fits) {
            return;
        }
        let round = WorldBox {
            min: b.min - ROUND,
            max: b.max + ROUND,
        };
        self.tracks = rails.near(reg, world, round);
        self.seen = Some(round);
    }
}

/// Where a wheel is by a way: that, how far along it is, and how far to the
/// left of it and above it.
struct By {
    way: Way,
    left: DVec3,
    up: DVec3,
    off: f64,
    high: f64,
}

impl By {
    fn of(track: &Track, line: Line, p: DVec3) -> Option<Self> {
        let s = line.beside(track.to_own(p));
        // (A joint is no gap.)
        if !(-0.5..=line.long() + 0.5).contains(&s) {
            return None;
        }
        let way = track.way(line, s);
        let left = way.left();
        let up = way.along.cross(left);
        let d = p - way.at;
        Some(Self {
            way,
            left,
            up,
            off: d.dot(left),
            high: d.dot(up) - rail::WHEEL as f64,
        })
    }

    /// How far it is from the rail on `side`, to the left.
    fn astray(&self, side: f64) -> f64 {
        self.off - side * GAUGE as f64
    }
}

impl Truck {
    /// Find what it's on, its middle at `p`, its axis along `axis` and the
    /// body's up `up`.
    fn settle(&mut self, tracks: &[Track], p: DVec3, axis: DVec3, up: DVec3) -> Option<By> {
        let sits = |by: &By| axis.dot(by.left).abs() > 0.7 && up.dot(by.up) > 0.5;
        if let Some(on) = &self.on {
            // (Only what's still there.)
            let there = tracks
                .iter()
                .any(|t| t.pos == on.track.pos && t.rail.lines().contains(&on.line));
            let by = By::of(&on.track, on.line, p).filter(|_| there);
            if let Some(by) = by {
                let holds = by.astray(on.side).abs() < OFF && by.high.abs() < OFF && sits(&by);
                if !holds {
                    self.on = None;
                    return None;
                }
                return Some(by);
            }
        }
        let crept = self.on.take().map_or(0.0, |o| o.crept);
        let mut best: Option<(f64, On, By)> = None;
        for track in tracks {
            for &line in track.rail.lines() {
                let Some(by) = By::of(track, line, p).filter(sits) else {
                    continue;
                };
                let side = by.off.signum();
                let far = by.astray(side).abs();
                if far > ON.0 || by.high.abs() > ON.1 {
                    continue;
                }
                // (At points, the way that's set unless it's come by the
                // other.)
                if best
                    .as_ref()
                    .is_none_or(|b| far + by.high.abs() < b.0 - 1.0)
                {
                    let on = On {
                        track: *track,
                        line,
                        side,
                        crept,
                    };
                    best = Some((far + by.high.abs(), on, by));
                }
            }
        }
        let (_, on, by) = best?;
        self.on = Some(on);
        Some(by)
    }
}

impl super::Physics {
    /// Have what's awake and has wheels for rails know the track about it.
    pub(super) fn lay_tracks(&mut self, world: &World) {
        let Self {
            yards, rails, reg, ..
        } = self;
        for y in yards.values_mut() {
            for (id, b) in &mut y.bodies {
                let Some(r) = b.rails.as_mut().filter(|_| !b.held) else {
                    continue;
                };
                // (All there is to know of one asleep is that it's so.)
                if y.rapier.bodies[b.handle].is_sleeping() && b.driver.is_none() {
                    r.seen = None;
                    continue;
                }
                let due = self.ticks.wrapping_add(id.0).is_multiple_of(EVERY);
                r.look(rails, reg, world, b.bounds, due);
            }
        }
    }

    /// How many wheels of body `h` are on rails.
    #[cfg(test)]
    pub fn on_rails(&self, h: super::BodyId) -> usize {
        self.loose(h).rails.as_ref().map_or(0, Railed::on)
    }
}

impl Yard {
    /// The forces of rails on the wheels on them, for the next substep.
    pub(super) fn run_on_rails(&mut self) {
        for id in self.ids(|b| b.rails.is_some() && !b.held) {
            let light = self.weighs(self.bodies[&id].handle);
            let loose = self.bodies.get_mut(&id).expect("just seen");
            let b = &mut self.rapier.bodies[loose.handle];
            if b.is_sleeping() || !b.is_dynamic() {
                continue;
            }
            let dt = self.rapier.integration_parameters.dt;
            ride(loose, b, self.origin, GRAVITY * light, dt);
        }
    }
}

/// How a wheel is driven: how fast along the way (m/s), and how hard at most
/// (newtons).
enum Run {
    Free,
    Motor(f32, f32),
    Braked,
}

fn ride(loose: &mut Loose, b: &mut RigidBody, origin: super::Origin, gravity: f32, dt: f32) {
    let Loose { rails, driver, .. } = loose;
    let Some(r) = rails
        .as_mut()
        .filter(|r| !r.tracks.is_empty() || r.on() > 0)
    else {
        return;
    };
    let (pos, rot) = origin.pose_of(b);
    let up = rot * DVec3::Y;
    let share = b.mass() / r.trucks.len() as f32;
    let middle = b.center_of_mass();
    let inertia = b.mass_properties().effective_world_inv_inertia;
    let brakes = match driver {
        Some(d) => d.drive.stick < 0.0,
        None => r.motor,
    };
    let Railed { trucks, tracks, .. } = r;
    let mut pushes: Vec<(Vec3, rapier3d::math::Vector)> = Vec::new();
    for t in trucks.iter_mut() {
        let p = pos + rot * t.at;
        let axis = rot * t.axis;
        let Some(by) = t.settle(tracks, p, axis, up) else {
            continue;
        };
        let on = t.on.as_mut().expect("it's on that");
        let at = origin.to(p);
        let v = gv(b.velocity_at_point(at));
        let arm = gv(at - middle);
        // How much more easily it gives here than all of it would: what's
        // light and sticks out is held less stiffly, or it'd be thrown about.
        let held = |dir: Vec3| {
            let twist = arm.cross(dir);
            let gives = 1.0 + b.mass() * twist.dot(gv(inertia * rv(twist)));
            let takes = 2.0 * DAMPING * STIFF * gives * dt;
            (TAKES / takes).min(1.0)
        };
        let spring = |dir: Vec3, off: f64| {
            let off = (off / UNITS_PER_METRE) as f32;
            -held(dir) * (STIFF * STIFF * off + 2.0 * DAMPING * STIFF * v.dot(dir))
        };
        let (rise, left) = (by.up.as_vec3(), by.left.as_vec3());
        let along = by.way.along.as_vec3();
        let weight = gravity.max(1.0);
        let bears = (gravity * rise.y + spring(rise, by.high)).max(-HOLDS * weight);
        let side = spring(left, by.astray(on.side)).clamp(-FLANGES * weight, FLANGES * weight);
        // (Seen from the middle of the track: on a bend the outer one goes
        // further.)
        let speed = gv(b.velocity_at_point(origin.to(by.way.at))).dot(along);
        let motor = driver.as_ref().and_then(|d| {
            let w = (d.drive.wheels.iter()).find(|w| w.at.distance_squared(t.at) < 1.0)?;
            // (Let go of, it rolls on.)
            let turns = w.speed.filter(|s| *s != 0.0)?;
            let rolls = axis.cross(up).as_vec3().dot(along);
            let radius = (rail::WHEEL as f64 / UNITS_PER_METRE) as f32;
            Some(Run::Motor(
                turns * radius * rolls.signum(),
                w.torque / radius,
            ))
        });
        let run = if brakes {
            Run::Braked
        } else {
            motor.unwrap_or(Run::Free)
        };
        let grips = GRIP * bears.clamp(0.0, 2.0 * weight);
        let rolls = -(speed / dt * 0.5).clamp(-ROLLS, ROLLS) - DRAG * speed;
        let drives = match run {
            Run::Free => 0.0,
            Run::Motor(want, hard) => {
                let most = grips.min(hard / share);
                ((want - speed) * PULL).clamp(-most, most)
            }
            Run::Braked => {
                let (k, c) = (STIFF * STIFF, 2.0 * STIFF);
                on.crept += speed * dt;
                let want = -k * on.crept - c * speed;
                let got = want.clamp(-grips, grips);
                if got != want {
                    // (Sliding: it holds from where it's got to.)
                    on.crept = 0.0;
                }
                got
            }
        };
        if !brakes {
            on.crept = 0.0;
        }
        let push = rise * bears + left * side + along * (drives + rolls);
        pushes.push((push * share, at));
    }
    for (push, at) in pushes {
        b.add_force_at_point(rv(push), at, false);
    }
}

#[cfg(test)]
mod tests;
