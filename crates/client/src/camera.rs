//! Free-flying camera and its keyboard/mouse controller.
//!
//! The camera position is kept in `f64` lattice units, so it stays exact far
//! from the origin. Rendering never sees it directly: matrices are built for a
//! camera at the origin, and geometry is offset relative to the camera (§4 of
//! the design doc).

use crate::sound::{Ground, Sound};
use std::f32::consts::FRAC_PI_2;

use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::shape::Colour;
use brickstead_common::water::Fluid;
use glam::camera::rh::{proj::directx, view};
use glam::{DVec3, Mat4, Quat, Vec3, Vec4};

use crate::physics::{self, Aabb};
use crate::terrain::Terrain;
use crate::tools::{Body, Gear, Wants};
use brickstead_common::power::{Input, Key};
use brickstead_common::protocol::Posture;
use winit::event::MouseScrollDelta;

use crate::input::bindings::Act;

/// Near plane distance in units (1 unit ≈ 3.5 cm). The far plane is at
/// infinity: depth is reversed, so precision doesn't suffer.
const NEAR: f32 = 1.0;

pub struct Camera {
    /// World position in lattice units.
    pub pos: DVec3,
    /// Rotation about +Y, in radians. 0 looks along -Z.
    pub yaw: f32,
    /// Rotation above the horizon, in radians.
    pub pitch: f32,
    /// Vertical field of view, in radians.
    pub fov_y: f32,
    /// How far it's tipped over to the left, in radians.
    pub roll: f32,
}

impl Camera {
    pub fn new(pos: DVec3) -> Self {
        Self {
            pos,
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 70f32.to_radians(),
            roll: 0.0,
        }
    }

    pub fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        Vec3::new(-sy * cp, sp, -cy * cp)
    }

    /// wgpu uses DirectX conventions: NDC Y up, depth 0..1.
    /// View-projection for a camera at the origin (camera-relative rendering),
    /// with reversed depth: near maps to 1, infinity to 0.
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let forward = self.forward();
        let up = Quat::from_axis_angle(-forward.normalize(), self.roll) * Vec3::Y;
        let view = view::look_to_mat4(Vec3::ZERO, forward, up);
        let proj = directx::perspective_infinite_reverse(self.fov_y, aspect, NEAR);
        proj * view
    }
}

/// The four side planes of a camera-relative view frustum (the far plane
/// is at infinity; the near one is too close to be worth testing).
pub struct Frustum([Vec4; 4]);

impl Frustum {
    pub fn new(view_proj: Mat4) -> Self {
        let (x, y, w) = (view_proj.row(0), view_proj.row(1), view_proj.row(3));
        Self([w + x, w - x, w + y, w - y])
    }

    /// Whether any of the camera-relative box `min..max` may be in view.
    pub fn sees(&self, min: Vec3, max: Vec3) -> bool {
        self.0.iter().all(|p| {
            // The box corner furthest along the plane's normal.
            let far = Vec3::select(p.truncate().cmpge(Vec3::ZERO), max, min);
            p.truncate().dot(far) + p.w >= 0.0
        })
    }
}

/// Fly speed bounds, in studs per second.
const MIN_SPEED: f32 = 2.0;
const MAX_SPEED: f32 = 2000.0;
/// Radians per pixel of mouse motion.
const MOUSE_SENSITIVITY: f32 = 0.0025;

/// Walking: the player's box, relative to the eye, in units.
const HALF_WIDTH: f64 = 4.0;
/// Its eye over its feet, standing.
pub const EYE: f64 = 50.0;
/// Units per second (sprinting multiplies), units/s², jump speed.
const WALK_SPEED: f64 = 140.0;
const WALK_SPRINT: f64 = 1.6;
pub const GRAVITY: f64 = 1100.0;
pub use drift::weight;
const JUMP_SPEED: f64 = 290.0;
/// Crouched and crawling, of that; and how loud a step is, and how long.
const CROUCHED: (f64, f32, f64) = (0.45, 0.35, 0.7);
const CRAWLING: (f64, f32, f64) = (0.25, 0.25, 0.6);
/// How soon the view follows down or up (times a second).
pub const BEND: f64 = 9.0;
/// A gamepad's B crouches; held for this long (seconds) it lies down.
const LIE: f32 = 0.35;
/// On ice the legs change how one goes by only this much (units/s²): it
/// takes a second or so to get going, and as long to stop.
const ICE_HOLD: f64 = 130.0;
/// Ledges up to one brick high are stepped onto without jumping.
const STEP: f64 = 12.0;
/// The view takes about this long (seconds) to follow a step, and is never
/// further off than this; off the ground for longer than `STEPPING`, it's
/// a fall.
const GLIDE: f64 = 0.09;
const MAX_LAG: f64 = 16.0;
const STEPPING: f64 = 0.15;
/// In water: gravity is weaker, sinking is slow and Space swims up (units
/// per second², per second, per second). Moving through it is slower.
const WATER_GRAVITY: f64 = 250.0;
const SINK_SPEED: f64 = 60.0;
const SWIM_SPEED: f64 = 90.0;
const SWIM_SLOWDOWN: f64 = 0.6;
/// Lava is thicker: all of it this much slower. Aether carries up what's
/// in it (Shift holds against it), this fast at most.
const LAVA_SLOWDOWN: f64 = 0.4;
const LIFT_SPEED: f64 = 170.0;
const LIFT: f64 = 600.0;
/// A footstep every this far walked (units); a landing this fast or
/// faster (units per second) thumps.
const STRIDE: f64 = 45.0;
/// And from one stroke to the next, swimming.
const STROKE: f64 = 130.0;
const LAND_SPEED: f64 = 250.0;
/// Nothing sends us off faster than this (units per second).
const MOST_SHOVE: f64 = 700.0;
/// How fast a gamepad's stick pushed all the way turns the view (radians a
/// second).
const STICK_TURN: f32 = 2.8;

