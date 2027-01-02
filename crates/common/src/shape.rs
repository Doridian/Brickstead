//! Brick shape definitions and the registry that names them.
//!
//! Shapes are defined in their own local space with the bounding box's
//! minimum corner at the origin and studs pointing up (+Y). Occupancy
//! boxes double as collision. Most shapes are drawn as their boxes; shapes
//! with slanted sides (slopes) list their faces instead.

use std::collections::HashMap;

use glam::{DVec3, IVec3};
use thiserror::Error;

use crate::lattice::{MAX_BRICK_EXTENT, UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::{Dir, Orientation};
use crate::threads::OnceLock;
use crate::world::Brick;

/// Index into a [`ShapeRegistry`]. Only valid for the registry that issued
/// it; anything persisted refers to shapes by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShapeId(pub u16);

/// Colour/material index, into the table in `colour.rs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Colour(pub u16);

/// The shapes a torch has: standing, and on a wall. In a hand or a bag it's
/// always the first.
pub const TORCH: &str = "torch";
pub const TORCH_ON_WALL: &str = "torch_on_wall";
/// The shapes a door has: shut, and open.
pub const DOORS: [&str; 2] = ["door_1x4x6", "door_1x4x6_open"];
/// What hangs from the ceilings of wet caves, and may drip.
pub const STALACTITES: [&str; 2] = ["stalactite_1x1", "stalactite_2x2"];

/// What a brick is: its shape plus its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BrickKind {
    pub shape: ShapeId,
    pub colour: Colour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectorKind {
    Stud,
    AntiStud,
    /// Where an axle ends or passes (§5.5): two meet end to end.
    Axle,
    /// Holds on to anything solid it's against: a torch on a wall.
    Clip,
}

/// A point where this brick can connect to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connector {
    /// Centre of the connector, on the brick's surface.
    pub pos: IVec3,
    /// Direction the connector faces, away from the brick.
    pub dir: Dir,
    pub kind: ConnectorKind,
}

/// A flat face of a shape that isn't drawn as a box: four corners (the
/// last two may be the same, for a triangle), counter-clockwise seen from
/// outside, and which edges are real brick edges (bit `i` for the edge
/// from corner `i` to the next), for drawing seams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeFace {
    pub corners: [IVec3; 4],
    pub edges: u8,
}

