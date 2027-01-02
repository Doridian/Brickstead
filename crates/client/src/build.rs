//! Building: what the player has selected and where a new brick goes.

use brickstead_common::colour::COLOURS;
use brickstead_common::connect;
use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::plumb::{PUMPS, VALVES};
use brickstead_common::protocol::{EditOp, Hotbar, WireBrick};
use brickstead_common::rail::{self, POINTS};
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{
    BrickKind, BrickShape, Colour, ConnectorKind, DOORS, ShapeId, ShapeRegistry, TORCH,
    TORCH_ON_WALL,
};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3};

use crate::input::bindings::Act;

use crate::terrain::Terrain;
use crate::tools::Tool;

/// How far the player can reach, in units (about 14 m).
pub use brickstead_common::protocol::REACH;

/// Shapes on the number keys, in pages (`Act::NextPage`), each
/// slot in its own colour to begin with.
const PAGES: [[(&str, Colour); 8]; 10] = {
    use brickstead_common::colour::*;
    [
        [
            ("brick_2x4", RED),
            ("brick_2x2", BLUE),
            ("brick_1x2", YELLOW),
            ("brick_1x1", WHITE),
            ("plate_2x4", GREEN),
            ("plate_2x2", TAN),
            ("slope_2x2", DARK_RED),
            ("slope_1x2", DARK_GREY),
        ],
        [
            ("brick_1x4", LIGHT_GREY),
            ("brick_2x6", REDDISH_BROWN),
            ("seat_2x2", BLACK),
            ("plate_1x4", ORANGE),
            ("plate_4x4", DARK_GREEN),
            ("slope_4x2", DARK_BLUE),
            ("slope_inverted_2x2", SAND_GREEN),
            ("slope_inverted_1x2", DARK_TAN),
        ],
        // Electricity: panels and batteries, a lamp (in the lamp colour)
        // and bricks of any shape in copper, which carry power.
        [
            ("solar_panel_2x2", DARK_BLUE),
            ("battery_1x1", DARK_GREY),
            ("battery_2x2", DARK_GREY),
            ("round_brick_1x1", LAMP),
            ("plate_1x2", COPPER),
            ("plate_1x4", COPPER),
            ("brick_1x4", COPPER),
            ("lamp_post", DARK_GREY),
        ],
        // Logic: light pipes (between the studs), a key sensor, switches,
        // sensors and gates.
        [
            ("pipe_1x4", LIGHT_GREY),
            ("pipe_1x2", LIGHT_GREY),
            ("key_sensor", DARK_GREY),
            ("switch_off", DARK_GREY),
            ("daylight_sensor", DARK_GREY),
            ("gate_and", DARK_GREY),
            ("gate_or", DARK_GREY),
            ("gate_not", DARK_GREY),
        ],
        // Cables (§5.4): connectors, and spools to string cables between
        // them.
        [
            ("wire_connector", DARK_GREY),
            ("wire_spool", DARK_GREY),
            ("fiber_hub", DARK_GREY),
            ("fiber_spool", DARK_GREY),
            ("plate_1x8", COPPER),
            ("pipe_1x8", LIGHT_GREY),
            ("gate_xor", DARK_GREY),
            ("relay", DARK_GREY),
        ],
        // Signal levels (§5.3): one-way pieces that pass, turn over,
        // weaken and strengthen signals, and what drives and reads them.
        [
            ("diode", LIGHT_GREY),
            ("inverter", PURPLE),
            ("attenuator", DARK_BLUE),
            ("amplifier", YELLOW),
            ("relay_optic", TEAL),
            ("relay_changeover", SAND_GREEN),
            ("fiber_hub", DARK_GREY),
            ("pipe_1x4", LIGHT_GREY),
        ],
        // Turning parts (§5.5): a motor, an axle, gears, a wheel, a pulley
        // and the belt that goes round them (the small pulley's in the
        // inventory).
        [
            ("motor", DARK_GREY),
            ("axle_2", LIGHT_GREY),
            ("gear_small", LIGHT_GREY),
            ("gear_medium", LIGHT_GREY),
            ("gear_large", LIGHT_GREY),
            ("wheel", BLACK),
            ("pulley_large", MEDIUM_BLUE),
            ("belt_spool", DARK_GREY),
        ],
        // Flying and turning structures (§5.5): propellers and a rotor to
        // fly on, a turntable to turn what's built on it, and what drives
        // them.
        [
            ("propeller", LIGHT_GREY),
            ("rotor", DARK_GREY),
            ("turntable", YELLOW),
            ("motor", DARK_GREY),
            ("axle_1", LIGHT_GREY),
            ("jet_engine", LIGHT_GREY),
            ("servo", ORANGE),
            ("seat_2x2", BLACK),
        ],
        // Water: a pump and what's joined to it, and a spring and a drain.
        [
            ("water_pump", DARK_GREY),
            ("water_pipe_1x4", DARK_GREY),
            ("water_pipe_1x1", DARK_GREY),
            ("water_mouth", DARK_GREY),
            ("hose_spool", DARK_GREEN),
            ("water_tank_4x4", DARK_GREY),
            ("spring", MEDIUM_BLUE),
            ("drain", DARK_BLUE),
        ],
        // Tools to get about with (`tools`), and a few things to leave on
        // the way.
        [
            ("ice_picks", DARK_GREY),
            ("climbing_claws", DARK_GREY),
            ("gecko_gloves", DARK_GREY),
            ("grappling_hook", DARK_GREY),
            ("glider", DARK_GREY),
            ("compass", DARK_GREY),
            ("torch", DARK_GREY),
            ("flashlight", DARK_GREY),
        ],
    ]
};
/// Where the page of water is, and how it was handed out before there were
/// pumps.
const WATER: usize = 8;
const WATER_BEFORE: [(&str, Colour); 8] = {
    use brickstead_common::colour::*;
    [
        ("spring", MEDIUM_BLUE),
        ("drain", DARK_BLUE),
        ("switch_off", DARK_GREY),
        ("pipe_1x4", LIGHT_GREY),
        ("gate_not", DARK_GREY),
        ("brick_1x4", LIGHT_GREY),
        ("plate_4x4", LIGHT_GREY),
        ("tile_2x2", WHITE),
    ]
};
/// The page of tools (the last) as it was handed out before: whoever still
/// has it so gets it as it is now, with what's come since.
const TOOLS_BEFORE: [[(&str, Colour); 8]; 3] = {
    use brickstead_common::colour::*;
    [
        [
            ("ice_picks", DARK_GREY),
            ("grappling_hook", DARK_GREY),
            ("glider", DARK_GREY),
            ("rope_spool", TAN),
            ("lamp_post", DARK_GREY),
            ("fence_1x4", REDDISH_BROWN),
            ("plate_2x4", PLANKS),
            ("brick_1x2", ROCK),
        ],
        [
            ("ice_picks", DARK_GREY),
            ("climbing_claws", DARK_GREY),
            ("gecko_gloves", DARK_GREY),
            ("grappling_hook", DARK_GREY),
            ("glider", DARK_GREY),
            ("rope_spool", TAN),
            ("lamp_post", DARK_GREY),
            ("brick_1x2", ROCK),
        ],
        [
            ("ice_picks", DARK_GREY),
            ("climbing_claws", DARK_GREY),
            ("gecko_gloves", DARK_GREY),
            ("grappling_hook", DARK_GREY),
            ("glider", DARK_GREY),
            ("compass", DARK_GREY),
            ("lamp_post", DARK_GREY),
            ("brick_1x2", ROCK),
        ],
    ]
};
const SLOTS: usize = PAGES[0].len();
/// The hotbar's cells: its slots, then the empty hand (9).
pub const CELLS: usize = SLOTS + 1;