/// Pressed again within this (seconds), forward sprints.
const TWICE: f32 = 0.3;

/// Moving the camera (keys as they are at first). Flying is
/// spectator-style: WASD moves in the look direction projected onto the
/// horizontal plane, Space and Shift move straight up and down, Control (or
/// forward pressed twice) sprints and Control with the scroll wheel changes
/// the base speed. F switches to walking, with gravity and collision, where
/// Space jumps, Shift crouches while it's held and B lies down.
pub struct FlyController {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    sprint: bool,
    /// Forward pressed twice quickly, and still held: that sprints too.
    dash: bool,
    /// How long since forward was last pressed (seconds).
    since_forward: f32,
    /// Mouse speed, of the usual, and whether it's upside down.
    pub mouse: f32,
    pub invert_y: bool,
    /// Base speed, in studs per second.
    speed: f32,
    pub walking: bool,
    /// Whether that's all there is: in survival nobody flies.
    pub grounded: bool,
    /// Or whether they can't walk: those who only look on.
    pub only_flies: bool,
    /// How fast (units a second) they last came down on something hard,
    /// till it's taken.
    landed: f64,
    /// Vertical speed while walking, units per second.
    fall: f64,
    /// How fast, and where to, something's sent us off (`shove`).
    thrown: DVec3,
    /// How the air there moves (units a second): on foot only a tornado's.
    pub air: DVec3,
    on_ground: bool,
    /// How far over the player's own height the view still is after a step
    /// down (or under it, after one up), and how long since the ground was
    /// last underfoot (seconds).
    lag: f64,
    aloft: f64,
    /// In water last step, and how far walked since the last footstep.
    wet: bool,
    stride: f64,
    /// Footsteps, landings and splashes since last taken, with volumes.
    sounds: Vec<(Sound, f32)>,
    /// The construct walked into last step, and where, which way and how
    /// fast we'd have gone.
    pushing: Option<Push>,
    /// The construct under our feet, the point of it (as it was built) they
    /// stand on, and how it was turned: we go along with it.
    pub(crate) aboard: Option<(u32, DVec3, glam::DQuat)>,
    /// The tool in hand, and what it's doing.
    pub gear: Gear,
    /// What a gamepad (or a scripted run) holds: see [`Self::set_pad`].
    pad: Input,
    /// Whether Space was down last step, and how it walked then (units a
    /// second).
    was_up: bool,
    went: DVec3,
    /// How fast the legs have us going, and whether that's on ice, or in the
    /// air off some: there it changes only slowly.
    skid: DVec3,
    on_ice: bool,
    /// How they hold themselves, and how they'd like to without Shift (B or
    /// a gamepad change that, and it stays so).
    posture: Posture,
    low: Posture,
    /// Space got them up, and is still down: that's no jump.
    risen: bool,
    /// How far over the eye the view still is, going down (or under it,
    /// getting up).
    bend: f64,
    /// How long the gamepad's B has been held (seconds).
    pad_b: f32,
    /// How much of their weight is gone where they are, 0 to 1.
    light: f64,
    /// The slide they're in, if they are.
    ride: ride::Riding,
}

/// Walking into a construct that stops us (see `ClientMsg::Push`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub id: u32,
    pub at: DVec3,
    pub dir: DVec3,
    pub speed: f64,
}

impl Default for FlyController {
    fn default() -> Self {
        Self {
            forward: false,
            back: false,
            left: false,
            right: false,
            up: false,
            down: false,
            sprint: false,
            dash: false,
            since_forward: f32::INFINITY,
            mouse: 1.0,
            invert_y: false,
            speed: 30.0,
            walking: false,
            grounded: false,
            only_flies: false,
            landed: 0.0,
            fall: 0.0,
            thrown: DVec3::ZERO,
            air: DVec3::ZERO,
            on_ground: false,
            lag: 0.0,
            aloft: 0.0,
            wet: false,
            stride: 0.0,
            sounds: Vec::new(),
            pushing: None,
            aboard: None,
            gear: Gear::default(),
            pad: Input::default(),
            was_up: false,
            went: DVec3::ZERO,
            skid: DVec3::ZERO,
            on_ice: false,
            posture: Posture::Standing,
            low: Posture::Standing,
            risen: false,
            bend: 0.0,
            pad_b: 0.0,
            light: 0.0,
            ride: Default::default(),
        }
    }
}