impl ShapeFace {
    /// A face with corners in either winding, put counter-clockwise as seen
    /// from `outward`.
    pub(crate) fn facing(corners: [IVec3; 4], edges: u8, outward: IVec3) -> Self {
        let [a, b, c, d] = corners;
        if (b - a).cross(c - a).dot(outward) >= 0 {
            return Self { corners, edges };
        }
        let bit = |i: u8| edges >> i & 1;
        if c == d {
            // A triangle reversed: a c b, keeping the repeat last.
            return Self {
                corners: [a, c, b, b],
                edges: bit(3) | bit(1) << 1 | bit(0) << 3,
            };
        }
        // Reversed: a d c b, with the edges following.
        Self {
            corners: [a, d, c, b],
            edges: bit(3) | bit(2) << 1 | bit(1) << 2 | bit(0) << 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct BrickShape {
    pub name: String,
    /// Boxes the brick occupies: what it collides with and what nothing
    /// else may overlap. Their union's bounding box starts at the origin.
    pub boxes: Vec<UnitBox>,
    /// Boxes certainly filled, which hide faces of bricks against them.
    /// The same as `boxes` for a plain brick; less for a slope, whose
    /// slanted part leaves gaps.
    pub solid: Vec<UnitBox>,
    /// Faces drawn instead of the boxes' faces, for shapes that aren't
    /// boxes; empty to draw `solid`'s faces.
    pub faces: Vec<ShapeFace>,
    pub connectors: Vec<Connector>,
    /// Bounding box of `boxes`.
    pub bounds: UnitBox,
    /// Colours of its own, whatever it's placed in (electrical and logic
    /// parts, so they look the part).
    pub paint: Option<Paint>,
    /// Which of `paint`'s colours each of `faces` is drawn in; empty for
    /// all in the first.
    pub face_paint: Vec<u8>,
    /// Colours some of `faces` have whatever it's placed in (a flower's
    /// green stem); empty, or None, for the brick's own.
    pub face_own: Vec<Option<Colour>>,
    /// How it turns, if it's a turning part (§5.5).
    pub kinetic: Option<crate::kinetic::Kinetic>,
    /// A plant that gives way ([`BrickShape::is_soft`]), and how it bends.
    pub sway: Option<Sway>,
    /// The sides (a bit for each [`Dir`]) where `solid` reaches the outside
    /// but isn't all drawn over: it hides nothing there, or there'd be a
    /// hole to see through. Worked out as the shape is registered.
    pub gaps: u8,
    /// What a pack says of it, if it's from one.
    pub given: Option<Given>,
}

/// A thing that a pack adds (`pack`).
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// Which of them.
    pub thing: u8,
    pub title: String,
    /// What it's made with; if nothing, it's only found.
    pub recipe: Vec<(Colour, u32)>,
}

/// Which way a plant grows from where it's held: how far each part of it
/// can bend goes by how far that is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sway {
    /// Up from the ground.
    Up,
    /// Hanging down.
    Down,
    /// Out along +Z from a clip a stud long.
    Out,
}

impl Sway {
    /// How far a point `p` (in the shape's own frame, `size` big) bends in
    /// the wind, 0 (held fast) to 3.
    pub fn share(self, p: IVec3, size: IVec3) -> u8 {
        let off = match self {
            Sway::Up => p.y,
            Sway::Down => size.y - p.y,
            Sway::Out => p.z - UNITS_PER_STUD,
        };
        ((off + 2) / 8).clamp(0, 3) as u8
    }
}

/// A shape's own colours: one for each of its `solid` boxes, and its
/// studs'. A brick of it is always stored in the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub boxes: Vec<Colour>,
    pub studs: Colour,
    /// The boxes that are a battery's gauge segments, emptiest first: lit
    /// as far as the battery is full ([`crate::colour::gauge_level`]).
    pub gauge: Vec<usize>,
    /// The box whose top shows the key a key sensor is set to (§5.3),
    /// in black, its top towards +z.
    pub label: Option<usize>,
    /// Boxes inside a logic part that show what it's doing (§5.3): its
    /// fibres lit, its shutters and mirrors moved, its power light. They
    /// follow the part's [`PartLook`], which the server works out.
    pub looks: Vec<(usize, Look)>,
}

impl Paint {
    pub fn base(&self) -> Colour {
        self.boxes[0]
    }

    /// Box `i` of a part that looks `look`, `b` as it's placed: a tank's
    /// water is only as high as it's full.
    pub fn box_of(&self, i: usize, b: UnitBox, look: PartLook) -> UnitBox {
        match self.looks.iter().find(|(k, _)| *k == i) {
            Some((_, Look::Level)) => crate::plumb::filled(b, look.0).unwrap_or(b),
            _ => b,
        }
    }

    /// The colour of box `i` of a brick that's `colour`: what's a lamp in it
    /// goes on and off with the brick.
    pub fn as_lit(&self, i: usize, colour: Colour) -> Colour {
        match self.boxes[i] {
            crate::colour::LAMP if colour == crate::colour::LAMP_OFF => colour,
            own => own,
        }
    }

    /// How box `i` is drawn for a part that looks `look`: in what colour,
    /// or None where it isn't (a shutter that's moved away).
    pub fn colour_of(&self, i: usize, look: PartLook) -> Option<Colour> {
        let Some(&(_, l)) = self.looks.iter().find(|(k, _)| *k == i) else {
            return Some(self.boxes[i]);
        };
        match l {
            Look::Glow(s) => Some(crate::colour::fiber(look.level(s))),
            Look::Show(cue, when) => (look.cue(cue) == when).then_some(self.boxes[i]),
            Look::Led => Some(if look.cue(Cue::Power) {
                crate::colour::LIME
            } else {
                crate::colour::RED
            }),
            Look::Level => (look.0 != 0).then_some(self.boxes[i]),
        }
    }
}

