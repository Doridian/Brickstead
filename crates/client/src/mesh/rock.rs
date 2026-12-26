//! The block of rock that stands in for a section of the deep we aren't sent
//! (`terrain/buried.rs`), and what it hides.

use std::sync::{Arc, OnceLock};

use brickstead_common::colour;
use brickstead_common::lattice::{
    LocalPos, SECTION_SIZE, SectionPos, UNITS_PER_BRICK, UNITS_PER_PLATE, UnitBox,
};
use brickstead_common::section::{Section, SectionBrick};
use brickstead_common::shape::{BrickKind, ShapeRegistry};
use brickstead_common::world::World;
use glam::IVec3;

use super::side::{Planes, faces};

/// How far bricks reach out of their section. There's nothing open so near
/// one that isn't sent (`WorldGen::deep_shown`), so all that's this near to
/// one is out of sight, whether what fills it is ours or its own.
const OVER: i32 = 80;

/// A section that's full: one for all of them.
pub fn block(reg: &ShapeRegistry) -> &'static Arc<Section> {
    static BLOCK: OnceLock<Arc<Section>> = OnceLock::new();
    BLOCK.get_or_init(|| {
        let brick = |shape, pos| SectionBrick {
            kind: BrickKind {
                shape,
                colour: colour::DEEP_ROCK,
            },
            pos: LocalPos::new(pos),
            orient: Default::default(),
            flags: Default::default(),
            state: 0,
        };
        let layer = |name, y| {
            let shape = reg.by_name(name).expect("built in");
            let size = reg.get(shape).expect("just found").bounds.max;
            let across = |n: i32| (0..SECTION_SIZE / n).map(move |k| k * n);
            across(size.z)
                .flat_map(move |z| across(size.x).map(move |x| IVec3::new(x, y, z)))
                .map(move |p| brick(shape, p))
        };
        let courses = SECTION_SIZE / UNITS_PER_BRICK;
        let bricks = (0..courses).flat_map(|c| layer("brick_4x8", c * UNITS_PER_BRICK));
        let left = (courses * UNITS_PER_BRICK..SECTION_SIZE).step_by(UNITS_PER_PLATE as usize);
        let plates = left.flat_map(|y| layer("plate_2x4", y));
        Arc::new(Section::of(reg, bricks.chain(plates)))
    })
}

/// Take the faces off `layers`, of section `pos`, that are in blocks round it
/// or against them. (Rock isn't laid to end where a section does, so looking
/// for the block's own faces against them isn't enough.)
pub(super) fn hide(reg: &ShapeRegistry, world: &World, pos: SectionPos, layers: &mut [Planes; 3]) {
    for d in (0..27).map(|k| IVec3::new(k % 3, k / 3 % 3, k / 9) - 1) {
        let there = world.section_arc(SectionPos(pos.0 + d));
        if !there.is_some_and(|s| Arc::ptr_eq(s, block(reg))) {
            continue;
        }
        let at = d * SECTION_SIZE;
        let rock = UnitBox::new(at - OVER, at + SECTION_SIZE + OVER);
        for (face, _, rect) in faces(rock) {
            let axis = face as usize / 2;
            let within = rock.min[axis]..=rock.max[axis];
            for (f, plane, side) in layers.iter_mut().flat_map(|l| &mut l.sides) {
                if *f == face && within.contains(plane) {
                    side.hide.push(rect);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::mesh_section_with;
    use brickstead_worldgen::{WorldGen, realms};

    /// Rock as it's generated, reaching out of its section and with gaps
    /// where what's beside it reaches in, has no faces if that's all rock we
    /// aren't sent; and all of a hole's, if there's one.
    #[test]
    fn whats_shut_in_by_rock_has_no_faces() {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(1, &reg);
        let mut looked = 0;
        for x in 0..40 {
            let pos = SectionPos(IVec3::new(x, -40, 0));
            let layer = brickstead_common::layer::Layer::of(pos.0.y);
            let open = realms::pocket(1, pos.origin()).is_some();
            if wg.deep_shown(layer, x, 0) != 0 || open {
                continue;
            }
            // (Crystal shows what's behind it.)
            let plain = |mut b: SectionBrick| {
                b.kind.colour = colour::DEEP_ROCK;
                b
            };
            let rock = wg.generate(&reg, pos);
            let rock = Section::of(&reg, rock.iter().map(|(_, b)| plain(b)));
            let mut world = World::new();
            for d in (0..27).map(|k| IVec3::new(k % 3, k / 3 % 3, k / 9) - 1) {
                world.insert_section(SectionPos(pos.0 + d), block(&reg).clone());
            }
            world.insert_section(pos, rock);
            let mesh = |w: &World| mesh_section_with(&reg, w, pos, true);
            let shut = mesh(&world);
            assert_eq!((shut.quads.len(), shut.studs.len()), (0, 0), "{x}");

            let middle = UnitBox::new(IVec3::splat(300), IVec3::splat(330));
            let mut dug = Vec::new();
            world.query(&reg, middle.to_world(pos.origin()), |r, _| dug.push(r));
            for r in dug {
                world.remove(&reg, r);
            }
            let holed = mesh(&world);
            assert!(holed.quads.len() >= 6 && holed.quads.len() < 400);
            looked += 1;
        }
        assert!(looked > 5, "{looked}");
    }
}
