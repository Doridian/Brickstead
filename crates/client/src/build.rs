//! Building: what the player has selected and where a new brick goes.

use glam::{DVec3, I64Vec3};
use superbrick_common::colour::COLOURS;
use superbrick_common::connect;
use superbrick_common::lattice::UNITS_PER_STUD;
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::protocol::{EditOp, WireBrick};
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::{BrickKind, Colour, ConnectorKind, ShapeId, ShapeRegistry};
use superbrick_common::world::Brick;
use winit::keyboard::KeyCode;

use crate::terrain::Terrain;

/// How far the player can reach, in units (about 14 m).
pub const REACH: f64 = 400.0;

/// Shapes on the number keys, in pages that Tab switches between.
const PAGES: [[&str; 8]; 6] = [
    [
        "brick_2x4",
        "brick_2x2",
        "brick_1x2",
        "brick_1x1",
        "plate_2x4",
        "plate_2x2",
        "slope_2x2",
        "slope_1x2",
    ],
    [
        "brick_1x4",
        "brick_2x6",
        "seat_2x2",
        "plate_1x4",
        "plate_4x4",
        "slope_4x2",
        "slope_inverted_2x2",
        "slope_inverted_1x2",
    ],
    // Electricity: panels and batteries, lamps (in the lamp colour) and
    // wires (in copper) of any shape.
    [
        "solar_panel_2x2",
        "battery_1x1",
        "battery_2x2",
        "round_brick_1x1",
        "plate_1x2",
        "plate_1x4",
        "tile_1x2",
        "lamp_post",
    ],
    // Logic: light pipes, switches, sensors and gates.
    [
        "light_pipe_1x4",
        "light_pipe_1x2",
        "light_pipe_up",
        "switch_off",
        "daylight_sensor",
        "gate_and",
        "gate_or",
        "gate_not",
    ],
    // Cables (§5.4): connectors, and spools to string cables between them.
    [
        "wire_connector",
        "wire_spool",
        "fiber_holder",
        "fiber_spool",
        "plate_1x8",
        "light_pipe_1x8",
        "gate_xor",
        "relay",
    ],
    // Turning parts (§5.5): a motor, an axle, gears, a wheel, pulleys and
    // the belt that goes round them.
    [
        "motor",
        "axle_2",
        "gear_small",
        "gear_large",
        "wheel",
        "pulley_small",
        "pulley_large",
        "belt_spool",
    ],
];
const SLOTS: usize = PAGES[0].len();

/// What the hotbar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hud {
    pub selected: usize,
    pub colour: u16,
    /// How the selected shape is turned.
    pub orient: Orientation,
    /// Per slot: footprint in studs (x, z), whether it's a plate, and
    /// whether it's a slope (sloping down towards +Z).
    pub slots: [(u8, u8, bool, bool); SLOTS],
}

pub struct Builder {
    /// The shapes on the current page's keys.
    hotbar: Vec<ShapeId>,
    /// Every page, as last left (a pick replaces a slot's shape).
    pages: Vec<Vec<ShapeId>>,
    page: usize,
    selected: usize,
    colour: u16,
    /// How a placed piece is turned: R turns it about the vertical, V
    /// tips it over (§3.2).
    orient: Orientation,
}

/// A quarter turn about `axis` (by the right-hand rule).
pub fn quarter_turn(axis: Dir) -> Orientation {
    Orientation::nearest(glam::DQuat::from_axis_angle(
        axis.vec().as_dvec3(),
        std::f64::consts::FRAC_PI_2,
    ))
}