/// A signal a logic part shows inside it: what comes in at its first
/// and second inputs, and what it sends out of its output and (a
/// changeover relay's) other output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    A,
    B,
    Out,
    Alt,
}

/// What moves a logic part's insides: a signal above 0, whether it has
/// power, or whether it's switched (a relay closed or thrown, an XOR's
/// inputs differing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    On(Signal),
    Power,
    Active,
    /// A pipe is joined to something there (`plumb::Port::arm`).
    Joint(u8),
}

/// How a box inside a logic part shows what it's doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// A fibre, lit at a signal's level as a light pipe would be.
    Glow(Signal),
    /// A shutter or mirror, there only while the cue is (or isn't).
    Show(Cue, bool),
    /// A little light, green with power and red without; it lights
    /// nothing.
    Led,
    /// The water in a tank: as high as its level (`plumb::filled`), and not
    /// there in an empty one.
    Level,
}

/// What a logic part is doing, as drawn (§5.3): each [`Signal`]'s level
/// in tenths (-10 to 10), whether it has power, and whether it's
/// switched. Packed in a `u32` to send.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PartLook(pub u32);

impl PartLook {
    const POWER: u32 = 1 << 20;
    const ACTIVE: u32 = 1 << 21;

    fn shift(s: Signal) -> u32 {
        5 * s as u32
    }

    /// With signal `s` at `level` (-1 to 1).
    pub fn with(self, s: Signal, level: f32) -> Self {
        let t = (level.clamp(-1.0, 1.0) * 10.0).round() as i32;
        let code = if t < 0 { 16 | (-t) as u32 } else { t as u32 };
        let sh = Self::shift(s);
        Self(self.0 & !(31 << sh) | code << sh)
    }

    pub fn powered(self, on: bool) -> Self {
        Self(if on {
            self.0 | Self::POWER
        } else {
            self.0 & !Self::POWER
        })
    }

    pub fn active(self, on: bool) -> Self {
        Self(if on {
            self.0 | Self::ACTIVE
        } else {
            self.0 & !Self::ACTIVE
        })
    }

    /// Signal `s`'s level, in percent (whole tenths).
    pub fn level(self, s: Signal) -> i8 {
        let code = self.0 >> Self::shift(s) & 31;
        let t = (code & 15) as i8;
        if code & 16 != 0 { -10 * t } else { 10 * t }
    }

    pub fn cue(self, c: Cue) -> bool {
        match c {
            Cue::On(s) => self.level(s) > 0,
            Cue::Power => self.0 & Self::POWER != 0,
            Cue::Active => self.0 & Self::ACTIVE != 0,
            Cue::Joint(k) => self.0 >> k & 1 != 0,
        }
    }
}

impl BrickShape {
    pub fn new(name: impl Into<String>, boxes: Vec<UnitBox>, connectors: Vec<Connector>) -> Self {
        let bounds = boxes
            .iter()
            .copied()
            .reduce(|a, b| UnitBox::new(a.min.min(b.min), a.max.max(b.max)))
            .expect("a shape needs at least one box");
        Self {
            name: name.into(),
            solid: boxes.clone(),
            boxes,
            faces: Vec::new(),
            connectors,
            bounds,
            paint: None,
            face_paint: Vec::new(),
            face_own: Vec::new(),
            kinetic: None,
            sway: None,
            gaps: 0,
            given: None,
        }
    }

