//! The two hands and the rifle share one frame, even while the magazine
//! is out. In the sight the bore stays centred as the field of view changes.

use brickstead_common::protocol::{Holding, RifleSkin};
use glam::{DQuat, DVec3};

use super::{IN, OUT, RELEASE, Reload, Rifle, model::*, smooth};
use crate::camera::Camera;
use crate::renderer::Placed;
use crate::tools::show::{NEARER, arm, placed};

/// By when a magazine let go of is out of sight, and the next one is in hand.
const FETCHED: f64 = 1.0;
const SEAT: DVec3 = DVec3::new(0., -9., -7.75);
/// Where the palms are. A hand is some 6 units round in the rifle's own, far
/// more than the handguard: it holds that from underneath, or its fingers would
/// come up through the slots.
const GRIP: DVec3 = DVec3::new(0., -11.5, 8.75);
/// The shooting hand forward on the right, its finger on the button that lets
/// the magazine go.
const BUTTON: DVec3 = DVec3::new(3.5, -8.75, 1.5);
const FORE: DVec3 = DVec3::new(-1., -7.75, -25.);
const HANDLE: DVec3 = DVec3::new(0., 1.75, 12.);
/// The palm beside the bolt catch, on the left over the magazine.
const CATCH: DVec3 = DVec3::new(-6.5, -4., -3.25);

pub(crate) struct Pose {
    skin: RifleSkin,
    at: DVec3,
    turn: DQuat,
    scale: f64,
    magazine: DVec3,
    /// How it's turned, and how far it has fallen (in the world).
    spin: DQuat,
    fallen: DVec3,
    rounds: u8,
    selector: f64,
    kick: f64,
    flash: bool,
    /// The eye's right behind the scope.
    sighted: bool,
    left: DVec3,
    right: DVec3,
}

impl Pose {
    fn new(skin: RifleSkin, at: DVec3, turn: DQuat, scale: f64) -> Self {
        Self {
            skin,
            at,
            turn,
            scale,
            magazine: SEAT,
            spin: DQuat::IDENTITY,
            fallen: DVec3::ZERO,
            rounds: super::FULL,
            selector: 1.,
            kick: 0.,
            flash: false,
            sighted: false,
            left: FORE,
            right: GRIP,
        }
    }

    pub(super) fn point(&self, offset: DVec3) -> DVec3 {
        self.at + self.turn * (offset * self.scale)
    }

    /// The middle of the eyepiece, and its radius.
    pub fn eyepiece(&self) -> (DVec3, f64) {
        let at = self.point(DVec3::new(0., AXIS as f64, REAR as f64));
        // (A little over the rim, whose corners are only so round.)
        (at, BORE as f64 * 1.07 * self.scale)
    }

    pub fn muzzle(&self) -> DVec3 {
        self.point(DVec3::NEG_Z * 54.25)
    }

    pub fn hand(&self, k: usize) -> DVec3 {
        self.point(if k == 0 { self.right } else { self.left })
    }