impl FlyController {
    /// Do `act`, or stop. Returns whether it's one the controller handles.
    pub fn act(&mut self, act: Act, pressed: bool) -> bool {
        let slot = match act {
            Act::Forward => {
                // (Held keys repeat.)
                if pressed && !self.forward {
                    self.dash = self.since_forward < TWICE;
                    self.since_forward = 0.0;
                }
                self.dash &= pressed;
                &mut self.forward
            }
            Act::Back => &mut self.back,
            Act::Left => &mut self.left,
            Act::Right => &mut self.right,
            Act::Up => &mut self.up,
            Act::Down => {
                if pressed && self.low == Posture::Prone {
                    // Up from lying down, as far as that.
                    self.low = Posture::Standing;
                }
                &mut self.down
            }
            Act::Lie => {
                if pressed && self.walking {
                    self.lie();
                }
                return true;
            }
            Act::Sprint => &mut self.sprint,
            Act::Fly => {
                if pressed && !self.grounded && !self.only_flies {
                    self.walking = !self.walking;
                    self.fall = 0.0;
                    self.stand();
                    self.gear.let_go();
                    log::info!("{}", if self.walking { "walking" } else { "flying" });
                }
                return true;
            }
            _ => return false,
        };
        *slot = pressed;
        true
    }

    /// Releases every key, e.g. when the window loses focus and key-up
    /// events would otherwise be missed.
    pub fn release_all(&mut self) {
        let mut gear = std::mem::take(&mut self.gear);
        gear.unhand();
        *self = Self {
            gear,
            mouse: self.mouse,
            invert_y: self.invert_y,
            speed: self.speed,
            walking: self.walking,
            grounded: self.grounded,
            only_flies: self.only_flies,
            fall: self.fall,
            thrown: self.thrown,
            on_ground: self.on_ground,
            lag: self.lag,
            posture: self.posture,
            low: self.low,
            bend: self.bend,
            light: self.light,
            ride: self.ride,
            ..Self::default()
        };
    }

    pub fn mouse_motion(&self, camera: &mut Camera, dx: f64, dy: f64) {
        let turn = MOUSE_SENSITIVITY * self.mouse;
        let dy = if self.invert_y { -dy } else { dy };
        self.look(camera, -dx as f32 * turn, -dy as f32 * turn);
    }

    /// A finger's dragged across: as the mouse, at its speed.
    pub fn sweep(&self, camera: &mut Camera, left: f32, up: f32) {
        let up = if self.invert_y { -up } else { up };
        self.look(camera, left * self.mouse, up * self.mouse);
    }

    /// Turn the view, to the left and up: as far as a glider lets it.
    fn look(&self, camera: &mut Camera, left: f32, up: f32) {
        let (left, up) = self.gear.dampened(camera.yaw, camera.pitch, left, up);
        camera.yaw = (camera.yaw + left).rem_euclid(std::f32::consts::TAU);
        camera.pitch = (camera.pitch + up).clamp(-FRAC_PI_2 + 0.001, FRAC_PI_2 - 0.001);
    }

    /// Lie down, or get up again.
    pub fn lie(&mut self) {
        self.low = match self.low {
            Posture::Prone => Posture::Standing,
            _ => Posture::Prone,
        };
    }

    /// Up on their feet at once, as when they fly or sit.
    pub fn stand(&mut self) {
        (self.low, self.posture, self.bend) = (Posture::Standing, Posture::Standing, 0.0);
    }

    /// How far the view still is from where their posture has it.
    pub fn bend(&self) -> f64 {
        self.bend
    }

    /// Whether they stand, crouch or lie.
    pub fn posture(&self) -> Posture {
        self.posture
    }

    /// What the gamepad's B does on foot: a press crouches or gets up, and
    /// held it lies down.
    fn pad_down(&mut self, dt: f32) {
        let was = self.pad_b;
        if self.holds(&[Key::PAD_B]) {
            self.pad_b += dt;
            if was < LIE && self.pad_b >= LIE {
                self.low = Posture::Prone;
            }
        } else if was > 0.0 {
            self.pad_b = 0.0;
            if was < LIE {
                self.low = match self.low {
                    Posture::Standing => Posture::Crouched,
                    _ => Posture::Standing,
                };
            }
        }
    }

