//! Free-flying camera and its keyboard/mouse controller.
//!
//! The camera position is kept in `f64` lattice units, so it stays exact far
//! from the origin. Rendering never sees it directly: matrices are built for a
//! camera at the origin, and geometry is offset relative to the camera (§4 of
//! the design doc).

use std::f32::consts::FRAC_PI_2;

use glam::camera::rh::{proj::directx, view};
use glam::{DVec3, Mat4, Vec3};
use superbrick_common::lattice::UNITS_PER_STUD;
use winit::event::{ElementState, MouseScrollDelta};
use winit::keyboard::KeyCode;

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
}

impl Camera {
    pub fn new(pos: DVec3) -> Self {
        Self {
            pos,
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 70f32.to_radians(),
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
        let view = view::look_to_mat4(Vec3::ZERO, self.forward(), Vec3::Y);
        let proj = directx::perspective_infinite_reverse(self.fov_y, aspect, NEAR);
        proj * view
    }
}

/// Fly speed bounds, in studs per second.
const MIN_SPEED: f32 = 2.0;
const MAX_SPEED: f32 = 2000.0;
/// Radians per pixel of mouse motion.
const MOUSE_SENSITIVITY: f32 = 0.0025;

/// Spectator-style flying: WASD moves in the look direction projected onto
/// the horizontal plane, Space and Shift move straight up and down, Control
/// sprints and the scroll wheel changes the base speed.
pub struct FlyController {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    sprint: bool,
    /// Base speed, in studs per second.
    speed: f32,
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
            speed: 30.0,
        }
    }
}

impl FlyController {
    /// Returns whether the key is one the controller handles.
    pub fn key(&mut self, code: KeyCode, state: ElementState) -> bool {
        let pressed = state.is_pressed();
        let slot = match code {
            KeyCode::KeyW => &mut self.forward,
            KeyCode::KeyS => &mut self.back,
            KeyCode::KeyA => &mut self.left,
            KeyCode::KeyD => &mut self.right,
            KeyCode::Space => &mut self.up,
            KeyCode::ShiftLeft | KeyCode::ShiftRight => &mut self.down,
            KeyCode::ControlLeft | KeyCode::ControlRight => &mut self.sprint,
            _ => return false,
        };
        *slot = pressed;
        true
    }

    /// Releases every key, e.g. when the window loses focus and key-up
    /// events would otherwise be missed.
    pub fn release_all(&mut self) {
        *self = Self {
            speed: self.speed,
            ..Self::default()
        };
    }

    pub fn mouse_motion(&self, camera: &mut Camera, dx: f64, dy: f64) {
        camera.yaw -= dx as f32 * MOUSE_SENSITIVITY;
        camera.yaw = camera.yaw.rem_euclid(std::f32::consts::TAU);
        camera.pitch -= dy as f32 * MOUSE_SENSITIVITY;
        camera.pitch = camera.pitch.clamp(-FRAC_PI_2 + 0.001, FRAC_PI_2 - 0.001);
    }

    pub fn scroll(&mut self, delta: MouseScrollDelta) {
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 50.0,
        };
        self.speed = (self.speed * 1.2f32.powf(steps)).clamp(MIN_SPEED, MAX_SPEED);
    }

    pub fn update(&self, camera: &mut Camera, dt: f32) {
        let axis = |pos: bool, neg: bool| pos as i32 as f32 - neg as i32 as f32;
        let (sy, cy) = camera.yaw.sin_cos();
        let ahead = Vec3::new(-sy, 0.0, -cy);
        let right = Vec3::new(cy, 0.0, -sy);
        let dir = ahead * axis(self.forward, self.back)
            + right * axis(self.right, self.left)
            + Vec3::Y * axis(self.up, self.down);
        let Some(dir) = dir.try_normalize() else {
            return;
        };
        let speed = self.speed * if self.sprint { 5.0 } else { 1.0 } * UNITS_PER_STUD as f32;
        camera.pos += (dir * speed * dt).as_dvec3();
    }
}
