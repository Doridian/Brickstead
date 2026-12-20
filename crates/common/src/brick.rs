//! Brick placeholders. The world is built from premade brick shapes on a
//! fine grid, not unit cubes.

use glam::{IVec3, UVec3};

/// Size of one grid unit ("stud") in world-space metres.
pub const STUD_SIZE: f32 = 0.1;

/// Rotation of a placed brick around the vertical axis, in 90° steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

/// Index into the brick shape registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BrickShapeId(pub u16);

/// A brick shape's footprint, in studs.
#[derive(Clone, Debug)]
pub struct BrickShape {
    pub name: &'static str,
    pub size: UVec3,
}

/// A brick placed in the world.
#[derive(Clone, Copy, Debug)]
pub struct PlacedBrick {
    pub shape: BrickShapeId,
    /// Grid position of the brick's minimum corner.
    pub origin: IVec3,
    pub rotation: Rotation,
}
