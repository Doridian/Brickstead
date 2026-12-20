//! The brick world: sections keyed by position, with placement rules that
//! span section borders.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{I64Vec3, IVec3};
use thiserror::Error;

use crate::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox, split};
use crate::orientation::Orientation;
use crate::section::{BrickFlags, Section, SectionBrick, Slot};
use crate::shape::{BrickKind, ShapeId, ShapeRegistry};

/// A brick with a world position: the minimum corner of its bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Brick {
    pub kind: BrickKind,
    pub pos: I64Vec3,
    pub orient: Orientation,
    pub flags: BrickFlags,
}

/// Identifies a brick independent of storage slots: no two bricks can share
/// shape, position and orientation, since they would overlap completely.
/// This is what the network and other processes use to name a brick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BrickKey {
    pub shape: ShapeId,
    pub pos: I64Vec3,
    pub orient: Orientation,
}

impl Brick {
    pub fn key(&self) -> BrickKey {
        BrickKey {
            shape: self.kind.shape,
            pos: self.pos,
            orient: self.orient,
        }
    }
}

/// In-process handle to a stored brick. Invalid once that brick is removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BrickRef {
    pub section: SectionPos,
    pub slot: Slot,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlaceError {
    #[error("unknown shape {0:?}")]
    UnknownShape(ShapeId),
    #[error("overlaps an existing brick")]
    Overlap(BrickRef),
}

/// Sections are shared copy-on-write, so cloning a world or handing a
/// few sections to another thread copies pointers, not bricks.
#[derive(Clone, Debug, Default)]
pub struct World {
    sections: HashMap<SectionPos, Arc<Section>>,
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn section(&self, pos: SectionPos) -> Option<&Section> {
        self.sections.get(&pos).map(|s| &**s)
    }

    /// The shared handle to a section, for cheap snapshots.
    pub fn section_arc(&self, pos: SectionPos) -> Option<&Arc<Section>> {
        self.sections.get(&pos)
    }

    pub fn sections(&self) -> impl Iterator<Item = (SectionPos, &Section)> {
        self.sections.iter().map(|(&p, s)| (p, &**s))
    }

    pub fn insert_section(
        &mut self,
        pos: SectionPos,
        section: impl Into<Arc<Section>>,
    ) -> Option<Arc<Section>> {
        self.sections.insert(pos, section.into())
    }

    pub fn remove_section(&mut self, pos: SectionPos) -> Option<Arc<Section>> {
        self.sections.remove(&pos)
    }

    pub fn get(&self, r: BrickRef) -> Option<Brick> {
        let b = self.sections.get(&r.section)?.get(r.slot)?;
        Some(to_world(r.section, b))
    }

    /// Bricks whose bounding box intersects `query`.
    pub fn query(&self, reg: &ShapeRegistry, query: WorldBox, mut f: impl FnMut(BrickRef, Brick)) {
        // A brick's bounds lie within [origin, origin + SECTION_SIZE +
        // MAX_BRICK_EXTENT) of its owning section.
        let s = SECTION_SIZE as i64;
        let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
        let lo = (query.min - reach).div_euclid(I64Vec3::splat(s)) + 1;
        let hi = (query.max - 1).div_euclid(I64Vec3::splat(s));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let pos = SectionPos(IVec3::new(x as i32, y as i32, z as i32));
                    let Some(section) = self.sections.get(&pos) else {
                        continue;
                    };
                    let local = query.relative_to(pos.origin());
                    section.query(reg, local, |slot, b| {
                        f(BrickRef { section: pos, slot }, to_world(pos, b))
                    });
                }
            }
        }
    }

    /// The first stored brick whose occupancy overlaps `brick`'s.
    pub fn find_overlap(
        &self,
        reg: &ShapeRegistry,
        brick: &Brick,
    ) -> Result<Option<BrickRef>, PlaceError> {
        let shape = reg
            .get(brick.kind.shape)
            .ok_or(PlaceError::UnknownShape(brick.kind.shape))?;
        let boxes: Vec<WorldBox> = shape
            .placed_boxes(brick.orient)
            .map(|b| b.to_world(brick.pos))
            .collect();
        let bounds = shape.placed_bounds(brick.orient).to_world(brick.pos);
        let mut found = None;
        self.query(reg, bounds, |r, other| {
            if found.is_some() {
                return;
            }
            let other_shape = reg
                .get(other.kind.shape)
                .expect("stored shapes are registered");
            let hit = other_shape
                .placed_boxes(other.orient)
                .map(|b| b.to_world(other.pos))
                .any(|ob| boxes.iter().any(|b| b.intersects(ob)));
            if hit {
                found = Some(r);
            }
        });
        Ok(found)
    }

    pub fn place(&mut self, reg: &ShapeRegistry, brick: Brick) -> Result<BrickRef, PlaceError> {
        if let Some(r) = self.find_overlap(reg, &brick)? {
            return Err(PlaceError::Overlap(r));
        }
        let (section, local) = split(brick.pos);
        let slot = Arc::make_mut(self.sections.entry(section).or_default()).insert(
            reg,
            SectionBrick {
                kind: brick.kind,
                pos: local,
                orient: brick.orient,
                flags: brick.flags,
            },
        );
        Ok(BrickRef { section, slot })
    }

    pub fn remove(&mut self, reg: &ShapeRegistry, r: BrickRef) -> Option<Brick> {
        let b = Arc::make_mut(self.sections.get_mut(&r.section)?).remove(reg, r.slot)?;
        Some(to_world(r.section, b))
    }

    /// Look a brick up by its [`BrickKey`].
    pub fn find(&self, reg: &ShapeRegistry, key: BrickKey) -> Option<BrickRef> {
        let shape = reg.get(key.shape)?;
        let (section, local) = split(key.pos);
        let s = self.sections.get(&section)?;
        let bounds = shape.placed_bounds(key.orient).translate(local.get());
        let mut found = None;
        s.query(reg, bounds, |slot, b| {
            if b.pos == local && b.kind.shape == key.shape && b.orient == key.orient {
                found = Some(BrickRef { section, slot });
            }
        });
        found
    }
}