impl Builder {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let pages: Vec<Vec<ShapeId>> = PAGES
            .iter()
            .map(|page| {
                page.iter()
                    .map(|n| reg.by_name(n).expect("hotbar shapes are built in"))
                    .collect()
            })
            .collect();
        Self {
            hotbar: pages[0].clone(),
            pages,
            page: 0,
            selected: 0,
            colour: superbrick_common::colour::RED.0,
            orient: Orientation::IDENTITY,
        }
    }

    pub fn hud(&self, reg: &ShapeRegistry) -> Hud {
        let mut slots = [(0, 0, false, false); SLOTS];
        for (slot, &id) in slots.iter_mut().zip(&self.hotbar) {
            if let Some(shape) = reg.get(id) {
                let size = shape.bounds.size();
                let stud = UNITS_PER_STUD;
                *slot = (
                    (size.x / stud) as u8,
                    (size.z / stud) as u8,
                    size.y < superbrick_common::lattice::UNITS_PER_BRICK,
                    // Drawn as a slope when its studs don't cover it.
                    !shape.faces.is_empty()
                        && shape
                            .connectors
                            .iter()
                            .filter(|c| c.kind == superbrick_common::shape::ConnectorKind::Stud)
                            .count()
                            < (size.x / stud * size.z / stud) as usize,
                );
            }
        }
        Hud {
            selected: self.selected,
            colour: self.colour,
            orient: self.orient,
            slots,
        }
    }

    /// The current page's shapes and the colour: what the hotbar shows.
    pub fn showing(&self) -> (Vec<ShapeId>, u16) {
        (self.hotbar.clone(), self.colour)
    }

    /// Handle a key press; returns whether it was a building key.
    pub fn key(&mut self, code: KeyCode) -> bool {
        let slot = match code {
            KeyCode::Digit1 => 0,
            KeyCode::Digit2 => 1,
            KeyCode::Digit3 => 2,
            KeyCode::Digit4 => 3,
            KeyCode::Digit5 => 4,
            KeyCode::Digit6 => 5,
            KeyCode::Digit7 => 6,
            KeyCode::Digit8 => 7,
            KeyCode::KeyR => {
                self.orient = self.orient.then(Self::TURN);
                return true;
            }
            KeyCode::Tab => {
                self.pages[self.page] = std::mem::take(&mut self.hotbar);
                self.page = (self.page + 1) % self.pages.len();
                self.hotbar = self.pages[self.page].clone();
                return true;
            }
            KeyCode::KeyC | KeyCode::KeyX => {
                // C forwards through the palette, X back.
                let n = COLOURS.len() as u16;
                let step = if code == KeyCode::KeyC { 1 } else { n - 1 };
                self.colour = (self.colour + step) % n;
                if !superbrick_common::colour::is_buildable(superbrick_common::shape::Colour(
                    self.colour,
                )) {
                    self.colour = (self.colour + step) % n;
                }
                log::info!("colour: {}", COLOURS[self.colour as usize].name);
                return true;
            }
            _ => return false,
        };
        self.selected = slot.min(self.hotbar.len() - 1);
        true
    }

    /// Take the shape, colour and turn of the brick under the crosshair:
    /// its slot if the hotbar has the shape, else in place of the selected
    /// one. Returns whether there was a brick.
    pub fn pick(&mut self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> bool {
        let Some((brick, _, _)) = terrain.raycast(eye, dir, REACH) else {
            return false;
        };
        self.pick_brick(&brick);
        true
    }

    /// Take `brick`'s shape, colour and turn, as [`Self::pick`] does.
    pub fn pick_brick(&mut self, brick: &Brick) {
        match self.hotbar.iter().position(|&s| s == brick.kind.shape) {
            Some(slot) => self.selected = slot,
            None => self.hotbar[self.selected] = brick.kind.shape,
        }
        // An unlit lamp is still a lamp to build with.
        self.colour = if superbrick_common::colour::is_buildable(brick.kind.colour) {
            brick.kind.colour.0
        } else {
            superbrick_common::colour::LAMP.0
        };
        self.orient = brick.orient;
    }

    /// What R does: a quarter turn about the vertical.
    pub const TURN_AXIS: Dir = Dir::PosY;
    const TURN: Orientation = Orientation::yaw(1);

    /// Tip the piece a quarter turn about horizontal `axis` (V, about the
    /// axis along the view).
    pub fn tip(&mut self, axis: Dir) {
        self.orient = self.orient.then(quarter_turn(axis));
    }

    /// Put `shape` in the selected slot (from the inventory).
    pub fn set_shape(&mut self, shape: ShapeId) {
        self.hotbar[self.selected] = shape;
    }

    pub fn set_colour(&mut self, colour: u16) {
        self.colour = colour;
    }

    pub fn colour(&self) -> u16 {
        self.colour
    }

    /// The selected slot's shape.
    pub fn shape(&self) -> ShapeId {
        self.hotbar[self.selected]
    }

    /// Move the selection `steps` slots along, wrapping (the mouse wheel
    /// while the inventory is open).
    pub fn scroll(&mut self, steps: i32) {
        let n = self.hotbar.len() as i32;
        self.selected = (self.selected as i32 - steps).rem_euclid(n) as usize;
    }

    /// The edit for breaking the brick under the crosshair.
    pub fn break_target(&self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> Option<EditOp> {
        let (brick, _, _) = terrain.raycast(eye, dir, REACH)?;
        Some(EditOp::Remove(WireBrick::new(&brick)))
    }

    /// The brick the selection would place at the crosshair.
    pub fn place_brick(&self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> Option<Brick> {
        let (target, face, t) = terrain.raycast(eye, dir, REACH)?;
        let reg = terrain.registry();
        let shape = self.hotbar[self.selected];
        let orient = self.orient;
        let size = reg.get(shape)?.placed_bounds(orient).size().as_i64vec3();
        let hit = eye + dir * t;
        let mut brick = Brick {
            kind: BrickKind {
                shape,
                colour: Colour(self.colour),
            },
            pos: placement(hit, face, size, target.pos.y),
            orient,
            flags: BrickFlags::default(),
        };
        // Onto an axle end on that face (§5.5): put its own axle end there,
        // the nearest such end to the crosshair.
        let theirs = connect::connectors(reg, &target)
            .into_iter()
            .filter(|c| c.kind == ConnectorKind::Axle && c.dir == face);
        let mine: Vec<_> = connect::connectors(reg, &brick)
            .into_iter()
            .filter(|c| c.kind == ConnectorKind::Axle && c.dir.vec() == -face.vec())
            .collect();
        let best = theirs
            .flat_map(|t| mine.iter().map(move |m| (t, *m)))
            .min_by(|a, b| {
                let d = |c: &connect::WorldConnector| c.pos.as_dvec3().distance_squared(hit);
                d(&a.0).total_cmp(&d(&b.0))
            });
        if let Some((t, m)) = best {
            brick.pos += t.pos - m.pos;
        }
        Some(brick)
    }
}

/// The player's own edits, for undo and redo. Undoing sends the opposite
/// edit, which the server checks like any other: it fails if the world
/// has moved on (the brick was since built over, say).
#[derive(Default)]
pub struct History {
    done: Vec<EditOp>,
    undone: Vec<EditOp>,
}

impl History {
    /// Edits remembered.
    const MAX: usize = 256;

    /// Remember an edit just made; it ends any redoing.
    pub fn record(&mut self, op: EditOp) {
        self.done.push(op);
        if self.done.len() > Self::MAX {
            self.done.remove(0);
        }
        self.undone.clear();
    }

    /// The edit that undoes the last one.
    pub fn undo(&mut self) -> Option<EditOp> {
        let op = self.done.pop()?;
        self.undone.push(op);
        Some(opposite(op))
    }

    /// The last undone edit, again.
    pub fn redo(&mut self) -> Option<EditOp> {
        let op = self.undone.pop()?;
        self.done.push(op);
        Some(op)
    }
}

fn opposite(op: EditOp) -> EditOp {
    op.inverse()
}

/// Minimum corner for a brick of `size` placed against a face at `hit`:
/// flush with the face along its normal, centred on the hit point and
/// snapped to studs along x and z. Against a side face it shares the
/// bottom of the targeted brick (`target_y`), continuing its course.
pub fn placement(hit: DVec3, face: Dir, size: I64Vec3, target_y: i64) -> I64Vec3 {
    let n = face.vec();
    let axis = (0..3).find(|&a| n[a] != 0).expect("faces are axis-aligned");
    let mut min = I64Vec3::ZERO;
    for a in 0..3 {
        min[a] = if a == axis {
            let plane = hit[a].round() as i64;
            if n[a] > 0 { plane } else { plane - size[a] }
        } else if a == 1 {
            target_y
        } else {
            let grid = UNITS_PER_STUD as f64;
            ((hit[a] - size[a] as f64 / 2.0) / grid).round() as i64 * grid as i64
        };
    }
    min
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placed_on_top_sits_flush_and_on_studs() {
        // Hitting the top of something at y = 48, near x = 33, z = 71.
        let size = I64Vec3::new(20, 12, 40);
        let min = placement(DVec3::new(33.2, 48.0, 71.9), Dir::PosY, size, 36);
        assert_eq!(min, I64Vec3::new(20, 48, 50));
    }

    #[test]
    fn placed_against_a_side_or_underneath_sits_flush() {
        let size = I64Vec3::new(20, 12, 40);
        // Against a side: continues the targeted brick's course.
        let min = placement(DVec3::new(100.0, 13.0, 5.0), Dir::NegX, size, 8);
        assert_eq!((min.x, min.y), (80, 8));
        let min = placement(DVec3::new(5.0, 36.0, 5.0), Dir::NegY, size, 36);
        assert_eq!(min.y, 24);
    }

    fn brick_of(reg: &ShapeRegistry, name: &str, colour: Colour, yaw: u8) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour,
            },
            pos: I64Vec3::ZERO,
            orient: Orientation::yaw(yaw),
            flags: BrickFlags::default(),
        }
    }

    #[test]
    fn pick_selects_the_slot_that_has_the_shape() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        let slots = b.hotbar.clone();
        // brick_1x1 is the fourth slot of the first page.
        b.pick_brick(&brick_of(&reg, "brick_1x1", Colour(5), 1));
        assert_eq!(b.selected, 3);
        assert_eq!(b.hotbar, slots, "no slot changed");
        assert_eq!((b.colour, b.orient), (5, Orientation::yaw(1)));
    }

    #[test]
    fn pick_puts_a_new_shape_in_the_selected_slot() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        b.key(KeyCode::Digit3);
        b.pick_brick(&brick_of(
            &reg,
            "flower",
            superbrick_common::colour::LAMP_OFF,
            0,
        ));
        assert_eq!(b.selected, 2);
        assert_eq!(b.shape(), reg.by_name("flower").unwrap());
        // Picking an unlit lamp builds lit ones.
        assert_eq!(b.colour, superbrick_common::colour::LAMP.0);
        // The pick stays on its page.
        for _ in 0..PAGES.len() {
            b.key(KeyCode::Tab);
        }
        assert_eq!(b.shape(), reg.by_name("flower").unwrap());
    }

    #[test]
    fn scrolling_wraps_round_the_hotbar() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        b.scroll(1);
        assert_eq!(b.selected, SLOTS - 1);
        b.scroll(-2);
        assert_eq!(b.selected, 1);
    }

    #[test]
    fn undo_reverses_edits_and_redo_brings_them_back() {
        let reg = ShapeRegistry::builtin();
        let brick = |x| {
            WireBrick::new(&Brick {
                kind: BrickKind {
                    shape: reg.by_name("brick_1x1").unwrap(),
                    colour: Colour(2),
                },
                pos: I64Vec3::new(x, 0, 0),
                orient: Orientation::IDENTITY,
                flags: BrickFlags::default(),
            })
        };
        let mut h = History::default();
        h.record(EditOp::Place(brick(0)));
        h.record(EditOp::Remove(brick(10)));
        assert_eq!(h.undo(), Some(EditOp::Place(brick(10))));
        assert_eq!(h.undo(), Some(EditOp::Remove(brick(0))));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(EditOp::Place(brick(0))));
        // A new edit drops what was left to redo.
        h.record(EditOp::Place(brick(20)));
        assert_eq!(h.redo(), None);
        assert_eq!(h.undo(), Some(EditOp::Remove(brick(20))));
    }
}
