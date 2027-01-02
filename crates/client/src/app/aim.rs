//! Where the view is from, and what's under the crosshair.

use brickstead_common::cable::Cable;
use brickstead_common::orientation::Dir;
use brickstead_common::plumb::{self, Fixture, Says};
use brickstead_common::world::Brick;
use glam::DVec3;

use super::App;
use crate::build::REACH;
use crate::camera::Camera;
use crate::input::bindings::Act;
use crate::terrain::Terrain;

/// Where the view is from (F5 goes round them): the player's eye, behind
/// them, or in front looking back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    First,
    Behind,
    Front,
}

impl View {
    pub(super) fn next(self) -> Self {
        match self {
            View::First => View::Behind,
            View::Behind => View::Front,
            View::Front => View::First,
        }
    }
}

/// How far behind (or in front of) the eye an outside view is, on foot, and
/// driving at least and at most, by how many times what's driven reaches; how
/// far over the right shoulder and up it sits (so the
/// player's own head isn't in front of the crosshair); and how far short
/// of anything in the way it stops.
pub(super) const VIEW_BACK: f64 = 110.0;
pub(super) const VIEW_BACK_DRIVING: f64 = 260.0;
pub(super) const VIEW_BACK_MOST: f64 = 900.0;
pub(super) const VIEW_REACHES: f64 = 1.6;
pub(super) const VIEW_SHOULDER: f64 = 18.0;
pub(super) const VIEW_UP: f64 = 10.0;
pub(super) const VIEW_CLEAR: f64 = 6.0;

impl App {
    /// Where we look from: not up and down with every stud walked over.
    pub(super) fn eye(&self) -> DVec3 {
        self.camera.pos + DVec3::Y * self.fly.lag()
    }

    /// Where the view is drawn from: the eye, or out behind or in front of
    /// it (stopping short of anything in the way).
    pub(super) fn view_camera(&self) -> Camera {
        let eye = self.eye();
        let mut view = Camera {
            pos: eye,
            yaw: self.camera.yaw,
            pitch: self.camera.pitch,
            fov_y: self.camera.fov_y,
            roll: 0.0,
        };
        self.fly.gear.rifle.view(&mut view);
        self.fly.gear.blaster.view(&mut view);
        if self.fly.gear.rifle.aiming() {
            view.pos = self.camera.pos;
            return view;
        }
        if self.view == View::First {
            view.pos += self.fly.gear.swayed();
            view.roll = self.fly.gear.roll() + self.fly.lean();
            return view;
        }
        let back = self.session.riding().map_or(VIEW_BACK, |ride| {
            // (All of it in view, however big it is.)
            let reach = self.session.terrain().and_then(|t| t.reach_of(ride.id));
            (reach.unwrap_or(0.0) * VIEW_REACHES).clamp(VIEW_BACK_DRIVING, VIEW_BACK_MOST)
        });
        let forward = self.camera.forward().as_dvec3().normalize();
        let (s, c) = (self.camera.yaw as f64).sin_cos();
        let right = DVec3::new(c, 0.0, -s);
        let want = match self.view {
            View::Behind => eye - forward * back + right * VIEW_SHOULDER + DVec3::Y * VIEW_UP,
            _ => {
                view.yaw += std::f32::consts::PI;
                view.pitch = -view.pitch;
                eye + forward * back + DVec3::Y * VIEW_UP
            }
        };
        let (dir, far) = ((want - eye).normalize_or_zero(), want.distance(eye));
        let reach = self
            .session
            .terrain()
            .and_then(|t| t.raycast_firm(eye, dir, far))
            .map_or(far, |hit| (hit.2 - VIEW_CLEAR).max(0.0));
        view.pos = eye + dir * reach;
        view
    }

    /// The ray aiming starts along: from the eye, towards what's under the
    /// crosshair (seen from behind, that's along the view's line, which
    /// doesn't start at the eye).
    pub(super) fn aim(&self) -> (DVec3, DVec3) {
        let eye = self.eye();
        let forward = self.camera.forward().as_dvec3().normalize();
        if self.view != View::Behind {
            return (eye, forward);
        }
        let from = self.view_camera().pos;
        let far = REACH + from.distance(eye);
        let hit = self.session.terrain().and_then(|t| {
            let world = t.raycast(from, forward, far).map(|h| h.2);
            let loose = t.raycast_constructs(from, forward, far).map(|h| h.2);
            [world, loose].into_iter().flatten().reduce(f64::min)
        });
        let target = from + forward * hit.unwrap_or(far);
        (eye, (target - eye).try_normalize().unwrap_or(forward))
    }

    /// The horizontal axis along the view, which V tips pieces over
    /// about (sideways, so its arc faces the viewer).
    pub(super) fn tip_axis(&self) -> Dir {
        let f = self.camera.forward();
        if f.x.abs() >= f.z.abs() {
            if f.x > 0.0 { Dir::PosX } else { Dir::NegX }
        } else if f.z > 0.0 {
            Dir::PosZ
        } else {
            Dir::NegZ
        }
    }

