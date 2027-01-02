//! What packs have that's held and fires (docs/packs.md): how it's carried
//! and aimed, when it goes off, and how hot it gets. Where its bolts end
//! comes back from the server.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;

use brickstead_common::pack::{Grips, Heat, Heats, Held, Sounds};
use brickstead_common::protocol::Holding;
use glam::{DQuat, DVec3, Vec2};

use super::show::{NEARER, arm, placed};
use super::{Gear, Tool, smooth};
use crate::camera::Camera;
use crate::renderer::Placed;
use crate::ui::{self, UiRect};

/// Seconds to bring it up to the eye.
const LIFTS: f64 = 0.16;

#[derive(Default)]
pub(crate) struct Blaster {
    /// What's in hand, if that's one.
    held: Option<(u8, Arc<Held>)>,
    /// How hot each is that's been fired, in hand or not.
    heats: HashMap<u8, (Heats, Heat)>,
    /// How far up it is, 0 to 1.
    lift: f64,
    wait: f64,
    /// Pressed, and not fired for that yet.
    pending: bool,
    recoil: f64,
    since: f64,
    seed: u64,
    /// Fired since last asked: which way.
    pub shots: Vec<DVec3>,
    /// It's just got too hot.
    pub steams: bool,
}

/// Where it is, and the hands on it.
pub(crate) struct Pose {
    at: DVec3,
    turn: DQuat,
    grips: Grips,
}

impl Pose {
    /// Held by its grip at `palm`.
    fn by(grips: Grips, palm: DVec3, turn: DQuat) -> Self {
        let off = turn * (Grips::at(grips.grip) * grips.scale as f64);
        Self {
            at: palm - off,
            turn,
            grips,
        }
    }

    /// Looked along, its sight at `eye`.
    fn aimed(grips: Grips, eye: DVec3, turn: DQuat) -> Self {
        let off = turn * (Grips::at(grips.sight) * grips.scale as f64);
        Self {
            at: eye - off,
            turn,
            grips,
        }
    }

    fn point(&self, p: [f32; 3]) -> DVec3 {
        self.at + self.turn * (Grips::at(p) * self.grips.scale as f64)
    }

    pub fn muzzle(&self) -> DVec3 {
        self.point(self.grips.muzzle)
    }

    /// Where the right (0) or the left palm is, if it's on it.
    pub fn hand(&self, k: usize) -> Option<DVec3> {
        let grip = if k == 0 {
            Some(self.grips.grip)
        } else {
            self.grips.fore
        };
        grip.map(|g| self.point(g))
    }

    /// Its model being the so manieth part.
    pub fn draw(&self, part: usize) -> Placed {
        placed(part, self.at, self.turn, self.grips.scale as f64)
    }
}

/// As others see it, held by somebody with their eye there.
pub(crate) fn carried(
    holding: Holding,
    grips: Option<Grips>,
    eye: DVec3,
    (yaw, pitch): (f64, f64),
) -> Option<Pose> {
    let (Holding::Given { aiming, .. }, Some(mut grips)) = (holding, grips) else {
        return None;
    };
    grips.scale *= 0.85;
    let look = super::light::looks(yaw, pitch.clamp(-1.3, 1.3));
    if aiming {
        return Some(Pose::aimed(
            grips,
            eye + look * DVec3::new(0.0, -1.0, -15.0),
            look,
        ));
    }
    // (With one hand it's held out before the shoulder; with both, close.)
    let palm = match grips.fore {
        Some(_) => DVec3::new(3.0, -14.0, -9.0),
        None => DVec3::new(7.5, -13.0, -15.5),
    };
    Some(Pose::by(grips, eye + look * palm, look))
}

impl Blaster {
    /// This is what there is now with the number `thing`.
    pub fn take(&mut self, thing: Option<(u8, Arc<Held>)>) {
        self.held = thing;
        self.reset();
    }

    pub(super) fn reset(&mut self) {
        (self.lift, self.recoil, self.pending) = (0.0, 0.0, false);
        self.since = 1.0;
    }

