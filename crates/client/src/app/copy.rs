//! Copying in creative worlds: copy, cut and paste for vehicles and whatever
//! else is one thing, and the ready-made ones in the inventory.

use glam::{DVec3, IVec3};
use superbrick_common::craft::{Craft, around, ready};
use superbrick_common::orientation::Orientation;
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::ShapeRegistry;

use super::*;
use crate::build::REACH;
use crate::input::bindings::Act;
use crate::sound::Sound;

/// How far in front of the player something's set down that they aren't
/// pointing at a place for, and how much room it leaves them (units).
const AHEAD: f64 = 500.0;
const ROOM: f64 = 60.0;

/// Which quarter turn of `craft` has it face the way `ahead` does: its seat,
/// if it has one, else what was its front (-z).
fn facing(reg: &ShapeRegistry, craft: &Craft, ahead: DVec3) -> Orientation {
    let front = (craft.bricks.iter())
        .filter_map(|b| b.brick(reg))
        .find(|b| reg.get(b.kind.shape).is_some_and(|s| s.is_seat()))
        .map_or(IVec3::NEG_Z, |b| b.orient.apply(IVec3::NEG_Z))
        .as_dvec3();
    let along = |o: &Orientation| (o.quat() * front).dot(ahead);
    (0..4)
        .map(Orientation::yaw)
        .max_by(|a, b| along(a).total_cmp(&along(b)))
        .expect("four of them")
}

/// Where a `craft` faced along `ahead` goes for somebody whose eye is at
/// `eye`: where they point, `far` off, but not on top of them.
fn place(
    reg: &ShapeRegistry,
    craft: &Craft,
    (eye, dir): (DVec3, DVec3),
    far: Option<f64>,
) -> Option<Craft> {
    let ahead = dir.with_y(0.0).try_normalize().unwrap_or(DVec3::NEG_Z);
    let turned = craft.set_at(reg, DVec3::ZERO, facing(reg, craft, ahead))?;
    let bricks: Vec<_> = (turned.bricks.iter())
        .filter_map(|b| b.brick(reg))
        .collect();
    let b = around(reg, &bricks)?;
    let half = (b.max - b.min).as_dvec3() / 2.0;
    let near = half.x * ahead.x.abs() + half.z * ahead.z.abs() + ROOM;
    let aimed = eye + dir * far.unwrap_or(AHEAD);
    let out = (aimed - eye).with_y(0.0).length().max(near);
    let y = match far {
        Some(_) => aimed.y,
        None => eye.y - crate::camera::EYE,
    };
    turned.set_at(reg, (eye + ahead * out).with_y(y), Orientation::IDENTITY)
}

impl App {
    /// Whether this world has copying; says so if not.
    fn may_copy(&mut self) -> bool {
        let creative = !self.session.survival();
        if !creative {
            self.chat.push("only creative worlds have copying".into());
        }
        creative
    }

    /// Copy what's under the crosshair: a loose thing, or all that's joined
    /// to the brick there. `cut`, it's done away with too.
    pub(super) fn copy(&mut self, cut: bool) {
        if !self.may_copy() {
            return;
        }
        let loose = self.aimed_construct().map(|c| c.0);
        let (copy, paste) = (self.keys().name(Act::Copy), self.keys().name(Act::Paste));
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let say = match (loose, self.aimed_brick()) {
            (Some(id), _) => {
                self.copied = terrain.craft(id);
                if cut {
                    self.session.cut(id);
                }
                let n = self.copied.as_ref().map_or(0, |c| c.bricks.len());
                let done = if cut { "cut" } else { "copied" };
                format!("{done} {n} bricks: {paste} sets them down")
            }
            (None, Some(_)) if cut => {
                format!("only what's loose can be cut: copy this with {copy}")
            }
            (None, Some(b)) if b.flags.contains(BrickFlags::NATURAL) => {
                "that's the land: aim at something built".into()
            }
            (None, Some(b)) => match Craft::joined(terrain.registry(), terrain.world(), b) {
                Some(craft) => {
                    let n = craft.bricks.len();
                    self.copied = Some(craft);
                    format!("copied {n} bricks: {paste} sets them down, loose")
                }
                None => format!(
                    "too big to copy: more than {} bricks",
                    superbrick_common::craft::MAX_VEHICLE_BRICKS
                ),
            },
            (None, None) => "aim at a vehicle or something built to copy it".into(),
        };
        self.chat.push(say);
        self.tick();
    }

    /// Set down what was copied last where the player points.
    pub(super) fn paste(&mut self) {
        if !self.may_copy() {
            return;
        }
        let Some(craft) = &self.copied else {
            let key = self.keys().name(Act::Copy);
            self.chat.push(format!(
                "nothing's copied: aim at a vehicle and press {key}"
            ));
            return;
        };
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let (eye, dir) = self.aim();
        let world = terrain.raycast_firm(eye, dir, REACH).map(|h| h.2);
        let loose = terrain.raycast_constructs(eye, dir, REACH).map(|h| h.2);
        let far = [world, loose].into_iter().flatten().reduce(f64::min);
        if let Some(there) = place(terrain.registry(), craft, (eye, dir), far) {
            self.session.paste(there);
            self.audio.play(Sound::Place { size: 1.0 }, 1.0);
        }
    }

    /// Set down ready-made vehicle `k`, and have pasting set down more.
    pub(super) fn set_down_ready(&mut self, k: usize) {
        if !self.may_copy() {
            return;
        }
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let all = ready::vehicles(terrain.registry(), glam::I64Vec3::ZERO);
        let Some((name, bricks, cables, _)) = all.get(k) else {
            return;
        };
        self.copied = Some(Craft::new(bricks, cables));
        let (get_in, paste) = (self.keys().name(Act::Use), self.keys().name(Act::Paste));
        self.chat.push(format!(
            "a {name}: {} ({get_in} on its seat gets in, {paste} sets down another)",
            ready::HOW[k]
        ));
        self.paste();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whichever way one looks, it's set down in front of one, facing that
    /// way, and never where one stands.
    #[test]
    fn what_is_pasted_faces_away_and_leaves_room() {
        let reg = ShapeRegistry::builtin();
        let eye = DVec3::new(500.0, 1050.0, -300.0);
        for (name, bricks, cables, _) in ready::vehicles(&reg, glam::I64Vec3::ZERO) {
            let craft = Craft::new(&bricks, &cables);
            for k in 0..8 {
                let a = k as f64 * std::f64::consts::FRAC_PI_4 + 0.1;
                let ahead = DVec3::new(-a.sin(), 0.0, -a.cos());
                for (dir, far) in [
                    (ahead, None),
                    ((ahead - DVec3::Y * 4.0).normalize(), Some(51.0)),
                ] {
                    let there = place(&reg, &craft, (eye, dir), far).unwrap();
                    let (bricks, _) = there.sound(&reg).unwrap();
                    let b = around(&reg, &bricks).unwrap();
                    let (lo, hi) = (b.min.as_dvec3(), b.max.as_dvec3());
                    let gap = (lo - eye).max(eye - hi).with_y(0.0);
                    assert!(gap.max_element() > 20.0, "{name} {k}: {lo} {hi}");
                    let seat = (bricks.iter())
                        .find(|b| reg.get(b.kind.shape).unwrap().is_seat())
                        .unwrap();
                    let front = seat.orient.apply(IVec3::NEG_Z).as_dvec3();
                    assert!(front.dot(ahead) > 0.7, "{name} {k}");
                }
            }
        }
    }
}
