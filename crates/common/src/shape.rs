//! Brick shape definitions and the registry that names them.
//!
//! Shapes are defined in their own local space with the bounding box's
//! minimum corner at the origin and studs pointing up (+Y). Render
//! geometry and dedicated collision hulls come later; occupancy boxes
//! double as collision for now.

use std::collections::HashMap;

use glam::IVec3;
use thiserror::Error;

use crate::lattice::{MAX_BRICK_EXTENT, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::{Dir, Orientation};

/// Index into a [`ShapeRegistry`]. Only valid for the registry that issued
/// it; anything persisted refers to shapes by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShapeId(pub u16);

/// Colour/material index. A real colour table comes later.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Colour(pub u16);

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

#[derive(Clone, Debug)]
pub struct BrickShape {
    pub name: String,
    /// Solid boxes that make up the brick. Their union's bounding box
    /// starts at the origin.
    pub boxes: Vec<UnitBox>,
    pub connectors: Vec<Connector>,
    /// Bounding box of `boxes`.
    pub bounds: UnitBox,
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
            boxes,
            connectors,
            bounds,
        }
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

#[derive(Debug, Default)]
pub struct ShapeRegistry {
    shapes: Vec<BrickShape>,
    by_name: HashMap<String, ShapeId>,
}

impl ShapeRegistry {
    /// A registry with the built-in brick set.
    pub fn builtin() -> Self {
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
        reg
    }

    pub fn register(&mut self, shape: BrickShape) -> Result<ShapeId, ShapeError> {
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