    fn find_gaps(&self) -> u8 {
        if self.faces.is_empty() {
            return 0;
        }
        let mut gaps = 0;
        for d in Dir::ALL {
            let axis = d as usize / 2;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let up = (d as usize).is_multiple_of(2);
            let side = |b: &UnitBox| if up { b.max[axis] } else { b.min[axis] };
            let end = side(&self.bounds);
            // Whether one of its faces is drawn over (x, y), in halves.
            let drawn = |x: i32, y: i32| {
                let mut there =
                    (self.faces.iter()).filter(|f| f.corners.iter().all(|c| c[axis] == end));
                there.any(|f| {
                    let turns = [0, 1, 2, 3].map(|k| {
                        let (a, b) = (f.corners[k], f.corners[(k + 1) % 4]);
                        (b[u] - a[u]) * (y - 2 * a[v]) - (b[v] - a[v]) * (x - 2 * a[u])
                    });
                    turns.iter().any(|&t| t != 0)
                        && (turns.iter().all(|&t| t >= 0) || turns.iter().all(|&t| t <= 0))
                })
            };
            let open = (self.solid.iter()).filter(|b| side(b) == end).any(|b| {
                (b.min[u]..b.max[u])
                    .any(|x| (b.min[v]..b.max[v]).any(|y| !drawn(2 * x + 1, 2 * y + 1)))
            });
            gaps |= (open as u8) << d as u8;
        }
        gaps
    }

    /// A 45-ish degree slope, `studs_x` wide and two studs deep, a brick
    /// tall: studs on the top at the back (z < 1 stud), sloping down
    /// towards +Z to a plate-high lip at the front.
    pub fn slope(name: impl Into<String>, studs_x: i32) -> Self {
        let (w, s, h, lip) = (
            studs_x * UNITS_PER_STUD,
            UNITS_PER_STUD,
            UNITS_PER_BRICK,
            UNITS_PER_PLATE,
        );
        let d = 2 * s;
        let p = IVec3::new;
        let mut connectors = Vec::new();
        for x in 0..studs_x {
            let cx = x * s + s / 2;
            connectors.push(Connector {
                pos: p(cx, h, s / 2),
                dir: Dir::PosY,
                kind: ConnectorKind::Stud,
            });
            for z in 0..2 {
                connectors.push(Connector {
                    pos: p(cx, 0, z * s + s / 2),
                    dir: Dir::NegY,
                    kind: ConnectorKind::AntiStud,
                });
            }
        }
        let all = 0b1111;
        let mut faces = vec![
            // Top, back, bottom, front lip and the slope itself.
            ShapeFace::facing(
                [p(0, h, 0), p(w, h, 0), p(w, h, s), p(0, h, s)],
                all,
                IVec3::Y,
            ),
            ShapeFace::facing(
                [p(0, 0, 0), p(w, 0, 0), p(w, h, 0), p(0, h, 0)],
                all,
                IVec3::NEG_Z,
            ),
            ShapeFace::facing(
                [p(0, 0, 0), p(w, 0, 0), p(w, 0, d), p(0, 0, d)],
                all,
                IVec3::NEG_Y,
            ),
            ShapeFace::facing(
                [p(0, 0, d), p(w, 0, d), p(w, lip, d), p(0, lip, d)],
                all,
                IVec3::Z,
            ),
            ShapeFace::facing(
                [p(0, h, s), p(w, h, s), p(w, lip, d), p(0, lip, d)],
                all,
                p(0, d - s, h - lip),
            ),
        ];
        // The sides: a rectangle up to the lip and a trapezoid above, with
        // no seam between them (edge 2 of the first, 0 of the second).
        for (x, out) in [(0, IVec3::NEG_X), (w, IVec3::X)] {
            faces.push(ShapeFace::facing(
                [p(x, 0, 0), p(x, 0, d), p(x, lip, d), p(x, lip, 0)],
                0b1011,
                out,
            ));
            faces.push(ShapeFace::facing(
                [p(x, lip, 0), p(x, lip, d), p(x, h, s), p(x, h, 0)],
                0b1110,
                out,
            ));
        }
        let mut shape = Self::new(
            name,
            vec![UnitBox::new(IVec3::ZERO, p(w, h, d))],
            connectors,
        );
        shape.solid = vec![
            UnitBox::new(IVec3::ZERO, p(w, h, s)),
            UnitBox::new(p(0, 0, s), p(w, lip, d)),
        ];
        shape.faces = faces;
        shape
    }

