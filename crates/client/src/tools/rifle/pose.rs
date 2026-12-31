//! The two hands and the rifle share one frame, even while the magazine
//! is out. In the sight the bore stays centred as the field of view changes.

use brickstead_common::protocol::{Holding, RifleSkin};
use glam::{DQuat, DVec3};

use super::{IN, OUT, PULL, Rifle, model::*, smooth};
use crate::camera::Camera;
use crate::renderer::Placed;
use crate::tools::show::{NEARER, arm, placed};

const SEAT: DVec3 = DVec3::new(0., -9., -7.75);
const GRIP: DVec3 = DVec3::new(0., -9., 8.);
const FORE: DVec3 = DVec3::new(-1., -2., -25.);
const HANDLE: DVec3 = DVec3::new(0., 1.75, 12.);

pub(crate) struct Pose {
    skin: RifleSkin,
    at: DVec3,
    turn: DQuat,
    scale: f64,
    magazine: DVec3,
    rounds: u8,
    pull: f64,
    selector: f64,
    kick: f64,
    flash: bool,
    /// The eye's behind the optic.
    sighted: bool,
    left: DVec3,
}

impl Pose {
    fn new(skin: RifleSkin, at: DVec3, turn: DQuat, scale: f64) -> Self {
        Self {
            skin,
            at,
            turn,
            scale,
            magazine: SEAT,
            rounds: super::FULL,
            pull: 0.,
            selector: 0.,
            kick: 0.,
            flash: false,
            sighted: false,
            left: FORE,
        }
    }

    fn point(&self, offset: DVec3) -> DVec3 {
        self.at + self.turn * (offset * self.scale)
    }

    pub fn muzzle(&self) -> DVec3 {
        self.point(DVec3::NEG_Z * 54.25)
    }

    pub fn hand(&self, k: usize) -> DVec3 {
        self.point(if k == 0 { GRIP } else { self.left })
    }

    pub fn draw(&self, first: usize) -> Vec<Placed> {
        let x = DQuat::from_rotation_x;
        let mut out = Vec::with_capacity(15);
        let mut add = |part, at, turn| {
            out.push(placed(
                first + part,
                self.point(at),
                self.turn * turn,
                self.scale,
            ))
        };
        if self.sighted {
            add(SIGHT, DVec3::ZERO, DQuat::IDENTITY);
            return out;
        }
        add(self.skin as usize, DVec3::ZERO, DQuat::IDENTITY);
        add(MAG, self.magazine, DQuat::IDENTITY);
        // Five short glints within the slot, the last one going with the
        // last round. The rest of the magazine stays closed.
        for n in 0..self.rounds.div_ceil(6) {
            add(
                BRASS,
                self.magazine + DVec3::new(0., -2.75 - n as f64 * 1.125, -0.75),
                DQuat::IDENTITY,
            );
        }
        add(BOLT, HANDLE + DVec3::Z * self.pull, DQuat::IDENTITY);
        add(
            LEVER,
            DVec3::new(0., -3.625, 5.875),
            x(0.32 - 2.94 * self.selector),
        );
        add(TRIGGER, DVec3::new(0., -4.625, 0.75), x(-0.38 * self.kick));
        if self.flash {
            add(FLASH, DVec3::new(0., 0., -54.25), DQuat::IDENTITY);
        }
        out
    }
}

/// Seen by others. Both palms follow the same grip points as in first person.
pub(crate) fn carried(holding: Holding, eye: DVec3, yaw: f64, pitch: f64) -> Option<Pose> {
    let Holding::Rifle {
        skin,
        aiming,
        reloading,
    } = holding
    else {
        return None;
    };
    let look = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch.clamp(-1.3, 1.3));
    let offset = if aiming {
        DVec3::new(0., -3.25, -12.)
    } else {
        DVec3::new(1., -9., -12.)
    };
    let roll = if reloading { -0.65 } else { 0. };
    let mut pose = Pose::new(
        skin,
        eye + look * offset,
        look * DQuat::from_rotation_z(roll),
        0.38,
    );
    if reloading {
        pose.left = SEAT - DVec3::Y * 3.;
    } else {
        pose.left = DVec3::new(-2., -2., -15.);
    }
    Some(pose)
}

