//! The turning parts of a section, meshed on their own (§5.5).

use brickstead_common::kinetic::KineticKind;
use brickstead_common::lattice::SectionPos;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;
use glam::{DVec3, I64Vec3};

use super::{SectionMesh, mesh_section};

/// A turning part of a section, drawn on its own so it can turn: its
/// brick's position (which names it), the point and world axis it turns
/// about, and its mesh, relative to the section's origin.
pub struct Turner {
    pub at: I64Vec3,
    pub pivot: DVec3,
    pub axis: DVec3,
    pub mesh: SectionMesh,
    /// A wheel's radius: on a moving construct it rolls as it goes.
    pub wheel: Option<f64>,
    /// A propeller's speed on a construct (rad/s, about `axis`): it turns
    /// while the construct moves. None if it stands.
    pub spin: Option<f32>,
    /// On a construct: the turning train it's in (its first part's
    /// brick), and how fast it turns about `axis` per turn of that.
    pub train: Option<(I64Vec3, f32)>,
    /// A lamp hood: it turns by the clock, as the beam does that it lets out.
    pub hood: bool,
}

/// Section `pos`'s turning parts drawn turning, each meshed alone.
pub fn turning(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Turner> {
    let Some(section) = world.section(pos) else {
        return Vec::new();
    };
    // Hardly any section has any.
    let spins = |kind: brickstead_common::shape::BrickKind| {
        let shape = reg.get(kind.shape);
        shape.is_some_and(|s| s.kinetic.is_some_and(|k| k.spins))
    };
    if !section.kinds().any(spins) {
        return Vec::new();
    }
    let origin = pos.origin();
    section
        .iter()
        .filter_map(|(_, b)| {
            let brick = brickstead_common::world::Brick {
                kind: b.kind,
                pos: origin + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            };
            let (pivot, axis) = brickstead_common::kinetic::pivot(reg, &brick)?;
            let mut alone = World::new();
            alone.place(reg, brick).ok()?;
            let kind = reg.get(brick.kind.shape)?.kinetic?.kind;
            let wheel = match kind {
                KineticKind::Wheel(r) => Some(r as f64),
                _ => None,
            };
            Some(Turner {
                at: brick.pos,
                pivot,
                axis,
                mesh: mesh_section(reg, &alone, pos),
                wheel,
                spin: None,
                train: None,
                hood: kind == KineticKind::Hood,
            })
        })
        .collect()
}