    /// A plain rectangular brick or plate: `studs_x` × `studs_z` studs,
    /// `plates` plates tall (3 for a standard brick), studs on top and
    /// anti-studs underneath.
    pub fn cuboid(name: impl Into<String>, studs_x: i32, plates: i32, studs_z: i32) -> Self {
        let size = IVec3::new(
            studs_x * UNITS_PER_STUD,
            plates * UNITS_PER_PLATE,
            studs_z * UNITS_PER_STUD,
        );
        let mut connectors = Vec::new();
        for x in 0..studs_x {
            for z in 0..studs_z {
                let cx = x * UNITS_PER_STUD + UNITS_PER_STUD / 2;
                let cz = z * UNITS_PER_STUD + UNITS_PER_STUD / 2;
                connectors.push(Connector {
                    pos: IVec3::new(cx, size.y, cz),
                    dir: Dir::PosY,
                    kind: ConnectorKind::Stud,
                });
                connectors.push(Connector {
                    pos: IVec3::new(cx, 0, cz),
                    dir: Dir::NegY,
                    kind: ConnectorKind::AntiStud,
                });
            }
        }
        Self::new(name, vec![UnitBox::new(IVec3::ZERO, size)], connectors)
    }

    /// A seat, two studs square: a plate-high front half to sit on,
    /// facing -Z, and a back four plates tall with two studs on top.
    pub fn seat(name: impl Into<String>) -> Self {
        let s = UNITS_PER_STUD;
        let p = UNITS_PER_PLATE;
        let mut connectors = Vec::new();
        for x in [s / 2, s + s / 2] {
            connectors.push(Connector {
                pos: IVec3::new(x, 4 * p, s + s / 2),
                dir: Dir::PosY,
                kind: ConnectorKind::Stud,
            });
            for z in [s / 2, s + s / 2] {
                connectors.push(Connector {
                    pos: IVec3::new(x, 0, z),
                    dir: Dir::NegY,
                    kind: ConnectorKind::AntiStud,
                });
            }
        }
        Self::new(
            name,
            vec![
                UnitBox::new(IVec3::ZERO, IVec3::new(2 * s, p, s)),
                UnitBox::new(IVec3::new(0, 0, s), IVec3::new(2 * s, 4 * p, 2 * s)),
            ],
            connectors,
        )
    }

    /// Whether it gives way: grass, flowers and the like, which are walked
    /// and driven through, let water by, and are built over.
    pub fn is_soft(&self) -> bool {
        self.sway.is_some()
    }

    /// How much of it (units, from its bottom up as it's modelled) gives way to
    /// what it's driven over: the cloth of a hovercraft's skirt.
    pub fn gives(&self) -> i32 {
        if self.name.starts_with("skirt_") {
            8
        } else {
            0
        }
    }

    /// Whether it holds on to walls ([`ConnectorKind::Clip`]).
    pub fn clips(&self) -> bool {
        // (There's nothing else to such a piece.)
        (self.connectors.first()).is_some_and(|c| c.kind == ConnectorKind::Clip)
    }

    /// Whether this is something to sit in and drive from.
    pub fn is_seat(&self) -> bool {
        self.name.starts_with("seat")
    }

    /// Where whoever's in seat `b` (of this shape) sits: the middle of its
    /// front half.
    pub fn sitting(&self, b: &Brick) -> Option<DVec3> {
        let base = self.placed_boxes(b.orient).next()?.to_world(b.pos);
        let (lo, hi) = (base.min.as_dvec3(), base.max.as_dvec3());
        self.is_seat().then(|| ((lo + hi) / 2.0).with_y(hi.y))
    }

    /// Whether it's a door, open or shut.
    pub fn is_door(&self) -> bool {
        DOORS.contains(&self.name.as_str())
    }

    /// Whether whoever uses this gets up by it after dying.
    pub fn is_bed(&self) -> bool {
        self.name.starts_with("bed_")
    }

