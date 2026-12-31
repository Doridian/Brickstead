//! The rifle in hand. Only the magazines stay with the pieces when put away.
//! Where a shot ends and what it does come back from the server.

mod model;
mod pose;
#[cfg(test)]
mod tests;

use brickstead_common::protocol::{RELOAD, RELOAD_EMPTY, ROUNDS as FULL, RifleSkin};
use glam::{DQuat, DVec3, Vec2};

use super::{Gear, Tool, smooth};
use crate::camera::Camera;
use crate::input::bindings::Act;
use crate::sound::Sound;
use crate::ui::{self, UiRect};

pub(super) use model::{PARTS, parts};
pub(crate) use pose::{Pose, carried};

pub(crate) fn brand(skin: RifleSkin) -> &'static str {
    match skin {
        RifleSkin::Superbrick => "SUPERBRICK ARMS",
        RifleSkin::BrickedUp => "BRICKED UP ARMS",
    }
}

const BETWEEN: f64 = 60.0 / 700.0;
const OUT: f64 = 0.44;
const IN: f64 = 1.58;
const PULL: f64 = 2.12;

pub(crate) struct Rifle {
    pub(super) skin: RifleSkin,
    rounds: [u8; 2],
    auto: bool,
    selector: f64,
    reload: Option<f64>,
    wait: f64,
    dry: bool,
    flash: bool,
    pending: bool,
    lift: f64,
    power: f64,
    high: bool,
    recoil: f64,
    since: f64,
    seed: u64,
    pub shots: Vec<DVec3>,
}

impl Default for Rifle {
    fn default() -> Self {
        Self {
            skin: RifleSkin::Superbrick,
            rounds: [FULL; 2],
            auto: false,
            selector: 0.0,
            reload: None,
            wait: 0.0,
            dry: false,
            flash: false,
            pending: false,
            lift: 0.0,
            power: 2.0,
            high: false,
            recoil: 0.0,
            since: 1.0,
            seed: 127,
            shots: Vec::new(),
        }
    }
}

impl Rifle {
    pub(super) fn reset(&mut self) {
        self.shots.clear();
        *self = Self {
            rounds: self.rounds,
            skin: self.skin,
            seed: self.seed,
            shots: std::mem::take(&mut self.shots),
            ..Self::default()
        };
    }

    pub fn empty(&mut self, skin: RifleSkin) {
        self.rounds[skin as usize] = 0;
    }

    fn left(&self) -> u8 {
        self.rounds[self.skin as usize]
    }

    pub fn aiming(&self) -> bool {
        self.lift > 0.0
    }

    pub fn reloading(&self) -> bool {
        self.reload.is_some()
    }

    pub fn zoom(&self) -> f32 {
        (1.0 + smooth(self.lift) * (self.power - 1.0)) as f32
    }

    pub fn magnify(&mut self, by: f32) {
        if by != 0.0 {
            self.high = by > 0.0;
        }
    }

    pub fn view(&self, view: &mut Camera) {
        if !self.aiming() && self.recoil == 0. {
            return;
        }
        view.fov_y = 2.0 * ((view.fov_y * 0.5).tan() / self.zoom()).atan();
        view.pitch = (view.pitch + self.recoil as f32).min(std::f32::consts::FRAC_PI_2 - 0.001);
    }

    fn spread(&mut self, camera: &Camera) -> DVec3 {
        self.seed = brickstead_worldgen::noise::mix(self.seed);
        let angle = self.seed as u32 as f64 * (std::f64::consts::TAU / 4294967296.0);
        let radius = ((self.seed >> 32) as f64 / 4294967296.0).sqrt();
        let wide = radius * (0.012 - 0.01145 * smooth(self.lift));
        let (x, y) = angle.sin_cos();
        let aim = DQuat::from_rotation_y(camera.yaw as f64)
            * DQuat::from_rotation_x((camera.pitch as f64 + self.recoil).min(1.56979));
        aim * DVec3::new(x * wide, y * wide, -1.0).normalize()
    }

    fn loading(&mut self, dt: f64, sounds: &mut Vec<(Sound, f32)>) {
        let Some(time) = self.reload else { return };
        let empty = self.left() == 0;
        for (at, sound) in [
            (OUT, Sound::MagOut),
            (IN, Sound::MagIn),
            (PULL, Sound::RifleBolt),
        ] {
            if (at != PULL || empty) && time < at && time + dt >= at {
                sounds.push((sound, 1.0));
            }
        }
        let duration = if empty { RELOAD_EMPTY } else { RELOAD };
        self.reload = (time + dt + 1e-8 < duration).then_some(time + dt);
        if self.reload.is_none() {
            self.rounds[self.skin as usize] = FULL;
            self.dry = false;
        }
    }

