//! Getting about where things weigh less, and in the end nothing
//! (`realms::space`): the less one weighs the further one's legs take one
//! from walking to drifting. There one goes on as one went, kicks off from
//! what's in reach, and has a little push of one's own to steer and to stop
//! by. There's no height where one turns into the other: every part of it
//! goes by how much of one's weight is gone (`light`, 0 to 1).

use super::*;
use brickstead_worldgen::realms::space;

/// What one's own push does with no weight (units/s²), and how fast it gets
/// one, sprinting too (units per second).
const PUSH: f64 = 230.0;
const GOES: f64 = 340.0;
const GOES_SPRINT: f64 = 620.0;
/// What legs do in the air at half one's weight, with keys held or let go.
const LEGS: f64 = 900.0;
/// How fast one goes after kicking off.
const KICK: f64 = 380.0;
/// Within this far (units) there's something to kick off from, or to hold on
/// to.
const REACH: f64 = 7.0;
/// How much of the speed goes in a second by itself, and with a hand on
/// something.
const DRAG: f64 = 0.12;
const HOLD: f64 = 5.0;
/// How soon (times a second) a throw or a swing is all one with drifting.
const MERGES: f64 = 4.0;
/// So light, one's told how it goes, and holds on to what moves.
const ADRIFT: f64 = 0.9;

/// How much gravity there is at height `y`, of the ground's.
pub fn weight(y: f64) -> f64 {
    space::weight(y)
}

/// What one does about it in a step.
#[derive(Default)]
pub(super) struct Drift {
    /// How much of one's weight is gone.
    pub light: f64,
    /// The way one wants to go, up and down too: level as the legs have it
    /// with all one's weight, and with none where one looks.
    pub way: DVec3,
    /// Which way what's in reach is from, and the construct that is.
    near: Option<(DVec3, Option<u32>)>,
}

/// What's in reach of `body`.
fn reach(t: &Terrain, body: Aabb) -> Option<(DVec3, Option<u32>)> {
    let mut off = DVec3::ZERO;
    let (mut any, mut of) = (false, None);
    for way in [DVec3::X, DVec3::Y, DVec3::Z]
        .into_iter()
        .flat_map(|w| [w, -w])
    {
        let (_, blocked, by) = if way.y == 0.0 {
            physics::sweep_by(t, body, way * REACH)
        } else {
            physics::drop_onto(t, body, way.y * REACH)
        };
        if blocked.contains(&true) {
            any = true;
            off -= way;
            of = of.or(by);
        }
    }
    any.then(|| (off.normalize_or_zero(), of))
}

impl Drift {
    pub fn new(held: &Holds, body: Aabb, t: &Terrain) -> Self {
        let light = 1.0 - weight(body.min.y);
        if light <= 0.0 {
            let way = held.dir;
            return Self {
                way,
                ..Self::default()
            };
        }
        let w = &held.wants;
        let right = w.look.cross(DVec3::Y).normalize_or(DVec3::X);
        let lift = held.up as i32 as f64 - held.down as i32 as f64;
        let free = w.look * w.ahead + right * w.side + DVec3::Y * lift;
        Self {
            light,
            way: held.dir.lerp(free.clamp_length_max(1.0), light),
            near: reach(t, body),
        }
    }

    /// How fast one goes of oneself, whose legs do `walks`.
    pub fn speed(&self, walks: f64, sprint: bool) -> f64 {
        let free = if sprint { GOES_SPRINT } else { GOES };
        walks + (free - walks) * self.light
    }

    /// How much the legs change how one goes, at most (units/s²): at once
    /// with all one's weight.
    pub fn grip(&self) -> f64 {
        if self.light <= 0.0 {
            return f64::INFINITY;
        }
        let push = if self.way == DVec3::ZERO { 0.0 } else { PUSH };
        LEGS * (1.0 - self.light) / self.light + push * self.light
    }
}

impl FlyController {
    /// Whether they weigh next to nothing.
    pub fn drifts(&self) -> bool {
        self.light > ADRIFT
    }

    /// Before the legs do anything: what else has them going becomes part of
    /// how they drift, and wears off the slower for it.
    pub(super) fn lighten(&mut self, d: &Drift, dt: f64) {
        self.light = d.light;
        if d.light <= 0.0 {
            return;
        }
        let part = 1.0 - (-MERGES * d.light * dt).exp();
        self.skid += (self.thrown + self.gear.momentum) * part;
        self.thrown *= 1.0 - part;
        self.gear.momentum *= 1.0 - part;
    }

    /// Up and down for a step of `dt`, and off from what's in reach.
    pub(super) fn float(&mut self, d: &Drift, held: &Holds, speed: f64, dt: f64) {
        if d.light <= 0.0 {
            return;
        }
        let kicks = d.near.filter(|_| held.wants.jump);
        if let Some((off, _)) = kicks {
            // The way one looks, but never into it.
            let look = held.wants.look;
            let into = look.dot(off).min(0.0);
            let kick = (look - off * into).normalize_or(off) * KICK * d.light;
            self.skid += kick.with_y(0.0);
            self.fall += kick.y;
            self.sounds.push((Sound::Rustle, 1.0));
        }
        if d.way != DVec3::ZERO {
            let most = PUSH * d.light * dt;
            self.fall += (d.way.y * speed - self.fall).clamp(-most, most);
        }
        let mut slows = DRAG * d.light;
        if d.near.is_some() && d.way == DVec3::ZERO && kicks.is_none() {
            // (Only with next to no weight: nobody hangs on to a wall.)
            slows += HOLD * d.light.powi(8);
        }
        let keeps = (-slows * dt).exp();
        self.skid *= keeps;
        self.fall *= keeps;
    }

    /// Holding on to something that goes somewhere, one goes with it.
    pub(super) fn hold_on(&mut self, d: &Drift, camera: &Camera, t: &Terrain) {
        if let Some((_, Some(id))) = d.near
            && self.aboard.is_none()
            && d.way == DVec3::ZERO
            && self.drifts()
        {
            self.stand_on(id, camera, t);
        }
    }
}
