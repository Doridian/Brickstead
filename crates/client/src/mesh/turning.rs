//! The turning parts of a section, meshed on their own (§5.5), and the leaves
//! of doors that are being opened or shut.

use brickstead_common::kinetic::KineticKind;
use brickstead_common::lattice::SectionPos;
use brickstead_common::section::{Section, SectionBrick};
use brickstead_common::shape::{BrickKind, BrickShape, DOORS, ShapeRegistry};
use brickstead_common::world::{Brick, World};
use glam::{DVec3, I64Vec3, IVec3};

use super::{SectionMesh, mesh_section, mesh_section_with};

/// The setting a door has in what's to be drawn while it swings.
pub const SWINGING: u32 = 1;
/// A door without its leaf.
const FRAME: &str = "door_frame_1x4x6";

/// What a part turns by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    /// What drives it.
    Power,
    /// The clock, as the beam does that a lamp hood lets out.
    Clock,
    /// Somebody's hand: a door's leaf, meshed as it stands open or shut.
    Hand { open: bool },
}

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
    pub by: By,
}

/// Section `pos`'s turning parts drawn turning, each meshed alone.
pub fn turning(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Turner> {
    let Some(section) = world.section(pos) else {
        return Vec::new();
    };
    // Hardly any section has any.
    let spins = |kind: BrickKind| {
        let shape = reg.get(kind.shape);
        shape.is_some_and(|s| s.kinetic.is_some_and(|k| k.spins))
    };
    let mut leaves = leaves(reg, section, pos);
    if !section.kinds().any(spins) {
        return leaves;
    }
    let origin = pos.origin();
    let parts = section.iter().filter_map(|(_, b)| {
        let brick = Brick {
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
            by: match kind {
                KineticKind::Hood => By::Clock,
                _ => By::Power,
            },
        })
    });
    leaves.extend(parts);
    leaves
}

/// How many of `b`'s faces are drawn where it stands: of a door that swings,
/// only its frame's, which come first.
pub(super) fn still_faces(reg: &ShapeRegistry, b: &SectionBrick, sh: &BrickShape) -> usize {
    if b.state == SWINGING && sh.is_door() {
        let frame = reg.by_name(FRAME).and_then(|id| reg.get(id));
        return frame.map_or(0, |f| f.faces.len());
    }
    sh.faces.len()
}

/// The leaves of the doors in `section` that swing.
fn leaves(reg: &ShapeRegistry, section: &Section, pos: SectionPos) -> Vec<Turner> {
    let door = |kind: BrickKind| reg.get(kind.shape).is_some_and(|s| s.is_door());
    if !section.kinds().any(door) {
        return Vec::new();
    }
    let alone = |b: &SectionBrick, state: u32| {
        let mut world = World::new();
        let brick = Brick {
            kind: b.kind,
            pos: pos.origin() + b.pos.get().as_i64vec3(),
            orient: b.orient,
            flags: b.flags,
            state,
        };
        world.place(reg, brick).ok()?;
        Some(mesh_section_with(reg, &world, pos, true))
    };
    let leaf = |b: SectionBrick| {
        let (all, frame) = (alone(&b, 0)?, alone(&b, SWINGING)?);
        let mut mesh = SectionMesh {
            glass_free: all.glass_free,
            ..Default::default()
        };
        let glass_from = all.free.len() - all.glass_free as usize;
        for (k, q) in all.free.into_iter().enumerate() {
            if !frame.free.contains(&q) {
                mesh.free.push(q);
            } else if k >= glass_from {
                mesh.glass_free -= 1;
            }
        }
        let shape = reg.get(b.kind.shape)?;
        // Its hinge, in the middle of how thick it is, and where the open
        // one turns round into the shut one.
        let hinge = b.orient.apply(IVec3::new(3, 0, 5)) + shape.placement_offset(b.orient);
        let at = pos.origin() + (b.pos.get() + hinge).as_i64vec3();
        Some(Turner {
            at,
            pivot: at.as_dvec3(),
            axis: b.orient.apply(IVec3::Y).as_dvec3(),
            mesh,
            wheel: None,
            spin: None,
            train: None,
            by: By::Hand {
                open: shape.name == DOORS[1],
            },
        })
    };
    let swings = section.iter().map(|(_, b)| b);
    let swings = swings.filter(|b| b.state == SWINGING && door(b.kind));
    swings.filter_map(leaf).collect()
}

#[cfg(test)]
mod tests {
    use brickstead_common::orientation::Orientation;
    use brickstead_common::power::flipped;
    use brickstead_common::section::BrickFlags;
    use glam::DQuat;

    use super::super::FreeQuad;
    use super::*;

    fn corners(q: &FreeQuad, by: impl Fn(DVec3) -> DVec3) -> [[i64; 3]; 4] {
        let mut all = q.corners.map(|c| {
            let at = [c & 1023, c >> 10 & 1023, c >> 20 & 1023].map(f64::from);
            by(DVec3::from_array(at)).round().as_i64vec3().to_array()
        });
        all.sort_unstable();
        all
    }

    /// Turned by a quarter about its hinge the open leaf is the shut one,
    /// whichever way the door's set, and the frame stays where it is.
    #[test]
    fn a_door_swings_about_its_hinge() {
        let reg = ShapeRegistry::builtin();
        let section = SectionPos::default();
        for turn in 0..4 {
            let shut = Brick {
                kind: BrickKind {
                    shape: reg.by_name(DOORS[0]).unwrap(),
                    colour: brickstead_common::shape::Colour(0),
                },
                pos: I64Vec3::new(200, 48, 200),
                orient: Orientation::yaw(turn),
                flags: BrickFlags::default(),
                state: SWINGING,
            };
            let drawn = |b: Brick| {
                let mut world = World::new();
                world.place(&reg, b).unwrap();
                let still = mesh_section_with(&reg, &world, section, true);
                let mut leaves = turning(&reg, &world, section);
                assert_eq!(leaves.len(), 1);
                (still, leaves.remove(0))
            };
            let (frame, leaf) = drawn(shut);
            let (frame_open, open) = drawn(flipped(&reg, &shut).unwrap());
            assert_eq!(leaf.by, By::Hand { open: false });
            assert_eq!(open.by, By::Hand { open: true });
            let same = |a: &SectionMesh, b: &SectionMesh, by: &dyn Fn(DVec3) -> DVec3| {
                let set = |m: &SectionMesh, by: &dyn Fn(DVec3) -> DVec3| {
                    let mut all: Vec<_> = m.free.iter().map(|q| corners(q, by)).collect();
                    all.sort_unstable();
                    all
                };
                assert!(!a.free.is_empty());
                assert_eq!(set(a, by), set(b, &|p| p));
            };
            same(&frame_open, &frame, &|p| p);
            assert_eq!((leaf.at, leaf.axis), (open.at, open.axis));
            let rot = DQuat::from_axis_angle(open.axis, std::f64::consts::FRAC_PI_2);
            same(&open.mesh, &leaf.mesh, &|p| {
                open.pivot + rot * (p - open.pivot)
            });
            assert!(leaf.mesh.glass_free > 0 && leaf.mesh.studs.is_empty());
        }
    }
}