impl Rifle {
    pub(super) fn pose(&self, view: &Camera, look: DQuat, breath: f64) -> Pose {
        let aim = smooth(self.lift);
        let time = self.reload.unwrap_or_default();
        let empty = self.left() == 0;
        let end = if empty {
            super::RELOAD_EMPTY
        } else {
            super::RELOAD
        };
        let ramp = |a, b| smooth((time - a) / (b - a));
        let tilt = ramp(0., OUT) - ramp(end - 0.48, end);
        let kick = (-self.since * 21.).exp();
        let scale = 0.45;
        let hip = DVec3::new(9., -8.75 + breath, -22.);
        let loading = DVec3::new(3.5, -2.25, -25.);
        // What's seen through the eyepiece spans this much of the frame's
        // height, however much it's magnified. At wide angles its rear rim
        // stays beyond the near plane.
        const SPANS: f64 = 0.62;
        let tan = (view.fov_y as f64 * 0.5).tan();
        let distance = (BORE as f64 / (SPANS * tan) - SIGHT_FRONT as f64).max(12.);
        let through = DVec3::new(0., -AXIS as f64, -distance) * scale;
        let offset =
            hip.lerp(loading, tilt).lerp(through, aim) + DVec3::Z * (kick * (1.6 - 1.3 * aim));
        let rest = 1. - aim;
        let turn = look
            * DQuat::from_rotation_y((0.22 + 0.82 * tilt) * rest)
            * DQuat::from_rotation_x((0.135 + 0.14 * tilt + 0.064 * kick) * rest)
            * DQuat::from_rotation_z((-0.10 - 0.36 * tilt) * rest);
        let mut pose = Pose::new(self.skin, view.pos + look * offset, turn, scale);
        let down = ramp(OUT, 0.94) - ramp(1.04, IN);
        pose.magazine += DVec3::new(-8., -58., 1.) * down;
        pose.rounds = if time >= 1. { super::FULL } else { self.left() };
        let release = if empty { PULL } else { IN };
        let on_mag = ramp(0.04, OUT) - ramp(release, release + 0.42);
        pose.left = FORE.lerp(pose.magazine + DVec3::new(-1., -5., 0.), on_mag);
        if empty {
            pose.pull = 6.0 * (ramp(PULL, PULL + 0.2) - ramp(PULL + 0.2, PULL + 0.31));
            let charging = ramp(IN + 0.06, PULL) - ramp(PULL + 0.23, end);
            pose.left = pose
                .left
                .lerp(HANDLE + DVec3::new(-3., 0., pose.pull + 2.), charging);
        }
        pose.sighted = self.lift > 0.85;
        pose.kick = kick;
        pose.flash = self.flash || self.since < 0.048;
        pose.selector = smooth(self.selector);
        pose
    }

    pub fn ejection(&self, view: &Camera) -> (DVec3, DVec3) {
        let look = super::super::light::looks(view.yaw as f64, view.pitch as f64);
        let pose = self.pose(view, look, 0.);
        (pose.point(DVec3::new(2.5, 0., -3.)), pose.turn * DVec3::X)
    }

    pub(crate) fn shown(
        &self,
        view: &Camera,
        first: usize,
        look: DQuat,
        breath: f64,
    ) -> Vec<Placed> {
        let pose = self.pose(view, look, breath);
        let mut out = pose.draw(first);
        // (Below the frame, or they'd reach out from nowhere.)
        let hands = if pose.sighted { 0..0 } else { 0..2 };
        for k in hands {
            let (part, (at, turn)) = arm(k, view.pos, look, pose.hand(k));
            out.push(placed(part, at, turn, 1.));
        }
        for (_, at, scale, _) in &mut out {
            *at = view.pos + (*at - view.pos) * NEARER;
            *scale *= NEARER as f32;
        }
        out
    }
}