    pub fn aiming(&self) -> bool {
        self.lift > 0.0
    }

    /// The server says `thing` is too hot, whatever we counted.
    pub fn spent(&mut self, thing: u8) {
        if let Some((by, heat)) = self.heats.get_mut(&thing) {
            (heat.hot, heat.spent) = (heat.hot.max(0.5 + 0.5 * by.again), true);
        }
    }

    /// The packs are others.
    pub fn forget(&mut self) {
        self.heats.clear();
        self.take(None);
    }

    /// The thing in hand, and the sound of it going off.
    pub fn held(&self) -> Option<&(u8, Arc<Held>)> {
        self.held.as_ref()
    }

    /// What's heard as it gets too hot.
    pub fn steam(&self) -> Option<&Sounds> {
        let heat = self.held.as_ref()?.1.fires.as_ref()?.heat.as_ref();
        heat?.sound.as_ref()
    }

    /// The kick.
    pub fn view(&self, view: &mut Camera) {
        if self.recoil > 0.0 {
            let most = std::f32::consts::FRAC_PI_2 - 0.001;
            view.pitch = (view.pitch + self.recoil as f32).min(most);
        }
    }

    fn spread(&mut self, camera: &Camera, wide: (f32, f32)) -> DVec3 {
        self.seed = brickstead_worldgen::noise::mix(self.seed ^ 0x9e37_79b9);
        let angle = self.seed as u32 as f64 * (TAU / 4_294_967_296.0);
        let radius = ((self.seed >> 32) as f64 / 4_294_967_296.0).sqrt();
        let aim = smooth(self.lift);
        let wide = radius * (wide.0 as f64 * (1.0 - aim) + wide.1 as f64 * aim);
        let (x, y) = angle.sin_cos();
        let up = (camera.pitch as f64 + self.recoil).min(1.569);
        super::light::looks(camera.yaw as f64, up)
            * DVec3::new(x * wide, y * wide, -1.0).normalize()
    }

    /// `dt` seconds on, the trigger pressed just now, or held down.
    fn step(&mut self, camera: &Camera, (aims, pressed, down): (bool, bool, bool), dt: f64) {
        self.heats
            .values_mut()
            .for_each(|(by, h)| h.cool(by, dt as f32));
        self.heats.retain(|_, (_, h)| h.hot > 0.0);
        self.since += dt;
        self.recoil *= (-dt * 9.0).exp();
        let Some((thing, held)) = self.held.clone() else {
            return;
        };
        let change = if aims { dt } else { -dt } / LIFTS;
        self.lift = (self.lift + change).clamp(0.0, 1.0);
        let Some(f) = &held.fires else { return };
        // A long frame has several shots in it, if it goes on by itself; and
        // one pressed a little too early isn't lost.
        self.pending |= pressed;
        let between = 1.0 / f.pace as f64;
        self.wait -= dt;
        while self.wait <= 0.0 && (self.pending || down && f.auto) {
            self.pending = false;
            if let Some(by) = &f.heat {
                let (_, heat) =
                    (self.heats.entry(thing)).or_insert_with(|| (by.clone(), Heat::default()));
                if !heat.fire(by, 1.0) {
                    break;
                }
                self.steams |= heat.spent;
            }
            let dir = self.spread(camera, (f.spread, f.aimed));
            self.shots.push(dir);
            self.recoil += f.kick as f64;
            self.since = 0.0;
            self.wait += between;
        }
        self.wait = self.wait.max(0.0);
    }