    fn settle(&mut self, dt: f64) {
        self.recoil *= (-dt * 13.0).exp();
        self.since += dt;
        self.wait -= dt;
    }
}

impl Gear {
    pub fn rifle_action(&mut self, act: Act) -> bool {
        if !matches!(self.held, Some(Tool::Rifle(_))) {
            return false;
        }
        let r = &mut self.rifle;
        match act {
            Act::Turn => {
                if r.left() < FULL && !r.reloading() {
                    r.reload = Some(0.0);
                    r.pending = false;
                    r.lift = 0.0;
                }
            }
            Act::Tip => {
                r.auto = !r.auto;
                self.sounds.push((Sound::Selector, 1.0));
            }
            _ => return false,
        }
        true
    }

    pub fn step_rifle(&mut self, camera: &Camera, sprint: bool, dt: f64) {
        if !matches!(self.held, Some(Tool::Rifle(_))) {
            return;
        }
        let r = &mut self.rifle;
        r.flash = false;
        let pressed = std::mem::take(&mut self.pressed[1]);
        let aim = self.right && !sprint && !r.reloading();
        r.lift = (r.lift + if aim { dt } else { -dt } / 0.19).clamp(0.0, 1.0);
        r.power = (r.power + if r.high { dt } else { -dt } * 14.0).clamp(2.0, 4.0);
        r.selector = (r.selector + if r.auto { dt } else { -dt } * 8.0).clamp(0.0, 1.0);
        if !self.left || pressed {
            r.dry = false
        }
        if r.reloading() {
            r.loading(dt, &mut self.sounds);
            r.settle(dt);
            return;
        }
        // A long frame can contain several shots. Let each kick settle for
        // just the part of the frame after it.
        let mut remaining = dt;
        r.pending |= pressed;
        let mut fires = r.pending || self.left && r.auto;
        while fires && r.wait < remaining - 1e-9 {
            r.pending = false;
            let until = r.wait.max(0.0);
            r.settle(until);
            remaining -= until;
            if r.left() == 0 {
                if !r.dry {
                    self.sounds.push((Sound::RifleDry, 1.0));
                }
                r.dry = true;
                break;
            }
            let dir = r.spread(camera);
            r.shots.push(dir);
            self.sounds.push((Sound::RifleShot, 1.0));
            r.rounds[r.skin as usize] -= 1;
            r.recoil += 0.014 - 0.009 * smooth(r.lift);
            r.since = 0.0;
            r.flash = true;
            r.wait = BETWEEN;
            fires = self.left && r.auto;
        }
        r.settle(remaining);
    }

    pub fn rifle_hud(&self, size: Vec2, out: &mut Vec<UiRect>) {
        if !matches!(self.held, Some(Tool::Rifle(_))) {
            return;
        }
        let r = &self.rifle;
        let px = (size.y / 380.0).round().clamp(1.0, 3.0);
        let mode = if r.auto { "GIGGLE" } else { "SEMI" };
        let info = if r.reloading() {
            "  RELOAD"
        } else if r.aiming() {
            if r.high { "  4x" } else { "  2x" }
        } else {
            ""
        };
        let label = format!("{:02}/{FULL}  {mode}{info}", r.left());
        let panel = Vec2::new(ui::text_width(&label, px) + 10.0 * px, 16.0 * px);
        let at = (size - panel - Vec2::new(8., 42.) * px).floor();
        out.push(UiRect::srgb(at, panel, [0.04, 0.05, 0.07], 0.76));
        let ink = if r.left() < 6 {
            ui::bar::BAD
        } else {
            ui::bar::PLAIN
        };
        ui::plain_text(out, at + Vec2::new(5., 3.) * px, &label, px, ink);
        self.rifle_dot(size, out);
    }

    /// A few screen pixels, whatever the magnification.
    pub fn rifle_dot(&self, size: Vec2, out: &mut Vec<UiRect>) {
        if self.rifle.lift < 0.99 {
            return;
        }
        let middle = size * 0.5;
        let px = (size.y / 360.).round().max(1.);
        for (width, alpha) in [(7., 0.12), (5., 0.3), (2., 1.)] {
            let side = Vec2::splat(width * px);
            out.push(UiRect::srgb(
                middle - side * 0.5,
                side,
                [1., 0.045, 0.015],
                alpha,
            ));
        }
    }
}
