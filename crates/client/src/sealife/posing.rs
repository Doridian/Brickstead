//! How sea life holds itself and moves: its strokes, and how its arms, fins
//! and tail go with them.

use std::f64::consts::TAU;

use brickstead_common::fauna::band::sea::Kind;
use glam::{DQuat, DVec3};

use super::{SeaLife, models};
use crate::avatar::MIDDLE_AT;
use crate::renderer::Placed;

/// How high over its foot a seahorse hangs.
const HANGS: f64 = 21.0;

/// How one that swims is to be drawn.
pub(super) struct Pose {
    pub kind: Kind,
    pub look: usize,
    pub at: DVec3,
    pub rot: DQuat,
    pub size: f64,
    pub beat: f64,
    pub alarm: f64,
    /// With its tail.
    pub whole: bool,
}

/// Turned `yaw`, its nose `up`, leaning over by `bank`.
pub(super) fn heading(yaw: f64, up: f64, bank: f64) -> DQuat {
    DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(up) * DQuat::from_rotation_z(bank)
}

/// Upright, but tipped a little the way it drifts.
pub(super) fn leaning(vel: DVec3, own: f64) -> DQuat {
    let v = vel.normalize_or(DVec3::Y);
    let tip = DQuat::from_rotation_arc(DVec3::Y, (v * 0.35 + DVec3::Y).normalize());
    tip * DQuat::from_rotation_y(own * TAU)
}

/// A part, its joint at `at`. (They're meshed about their joints, in the
/// middle of the mesh.)
fn put(part: usize, at: DVec3, rot: DQuat, size: f64) -> Placed {
    let corner = at - rot * DVec3::splat(MIDDLE_AT) * size;
    (part, corner, size as f32, rot)
}

/// How one on the bottom is.
#[derive(Clone, Copy)]
pub(super) struct Dweller {
    /// Its foot.
    pub at: DVec3,
    pub yaw: f64,
    pub own: f64,
    /// How far out it is, or on its way, 0 to 1.
    pub out: f64,
    /// Which way it's going, a unit long, while it's on its way.
    pub way: DVec3,
    /// How far through its steps or strokes it is (turns).
    pub beat: f64,
    /// How far a crab has its claws up, and has dug itself in, 0 to 1.
    pub claws: f64,
    pub dug: f64,
}

impl Dweller {
    /// Where it's drawn: a seahorse hangs in the water.
    fn shown(&self, age: f64) -> DVec3 {
        let t = age + 40.0 * self.own;
        let sway = DVec3::new((0.41 * t).sin(), 0.0, (0.33 * t).cos()) * 5.0;
        self.at + DVec3::Y * (HANGS + 6.0 * self.own + 2.5 * (0.7 * t).sin()) + sway
    }
}

impl SeaLife {
    pub(super) fn swimmer(&self, p: &Pose, out: &mut Vec<Placed>) {
        let rig = self.rig(p.kind, p.look);
        let size = rig.size * p.size;
        let (x, y, z) = (
            DQuat::from_rotation_x,
            DQuat::from_rotation_y,
            DQuat::from_rotation_z,
        );
        let wave = |late: f64| ((p.beat - late) * TAU).sin();
        let joint = |body: DQuat, k: usize| p.at + body * rig.joints[k] * size;
        match p.kind {
            Kind::Jelly => {
                // It draws its bell together, and is pushed up by that.
                let open = 0.1 * wave(0.0);
                let up = p.at + p.rot * DVec3::Y * (3.0 * wave(0.3) * p.size);
                let bell = size * (1.0 + open);
                out.push(put(rig.first, up, p.rot, bell));
                let hang = p.rot * x(0.12 * wave(0.45)) * z(0.1 * wave(0.7));
                let at = up + p.rot * rig.joints[1] * bell;
                out.push(put(rig.first + 1, at, hang, size * (1.0 - 0.5 * open)));
            }
            Kind::Manta | Kind::Stingray => {
                let (up, sweep) = if p.kind == Kind::Manta {
                    (0.42, 0.1)
                } else {
                    (0.3, 0.05)
                };
                let body = p.rot * x(0.05 * wave(0.25));
                out.push(put(rig.first, p.at, body, size));
                for (k, side) in [(1, 1.0), (2, -1.0)] {
                    let turn = z(side * (0.08 + up * wave(0.0))) * y(side * sweep * wave(0.25));
                    out.push(put(rig.first + k, joint(body, k), body * turn, size));
                }
            }
            Kind::Turtle => {
                let body = p.rot * x(0.05 * wave(0.2));
                out.push(put(rig.first, p.at, body, size));
                for k in 1..5 {
                    let side = if k % 2 == 1 { 1.0 } else { -1.0 };
                    let turn = if k < 3 {
                        z(side * (0.05 + 0.6 * wave(0.0)))
                            * y(-side * 0.35 * wave(0.2))
                            * x(0.4 * wave(0.25))
                    } else {
                        z(side * -0.15) * y(-side * 0.25 * wave(0.4))
                    };
                    out.push(put(rig.first + k, joint(body, k), body * turn, size));
                }
            }
            kind => {
                // From side to side, the tail behind the body.
                let (sway, swing) = match kind {
                    Kind::Shark => (0.07, 0.34),
                    Kind::Angler => (0.05, 0.4),
                    _ => (0.1, 0.55),
                };
                let hard = 1.0 + 0.4 * p.alarm;
                let body = p.rot * y(sway * hard * wave(0.0));
                out.push(put(rig.first, p.at, body, size));
                let small = !matches!(kind, Kind::Shark | Kind::Tuna);
                if p.whole || !small {
                    let turn = y(-swing * hard * wave(0.18));
                    out.push(put(rig.first + 1, joint(body, 1), body * turn, size));
                }
            }
        }
    }