/// A hotbar slot: a shape, in a colour.
pub type Slot = (ShapeId, u16);

/// What the hotbar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hud {
    /// The selected cell: a slot, or [`SLOTS`] for the empty hand.
    pub selected: usize,
    /// The selected slot's colour.
    pub colour: u16,
    /// How the selected shape is turned.
    pub orient: Orientation,
    /// Per slot: footprint in studs (x, z), whether it's a plate, and
    /// whether it's a slope (sloping down towards +Z); the empty hand
    /// last, with nothing.
    pub slots: [(u8, u8, bool, bool); CELLS],
}

pub struct Builder {
    /// The current page's slots, on the number keys.
    hotbar: Vec<Slot>,
    /// Every page, as last left (a pick replaces a slot's shape).
    pages: Vec<Vec<Slot>>,
    page: usize,
    selected: usize,
    /// Holding nothing (9, or the wheel past the last slot): no ghost,
    /// nothing placed, for driving or looking about. `selected` is kept.
    empty: bool,
    /// How a placed piece is turned: R turns it about the vertical, V
    /// tips it over (§3.2).
    orient: Orientation,
    /// What was kept of packs that aren't there now: page and slot, what
    /// stands in for it, and what it was. It's there again when they are.
    missing: Vec<Missing>,
}

/// Something in a hotbar that there isn't here: its page and slot, what stands
/// in for it, and its name and colour.
type Missing = ((usize, usize), Slot, (String, u16));

/// A quarter turn about `axis` (by the right-hand rule).
pub fn quarter_turn(axis: Dir) -> Orientation {
    Orientation::nearest(glam::DQuat::from_axis_angle(
        axis.vec().as_dvec3(),
        std::f64::consts::FRAC_PI_2,
    ))
}