    /// Down or up to how they'd like to be, or as near to it as there's
    /// room for: their feet stay where they are.
    fn pose(&mut self, camera: &mut Camera, t: &Terrain) {
        if self.gear.busy() {
            // It takes standing up to do anything with a tool.
            self.low = Posture::Standing;
        }
        let crouches = self.down || self.holds(&[Key::SHIFT]);
        // (Hardly weighing anything, one goes down by the same key.)
        let floats = self.light > 0.5 && !self.on_ground;
        let want = match self.low {
            Posture::Standing if crouches && !self.gear.busy() && !floats => Posture::Crouched,
            low => low,
        };
        let body = crouching(camera.pos, self.posture);
        for to in [Posture::Standing, Posture::Crouched, Posture::Prone] {
            if to.height() > want.height() {
                continue;
            }
            let grow = to.height() - self.posture.height();
            if grow > 0.0 && physics::sweep(t, body, DVec3::Y * grow).0.y < grow - 1e-6 {
                continue;
            }
            if to == self.posture {
                return;
            }
            let up = to.eye() - self.posture.eye();
            camera.pos.y += up;
            self.bend -= up;
            self.posture = to;
            self.sounds.push((Sound::Rustle, 1.0));
            return;
        }
    }

    /// The view after that, `dt` on: never up into what's overhead.
    fn unbend(&mut self, camera: &Camera, dt: f64, t: &Terrain) {
        self.bend *= (-dt * BEND).exp();
        if self.bend.abs() < 0.01 {
            self.bend = 0.0;
        } else if self.bend > 0.0 {
            let head = Aabb {
                min: camera.pos - 3.0,
                max: camera.pos + 3.0,
            };
            self.bend = physics::sweep(t, head, DVec3::Y * self.bend).0.y;
        }
    }