    /// In the player's own hands.
    fn pose(&self, view: &Camera, look: DQuat, breath: f64) -> Option<Pose> {
        let grips = self.held.as_ref()?.1.grips;
        let aim = smooth(self.lift);
        let kick = (-self.since * 16.0).exp();
        let palm = match grips.fore {
            Some(_) => DVec3::new(8.0, -13.0 + breath, -18.0),
            None => DVec3::new(8.0, -11.0 + breath, -21.0),
        };
        let turn = look
            * DQuat::from_rotation_y(0.16 * (1.0 - aim))
            * DQuat::from_rotation_x((0.03 + 0.14 * kick) * (1.0 - 0.7 * aim));
        let back = look * DVec3::Z * (kick * (2.2 - 1.2 * aim));
        let hip = Pose::by(grips, view.pos + look * palm, turn);
        let up = Pose::aimed(grips, view.pos + look * DVec3::new(0.0, -0.8, -16.0), turn);
        Some(Pose {
            at: hip.at.lerp(up.at, aim) + back,
            ..hip
        })
    }

    /// Where bolts leave it, seen from `view`.
    pub fn muzzle(&self, view: &Camera) -> Option<DVec3> {
        let look = super::light::looks(view.yaw as f64, view.pitch as f64);
        let at = self.pose(view, look, 0.0)?.muzzle();
        // (It's drawn nearer the eye, and as much smaller.)
        Some(view.pos + (at - view.pos) * NEARER)
    }

    /// It and the hands on it, as their player sees them. Its model is part
    /// `first` and on, by its number.
    pub(super) fn shown(
        &self,
        view: &Camera,
        first: usize,
        look: DQuat,
        breath: f64,
    ) -> Vec<Placed> {
        let (Some((thing, _)), Some(pose)) = (&self.held, self.pose(view, look, breath)) else {
            return Vec::new();
        };
        let mut out = vec![pose.draw(first + 2 * *thing as usize)];
        for k in 0..2 {
            if let Some(hand) = pose.hand(k) {
                let (part, (at, turn)) = arm(k, view.pos, look, hand);
                out.push(placed(part, at, turn, 1.0));
            }
        }
        for (_, at, scale, _) in &mut out {
            *at = view.pos + (*at - view.pos) * NEARER;
            *scale *= NEARER as f32;
        }
        out
    }
}

impl Gear {
    pub fn step_blaster(&mut self, camera: &Camera, sprint: bool, dt: f64) {
        let holds = matches!(self.held, Some(Tool::Given(_)));
        let pressed = holds && std::mem::take(&mut self.pressed[1]);
        let trigger = (holds && self.right && !sprint, pressed, holds && self.left);
        self.blaster.step(camera, trigger, dt);
    }

    /// How hot what's in hand is, if it gets hot.
    pub fn blaster_hud(&self, size: Vec2, out: &mut Vec<UiRect>) {
        let Some((thing, held)) = &self.blaster.held else {
            return;
        };
        if !matches!(self.held, Some(Tool::Given(_)))
            || held.fires.as_ref().is_none_or(|f| f.heat.is_none())
        {
            return;
        }
        let heat = self
            .blaster
            .heats
            .get(thing)
            .map_or(Heat::default(), |h| h.1);
        let px = (size.y / 380.0).round().clamp(1.0, 3.0);
        let label = if heat.spent { "TOO HOT" } else { "HEAT" };
        let wide = 44.0 * px;
        let panel = Vec2::new(wide + ui::text_width("TOO HOT", px) + 15.0 * px, 16.0 * px);
        let at = (size - panel - Vec2::new(8.0, 42.0) * px).floor();
        out.push(UiRect::srgb(at, panel, [0.04, 0.05, 0.07], 0.76));
        let ink = match heat.spent || heat.hot > 0.8 {
            true => ui::bar::BAD,
            false => ui::bar::PLAIN,
        };
        ui::plain_text(out, at + Vec2::new(5.0, 3.0) * px, label, px, ink);
        let bar = at + Vec2::new(panel.x - wide - 5.0 * px, 6.0 * px);
        let (back, full) = (Vec2::new(wide, 4.0 * px), heat.hot.clamp(0.0, 1.0));
        out.push(UiRect::srgb(bar, back, [0.25, 0.27, 0.3], 0.9));
        out.push(UiRect::srgb(bar, back * Vec2::new(full, 1.0), ink, 1.0));
    }
}

#[cfg(test)]
mod tests;
