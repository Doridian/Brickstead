//! Changes to the world on the wire: bricks, cables and water.

use glam::I64Vec3;

use crate::cable::Cable;
use crate::colour::is_world_colour;
use crate::lattice::{self, SectionPos};
use crate::orientation::Orientation;
use crate::section::BrickFlags;
use crate::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use crate::world::{Brick, BrickKey};

/// A brick on the wire. Peers are untrusted, so it is checked when turned
/// back into a [`Brick`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct WireBrick {
    pub shape: u16,
    pub colour: u16,
    pub pos: [i64; 3],
    pub orient: u8,
    /// Its setting (a key sensor's key).
    pub state: u32,
}

impl WireBrick {
    pub fn position(&self) -> I64Vec3 {
        I64Vec3::from_array(self.pos)
    }

    pub fn new(b: &Brick) -> Self {
        Self {
            shape: b.kind.shape.0,
            colour: b.kind.colour.0,
            pos: b.pos.to_array(),
            orient: b.orient.index(),
            state: b.state,
        }
    }

    /// The brick, if its shape, colour, orientation and place exist. Bricks
    /// from the network are never natural.
    pub fn brick(&self, reg: &ShapeRegistry) -> Option<Brick> {
        let shape = reg.get(ShapeId(self.shape))?;
        // A shape with colours of its own is always in its base colour.
        let colour = shape
            .paint
            .as_ref()
            .map_or(Colour(self.colour), |p| p.base());
        if !is_world_colour(colour) || !lattice::exists(self.position()) {
            return None;
        }
        Some(Brick {
            kind: BrickKind {
                shape: ShapeId(self.shape),
                colour,
            },
            pos: I64Vec3::from_array(self.pos),
            orient: Orientation::new(self.orient)?,
            flags: BrickFlags::default(),
            // A setting it can't have is none.
            state: if crate::power::valid_state(reg, ShapeId(self.shape), self.state) {
                self.state
            } else {
                0
            },
        })
    }

    pub fn key(&self, reg: &ShapeRegistry) -> Option<BrickKey> {
        self.brick(reg).map(|b| b.key())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum EditOp {
    Place(WireBrick),
    /// Remove the brick with this key; colour is ignored.
    Remove(WireBrick),
    /// String a cable between two connectors (§5.4).
    Cable(Cable),
    /// Take a cable down.
    Uncable(Cable),
    /// Change a brick's setting (a key sensor's key) from `from` to its
    /// `state`.
    Configure {
        brick: WireBrick,
        from: u32,
    },
}

impl EditOp {
    /// The brick placed or removed, if it's about a brick.
    pub fn wire(&self) -> Option<&WireBrick> {
        match self {
            EditOp::Place(w) | EditOp::Remove(w) => Some(w),
            EditOp::Cable(_) | EditOp::Uncable(_) | EditOp::Configure { .. } => None,
        }
    }

    /// The section it changes.
    pub fn section(&self) -> SectionPos {
        match self {
            EditOp::Place(w) | EditOp::Remove(w) | EditOp::Configure { brick: w, .. } => {
                SectionPos::containing(w.position())
            }
            EditOp::Cable(c) | EditOp::Uncable(c) => c.section(),
        }
    }

    /// The edit that undoes it.
    pub fn inverse(self) -> EditOp {
        match self {
            EditOp::Place(b) => EditOp::Remove(b),
            EditOp::Remove(b) => EditOp::Place(b),
            EditOp::Cable(c) => EditOp::Uncable(c),
            EditOp::Uncable(c) => EditOp::Cable(c),
            EditOp::Configure { brick, from } => EditOp::Configure {
                brick: WireBrick {
                    state: from,
                    ..brick
                },
                from: brick.state,
            },
        }
    }
}

/// A column of a section's water on the wire: its index (x + z × 64) and
/// its spans (lo, hi, kind; section-local steps of a sixteenth of a unit, `water::Span`),
/// and which of its cells run and how (`Water::runs`).
/// Peers are untrusted: [`WaterColumn::spans`] checks them.
#[derive(Clone, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct WaterColumn {
    pub index: u16,
    pub spans: Vec<(u16, u16, u8)>,
    pub runs: Vec<(u8, crate::water::Runs)>,
}

impl WaterColumn {
    /// Column (x, z) of `water` as sent.
    pub fn of(water: &crate::water::Water, x: usize, z: usize) -> Self {
        Self {
            index: (x + z * crate::water::COLS) as u16,
            spans: water
                .column(x, z)
                .iter()
                .map(|s| (s.lo, s.hi, s.kind()))
                .collect(),
            runs: water.runs(x, z).to_vec(),
        }
    }

    /// Its column (x, z) and spans, if they make sense.
    pub fn spans(&self) -> Option<(usize, usize, Vec<crate::water::Span>)> {
        use crate::water::{COLS, HEIGHT, Span};
        let i = self.index as usize;
        let layers = HEIGHT as i64 / crate::water::CELL;
        if i >= COLS * COLS
            || self.spans.len() > HEIGHT as usize
            || self.runs.last().is_some_and(|r| r.0 as i64 >= layers)
            || self.runs.windows(2).any(|r| r[0].0 >= r[1].0)
            || self
                .spans
                .iter()
                .any(|&(lo, hi, _)| lo >= hi || hi > HEIGHT)
        {
            return None;
        }
        let spans = self
            .spans
            .iter()
            .map(|&(lo, hi, kind)| Span::of_kind(lo, hi, kind))
            .collect::<Option<_>>()?;
        Some((i % COLS, i / COLS, spans))
    }
}