    /// Fly speed, studs per second.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
    }

    pub fn running(&self) -> bool {
        self.sprint || self.dash || self.holds(&[Key::CTRL, Key::PAD_L3])
    }

    /// Whether Control is held (sprinting; with the wheel, the speed).
    pub fn sprinting(&self) -> bool {
        self.sprint
    }

    pub fn scroll(&mut self, delta: MouseScrollDelta) {
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
        };
        self.speed = (self.speed * 1.2f32.powf(steps)).clamp(MIN_SPEED, MAX_SPEED);
    }

    /// What a gamepad holds, for getting about on foot (or flying): the
    /// left stick (or the keys it's told are held) moves, the right one
    /// looks, A jumps, B goes down, the left stick pressed in hurries, and
    /// the triggers are the mouse's buttons for the tool in hand.
    pub fn set_pad(&mut self, pad: Input) {
        let trigger = |i: &Input, k: usize| i.axes[k] > 30;
        for (second, k) in [(false, Input::RIGHT_TRIGGER), (true, Input::LEFT_TRIGGER)] {
            // (Only when it changes: the mouse may be holding it.)
            if trigger(&pad, k) != trigger(&self.pad, k) {
                self.gear.button(second, trigger(&pad, k));
            }
        }
        self.pad = pad;
    }

    /// Whether the gamepad (or script) holds any of `keys`.
    fn holds(&self, keys: &[Key]) -> bool {
        keys.iter().any(|k| self.pad.keys & k.bit() != 0)
    }

    /// Move the camera. Walking needs the terrain to collide with; without
    /// it (still joining) the camera flies.
    pub fn update(&mut self, camera: &mut Camera, dt: f32, terrain: Option<&Terrain>) {
        self.since_forward += dt;
        let axis = |pos: bool, neg: bool| pos as i32 as f32 - neg as i32 as f32;
        let stick = |i: usize| self.pad.axes[i] as f32 / 100.0;
        // (Finely near the middle.)
        let turn = |v: f32| v * v.abs() * STICK_TURN * self.mouse * dt;
        let left = -turn(stick(Input::RIGHT_X));
        let up = turn(stick(Input::RIGHT_Y)) * if self.invert_y { -1.0 } else { 1.0 };
        self.look(camera, left, up);
        let (left, up) = self.gear.take_turn(camera.yaw, camera.pitch, dt as f64);
        camera.yaw = (camera.yaw + left as f32).rem_euclid(std::f32::consts::TAU);
        camera.pitch += up as f32;
        let fore = axis(
            self.forward || self.holds(&[Key::W]),
            self.back || self.holds(&[Key::S]),
        ) + stick(Input::LEFT_Y);
        let side = axis(
            self.right || self.holds(&[Key::D]),
            self.left || self.holds(&[Key::A]),
        ) + stick(Input::LEFT_X);
        let mut up = self.up || self.holds(&[Key::SPACE, Key::PAD_A]);
        let down = self.down || self.holds(&[Key::SHIFT, Key::PAD_B]);
        if self.walking {
            self.pad_down(dt);
            if up && self.low == Posture::Prone {
                // Space gets them up, and the next one jumps.
                self.low = Posture::Standing;
                self.risen = true;
            }
        }
        self.risen &= up;
        // (Lying in a slide, one jumps out of it.)
        up &= !self.risen && (self.posture != Posture::Prone || self.ride.is_on());
        let fresh = up && !self.was_up;
        self.was_up = up;
        let sprint = self.running();
        let (sy, cy) = camera.yaw.sin_cos();
        let ahead = Vec3::new(-sy, 0.0, -cy);
        let right = Vec3::new(cy, 0.0, -sy);
        let flat = ahead * fore + right * side;
        let held = Holds {
            dir: flat.clamp_length_max(1.0).as_dvec3(),
            up,
            down,
            sprint,
            wants: Wants {
                ahead: fore.clamp(-1.0, 1.0) as f64,
                side: side.clamp(-1.0, 1.0) as f64,
                jump: fresh,
                sprint,
                look: camera.forward().as_dvec3().normalize(),
            },
        };
        if let (false, Some(t)) = (self.walking, terrain) {
            // Digging in, the hook catching and spreading the wing are
            // done on foot (or off it): no more flying then.
            let body = self.tool_body(camera);
            if self.gear.grounds(t, &body, &held.wants) {
                self.walking = true;
                self.fall = 0.0;
                self.on_ground = false;
                (self.went, self.skid) = (DVec3::ZERO, DVec3::ZERO);
            } else {
                self.gear.aloft(t, camera.pos, &held.wants, dt as f64);
            }
        }
        if let (true, Some(t)) = (self.walking, terrain) {
            if self.ride(camera, &held, dt as f64, t) {
                self.unbend(camera, dt as f64, t);
                return;
            }
            self.pose(camera, t);
            self.walk(camera, &held, dt as f64, t);
            self.unbend(camera, dt as f64, t);
            self.gear.sway_from(t, camera.pos);
            return;
        }
        (self.lag, self.light) = (0.0, 0.0);
        self.ride = Default::default();
        (self.on_ground, self.wet) = (false, false);
        let dir = flat + Vec3::Y * axis(up, down);
        let Some(dir) = dir.try_normalize() else {
            return;
        };
        let speed = self.speed * if sprint { 5.0 } else { 1.0 } * UNITS_PER_STUD as f32;
        camera.pos += (dir * speed * dt).as_dvec3();
    }

    /// Something's hit us, and sends us off at `push` (units per second):
    /// not when we're flying, which nothing on the ground gets at.
    pub fn shove(&mut self, push: DVec3) {
        if !self.walking || !push.is_finite() {
            return;
        }
        let push = push.clamp_length_max(MOST_SHOVE);
        // (It knocks us off a wall or a rope, too.)
        self.gear.let_go();
        self.thrown = push.with_y(0.0);
        self.fall = self.fall.max(push.y);
        self.on_ground = false;
    }

    /// How fast they came down on something hard since last asked (units a
    /// second).
    pub fn take_landed(&mut self) -> f64 {
        std::mem::take(&mut self.landed)
    }

    /// Whether they've come down, on the ground or into water.
    pub fn is_down(&self) -> bool {
        self.on_ground || self.wet
    }

    /// As if they'd come down so fast, and were falling so still.
    #[cfg(test)]
    pub fn fell(&mut self, speed: f64) {
        (self.fall, self.landed) = (-speed, speed);
    }

    /// They've been put somewhere else, or sit: nothing they were doing goes on.
    pub fn settle(&mut self) {
        self.gear.let_go();
        self.stand();
        (self.fall, self.landed, self.lag) = (0.0, 0.0, 0.0);
        (self.thrown, self.aboard) = (DVec3::ZERO, None);
    }

    /// Feel how the air moves at `at`, `day` days on: all of it on a
    /// glider, and on foot only a tornado's.
    pub fn feel(
        &mut self,
        weather: &crate::weather::WeatherState,
        at: DVec3,
        day: f64,
        clock: Option<crate::weather::Clock>,
    ) {
        self.air = clock.map_or(DVec3::ZERO, |clock| match self.gear.glides() {
            true => weather.air(at, day.rem_euclid(1.0), clock),
            false => weather.drags(at, clock),
        });
    }

    /// How far (level) a tornado's wind (`air`) drags us in `dt` seconds; and
    /// close by it lifts us off our feet. A lesser wind we lean into.
    fn dragged(&mut self, dt: f64) -> DVec3 {
        const HOLDS: f64 = 550.0;
        let hard = (self.air.length() - HOLDS).max(0.0) / self.air.length().max(1.0);
        if hard <= 0.0 {
            return DVec3::ZERO;
        }
        if self.air.y > 700.0 && self.fall < 0.5 * self.air.y {
            self.fall += 2.6 * self.air.y * dt;
            self.on_ground = false;
        }
        self.air.with_y(0.0) * (0.4 * hard * dt)
    }

    /// How far (level) that takes us in `dt` seconds. It wears off, sooner
    /// with our feet on the ground, or in the water.
    fn thrown(&mut self, dt: f64, wet: bool) -> DVec3 {
        let far = self.thrown * dt;
        let drag = if self.on_ground || wet { 7.0 } else { 1.2 } * (1.0 - self.light);
        self.thrown *= (-drag * dt).exp();
        if self.thrown.length() < 5.0 {
            self.thrown = DVec3::ZERO;
        }
        far
    }

    /// How far over (or under) the player's eye the view is: it glides over
    /// steps rather than jumping up and down them, and down as they crouch.
    pub fn lag(&self) -> f64 {
        self.lag + self.bend
    }

    /// The construct being walked into, if one is.
    pub fn pushing(&self) -> Option<Push> {
        self.pushing
    }

    /// The sounds walking has made since last asked.
    pub fn take_sounds(&mut self) -> Vec<(Sound, f32)> {
        let mut all = std::mem::take(&mut self.sounds);
        all.extend(self.gear.take_sounds());
        all
    }

    /// The player's box while walking; flying has none.
    pub fn body(&self, camera: &Camera) -> Option<Aabb> {
        self.walking.then(|| crouching(camera.pos, self.posture))
    }

    /// Go where the construct we stand on is drawn: each frame once it's
    /// moved on, or we'd be seen a frame's way behind it.
    pub fn ride_along(&mut self, camera: &mut Camera, t: &Terrain) {
        /// Further than this at once (units) isn't going along. (Half a
        /// second at a hovercraft's speed: a hitch mustn't leave them behind.)
        const LOST: f64 = 600.0;
        let feet = camera.pos - DVec3::Y * self.posture.eye();
        if let Some((id, point, was)) = self.aboard
            && let Some((now, rot)) = t.on_construct(id, point)
            && now.distance(feet) < LOST
            && let Some(body) = self.body(camera)
        {
            camera.pos += physics::carry(t, body, now - feet);
            // Turning with it, too, as far as that's not tipping over.
            let turn = rot * was.inverse();
            camera.yaw += 2.0 * turn.y.atan2(turn.w) as f32;
            self.stand_on(id, camera, t);
        }
    }

    /// It's construct `id` we stand on, where we are.
    fn stand_on(&mut self, id: u32, camera: &Camera, t: &Terrain) {
        let feet = camera.pos - DVec3::Y * self.posture.eye();
        self.aboard = (t.of_construct(id, feet))
            .and_then(|point| Some((id, point, t.on_construct(id, point)?.1)));
    }

    /// Go where the construct we stand on has gone since, and out of the way
    /// of any that has come into us.
    fn go_along(&mut self, camera: &mut Camera, t: &Terrain) {
        self.ride_along(camera, t);
        let body = self.body(camera).expect("walking");
        let out = physics::pushed_out(t, body, STEP);
        if out != DVec3::ZERO {
            camera.pos += out;
            if out.y > 0.0 {
                self.fall = self.fall.max(0.0);
            }
        }
    }

    /// The player as a tool moves them.
    fn tool_body(&self, camera: &Camera) -> Body {
        Body {
            at: crouching(camera.pos, self.posture),
            fall: self.fall,
            on_ground: self.on_ground,
        }
    }

    fn walk(&mut self, camera: &mut Camera, held: &Holds, dt: f64, t: &Terrain) {
        let dir = held.dir;
        self.pushing = None;
        self.go_along(camera, t);
        // Stand still where the ground hasn't arrived yet.
        let feet = camera.pos - DVec3::Y * (self.posture.eye() + 1.0);
        if !t.has_section(feet) || !t.has_section(camera.pos) {
            return;
        }
        // A tool that has hold of something moves us instead.
        let mut carried = self.tool_body(camera);
        let from = carried.at.min;
        let went = self.went;
        // (Not while there's no room to stand up and use it.)
        let by_tool = if self.posture == Posture::Standing {
            self.gear.air = self.air;
            self.gear.carry(t, &mut carried, &held.wants, went, dt)
        } else {
            self.gear.wait();
            false
        };
        (self.fall, self.on_ground) = (carried.fall, carried.on_ground);
        camera.pos += carried.at.min - from;
        if by_tool {
            self.wet = physics::wet(t, carried.at);
            self.aloft = if self.on_ground { 0.0 } else { STEPPING };
            self.lag *= (-dt / GLIDE).exp();
            (self.went, self.skid) = (DVec3::ZERO, DVec3::ZERO);
            (self.aboard, self.thrown) = (None, DVec3::ZERO);
            return;
        }
        let body = self.body(camera).expect("walking");
        let fluid = physics::fluid(t, body);
        let wet = fluid.is_some();
        let drift = Drift::new(held, body, t);
        self.lighten(&drift, dt);
        let thick = if fluid == Some(Fluid::Lava) {
            LAVA_SLOWDOWN
        } else {
            1.0
        };
        let (slower, softer, shorter) = match self.posture {
            Posture::Standing if held.sprint => (WALK_SPRINT, 1.0, 1.0),
            Posture::Standing => (1.0, 1.0, 1.0),
            Posture::Crouched => CROUCHED,
            Posture::Prone => CRAWLING,
        };
        let speed = WALK_SPEED * slower * if wet { SWIM_SLOWDOWN * thick } else { 1.0 };
        let speed = drift.speed(speed, held.sprint);
        // Afloat, the sea's waves and currents carry us along; standing, we hold.
        let waves = if fluid == Some(Fluid::Water) && !self.on_ground {
            physics::carried(t, camera.pos) + physics::current(t, camera.pos)
        } else {
            DVec3::ZERO
        };
        // What's left of a swing or a leap carries on, and leaves less for
        // the legs to do.
        if wet || self.on_ground {
            let ice = brickstead_common::colour::is_slippery;
            let feet = DVec3::new(camera.pos.x, body.min.y + 1.0, camera.pos.z);
            self.on_ice = !wet && self.aboard.is_none() && under(t, feet).is_some_and(ice);
        }
        let holds = (self.on_ground && !self.on_ice) || wet;
        self.gear.fade(holds, 1.0 - drift.light, dt);
        let kept = self.gear.momentum;
        let legs = 1.0 - 0.7 * (kept.length() / WALK_SPEED).min(1.0);
        let most = if self.on_ice {
            ICE_HOLD * dt
        } else {
            drift.grip() * dt
        };
        self.skid += (drift.way.with_y(0.0) * speed * legs - self.skid).clamp_length_max(most);
        let feet = DVec3::new(camera.pos.x, body.min.y + 1.0, camera.pos.z);
        self.slide(t, feet, dt);
        self.went = self.skid + kept;
        let mut step = (self.went + waves.with_y(0.0)) * dt;
        if self.posture != Posture::Standing
            && self.on_ground
            && !wet
            && !held.up
            && self.thrown == DVec3::ZERO
        {
            let kept = kept_on(t, &body, step);
            if kept != step {
                // (It holds on there, on ice too.)
                (step, self.skid) = (kept, DVec3::ZERO);
            }
            // (All the sideways speed they have, they give up there.)
            self.gear.momentum = DVec3::ZERO;
        }
        step += self.thrown(dt, wet);
        step += self.dragged(dt);
        let mut climbed = 0.0;
        let (mut moved, blocked, by) = physics::sweep_by(t, body, step);
        // (Against a wall, that's the end of being thrown.)
        if blocked[0] {
            self.thrown.x = 0.0;
        }
        if blocked[2] {
            self.thrown.z = 0.0;
        }
        // Walk (or swim) up a ledge instead of into it.
        if (self.on_ground || wet)
            && (blocked[0] || blocked[2])
            && let Some(over) = step_up(t, body, step, moved)
        {
            moved = over;
            climbed = moved.y;
        } else {
            for a in [0, 2] {
                if blocked[a] {
                    self.gear.momentum[a] = 0.0;
                    self.skid[a] = 0.0;
                }
            }
        }
        // Still held up by a construct: push it.
        let short = (step - moved).with_y(0.0);
        if let Some(id) = by
            && short.length() > 1e-6
            && dir != DVec3::ZERO
        {
            self.pushing = Some(Push {
                id,
                at: (body.min + body.max) / 2.0 + moved,
                dir,
                speed,
            });
        }
        let body = body.translate(moved);

        if fluid == Some(Fluid::Aether) {
            let to = if held.down { -SINK_SPEED } else { LIFT_SPEED };
            let step = (LIFT * dt).min((to - self.fall).abs());
            self.fall += step * (to - self.fall).signum();
        } else if wet {
            self.fall = if held.up {
                SWIM_SPEED * thick
            } else {
                (self.fall - WATER_GRAVITY * dt).max(-SINK_SPEED * thick)
            };
        } else {
            if self.on_ground && held.up {
                self.fall = JUMP_SPEED * (1.0 - drift.light);
                self.aloft = STEPPING;
            }
            self.fall -= GRAVITY * (1.0 - drift.light) * dt;
            self.float(&drift, held, speed, dt);
        }
        let (dy, hit, onto) = physics::drop_onto(t, body, (self.fall + waves.y) * dt);
        let was_on_ground = self.on_ground;
        self.on_ground = hit[1] && self.fall + waves.y < 0.0;
        if self.on_ground && !was_on_ground && self.fall < -LAND_SPEED {
            self.landed = self.landed.max(-self.fall);
            let v = (-self.fall / (2.0 * JUMP_SPEED)).min(1.0) as f32;
            self.sounds.push((Sound::Land, v));
        }
        // (Not for every wave that laps at someone standing on the beach.)
        if wet && !self.wet && (!was_on_ground || dir != DVec3::ZERO) {
            let v = (0.4 + -self.fall.min(0.0) / 600.0).min(1.0) as f32;
            self.sounds.push((Sound::Splash, v));
        }
        self.wet = wet;
        // (Sliding on isn't a step.)
        if wet || (self.on_ground && !(self.on_ice && dir == DVec3::ZERO)) {
            self.stride += (moved * DVec3::new(1.0, 0.0, 1.0)).length();
            if self.stride > if wet { STROKE } else { STRIDE * shorter } {
                self.stride = 0.0;
                let sound = if wet {
                    Sound::Swim
                } else {
                    let feet = DVec3::new(camera.pos.x, body.min.y + 1.0, camera.pos.z);
                    Sound::Step(ground_at(t, feet))
                };
                self.sounds.push((sound, if wet { 1.0 } else { softer }));
            }
        }
        if hit[1] {
            self.fall = 0.0;
        }
        camera.pos += moved + dy;
        self.aboard = None;
        if let Some(id) = onto.filter(|_| self.on_ground) {
            self.stand_on(id, camera, t);
        }
        self.hold_on(&drift, camera, t);
        // Down a step or a few as well as up: a short drop off one is still
        // walking, a jump or a fall isn't.
        self.aloft = if self.on_ground { 0.0 } else { self.aloft + dt };
        if self.aloft < STEPPING {
            climbed += dy.y;
        }
        self.lag = (self.lag - climbed).clamp(-MAX_LAG, MAX_LAG) * (-dt / GLIDE).exp();
    }
}

