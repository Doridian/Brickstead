//! How other players look: a small figure built from bricks, meshed once
//! like any section and drawn wherever a player is.

use glam::{DVec3, I64Vec3};
use superbrick_common::colour::{BLUE, RED, YELLOW};
use superbrick_common::lattice::SectionPos;
use superbrick_common::orientation::Orientation;
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::{BrickKind, ShapeRegistry};
use superbrick_common::world::{Brick, World};

use crate::mesh::{SectionMesh, mesh_section};

/// Where the figure is built inside its section, clear of the borders.
const BASE: I64Vec3 = I64Vec3::new(100, 100, 100);

/// The player's eye relative to the figure's minimum corner: the middle of
/// its head.
const EYE: DVec3 = DVec3::new(10.0, 54.0, 5.0);

/// The figure's mesh, in section (0, 0, 0).
pub fn mesh(reg: &ShapeRegistry) -> SectionMesh {
    let shape = |name| reg.by_name(name).expect("built-in shape");
    let (body, head) = (shape("brick_1x2"), shape("brick_1x1"));
    let parts = [
        (body, BLUE, I64Vec3::new(0, 0, 0)),
        (body, BLUE, I64Vec3::new(0, 12, 0)),
        (body, RED, I64Vec3::new(0, 24, 0)),
        (body, RED, I64Vec3::new(0, 36, 0)),
        (head, YELLOW, I64Vec3::new(5, 48, 0)),
    ];
    let mut world = World::new();
    for (shape, colour, pos) in parts {
        world
            .place(
                reg,
                Brick {
                    kind: BrickKind { shape, colour },
                    pos: BASE + pos,
                    // Two studs wide along x.
                    orient: if shape == body {
                        Orientation::yaw(1)
                    } else {
                        Orientation::IDENTITY
                    },
                    flags: BrickFlags::default(),
                },
            )
            .expect("the figure's bricks don't overlap");
    }
    mesh_section(reg, &world, SectionPos(Default::default()))
}

/// Where to draw the figure's section so its eye is at `eye`.
pub fn origin(eye: DVec3) -> DVec3 {
    eye - EYE - BASE.as_dvec3()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figure_meshes() {
        let m = mesh(&ShapeRegistry::builtin());
        assert!(m.quads.len() >= 6);
        // The head sits between the shoulder studs; at least its own shows.
        assert!(!m.studs.is_empty());
    }
}
