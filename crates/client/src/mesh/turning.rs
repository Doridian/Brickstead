//! The turning parts of a section, meshed on their own (§5.5).

use std::sync::OnceLock;

use brickstead_common::colour;
use brickstead_common::lattice::SectionPos;
use brickstead_common::orientation::Dir;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{BrickKind, BrickShape, ShapeId, ShapeRegistry};
use brickstead_common::world::{Brick, World};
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
    /// A lighthouse lamp's mirror: it turns by the clock, a beam before it.
    pub sweep: Option<Sweep>,
}

/// Which way a lighthouse lamp's light goes when its mirror isn't turned, and
/// whether it was lit when it was meshed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub along: DVec3,
    pub lit: bool,
}

/// The mirror's shape, which is no piece to build with, and the pieces with it
/// added to them. (Meshing looks for some of those, whatever it's to mesh.)
fn mirrors() -> &'static (ShapeRegistry, ShapeId) {
    static MIRRORS: OnceLock<(ShapeRegistry, ShapeId)> = OnceLock::new();
    MIRRORS.get_or_init(|| {
        let mut reg = ShapeRegistry::builtin();
        let mirror = reg.register(brickstead_common::pieces::mirror());
        (reg, mirror.expect("there's no such piece"))
    })
}

/// The mirror of a lighthouse's lamp.
pub(super) fn mirror() -> &'static BrickShape {
    let (reg, mirror) = mirrors();
    reg.get(*mirror).expect("registered")
}

/// The turning mirror of the lighthouse lamp `b`.
fn sweeping(reg: &ShapeRegistry, b: &Brick, pos: SectionPos) -> Option<Turner> {
    let shape = reg.get(b.kind.shape).filter(|s| s.sweeps)?;
    // Standing up it's meshed as if it weren't turned, so that how it stands
    // in the end is by the clock alone.
    let up = b.orient.apply_dir(Dir::PosY);
    let orient = match up {
        Dir::PosY => Orientation::default(),
        _ => b.orient,
    };
    let there = shape.placed_bounds(b.orient).to_world(b.pos);
    let (with_mirror, mirror) = mirrors();
    let mut alone = World::new();
    let brick = Brick {
        kind: BrickKind {
            shape: *mirror,
            colour: with_mirror.get(*mirror)?.paint.as_ref()?.base(),
        },
        orient,
        ..*b
    };
    alone.place(with_mirror, brick).ok()?;
    Some(Turner {
        at: b.pos,
        pivot: (there.min + there.max).as_dvec3() / 2.0,
        axis: up.vec().as_dvec3(),
        mesh: mesh_section(with_mirror, &alone, pos),
        wheel: None,
        spin: None,
        train: None,
        sweep: Some(Sweep {
            along: orient.apply_dir(Dir::PosZ).vec().as_dvec3(),
            lit: b.kind.colour == colour::LAMP,
        }),
    })
}

/// Section `pos`'s turning parts drawn turning, each meshed alone.
pub fn turning(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Turner> {
    let Some(section) = world.section(pos) else {
        return Vec::new();
    };
    // Hardly any section has any.
    let spins = |kind: brickstead_common::shape::BrickKind| {
        let shape = reg.get(kind.shape);
        shape.is_some_and(|s| s.sweeps || s.kinetic.is_some_and(|k| k.spins))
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
            if let Some(mirror) = sweeping(reg, &brick, pos) {
                return Some(mirror);
            }
            let (pivot, axis) = brickstead_common::kinetic::pivot(reg, &brick)?;
            let mut alone = World::new();
            alone.place(reg, brick).ok()?;
            let wheel = match reg.get(brick.kind.shape)?.kinetic?.kind {
                brickstead_common::kinetic::KineticKind::Wheel(r) => Some(r as f64),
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
                sweep: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour::{LAMP, LAMP_OFF};

    use super::*;

    /// A lighthouse lamp of `colour` at (20, 0, 40), turned by `yaw`.
    fn lamp(colour: brickstead_common::shape::Colour, yaw: u8) -> (ShapeRegistry, World) {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let brick = Brick {
            kind: BrickKind {
                shape: reg.by_name("lighthouse_lamp").unwrap(),
                colour,
            },
            pos: I64Vec3::new(20, 0, 40),
            orient: Orientation::yaw(yaw),
            flags: Default::default(),
            state: 0,
        };
        world.place(&reg, brick).unwrap();
        (reg, world)
    }

    #[test]
    fn a_lighthouse_lamps_mirror_turns_about_its_middle_however_it_stands() {
        let pos = SectionPos(glam::IVec3::ZERO);
        for yaw in 0..4 {
            for colour in [LAMP, LAMP_OFF] {
                let (reg, world) = lamp(colour, yaw);
                let all = turning(&reg, &world, pos);
                assert_eq!(all.len(), 1);
                let t = &all[0];
                assert_eq!((t.pivot, t.axis), (DVec3::new(30.0, 12.0, 50.0), DVec3::Y));
                assert!(!t.mesh.is_empty());
                let (along, lit) = (DVec3::Z, colour == LAMP);
                assert_eq!(t.sweep, Some(Sweep { along, lit }));
            }
        }
    }

    /// The bulb goes on and off; its foot stays as it is.
    #[test]
    fn only_the_bulb_of_a_lighthouse_lamp_is_lit() {
        let pos = SectionPos(glam::IVec3::ZERO);
        let colours = |colour| {
            let (reg, world) = lamp(colour, 0);
            let mesh = crate::mesh::mesh_section_with(&reg, &world, pos, true);
            let mut all: Vec<_> = mesh.free.iter().map(|q| q.colour_edges & 0xffff).collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let (on, off) = (colours(LAMP), colours(LAMP_OFF));
        let bulb = |c: brickstead_common::shape::Colour| c.0 as u32;
        assert!(on.contains(&bulb(LAMP)) && !on.contains(&bulb(LAMP_OFF)));
        assert!(off.contains(&bulb(LAMP_OFF)) && !off.contains(&bulb(LAMP)));
        assert_eq!((on.len(), off.len()), (3, 3));
    }
}