/// What's held down for walking or flying, by the keys or a gamepad.
struct Holds {
    /// Which way over the ground, at most 1 long.
    dir: DVec3,
    up: bool,
    down: bool,
    sprint: bool,
    wants: Wants,
}

/// The box of a player whose eye is at `eye`, held so.
pub fn crouching(eye: DVec3, posture: Posture) -> Aabb {
    let (over, height) = (posture.eye(), posture.height());
    Aabb {
        min: eye - DVec3::new(HALF_WIDTH, over, HALF_WIDTH),
        max: eye + DVec3::new(HALF_WIDTH, height - over, HALF_WIDTH),
    }
}

/// As much of `step` as doesn't take `body` off an edge: it stays over
/// something no further down than a step. Along the edge it still goes.
fn kept_on(t: &Terrain, body: &Aabb, step: DVec3) -> DVec3 {
    let held = |step: DVec3| {
        let (moved, _) = physics::sweep(t, *body, step);
        // (Up onto a ledge isn't off an edge.)
        let there = body.translate(moved);
        physics::sweep(t, there, DVec3::Y * -(STEP + 1.0)).1[1]
    };
    if held(step) {
        return step;
    }
    let mut kept = DVec3::ZERO;
    for axis in [DVec3::X, DVec3::Z] {
        let whole = axis * step.dot(axis);
        let mut part = 1.0;
        for _ in 0..5 {
            if held(kept + whole * part) {
                kept += whole * part;
                break;
            }
            part *= 0.5;
        }
    }
    kept
}