impl Builder {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let pages: Vec<Vec<Slot>> = PAGES
            .iter()
            .map(|page| {
                page.iter()
                    .map(|(n, c)| (reg.by_name(n).expect("hotbar shapes are built in"), c.0))
                    .collect()
            })
            .collect();
        Self {
            hotbar: pages[0].clone(),
            pages,
            page: 0,
            selected: 0,
            empty: false,
            orient: Orientation::IDENTITY,
            missing: Vec::new(),
        }
    }

    pub fn hud(&self, reg: &ShapeRegistry) -> Hud {
        let mut slots = [(0, 0, false, false); CELLS];
        for (slot, &(id, _)) in slots.iter_mut().zip(&self.hotbar) {
            if let Some(shape) = reg.get(id) {
                let size = shape.bounds.size();
                let stud = UNITS_PER_STUD;
                *slot = (
                    (size.x / stud) as u8,
                    (size.z / stud) as u8,
                    size.y < brickstead_common::lattice::UNITS_PER_BRICK,
                    // Drawn as a slope when its studs don't cover it.
                    !shape.faces.is_empty()
                        && shape
                            .connectors
                            .iter()
                            .filter(|c| c.kind == brickstead_common::shape::ConnectorKind::Stud)
                            .count()
                            < (size.x / stud * size.z / stud) as usize,
                );
            }
        }
        Hud {
            selected: if self.empty { SLOTS } else { self.selected },
            colour: self.colour(),
            orient: self.orient,
            slots,
        }
    }

    /// The hotbar as kept between visits.
    pub fn kept(&self, reg: &ShapeRegistry) -> Hotbar {
        let name = |&(id, colour): &Slot| {
            (
                reg.get(id).map_or_else(String::new, |s| s.name.clone()),
                colour,
            )
        };
        Hotbar {
            pages: (0..self.pages.len())
                .map(|p| {
                    let page = if p == self.page {
                        &self.hotbar
                    } else {
                        &self.pages[p]
                    };
                    let slots = page.iter().enumerate();
                    let kept = |(i, slot): (usize, &Slot)| {
                        let missing = (self.missing.iter()).find(|m| m.0 == (p, i) && m.1 == *slot);
                        missing.map_or_else(|| name(slot), |m| m.2.clone())
                    };
                    slots.map(kept).collect()
                })
                .collect(),
            page: self.page as u8,
            selected: self.selected as u8,
            empty: self.empty,
            orient: self.orient.index(),
        }
    }

    /// The hotbar as kept. Slots whose shape is gone (or whose colour
    /// isn't one to build with), and pages that weren't, are as they
    /// start.
    pub fn restore(&mut self, reg: &ShapeRegistry, kept: &Hotbar) {
        let fresh = Self::new(reg);
        let missing = &mut self.missing;
        missing.clear();
        let as_it_was = |p: usize, page: &[(String, u16)]| {
            let before = match p {
                WATER => std::slice::from_ref(&WATER_BEFORE),
                p if p + 1 == PAGES.len() => &TOOLS_BEFORE[..],
                _ => &[],
            };
            before.iter().any(|old| {
                let old = old.iter().map(|&(name, colour)| (name, colour.0));
                old.eq(page.iter().map(|(name, colour)| (name.as_str(), *colour)))
            })
        };
        self.pages = fresh
            .pages
            .iter()
            .enumerate()
            .map(|(p, page)| {
                page.iter()
                    .enumerate()
                    .map(|(i, &slot)| {
                        kept.pages
                            .get(p)
                            .filter(|k| !as_it_was(p, k))
                            .and_then(|k| k.get(i))
                            .and_then(|(name, colour)| {
                                let shape = reg.by_name(name);
                                if shape.is_none() && name.contains(':') {
                                    missing.push(((p, i), slot, (name.clone(), *colour)));
                                }
                                let shape = shape?;
                                brickstead_common::colour::is_buildable(Colour(*colour))
                                    .then_some((shape, *colour))
                            })
                            .unwrap_or(slot)
                    })
                    .collect()
            })
            .collect();
        self.page = (kept.page as usize).min(self.pages.len() - 1);
        self.hotbar = self.pages[self.page].clone();
        self.selected = (kept.selected as usize).min(self.hotbar.len() - 1);
        self.empty = kept.empty;
        self.orient = Orientation::new(kept.orient).unwrap_or(Orientation::IDENTITY);
    }

    /// The current page's slots: what the hotbar shows.
    pub fn showing(&self) -> Vec<Slot> {
        self.hotbar.clone()
    }

    /// Do `act`; returns whether it was one for building.
    pub fn act(&mut self, act: Act) -> bool {
        match act {
            Act::Slot(k) => {
                self.selected = (k as usize).min(self.hotbar.len() - 1);
                self.empty = false;
            }
            Act::EmptyHand => {
                self.empty = true;
            }
            Act::Turn => {
                self.orient = self.orient.then(Self::TURN);
            }
            Act::NextPage => {
                self.pages[self.page] = std::mem::take(&mut self.hotbar);
                self.page = (self.page + 1) % self.pages.len();
                self.hotbar = self.pages[self.page].clone();
            }
            Act::LastPage => {
                for _ in 1..self.pages.len() {
                    self.act(Act::NextPage);
                }
            }
            Act::NextColour | Act::LastColour if !self.empty => {
                // Forwards through the palette or back: the selected slot's
                // colour.
                let n = COLOURS.len() as u16;
                let step = if act == Act::NextColour { 1 } else { n - 1 };
                let mut colour = (self.colour() + step) % n;
                while !brickstead_common::colour::is_buildable(Colour(colour)) {
                    colour = (colour + step) % n;
                }
                self.set_colour(colour);
                log::info!("colour: {}", COLOURS[colour as usize].name);
            }
            _ => return false,
        }
        true
    }

    /// Take what's in cell `k`, the one after the last being the empty hand.
    pub fn select(&mut self, k: usize) {
        self.empty = k >= self.hotbar.len();
        if !self.empty {
            self.selected = k;
        }
    }

    /// Whether the hand is empty: nothing placed or broken.
    pub fn empty(&self) -> bool {
        self.empty
    }

    /// The tool in hand, if that's what the slot holds.
    pub fn tool(&self, reg: &ShapeRegistry) -> Option<Tool> {
        let shape = reg.get(self.shape()).filter(|_| !self.empty)?;
        Tool::in_shape(shape)
    }

    /// Take the shape, colour and turn of the brick under the crosshair:
    /// the slot that has both if there is one, else one with the shape
    /// (recoloured), else in place of the selected one. Returns whether
    /// there was a brick.
    pub fn pick(&mut self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> bool {
        let Some((brick, _, _)) = terrain.raycast(eye, dir, REACH) else {
            return false;
        };
        self.pick_brick(terrain.registry(), &brick);
        true
    }

    /// Take `brick`'s shape, colour and turn, as [`Self::pick`] does.
    pub fn pick_brick(&mut self, reg: &ShapeRegistry, brick: &Brick) {
        // An unlit lamp is still a lamp to build with.
        let colour = if brickstead_common::colour::is_buildable(brick.kind.colour) {
            brick.kind.colour.0
        } else {
            brickstead_common::colour::LAMP.0
        };
        // (And a torch on a wall a torch.)
        let on_wall = reg.get(brick.kind.shape).filter(|s| s.clips());
        let shape = on_wall
            .and_then(|_| reg.by_name(TORCH))
            .or_else(|| {
                // (And one that's open a door, and so on.)
                let name = &reg.get(brick.kind.shape)?.name;
                let [left, right] = POINTS;
                let two = [DOORS, PUMPS, VALVES, left, right];
                reg.by_name(two.iter().find(|t| *name == t[1])?[0])
            })
            .unwrap_or(brick.kind.shape);
        let slot = (shape, colour);
        let at = self
            .hotbar
            .iter()
            .position(|&s| s == slot)
            .or_else(|| self.hotbar.iter().position(|s| s.0 == shape));
        if let Some(at) = at {
            self.selected = at;
        }
        self.empty = false;
        self.hotbar[self.selected] = slot;
        if on_wall.is_none() {
            self.orient = brick.orient;
        }
    }

    /// What R does: a quarter turn about the vertical.
    pub const TURN_AXIS: Dir = Dir::PosY;
    const TURN: Orientation = Orientation::yaw(1);

    /// Tip the piece a quarter turn about horizontal `axis` (V, about the
    /// axis along the view).
    pub fn tip(&mut self, axis: Dir) {
        self.orient = self.orient.then(quarter_turn(axis));
    }

    /// Put `shape` in the selected slot (from the inventory), keeping its
    /// colour.
    pub fn set_shape(&mut self, shape: ShapeId) {
        self.empty = false;
        self.hotbar[self.selected].0 = shape;
    }

    /// Give colour `c`, if no slot has it, to the first slot that
    /// `useless` says is that.
    pub fn offer(&mut self, c: u16, useless: impl Fn(ShapeId, u16) -> bool) {
        if self.hotbar.iter().any(|s| s.1 == c)
            || !brickstead_common::colour::is_buildable(Colour(c))
        {
            return;
        }
        if let Some(slot) = self.hotbar.iter_mut().find(|s| useless(s.0, s.1)) {
            slot.1 = c;
        }
    }

    /// Paint the selected slot `colour`.
    pub fn set_colour(&mut self, colour: u16) {
        self.empty = false;
        self.hotbar[self.selected].1 = colour;
    }

    /// How the next brick is turned, against a flat face.
    pub fn orient(&self) -> Orientation {
        self.orient
    }

    /// The selected slot's colour.
    pub fn colour(&self) -> u16 {
        self.hotbar[self.selected].1
    }

    /// The selected slot's shape.
    pub fn shape(&self) -> ShapeId {
        self.hotbar[self.selected].0
    }

    /// Move the selection `steps` cells back, wrapping through the empty
    /// hand after the last slot (the mouse wheel: up goes left).
    pub fn scroll(&mut self, steps: i32) {
        let n = self.hotbar.len() as i32;
        let at = if self.empty { n } else { self.selected as i32 };
        let to = (at - steps).rem_euclid(n + 1);
        self.empty = to == n;
        if !self.empty {
            self.selected = to as usize;
        }
    }

    /// The edit for breaking the brick under the crosshair: none with
    /// the hand empty, so nothing breaks by accident.
    pub fn break_target(&self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> Option<EditOp> {
        if self.empty || self.tool(terrain.registry()).is_some() {
            return None;
        }
        let (brick, _, _) = terrain.raycast(eye, dir, REACH)?;
        Some(EditOp::Remove(WireBrick::new(&brick)))
    }

    /// The brick the selection would place at the crosshair.
    /// Nothing, with the hand empty or a tool in it.
    pub fn place_brick(&self, terrain: &Terrain, eye: DVec3, dir: DVec3) -> Option<Brick> {
        if self.empty || self.tool(terrain.registry()).is_some() {
            return None;
        }
        let reg = terrain.registry();
        let (shape, colour) = self.hotbar[self.selected];
        let orient = self.orient;
        let s = reg.get(shape)?;
        // Building goes on through grass, onto what it stands on.
        let (target, face, t) = if s.is_soft() {
            terrain.raycast(eye, dir, REACH)?
        } else {
            terrain.raycast_firm(eye, dir, REACH)?
        };
        let hit = eye + dir * t;
        if s.name == TORCH && face != Dir::PosY && face != Dir::NegY {
            return torch_on(reg, face, hit, Colour(colour));
        }
        let size = s.placed_bounds(orient).size().as_i64vec3();
        let phase = phase(s, orient, face);
        let pos = placement(hit - phase.as_dvec3(), face, size, target.pos.y) + phase;
        let mut brick = Brick {
            kind: BrickKind {
                shape,
                colour: Colour(colour),
            },
            pos,
            orient,
            flags: BrickFlags::default(),
            state: 0,
        };
        // Track goes on from the end of other track, wherever on that one
        // points.
        if let Some(on) = rail::onto_end(reg, &target, &brick, hit) {
            return Some(on);
        }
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
        } else {
            brick.pos += onto_studs(reg, &target, &brick, face, hit);
        }
        Some(brick)
    }
}

