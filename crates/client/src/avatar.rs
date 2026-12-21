//! How other players look: a small figure built from bricks, meshed once
//! like any section and drawn wherever a player is.

use glam::{DQuat, DVec3, I64Vec3};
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
                    state: 0,
                },
            )
            .expect("the figure's bricks don't overlap");
    }
    mesh_section(reg, &world, SectionPos(Default::default()))
}

/// Where to draw the figure's section, and turned how, so its eye is at
/// `eye` and it faces `yaw` (radians about +Y, 0 along -Z).
pub fn origin(eye: DVec3, yaw: f32) -> (DVec3, DQuat) {
    let rot = DQuat::from_rotation_y(yaw as f64);
    (eye - rot * (EYE + BASE.as_dvec3()), rot)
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

    #[test]
    fn a_turned_figure_keeps_its_eye_in_place() {
        let eye = DVec3::new(1000.0, 50.0, -300.0);
        for yaw in [0.0, 1.0, std::f32::consts::PI, -2.0] {
            let (origin, rot) = origin(eye, yaw);
            let drawn = origin + rot * (EYE + BASE.as_dvec3());
            assert!((drawn - eye).length() < 1e-9, "{yaw}: {drawn}");
        }
        // Facing +x, the figure's width runs along z.
        let (_, rot) = origin(eye, -std::f32::consts::FRAC_PI_2);
        assert!((rot * DVec3::X - DVec3::Z).length() < 1e-6);
    }
}