    /// An inverted slope, `studs_x` wide and two studs deep, a brick tall:
    /// flat on top with studs, standing on the back row only and sloping
    /// up underneath towards +Z to a plate-high lip at the front.
    pub fn inverted_slope(name: impl Into<String>, studs_x: i32) -> Self {
        let (w, s, h, lip) = (
            studs_x * UNITS_PER_STUD,
            UNITS_PER_STUD,
            UNITS_PER_BRICK,
            UNITS_PER_PLATE,
        );
        let (d, low) = (2 * s, h - lip);
        let p = IVec3::new;
        let mut connectors = Vec::new();
        for x in 0..studs_x {
            let cx = x * s + s / 2;
            for z in 0..2 {
                connectors.push(Connector {
                    pos: p(cx, h, z * s + s / 2),
                    dir: Dir::PosY,
                    kind: ConnectorKind::Stud,
                });
            }
            connectors.push(Connector {
                pos: p(cx, 0, s / 2),
                dir: Dir::NegY,
                kind: ConnectorKind::AntiStud,
            });
        }
        let all = 0b1111;
        let mut faces = vec![
            // Top, back, the bottom of the back row, front lip and the
            // slope underneath.
            ShapeFace::facing(
                [p(0, h, 0), p(w, h, 0), p(w, h, d), p(0, h, d)],
                all,
                IVec3::Y,
            ),
            ShapeFace::facing(
                [p(0, 0, 0), p(w, 0, 0), p(w, h, 0), p(0, h, 0)],
                all,
                IVec3::NEG_Z,
            ),
            ShapeFace::facing(
                [p(0, 0, 0), p(w, 0, 0), p(w, 0, s), p(0, 0, s)],
                all,
                IVec3::NEG_Y,
            ),
            ShapeFace::facing(
                [p(0, low, d), p(w, low, d), p(w, h, d), p(0, h, d)],
                all,
                IVec3::Z,
            ),
            ShapeFace::facing(
                [p(0, 0, s), p(w, 0, s), p(w, low, d), p(0, low, d)],
                all,
                p(0, -(d - s), low),
            ),
        ];
        // The sides: a trapezoid below the lip and a rectangle above, with
        // no seam between them.
        for (x, out) in [(0, IVec3::NEG_X), (w, IVec3::X)] {
            faces.push(ShapeFace::facing(
                [p(x, 0, 0), p(x, 0, s), p(x, low, d), p(x, low, 0)],
                0b1011,
                out,
            ));
            faces.push(ShapeFace::facing(
                [p(x, low, 0), p(x, low, d), p(x, h, d), p(x, h, 0)],
                0b1110,
                out,
            ));
        }
        let mut shape = Self::new(
            name,
            vec![UnitBox::new(IVec3::ZERO, p(w, h, d))],
            connectors,
        );
        shape.solid = vec![
            UnitBox::new(IVec3::ZERO, p(w, h, s)),
            UnitBox::new(p(0, low, s), p(w, h, d)),
        ];
        shape.faces = faces;
        shape
    }

    /// Offset that puts the rotated bounding box's minimum corner at the
    /// placement position: a brick placed at `pos` occupies
    /// `pos + o.apply_box(b) + placement_offset(o)` for each box `b`.
    pub fn placement_offset(&self, o: Orientation) -> IVec3 {
        -o.apply_box(self.bounds).min
    }

    /// Bounding box of the brick placed at the origin in orientation `o`.
    pub fn placed_bounds(&self, o: Orientation) -> UnitBox {
        UnitBox::new(IVec3::ZERO, o.apply_box(self.bounds).size())
    }

    /// Solid boxes (see [`BrickShape::solid`]) of the brick placed at the
    /// origin in orientation `o`.
    pub fn placed_solid(&self, o: Orientation) -> impl Iterator<Item = UnitBox> + '_ {
        let offset = self.placement_offset(o);
        self.solid
            .iter()
            .map(move |&b| o.apply_box(b).translate(offset))
    }

    /// Occupancy boxes of the brick placed at the origin in orientation `o`.
    pub fn placed_boxes(&self, o: Orientation) -> impl Iterator<Item = UnitBox> + '_ {
        let offset = self.placement_offset(o);
        self.boxes
            .iter()
            .map(move |&b| o.apply_box(b).translate(offset))
    }
}

