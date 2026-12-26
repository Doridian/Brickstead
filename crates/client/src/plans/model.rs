//! A plan as it looks: its meshes, for its picture and its ghost.

use brickstead_common::cable::Cable;
use brickstead_common::lattice::SectionPos;
use brickstead_common::shape::{Colour, ShapeRegistry};
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3};

use crate::mesh::{SectionMesh, mesh_section};

/// Its meshes, and where each starts from its lowest corner.
#[derive(Default)]
pub struct Model {
    pub parts: Vec<(DVec3, SectionMesh)>,
    /// How big all of it is (units).
    pub size: DVec3,
}

/// A thing this big (units) has studs too small to see in a small picture.
const STUDS_TO: f64 = 400.0;

impl Model {
    /// Of these, the lowest corner of the box round them at the origin.
    pub fn of(reg: &ShapeRegistry, bricks: &[Brick], strung: &[Cable], size: I64Vec3) -> Self {
        let mut world = World::new();
        for b in bricks {
            // (One that's in another isn't there.)
            let _ = world.place(reg, *b);
        }
        for c in strung.iter().filter(|c| c.valid()) {
            world.add_cable(c);
        }
        let mut sections: Vec<SectionPos> = world.sections().map(|s| s.0).collect();
        sections.sort_by_key(|s| s.0.to_array());
        let parts = sections.into_iter().map(|at| {
            let mesh = mesh_section(reg, &world, at);
            (at.origin().as_dvec3(), mesh)
        });
        Self {
            parts: parts.filter(|(_, m)| !m.is_empty()).collect(),
            size: size.as_dvec3(),
        }
    }

    /// Of these all in one colour, whatever they're painted.
    pub fn in_colour(reg: &ShapeRegistry, bricks: &[Brick], colour: Colour) -> Self {
        let mut all = Self::of(reg, bricks, &[], I64Vec3::ZERO);
        let colour = colour.0 as u32;
        for (_, mesh) in &mut all.parts {
            for q in &mut mesh.quads {
                q.colour = q.colour >> 16 << 16 | colour;
            }
            for s in &mut mesh.studs {
                s.face_colour = s.face_colour & 7 | colour << 3;
            }
            for f in &mut mesh.free {
                f.colour_edges = f.colour_edges >> 16 << 16 | colour;
            }
        }
        all
    }

    /// As it's seen in a small picture.
    pub fn small(mut self) -> Self {
        if self.size.max_element() > STUDS_TO {
            for (_, mesh) in &mut self.parts {
                mesh.studs.clear();
                (mesh.clear_studs, mesh.glass_studs) = (0, 0);
            }
        }
        self
    }
}