    /// Whether `brick` would overlap the walking player.
    pub(super) fn inside_player(&self, terrain: &Terrain, brick: &Brick) -> bool {
        let Some(body) = self.fly.body(&self.camera) else {
            return false;
        };
        let reg = terrain.registry();
        reg.get(brick.kind.shape).is_some_and(|s| {
            !s.is_soft()
                && s.placed_boxes(brick.orient)
                    .any(|b| body.intersects(b.to_world(brick.pos)))
        })
    }

    /// The construct under the crosshair, if one is nearer than the world:
    /// its id and the brick aimed at (as the construct was spawned).
    pub(super) fn aimed_construct(&self) -> Option<(u32, Brick)> {
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let world = terrain.raycast(eye, dir, REACH).map_or(REACH, |h| h.2);
        let (id, brick, _) = terrain.raycast_constructs(eye, dir, world)?;
        Some((id, brick))
    }

    /// The rope under the crosshair that a construct's tied up with, if
    /// nothing's nearer: the construct's id and the rope.
    pub(super) fn aimed_mooring(&self) -> Option<(u32, Cable)> {
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let near = terrain.raycast(eye, dir, REACH).map_or(REACH, |h| h.2);
        let near = terrain
            .raycast_constructs(eye, dir, near)
            .map_or(near, |h| h.2);
        let (id, rope, _) = terrain.raycast_moorings(eye, dir, near)?;
        Some((id, rope))
    }

    /// The brick at the crosshair, if there's one within reach.
    pub(super) fn aimed_brick(&self) -> Option<Brick> {
        let (eye, dir) = self.aim();
        Some(self.session.terrain()?.raycast(eye, dir, REACH)?.0)
    }

    /// The brick at the crosshair with settings to change (a key sensor or
    /// a motor).
    pub(super) fn aimed_configurable(&self) -> Option<Brick> {
        let reg = self.session.terrain()?.registry();
        self.aimed_brick()
            .filter(|b| brickstead_common::power::configurable(reg, b.kind.shape))
    }

    /// The switch at the crosshair, if that's what it is.
    pub(super) fn aimed_switch(&self) -> Option<Brick> {
        let reg = self.session.terrain()?.registry();
        self.aimed_brick()
            .filter(|b| brickstead_common::power::toggled(reg, b.kind.shape).is_some())
            .filter(|b| brickstead_common::circuit::within_grasp(reg, b, self.aim().0))
    }

    /// What to write over the pump, valve or tank at the crosshair: what
    /// it's up to, and what using it does.
    pub(super) fn plumbing_label(&self) -> Option<(DVec3, String)> {
        if !self.session.is_playing() {
            return None;
        }
        let terrain = self.session.terrain()?;
        let brick = self.aimed_brick()?;
        let shape = terrain.registry().get(brick.kind.shape)?;
        let look = terrain.look(brick.pos);
        let key = self.keys().name(Act::Use);
        let text = match plumb::fixture(&shape.name)? {
            Fixture::Pump { .. } => match Says::of(look).text() {
                "" => format!("{key}: pump the other way"),
                says => format!("{says} ({key}: the other way)"),
            },
            Fixture::Valve { open: true } => format!("open ({key}: shut it)"),
            Fixture::Valve { open: false } => format!("shut ({key}: open it)"),
            Fixture::Tank(_) => match look.0 * 100 / plumb::LEVELS {
                0 if look.0 > 0 => "nearly empty".into(),
                0 => "empty".into(),
                n => format!("{n}% full"),
            },
            _ => return None,
        };
        let b = shape.placed_bounds(brick.orient);
        let over = DVec3::new(
            0.5 * b.max.x as f64,
            b.max.y as f64 + 8.0,
            0.5 * b.max.z as f64,
        );
        Some((brick.pos.as_dvec3() + over, text))
    }

    /// The bed at the crosshair, one that stands in the world.
    pub(super) fn aimed_bed(&self) -> Option<Brick> {
        let reg = self.session.terrain()?.registry();
        self.aimed_brick()
            .filter(|b| reg.get(b.kind.shape).is_some_and(|s| s.is_bed()))
    }

    /// The seat at the crosshair: of the construct given, or in the world.
    pub(super) fn aimed_seat(&self) -> Option<(Option<u32>, Brick)> {
        let reg = self.session.terrain()?.registry();
        let (id, brick) = match self.aimed_construct() {
            Some((id, brick)) => (Some(id), brick),
            None => (None, self.aimed_brick()?),
        };
        let seat = reg.get(brick.kind.shape).is_some_and(|s| s.is_seat());
        seat.then_some((id, brick))
    }

    /// The animal under the crosshair, if it's near enough and nothing's in
    /// the way.
    pub(super) fn look_at_animal(&self) -> Option<brickstead_common::fauna::Who> {
        if self.animals.is_empty() || !self.session.is_playing() {
            return None;
        }
        let terrain = self.session.terrain()?;
        let (eye, dir) = self.aim();
        let far = brickstead_common::fauna::REACH;
        let within = terrain.raycast(eye, dir, far).map_or(far, |h| h.2);
        self.animals.aimed(eye, dir, within)
    }
}