/// How far to move `brick` so that it goes on the studs `target` has on
/// `face`, where those are off the grid: on a jumper plate, on a brick's side
/// or on what's on one of those. Not at all if it's on one as it is.
fn onto_studs(
    reg: &ShapeRegistry,
    target: &Brick,
    brick: &Brick,
    face: Dir,
    hit: DVec3,
) -> I64Vec3 {
    use ConnectorKind::{AntiStud, Stud};
    let is = |c: &connect::WorldConnector| matches!(c.kind, Stud | AntiStud);
    let mut theirs = connect::connectors(reg, target);
    theirs.retain(|c| is(c) && c.dir == face);
    let mut mine = connect::connectors(reg, brick);
    mine.retain(|c| is(c) && c.dir.vec() == -face.vec());
    let far = |c: &connect::WorldConnector| c.pos.as_dvec3().distance_squared(hit);
    let Some(to) = (theirs.iter()).min_by(|a, b| far(a).total_cmp(&far(b))) else {
        return I64Vec3::ZERO;
    };
    let fits = |t: &connect::WorldConnector, m: &connect::WorldConnector| t.kind != m.kind;
    let pairs = |t: &connect::WorldConnector| mine.iter().any(|m| fits(t, m) && m.pos == t.pos);
    if theirs.iter().any(pairs) {
        return I64Vec3::ZERO;
    }
    (mine.iter().filter(|m| fits(to, m)))
        .map(|m| to.pos - m.pos)
        .min_by_key(|d| d.length_squared())
        .unwrap_or_default()
}