fn to_world(section: SectionPos, b: SectionBrick) -> Brick {
    Brick {
        kind: b.kind,
        pos: section.origin() + b.pos.get().as_i64vec3(),
        orient: b.orient,
        flags: b.flags,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Colour;

    fn brick(reg: &ShapeRegistry, name: &str, pos: I64Vec3, orient: Orientation) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(0),
            },
            pos,
            orient,
            flags: BrickFlags::default(),
        }
    }

    #[test]
    fn rejects_overlap_across_section_border() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        // 2x4 along +Z from z = 620 reaches z = 660, into the next section.
        let a = brick(
            &reg,
            "brick_2x4",
            I64Vec3::new(0, 0, 620),
            Orientation::IDENTITY,
        );
        let r = w.place(&reg, a).unwrap();
        let b = brick(
            &reg,
            "brick_1x1",
            I64Vec3::new(10, 0, 650),
            Orientation::IDENTITY,
        );
        assert_eq!(w.place(&reg, b), Err(PlaceError::Overlap(r)));
        // Directly next to it is fine, and so is on top.
        let c = brick(
            &reg,
            "brick_1x1",
            I64Vec3::new(20, 0, 650),
            Orientation::IDENTITY,
        );
        let d = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(10, 12, 650),
            Orientation::IDENTITY,
        );
        w.place(&reg, c).unwrap();
        w.place(&reg, d).unwrap();
    }

    #[test]
    fn negative_coordinates_and_rotation() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        // Turned 90°, a 2x4 is 40 wide in X and 20 deep in Z.
        let a = brick(
            &reg,
            "brick_2x4",
            I64Vec3::new(-30, -12, -10),
            Orientation::yaw(1),
        );
        w.place(&reg, a).unwrap();
        let inside = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(0, -4, 0),
            Orientation::IDENTITY,
        );
        assert!(matches!(w.place(&reg, inside), Err(PlaceError::Overlap(_))));
        let past = brick(
            &reg,
            "plate_1x1",
            I64Vec3::new(10, -4, 0),
            Orientation::IDENTITY,
        );
        w.place(&reg, past).unwrap();
    }

    #[test]
    fn find_by_key_and_remove() {
        let reg = ShapeRegistry::builtin();
        let mut w = World::new();
        let a = brick(
            &reg,
            "brick_2x2",
            I64Vec3::new(-640, 0, 5),
            Orientation::yaw(2),
        );
        let r = w.place(&reg, a).unwrap();
        assert_eq!(w.find(&reg, a.key()), Some(r));
        assert_eq!(w.get(r), Some(a));
        assert_eq!(w.remove(&reg, r), Some(a));
        assert_eq!(w.find(&reg, a.key()), None);
        w.place(&reg, a).unwrap();
    }
}