#[derive(Debug, Error)]
pub enum ShapeError {
    #[error("shape {0:?} is already registered")]
    Duplicate(String),
    #[error("shape {name:?} is {size}, larger than the {MAX_BRICK_EXTENT}-unit limit")]
    TooLarge { name: String, size: IVec3 },
    #[error("shape {0:?} does not start at the origin")]
    NotAtOrigin(String),
    #[error("too many shapes")]
    Full,
}

#[derive(Clone, Debug, Default)]
pub struct ShapeRegistry {
    shapes: Vec<BrickShape>,
    by_name: HashMap<String, ShapeId>,
}

impl ShapeRegistry {
    /// A registry with the built-in brick set. Working it out takes
    /// 5 ms in a release build and a copy 0.1, so it's done once.
    pub fn builtin() -> Self {
        static BUILTIN: OnceLock<ShapeRegistry> = OnceLock::new();
        BUILTIN.get_or_init(Self::make_builtin).clone()
    }

    /// The same with `things` of packs after them, so that the game's own have
    /// the numbers they have anywhere. They've been checked (`pack::checked`).
    pub fn with(things: &[crate::pack::Held]) -> Self {
        let mut reg = Self::builtin();
        for (k, t) in things.iter().enumerate() {
            let corner = |p: [u8; 3]| IVec3::from_array(p.map(i32::from));
            let lo = t.boxes.iter().map(|b| corner(b.0)).reduce(IVec3::min);
            let hi = t.boxes.iter().map(|b| corner(b.1)).reduce(IVec3::max);
            let (Some(lo), Some(hi)) = (lo, hi) else {
                continue;
            };
            // Like the game's own tools it's never built, so it connects to
            // nothing.
            let size = UnitBox::new(IVec3::ZERO, hi - lo);
            let mut shape = BrickShape::new(t.name.clone(), vec![size], Vec::new());
            let boxes = t.boxes.iter();
            shape.solid = (boxes.clone())
                .map(|b| UnitBox::new(corner(b.0) - lo, corner(b.1) - lo))
                .collect();
            shape.paint = Some(Paint {
                boxes: boxes.map(|b| Colour(b.2)).collect(),
                studs: Colour(t.boxes[0].2),
                gauge: Vec::new(),
                label: None,
                looks: Vec::new(),
            });
            shape.given = Some(Given {
                thing: k as u8,
                title: t.title.clone(),
                recipe: t.recipe.iter().map(|&(c, n)| (Colour(c), n)).collect(),
            });
            reg.register(shape)
                .expect("no two are called the same, and none's too large");
        }
        reg
    }