/// A torch on the wall facing `face`, about where it's `hit`: its clip a
/// plate or so under that.
fn torch_on(reg: &ShapeRegistry, face: Dir, hit: DVec3, colour: Colour) -> Option<Brick> {
    let id = reg.by_name(TORCH_ON_WALL)?;
    let shape = reg.get(id)?;
    // Its back is its -z.
    let orient = (0..4)
        .map(Orientation::yaw)
        .find(|o| o.apply_dir(Dir::PosZ) == face)?;
    let size = shape.placed_bounds(orient).size().as_i64vec3();
    let plate = brickstead_common::lattice::UNITS_PER_PLATE as i64;
    let low = (hit.y.floor() as i64 - 2 * plate).div_euclid(plate) * plate;
    Some(Brick {
        kind: BrickKind { shape: id, colour },
        pos: placement(hit, face, size, low),
        orient,
        flags: BrickFlags::default(),
        state: 0,
    })
}

/// The player's own edits, for undo and redo. Undoing sends the opposite
/// edit, which the server checks like any other: it fails if the world
/// has moved on (the brick was since built over, say). A whole job of many
/// (`session/works.rs`) is one of them, which the server undoes itself.
#[derive(Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
}

/// Something that can be undone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Edit(EditOp),
    /// A job, by its number.
    Work(u32),
}

impl From<EditOp> for Step {
    fn from(op: EditOp) -> Self {
        Step::Edit(op)
    }
}

impl History {
    /// Edits remembered.
    const MAX: usize = 256;

    /// Remember an edit just made; it ends any redoing.
    pub fn record(&mut self, step: impl Into<Step>) {
        self.done.push(step.into());
        if self.done.len() > Self::MAX {
            self.done.remove(0);
        }
        self.undone.clear();
    }

    /// `first` turned out to be the beginning of `job`, which undoes it with
    /// the rest; with none it's a job like any other.
    pub fn go_on(&mut self, first: Option<WireBrick>, job: u32) {
        let first = first.map(|b| Step::Edit(EditOp::Place(b)));
        match (self.done.iter().rposition(|s| Some(*s) == first)).filter(|_| first.is_some()) {
            Some(k) => self.done[k] = Step::Work(job),
            None => self.record(Step::Work(job)),
        }
    }

