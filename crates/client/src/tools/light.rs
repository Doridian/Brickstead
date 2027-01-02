//! Light in the hand: a torch, which is a piece to build with and burns
//! while it's in hand, and a flashlight, which stays on while its player
//! builds or mines with something else. They're in the left hand.
//!
//! The renderer lights what's near them (`hand_lights` in
//! parts/hand_lights.wgsl), and for others' looks what's in between
//! (`sight/`): whoever holds one sees nearly the same from where they are.

use brickstead_common::colour as c;
use brickstead_common::protocol::HandLight;
use glam::{DQuat, DVec3, Vec3};

use super::Gear;
use super::show::{NEARER, arm, facing, placed};
use crate::avatar::Model;
use crate::camera::Camera;
use crate::renderer::Placed;

/// The models, from the first of [`parts`] on.
const TORCH: usize = 0;
const FLASHLIGHT: usize = 1;
/// How many there are.
pub const PARTS: usize = 2;
/// The flame, from where the torch is held.
const FLAME: DVec3 = DVec3::new(0.0, 13.0, 0.0);
/// Where the player's own is, from their eye: near enough that it's never in
/// a wall they stand at.
const OWN: DVec3 = DVec3::new(-5.0, 0.5, -8.0);

/// What gives light and moves about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Torch,
    Flashlight,
    /// Lamps on a vehicle: how strong, and how much of it goes the one way
    /// (0 all round to 1).
    Lamp(f32, f32),
    /// Something that glows, as it flies: its colour, and how far it reaches.
    Glow(Vec3, f32),
    /// One that throws a beam (`terrain/beams.rs`): how far, whether by a
    /// mirror, and whether it turns.
    Beam {
        reach: f32,
        mirror: bool,
        turns: bool,
    },
}

/// A light held, or on a vehicle: what, where, and which way it shines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shines {
    pub what: Source,
    pub at: DVec3,
    pub dir: DVec3,
}

impl Shines {
    /// Its colour, how far off half of it is left, and how far it reaches
    /// (units), at `secs` on the clock.
    pub fn gives(&self, secs: f64) -> (Vec3, f32, f32) {
        match self.what {
            Source::Torch => {
                // It flickers a little.
                let t = secs.rem_euclid(1000.0) as f32;
                let flicker =
                    1.0 + 0.05 * (t * 11.0).sin() * (t * 7.3).sin() + 0.04 * (t * 3.1).sin();
                (Vec3::new(1.0, 0.68, 0.36) * 1.5 * flicker, 170.0, 1000.0)
            }
            Source::Flashlight => (Vec3::new(1.0, 0.95, 0.84) * 1.9, 700.0, 4500.0),
            Source::Beam { reach, mirror, .. } => {
                let much = if mirror { 2.8 } else { 1.5 };
                (Vec3::new(1.0, 0.90, 0.68) * much, 0.35 * reach, reach)
            }
            Source::Glow(colour, reach) => (colour * 2.2, 0.35 * reach, reach),
            Source::Lamp(much, _) => (Vec3::new(1.0, 0.86, 0.6) * 2.4 * much, 320.0, 1800.0),
        }
    }

    pub fn reach(&self) -> f64 {
        self.gives(0.0).2 as f64
    }

    /// Whether it's all in a beam.
    pub fn beam(&self) -> bool {
        matches!(self.what, Source::Flashlight | Source::Beam { .. })
    }

    /// How far round a beam's middle it ends (a cosine).
    pub fn edge(&self) -> f32 {
        match self.what {
            Source::Beam { mirror: true, .. } => 0.99,
            Source::Beam { .. } => 0.93,
            _ => 0.90,
        }
    }

    /// Half as wide as what's looked at of a beam's way is, a unit off: the
    /// beam, and as far as one that turns comes till it's looked at again.
    pub fn wide(&self) -> f32 {
        match self.what {
            Source::Beam { turns: true, .. } => 0.37,
            Source::Beam { mirror: true, .. } => 0.16,
            Source::Beam { .. } => 0.42,
            _ => 0.5,
        }
    }
}

/// Which way someone looks who's turned so.
pub fn looks(yaw: f64, pitch: f64) -> DQuat {
    DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch)
}

pub(super) fn parts() -> [Model; PARTS] {
    [torch(), flashlight()]
}