    fn make_builtin() -> Self {
        let mut reg = Self::default();
        let sizes = [
            (1, 1),
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 6),
            (1, 8),
            (2, 2),
            (2, 3),
            (2, 4),
            (2, 6),
            (2, 8),
            (4, 4),
            (4, 6),
            (4, 8),
            (6, 6),
            (8, 8),
        ];
        for (x, z) in sizes {
            reg.register(BrickShape::cuboid(format!("plate_{x}x{z}"), x, 1, z))
                .expect("builtin shapes are valid");
            reg.register(BrickShape::cuboid(format!("brick_{x}x{z}"), x, 3, z))
                .expect("builtin shapes are valid");
        }
        for x in [1, 2, 4] {
            reg.register(BrickShape::slope(format!("slope_{x}x2"), x))
                .expect("builtin shapes are valid");
        }
        for x in [1, 2] {
            reg.register(BrickShape::inverted_slope(
                format!("slope_inverted_{x}x2"),
                x,
            ))
            .expect("builtin shapes are valid");
        }
        reg.register(BrickShape::seat("seat_2x2"))
            .expect("builtin shapes are valid");
        for s in crate::pieces::all() {
            reg.register(s).expect("builtin shapes are valid");
        }
        reg
    }

    pub fn register(&mut self, mut shape: BrickShape) -> Result<ShapeId, ShapeError> {
        if self.by_name.contains_key(&shape.name) {
            return Err(ShapeError::Duplicate(shape.name));
        }
        if shape.bounds.min != IVec3::ZERO {
            return Err(ShapeError::NotAtOrigin(shape.name));
        }
        let size = shape.bounds.size();
        if size.max_element() > MAX_BRICK_EXTENT {
            return Err(ShapeError::TooLarge {
                name: shape.name,
                size,
            });
        }
        let id = ShapeId(u16::try_from(self.shapes.len()).map_err(|_| ShapeError::Full)?);
        shape.gaps = shape.find_gaps();
        self.by_name.insert(shape.name.clone(), id);
        self.shapes.push(shape);
        Ok(id)
    }

    pub fn get(&self, id: ShapeId) -> Option<&BrickShape> {
        self.shapes.get(id.0 as usize)
    }

    pub fn by_name(&self, name: &str) -> Option<ShapeId> {
        self.by_name.get(name).copied()
    }

    pub fn len(&self) -> usize {
        self.shapes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shapes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slopes_face_outwards_and_stay_inside_their_box() {
        for s in [
            BrickShape::slope("s", 2),
            BrickShape::inverted_slope("i", 2),
        ] {
            check_slope(&s);
        }
        assert!(ShapeRegistry::builtin().by_name("slope_2x2").is_some());
        assert!(
            ShapeRegistry::builtin()
                .by_name("slope_inverted_1x2")
                .is_some()
        );
    }

    fn check_slope(s: &BrickShape) {
        assert_eq!(s.bounds, UnitBox::new(IVec3::ZERO, IVec3::new(20, 12, 20)));
        assert_eq!(s.faces.len(), 9);
        let centre = (s.bounds.min + s.bounds.max).as_vec3() / 2.0;
        for f in &s.faces {
            let [a, b, c, _] = f.corners.map(|v| v.as_vec3());
            for v in f.corners {
                assert!(v.cmpge(s.bounds.min).all() && v.cmple(s.bounds.max).all());
            }
            // Counter-clockwise from outside: the normal points away from
            // the middle.
            let n = (b - a).cross(c - a);
            assert!(n.dot(a - centre) > 0.0, "{f:?}");
        }
        // Solid parts are inside the occupied box.
        for b in &s.solid {
            assert!(b.min.cmpge(s.bounds.min).all() && b.max.cmple(s.bounds.max).all());
        }
        // Every connector sits on a solid box's face.
        for c in &s.connectors {
            assert!(
                s.solid
                    .iter()
                    .any(|b| c.pos.cmpge(b.min).all() && c.pos.cmple(b.max).all()),
                "{c:?}"
            );
        }
    }

    #[test]
    fn cuboid_has_studs_on_top() {
        let s = BrickShape::cuboid("b", 2, 3, 4);
        assert_eq!(s.bounds.size(), IVec3::new(20, 12, 40));
        let studs = s
            .connectors
            .iter()
            .filter(|c| c.kind == ConnectorKind::Stud);
        assert_eq!(studs.clone().count(), 8);
        assert!(
            studs
                .into_iter()
                .all(|c| c.pos.y == 12 && c.dir == Dir::PosY)
        );
    }

    #[test]
    fn placed_boxes_start_at_origin_in_every_orientation() {
        let s = BrickShape::cuboid("b", 2, 3, 4);
        for o in Orientation::all() {
            let b: Vec<_> = s.placed_boxes(o).collect();
            assert_eq!(b[0].min, IVec3::ZERO, "{o:?}");
            assert_eq!(b[0], s.placed_bounds(o));
        }
    }

    #[test]
    fn registry_rejects_duplicates_and_oversize() {
        let mut reg = ShapeRegistry::builtin();
        assert!(reg.by_name("brick_2x4").is_some());
        assert!(matches!(
            reg.register(BrickShape::cuboid("brick_2x4", 2, 3, 4)),
            Err(ShapeError::Duplicate(_))
        ));
        assert!(matches!(
            reg.register(BrickShape::cuboid("huge", 48, 1, 48)),
            Err(ShapeError::TooLarge { .. })
        ));
    }
}