    pub(super) fn dweller(
        &self,
        (kind, look): (Kind, usize),
        d: &Dweller,
        (age, alarm): (f64, f64),
        size: f64,
        out: &mut Vec<Placed>,
    ) {
        let rig = self.rig(kind, look);
        let size = rig.size * size;
        let (x, y, z) = (
            DQuat::from_rotation_x,
            DQuat::from_rotation_y,
            DQuat::from_rotation_z,
        );
        let t = age + 30.0 * d.own;
        let yaw = y(d.yaw);
        match kind {
            Kind::Eel => {
                // Swaying in the current; the deeper in the sand, the less.
                let sway = d.out * (0.13 * (0.9 * t).sin() + 0.05 * (2.1 * t).sin());
                let rot = yaw * x(0.08 + 0.6 * sway) * z(sway);
                let at = d.at - DVec3::Y * (1.0 - d.out) * 31.0 * size;
                if d.out > 0.0 {
                    out.push(put(rig.first, at, rot, size));
                }
            }
            Kind::Seahorse => {
                let rot = yaw * x(0.1 + 0.08 * (0.8 * t).sin()) * z(0.06 * (0.6 * t).sin());
                let at = d.shown(age);
                out.push(put(rig.first, at, rot, size));
                let fin = rot * y(0.5 * (TAU * d.beat).sin());
                out.push(put(
                    rig.first + 1,
                    at + rot * rig.joints[1] * size,
                    fin,
                    size,
                ));
            }
            Kind::Crab => {
                let step = |late: f64| d.out * (TAU * (d.beat - late)).sin();
                let up = 0.7 * d.out * (2.0 * TAU * d.beat).sin().abs();
                let at = d.at + DVec3::Y * (up - 9.0 * d.dug * size);
                let body = yaw * z(0.05 * step(0.0));
                out.push(put(rig.first, at, body, size));
                for k in 1..5 {
                    let side = if k % 2 == 1 { 1.0 } else { -1.0 };
                    let turn = if k < 3 {
                        z(side * 0.22 * step(0.25 * side))
                    } else {
                        // Claws up at whoever comes.
                        let feels = 0.12 * (1.7 * t + side).sin();
                        x(0.9 * alarm.max(d.claws) + feels) * y(side * 0.15 * (1.1 * t).sin())
                    };
                    out.push(put(
                        rig.first + k,
                        at + body * rig.joints[k] * size,
                        body * turn,
                        size,
                    ));
                }
            }
            Kind::Octopus => {
                // Head first through the water, its arms behind it.
                let along = DQuat::from_rotation_arc(DVec3::Y, d.way.normalize_or(DVec3::Y));
                let body = DQuat::IDENTITY.slerp(along, 0.9 * d.out) * yaw;
                let squeeze = (TAU * d.beat).sin();
                let breath = 1.0 + 0.02 * (1.6 * t).sin() + 0.05 * d.out * squeeze;
                let at = d.at + DVec3::Y * 9.0 * d.out * size;
                out.push(put(rig.first, at, body, size * breath));
                for k in 0..models::ARMS {
                    let n = 1 + k * models::PIECES;
                    let own = t * 0.7 + 2.4 * k as f64;
                    let turn = (k as f64 + 0.5) / models::ARMS as f64 * TAU;
                    // (Curling this way and that, each in its own time.)
                    let down = 0.17 + d.out * (1.1 + 0.22 * squeeze);
                    let idle = 1.0 - d.out;
                    let first = body * y(turn + 0.16 * idle * own.sin()) * x(down);
                    let foot = at + body * rig.joints[n] * size;
                    out.push(put(rig.first + n, foot, first, size));
                    let knee = foot + first * DVec3::Z * models::ARM * size;
                    let curl = idle * (0.2 + 0.55 * (0.8 * own).sin());
                    let lift = -0.1 * idle * (1.0 + (0.9 * own).cos()) + 0.12 * d.out;
                    let second = first * y(curl) * x(lift);
                    out.push(put(rig.first + n + 1, knee, second, size));
                }
            }
            _ => out.push(put(rig.first, d.at, yaw, size)),
        }
    }
}