    pub fn draw(&self, first: usize) -> Vec<Placed> {
        let x = DQuat::from_rotation_x;
        let mut out = Vec::with_capacity(15);
        let mut add = |part, at, turn| {
            let loose = part == MAG || part == BRASS;
            let fallen = if loose { self.fallen } else { DVec3::ZERO };
            out.push(placed(
                first + part,
                self.point(at) + fallen,
                self.turn * turn,
                self.scale,
            ))
        };
        add(self.skin as usize, DVec3::ZERO, DQuat::IDENTITY);
        add(MAG, self.magazine, self.spin);
        // Five short glints within the slot, the last one going with the
        // last round. The rest of the magazine stays closed.
        for n in 0..self.rounds.div_ceil(6) {
            let (offset, turn) = glint(n);
            add(BRASS, self.magazine + self.spin * offset, self.spin * turn);
        }
        add(BOLT, HANDLE, DQuat::IDENTITY);
        add(
            LEVER,
            DVec3::new(0., -3.625, 5.875),
            // Forward for safe, up, and back for automatic.
            x(std::f64::consts::FRAC_PI_2 * self.selector),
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
        pose.left = SEAT - DVec3::Y * 8.;
    } else {
        pose.left = DVec3::new(-1., -8.75, -15.);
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
        // The bolt going home shoves the rifle forward.
        let home = if empty && time >= RELEASE {
            (-(time - RELEASE) * 16.).exp()
        } else {
            0.
        };
        let scale = 0.45;
        let hip = DVec3::new(8., -8.5 + breath, -22.);
        let loading = DVec3::new(6.5, -5.5, -22.5);
        // What's seen through the eyepiece spans this much of the frame's
        // height. The rest of the scope is hidden by it (`Lens`).
        const SPANS: f64 = 0.6;
        let tan = (view.fov_y as f64 * 0.5).tan();
        let distance = (BORE as f64 / (SPANS * tan)).max(2.75) + REAR as f64;
        let through = DVec3::new(0., -AXIS as f64, -distance) * scale;
        let offset = hip.lerp(loading, tilt).lerp(through, aim)
            + DVec3::Z * (kick * (1.6 - 1.3 * aim) - 0.7 * home);
        let rest = 1. - aim;
        let push = ramp(OUT - 0.08, OUT) - ramp(OUT + 0.03, OUT + 0.12);
        // Turned out to throw the magazine, and back.
        let flick = if self.way == Reload::Flicked {
            ramp(OUT - 0.16, OUT + 0.02) - ramp(OUT + 0.06, OUT + 0.34)
        } else {
            0.
        };
        let turn = look
            * DQuat::from_rotation_y((0.035 + 0.3 * tilt) * rest)
            * DQuat::from_rotation_x((0.03 + 0.2 * tilt + 0.064 * kick - 0.03 * home) * rest)
            * DQuat::from_rotation_z((-0.03 - 0.55 * tilt - 0.4 * flick + 0.05 * push) * rest);
        let mut pose = Pose::new(self.skin, view.pos + look * offset, turn, scale);
        let kept = self.way == Reload::Kept;
        let down = ramp(OUT, 0.94) - ramp(1.04, IN);
        if kept || time > FETCHED {
            pose.magazine += DVec3::new(-8., -58., 1.) * down;
        } else if time > OUT {
            // On its own: down, and turning over.
            let t = time - OUT;
            let (aside, over) = match self.way {
                Reload::Flicked => (-62., 7.),
                _ => (-5., 1.6),
            };
            let side = look * DVec3::X * (aside * t);
            pose.magazine -= DVec3::Y * (14. * t);
            pose.fallen = side - DVec3::Y * (150. * t * t);
            pose.spin = DQuat::from_rotation_z(-over * 0.6 * t) * DQuat::from_rotation_x(over * t);
        }
        pose.rounds = if time >= 1. { super::FULL } else { self.left() };
        let release = if empty { RELEASE } else { IN };
        let on_mag = ramp(0.04, OUT) - ramp(release, release + 0.42);
        pose.left = FORE.lerp(pose.magazine + DVec3::new(-1., -9., 2.), on_mag);
        if empty {
            // Drawn back a little first, then slapped against it.
            let reach = ramp(IN + 0.04, RELEASE - 0.08) - ramp(RELEASE + 0.1, end);
            let press = ramp(RELEASE - 0.08, RELEASE) - ramp(RELEASE + 0.06, RELEASE + 0.2);
            let palm = CATCH - DVec3::X * (2. * (1. - press));
            pose.left = pose.left.lerp(palm, reach);
        }
        if !kept && time > 0. {
            // The hand's off to the belt for the next one meanwhile.
            let gone = ramp(0.06, 0.5) - ramp(FETCHED, FETCHED + 0.05);
            pose.left = (pose.left).lerp(DVec3::new(-12., -62., 6.), gone);
        }
        // Forward to the button, in on it, and back to the grip.
        let reach = ramp(OUT - 0.3, OUT - 0.1) - ramp(OUT + 0.08, OUT + 0.3);
        pose.right = GRIP.lerp(BUTTON - DVec3::X * (1.75 * push), reach);
        pose.sighted = self.lift > super::SIGHTED;
        pose.kick = kick;
        pose.flash = self.flash || self.since < 0.048;
        pose.selector = self.selector;
        pose
    }

    pub fn ejection(&self, view: &Camera) -> (DVec3, DVec3) {
        let look = super::super::light::looks(view.yaw as f64, view.pitch as f64);
        let pose = self.pose(view, look, 0.);
        // (Aiming, the port's right under the eye: they'd fly in one's face.)
        let port = DVec3::new(2.5, 0., -3.).lerp(DVec3::new(7., -2., -34.), smooth(self.lift));
        (pose.point(port), pose.turn * DVec3::X)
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
        // (Aiming, the shooting hand's behind the eye.)
        let hands = if pose.sighted { 1..2 } else { 0..2 };
        for k in hands {
            let (part, (at, turn)) = arm(k, view.pos, look, pose.hand(k));
            out.push(placed(part, at, turn, 1.));
        }
        // (Up at the eye it would be cut open if it were any nearer.)
        let nearer = NEARER + (1. - NEARER) * smooth(self.lift);
        for (_, at, scale, _) in &mut out {
            *at = view.pos + (*at - view.pos) * nearer;
            *scale *= nearer as f32;
        }
        out
    }
}