fn torch() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, -5.0, 0.0), 0.9), (v(0.0, 9.0, 0.0), 1.2)],
        c::PLANKS_DARK,
    );
    m.tube(
        &[(v(0.0, 8.4, 0.0), 1.9), (v(0.0, 10.2, 0.0), 2.1)],
        c::DARK_GREY,
    );
    m.tube(
        &[
            (v(0.0, 10.2, 0.0), 1.5),
            (v(0.0, 12.2, 0.0), 2.3),
            (v(0.2, 14.4, 0.1), 1.6),
            (v(-0.2, 17.0, 0.0), 0.2),
        ],
        c::FLAME,
    );
    m
}

/// Its lens towards -Z.
fn flashlight() -> Model {
    let mut m = Model::default();
    let v = Vec3::new;
    m.tube(
        &[(v(0.0, 0.0, 6.0), 1.5), (v(0.0, 0.0, -4.0), 1.5)],
        c::DARK_GREY,
    );
    m.tube(
        &[
            (v(0.0, 0.0, -3.6), 1.7),
            (v(0.0, 0.0, -5.6), 2.6),
            (v(0.0, 0.0, -7.6), 2.6),
        ],
        c::BLACK,
    );
    m.tube(
        &[(v(0.0, 0.0, -7.5), 2.1), (v(0.0, 0.0, -7.8), 2.1)],
        c::LAMP,
    );
    m.tube(
        &[(v(0.0, 1.4, -1.6), 0.6), (v(0.0, 1.9, -1.6), 0.6)],
        c::RED,
    );
    m
}

/// `what` as another player holds it, with their hand at `hand` and looking
/// along `look`: the tools' lights start at `first`.
pub(super) fn in_hand(first: usize, what: HandLight, hand: DVec3, look: DQuat) -> Option<Placed> {
    let (part, turned) = match what {
        HandLight::None => return None,
        HandLight::Torch => (TORCH, DQuat::IDENTITY),
        HandLight::Flashlight => (FLASHLIGHT, look),
    };
    Some(placed(first + part, hand, turned, 1.0))
}

/// The light `what` gives, held at `hand` by someone looking along `look`.
pub fn shines(what: HandLight, hand: DVec3, look: DQuat) -> Option<Shines> {
    let (what, off) = match what {
        HandLight::None => return None,
        HandLight::Torch => (Source::Torch, FLAME),
        HandLight::Flashlight => (Source::Flashlight, look * DVec3::NEG_Z * 8.0),
    };
    Some(Shines {
        what,
        at: hand + off,
        dir: look * DVec3::NEG_Z,
    })
}

impl Gear {
    /// Switch the flashlight on, or off.
    pub fn flick(&mut self) {
        self.flashlight = !self.flashlight;
        self.sounds.push((crate::sound::Sound::Tick, 0.6));
    }

    /// What lights the way now: a torch if that's in hand (`torch`), or the
    /// flashlight if it's on and they have one.
    pub fn light_up(&mut self, torch: bool, has_flashlight: bool) {
        self.light = match () {
            _ if torch => HandLight::Torch,
            _ if self.flashlight && has_flashlight => HandLight::Flashlight,
            _ => HandLight::None,
        };
    }

    pub fn light(&self) -> HandLight {
        self.light
    }

    /// The light the player themself holds, seen from `view`.
    pub fn own_light(&self, view: &Camera) -> Option<Shines> {
        let look = looks(view.yaw as f64, view.pitch as f64);
        Some(Shines {
            at: view.pos + look * OWN,
            ..shines(self.light, view.pos, look)?
        })
    }

    /// The player's own left hand with their light, where no tool wants it.
    pub(super) fn light_hand(&self, view: &Camera, first: usize) -> Vec<Placed> {
        let eye = view.pos;
        let look =
            looks(view.yaw as f64, view.pitch as f64) * DQuat::from_rotation_z(view.roll as f64);
        let flashlight = self.light == HandLight::Flashlight;
        let held = DVec3::new(-10.5, if flashlight { -9.0 } else { -11.5 }, -18.0);
        let hand = eye + look * held;
        let turned = match self.light {
            HandLight::Torch => look * DQuat::from_rotation_z(0.12) * DQuat::from_rotation_x(-0.2),
            // At what's in the middle, some way off.
            _ => look * facing(DVec3::new(10.5, 9.0, -300.0)),
        };
        let part = match self.light {
            HandLight::None => return Vec::new(),
            HandLight::Torch => TORCH,
            HandLight::Flashlight => FLASHLIGHT,
        };
        let (left, at) = arm(1, eye, look, hand);
        let near = |(part, at, scale, turned): Placed| {
            (
                part,
                eye + (at - eye) * NEARER,
                scale * NEARER as f32,
                turned,
            )
        };
        vec![
            near(placed(first + part, hand, turned, 1.0)),
            near(placed(left, at.0, at.1, 1.0)),
        ]
    }
}