    /// The edit that undoes the last one, or the job that's to be undone.
    pub fn undo(&mut self) -> Option<Step> {
        let step = self.done.pop()?;
        self.undone.push(step);
        Some(opposite(step))
    }

    /// The last undone edit, again.
    pub fn redo(&mut self) -> Option<Step> {
        let step = self.undone.pop()?;
        self.done.push(step);
        Some(step)
    }

    /// The edit last undone (or redone, if `redo`) wasn't after all.
    pub fn put_back(&mut self, redo: bool) {
        if redo {
            self.undo();
        } else {
            self.redo();
        }
    }

    /// `op`, made or made again or as an undoing, was refused: there's
    /// nothing of it to undo or redo.
    pub fn forget(&mut self, op: impl Into<Step>) {
        let op = op.into();
        if let Some(k) = self.done.iter().rposition(|o| *o == op) {
            self.done.remove(k);
        } else if let Some(k) = self.undone.iter().rposition(|o| opposite(*o) == op) {
            self.undone.remove(k);
        }
    }
}

fn opposite(step: Step) -> Step {
    match step {
        Step::Edit(op) => Step::Edit(op.inverse()),
        job => job,
    }
}

/// How far off the stud grid a brick of `shape` turned `orient` goes,
/// placed against a face that faces `face`: studs line up with studs, so a
/// piece whose anti-studs aren't half a stud in from its corner (a light
/// pipe lying between the studs) goes that much over, along the face.
fn phase(shape: &BrickShape, orient: Orientation, face: Dir) -> I64Vec3 {
    let stud = UNITS_PER_STUD as i64;
    shape
        .connectors
        .iter()
        .find(|c| c.kind == ConnectorKind::AntiStud)
        .map_or(I64Vec3::ZERO, |c| {
            let at = (orient.apply(c.pos) + shape.placement_offset(orient)).as_i64vec3();
            (at - stud / 2).rem_euclid(I64Vec3::splat(stud))
        })
        * (I64Vec3::ONE - face.vec().as_i64vec3().abs())
        * I64Vec3::new(1, 0, 1)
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

    /// Whichever wall it's put on, a torch holds there: at the height it's
    /// aimed at, with its flame away from the wall.
    #[test]
    fn a_torch_goes_on_a_wall_as_well() {
        let reg = ShapeRegistry::builtin();
        let wall = brick_of(&reg, "brick_2x4", brickstead_common::colour::ROCK, 0);
        let b = reg.get(wall.kind.shape).unwrap().placed_bounds(wall.orient);
        let (lo, hi) = (
            wall.pos.as_dvec3(),
            (wall.pos + b.max.as_i64vec3()).as_dvec3(),
        );
        let mut world = brickstead_common::world::World::new();
        world.place(&reg, wall).unwrap();
        for face in [Dir::PosX, Dir::NegX, Dir::PosZ, Dir::NegZ] {
            let n = face.vec().as_dvec3();
            let middle = (lo + hi) / 2.0;
            let hit = middle + n * (hi - lo) / 2.0;
            let torch = torch_on(&reg, face, hit, Colour(0)).unwrap();
            assert!(
                connect::placeable(&reg, &world, &torch),
                "{face:?}: {torch:?}"
            );
            let shape = reg.get(torch.kind.shape).unwrap();
            let flame = shape.placed_solid(torch.orient).last().unwrap();
            let flame = (torch.pos.as_ivec3() + (flame.min + flame.max) / 2).as_dvec3();
            assert!((flame - hit).dot(n) > 2.0 && flame.y > hit.y, "{flame}");
        }
    }

    /// Studs that are off the grid take a piece as well: a jumper's, those on
    /// a side, and whatever's on one of those.
    #[test]
    fn pieces_go_on_studs_wherever_they_are() {
        use brickstead_common::colour::RED;
        let reg = ShapeRegistry::builtin();
        // Where `name` goes when `target` is hit at `hit`, on `face`.
        let put = |target: &Brick, name: &str, face: Dir, hit: DVec3, o: Orientation| {
            let b = brick_of(&reg, name, RED, 0);
            let shape = reg.get(b.kind.shape).unwrap();
            let size = shape.placed_bounds(o).size().as_i64vec3();
            let phase = phase(shape, o, face);
            let pos = placement(hit - phase.as_dvec3(), face, size, target.pos.y) + phase;
            let mut b = Brick {
                pos,
                orient: o,
                ..b
            };
            let by = onto_studs(&reg, target, &b, face, hit);
            b.pos += by;
            let mut world = brickstead_common::world::World::new();
            world.place(&reg, *target).unwrap();
            (connect::placeable(&reg, &world, &b), by, b)
        };
        let up = Orientation::IDENTITY;
        let at = |b: Brick| Brick {
            pos: I64Vec3::new(20, 40, 60),
            ..b
        };
        let jumper = at(brick_of(&reg, "plate_jumper_1x2", RED, 0));
        let hit = DVec3::new(25.0, 44.0, 71.0);
        let (holds, by, on) = put(&jumper, "brick_1x1", Dir::PosY, hit, up);
        assert!(holds && by != I64Vec3::ZERO);
        // And one on that, which is off the grid too.
        let (holds, _, _) = put(&on, "plate_2x2", Dir::PosY, hit + DVec3::Y * 12.0, up);
        assert!(holds);
        // Sideways: a plate whose underside is to the stud.
        let side = at(brick_of(&reg, "brick_side_studs_1x2", RED, 0));
        let hit = DVec3::new(33.0, 45.0, 70.0);
        let faces = |o: &Orientation| o.apply_dir(Dir::NegY) == Dir::NegZ;
        for o in Orientation::all().filter(faces) {
            assert!(put(&side, "plate_1x2", Dir::PosZ, hit, o).0, "{o:?}");
        }
        // Where the grid does, nothing's moved.
        let plain = at(brick_of(&reg, "brick_2x4", RED, 0));
        for (face, hit) in [
            (Dir::PosY, DVec3::new(27.0, 52.0, 83.0)),
            (Dir::PosX, DVec3::new(40.0, 45.0, 83.0)),
            (Dir::NegY, DVec3::new(27.0, 40.0, 83.0)),
        ] {
            assert_eq!(put(&plain, "brick_2x4", face, hit, up).1, I64Vec3::ZERO);
        }
    }

    /// A light pipe goes half a stud over, across its length: between
    /// the studs. A brick doesn't.
    #[test]
    fn pipes_go_between_the_studs() {
        let reg = ShapeRegistry::builtin();
        let pipe = reg.get(reg.by_name("pipe_1x4").unwrap()).unwrap();
        let brick = reg.get(reg.by_name("brick_2x4").unwrap()).unwrap();
        let id = Orientation::IDENTITY;
        assert_eq!(phase(pipe, id, Dir::PosY), I64Vec3::new(5, 0, 0));
        assert_eq!(
            phase(pipe, Orientation::yaw(1), Dir::PosY),
            I64Vec3::new(0, 0, 5)
        );
        assert_eq!(phase(brick, id, Dir::PosY), I64Vec3::ZERO);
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
            state: 0,
        }
    }

    #[test]
    fn pick_selects_the_slot_that_has_the_shape() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        let slots = b.hotbar.clone();
        // brick_1x1 is the fourth slot of the first page.
        b.pick_brick(&reg, &brick_of(&reg, "brick_1x1", Colour(5), 1));
        assert_eq!(b.selected, 3);
        assert_eq!(b.hotbar[..3], slots[..3], "no other slot changed");
        assert_eq!((b.colour(), b.orient), (5, Orientation::yaw(1)));
    }

    #[test]
    fn pick_puts_a_new_shape_in_the_selected_slot() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        b.act(Act::Slot(2));
        b.pick_brick(
            &reg,
            &brick_of(&reg, "flower", brickstead_common::colour::LAMP_OFF, 0),
        );
        assert_eq!(b.selected, 2);
        assert_eq!(b.shape(), reg.by_name("flower").unwrap());
        // Picking an unlit lamp builds lit ones.
        assert_eq!(b.colour(), brickstead_common::colour::LAMP.0);
        // The pick stays on its page.
        for _ in 0..PAGES.len() {
            b.act(Act::NextPage);
        }
        assert_eq!(b.shape(), reg.by_name("flower").unwrap());
    }

    #[test]
    fn each_slot_keeps_its_own_colour() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        b.act(Act::Slot(1));
        let second = b.colour();
        b.act(Act::Slot(0));
        b.set_colour(brickstead_common::colour::PURPLE.0);
        b.act(Act::NextColour);
        let first = b.colour();
        assert_ne!(first, brickstead_common::colour::PURPLE.0);
        b.act(Act::Slot(1));
        assert_eq!(b.colour(), second, "the second slot didn't change");
        b.act(Act::Slot(0));
        assert_eq!(b.colour(), first);
        // Through a page and back.
        for _ in 0..PAGES.len() {
            b.act(Act::NextPage);
        }
        assert_eq!(b.colour(), first);
        // Placing uses it.
        assert_eq!(b.showing()[0].1, first);
    }

    #[test]
    fn picking_a_shape_in_another_colour_recolours_its_slot() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        let blue = brickstead_common::colour::BLUE;
        // brick_2x2 (slot 2) starts blue, brick_2x4 (slot 1) red.
        b.pick_brick(&reg, &brick_of(&reg, "brick_2x2", blue, 0));
        assert_eq!(b.selected, 1);
        b.pick_brick(&reg, &brick_of(&reg, "brick_2x4", blue, 0));
        assert_eq!((b.selected, b.colour()), (0, blue.0));
        assert_eq!(b.showing()[1].1, blue.0, "slot 2 kept its colour");
    }

    #[test]
    fn scrolling_wraps_round_the_hotbar() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        // Left of the first slot: the empty hand, then the last slot.
        b.scroll(1);
        assert!(b.empty);
        assert_eq!(b.hud(&reg).selected, SLOTS);
        b.scroll(1);
        assert_eq!((b.empty, b.selected), (false, SLOTS - 1));
        // Past the last slot: the empty hand, then round to the first.
        b.scroll(-1);
        assert!(b.empty);
        b.scroll(-1);
        assert!(!b.empty);
        assert_eq!(b.selected, 0);
        b.scroll(1);
        assert!(b.empty, "and back");
        b.act(Act::Slot(2));
        assert_eq!((b.empty, b.selected), (false, 2));
        b.act(Act::EmptyHand);
        assert!(b.empty);
        b.scroll(-2);
        assert_eq!(b.selected, 1);
    }

    #[test]
    fn a_row_is_undone_with_the_piece_it_began_with() {
        let w = WireBrick {
            shape: 0,
            colour: 1,
            pos: [0; 3],
            orient: 0,
            state: 0,
        };
        let mut h = History::default();
        h.record(EditOp::Place(w));
        h.go_on(Some(w), 7);
        assert_eq!((h.undo(), h.undo()), (Some(Step::Work(7)), None));
        assert_eq!((h.redo(), h.redo()), (Some(Step::Work(7)), None));
        // One that didn't begin with a piece leaves those alone.
        h.record(EditOp::Place(w));
        h.go_on(None, 8);
        assert_eq!(h.undo(), Some(Step::Work(8)));
        assert_eq!(h.undo(), Some(Step::Edit(EditOp::Remove(w))));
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
                state: 0,
            })
        };
        let mut h = History::default();
        h.record(EditOp::Place(brick(0)));
        h.record(EditOp::Remove(brick(10)));
        assert_eq!(h.undo(), Some(EditOp::Place(brick(10)).into()));
        assert_eq!(h.undo(), Some(EditOp::Remove(brick(0)).into()));
        assert_eq!(h.undo(), None);
        assert_eq!(h.redo(), Some(EditOp::Place(brick(0)).into()));
        // A new edit drops what was left to redo.
        h.record(EditOp::Place(brick(20)));
        assert_eq!(h.redo(), None);
        assert_eq!(h.undo(), Some(EditOp::Remove(brick(20)).into()));
        // A job is undone as one.
        h.record(Step::Work(3));
        assert_eq!(h.undo(), Some(Step::Work(3)));
        assert_eq!(h.redo(), Some(Step::Work(3)));
    }

    #[test]
    fn a_hotbar_comes_back_as_kept() {
        let reg = ShapeRegistry::builtin();
        let mut b = Builder::new(&reg);
        b.act(Act::NextPage);
        b.act(Act::Slot(2));
        b.set_shape(reg.by_name("brick_1x1").unwrap());
        b.set_colour(brickstead_common::colour::RED.0);
        b.act(Act::Turn);
        let kept = b.kept(&reg);
        let mut back = Builder::new(&reg);
        back.restore(&reg, &kept);
        assert_eq!(back.kept(&reg), kept);
        assert_eq!(back.shape(), b.shape());
        assert_eq!(back.colour(), b.colour());
        assert_eq!(back.page, 1);

        // What a pack had that isn't there now is kept, for when it is,
        // till something else goes there.
        let mut packed = kept.clone();
        packed.pages[1][2] = ("gone:thing".into(), brickstead_common::colour::RED.0);
        back.restore(&reg, &packed);
        assert_eq!(back.kept(&reg), packed);
        back.act(Act::Slot(2));
        back.set_shape(reg.by_name("plate_2x4").unwrap());
        assert_eq!(back.kept(&reg).pages[1][2].0, "plate_2x4");

        // One kept before there were tools: those are on the page that's
        // come since, and the rest as it was.
        let mut old = kept.clone();
        old.pages.truncate(PAGES.len() - 1);
        back.restore(&reg, &old);
        assert_eq!(back.kept(&reg), kept);
        assert_eq!(back.tool(&reg), None);
        back.act(Act::LastPage);
        back.act(Act::LastPage);
        back.act(Act::Slot(0));
        assert_eq!(back.tool(&reg), Some(Tool::Picks));

        // The tools' page as it was handed out before gets the new ones;
        // once it's been changed it's left alone.
        for before in TOOLS_BEFORE {
            let mut old = kept.clone();
            let page = before.map(|(name, colour)| (name.to_string(), colour.0));
            *old.pages.last_mut().unwrap() = page.to_vec();
            back.restore(&reg, &old);
            assert_eq!(back.kept(&reg), kept);
            old.pages.last_mut().unwrap()[7].0 = "brick_2x2".into();
            back.restore(&reg, &old);
            assert_eq!(back.kept(&reg), old);
        }

        // And the page of water.
        let mut old = kept.clone();
        old.pages[WATER] = (WATER_BEFORE.iter())
            .map(|&(name, colour)| (name.to_string(), colour.0))
            .collect();
        back.restore(&reg, &old);
        assert_eq!(back.kept(&reg), kept);

        // A shape that's gone is as it starts.
        let mut odd = kept.clone();
        odd.pages[1][2].0 = "no_such_piece".into();
        back.restore(&reg, &odd);
        assert_eq!(back.shape(), Builder::new(&reg).pages[1][2].0);
    }
}