/// How `body` goes by `step` if it steps up onto what's in its way, where
/// that gets it further than `moved`. (A plate at a time: under a low
/// lintel there's no room to go up higher than it takes.)
fn step_up(t: &Terrain, body: Aabb, step: DVec3, moved: DVec3) -> Option<DVec3> {
    let far = |v: DVec3| v.with_y(0.0).length_squared();
    let mut best = None;
    for rise in [STEP / 3.0, STEP * 2.0 / 3.0, STEP] {
        let (up, _) = physics::sweep(t, body, DVec3::Y * rise);
        let raised = body.translate(up);
        let (across, _) = physics::sweep(t, raised, step);
        let (down, _) = physics::sweep(t, raised.translate(across), -up);
        if far(across) > far(best.unwrap_or(moved)) + 1e-9 {
            best = Some(up + across + down);
        }
    }
    best
}

/// What the brick just under `feet` is made of.
fn under(terrain: &Terrain, feet: DVec3) -> Option<Colour> {
    let hit = terrain.raycast_firm(feet, DVec3::NEG_Y, 12.0);
    hit.map(|(b, ..)| b.kind.colour)
}

/// What's under feet at `feet`, by what it's made of.
fn ground_at(terrain: &Terrain, feet: DVec3) -> Ground {
    use brickstead_common::colour as c;
    if crate::damp::puddle(terrain.seed(), feet) {
        return Ground::Wet;
    }
    match under(terrain, feet) {
        Some(c::TURF | c::TURF_DARK | c::TURF_PALE | c::TURF_DRY | c::SOIL) => Ground::Grass,
        Some(c::SAND | c::RED_SAND | c::ASH) => Ground::Sand,
        Some(c::SNOW) => Ground::Snow,
        Some(c::CARPET | c::CARPET_RED) => Ground::Carpet,
        Some(
            c::PLANKS
            | c::PLANKS_DARK
            | c::BARK
            | c::BARK_DARK
            | c::BIRCH
            | c::PALM_BARK
            | c::BROWN
            | c::REDDISH_BROWN,
        ) => Ground::Wood,
        _ => Ground::Brick,
    }
}

mod drift;
mod ride;
mod slide;
use drift::Drift;
#[cfg(test)]
mod tests;
