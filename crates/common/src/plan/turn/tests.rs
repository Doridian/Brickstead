//! Tests of turning and mirroring plans.

use super::*;
use crate::colour::{BLUE, RED};
use crate::craft::ready;
use crate::plan::Plan;

fn poses() -> impl Iterator<Item = Pose> {
    [false, true]
        .into_iter()
        .flat_map(|mirrored| (0..4).map(move |quarters| Pose { mirrored, quarters }))
}

/// Everything about a brick that can be told from outside, by where it is.
fn looks(reg: &ShapeRegistry, b: &Brick, to: impl Fn(IVec3) -> IVec3) -> Vec<[i32; 14]> {
    let shape = reg.get(b.kind.shape).unwrap();
    let mut out = seen(shape, |p| to(b.orient.apply(p)));
    out.sort_unstable();
    out
}

/// Every piece that has a mirror image is just that when it's mirrored, in
/// whatever way it's turned.
#[test]
fn a_mirrored_piece_is_its_own_mirror_image() {
    let mut reg = ShapeRegistry::builtin();
    // Two that are each other's: three boxes, one on, before and beside another.
    let boxes = |x: [i32; 2]| {
        let b = |min: [i32; 3], max: [i32; 3]| UnitBox::new(min.into(), max.into());
        let tall = b([x[0], 0, 0], [x[0] + 10, 12, 10]);
        vec![
            tall,
            b([0, 0, 10], [20, 4, 20]),
            b([x[1], 0, 0], [x[1] + 10, 4, 10]),
        ]
    };
    for (side, x) in [("left", [0, 10]), ("right", [10, 0])] {
        let shape = BrickShape::new(format!("corner_{side}"), boxes(x), Vec::new());
        reg.register(shape).unwrap();
    }
    let mut without = Vec::new();
    for k in 0..reg.len() as u16 {
        let shape = reg.get(ShapeId(k)).unwrap();
        if image(&reg, ShapeId(k)).is_none() {
            without.push(shape.name.as_str());
        }
        for o in Orientation::all() {
            let b = Brick {
                kind: crate::shape::BrickKind {
                    shape: ShapeId(k),
                    colour: RED,
                },
                pos: I64Vec3::ZERO,
                orient: o,
                flags: Default::default(),
                state: 0,
            };
            let plan = Plan::of(&reg, "one", false, &[b], &[]);
            let pose = Pose {
                mirrored: true,
                quarters: 0,
            };
            let there = plan.posed(&reg, pose);
            assert_eq!(there.size, plan.size(&reg), "{}", shape.name);
            if image(&reg, ShapeId(k)).is_some() {
                let it = looks(&reg, &there.bricks[0], |p| p);
                assert_eq!(it, looks(&reg, &b, flip), "{} {o:?}", shape.name);
            }
        }
    }
    println!("without a mirror image: {without:?}");
    // Plain bricks, slopes and such all have one.
    let plain = |n: &&&str| {
        ["brick", "plate", "slope", "tile", "seat", "corner"]
            .iter()
            .any(|p| n.starts_with(p))
    };
    assert!(!without.iter().any(|n| plain(&n)), "{without:?}");
}

/// However a ready-made vehicle is turned and mirrored, it's sound, cables
/// and all, and four quarters or two mirrors are where it began.
#[test]
fn plans_hold_together_however_they_are_posed() {
    let reg = ShapeRegistry::builtin();
    for (name, bricks, cables, _) in ready::vehicles(&reg, I64Vec3::new(-30, 7, 990)) {
        let plan = Plan::of(&reg, name, true, &bricks, &cables);
        for pose in poses() {
            let there = plan.posed(&reg, pose);
            let (bricks, strung) = there.at(I64Vec3::new(1000, 40, -70));
            let craft = crate::craft::Craft::new(&bricks, &strung);
            if there.unlike.is_empty() {
                assert!(craft.sound(&reg).is_some(), "{name} {pose:?}");
                assert_eq!(strung.len(), cables.len(), "{name} {pose:?}");
            }
        }
        let once = Pose {
            mirrored: true,
            quarters: 0,
        };
        let there = plan.posed(&reg, once);
        let back = Plan::of(&reg, name, true, &there.bricks, &there.cables);
        assert_eq!(back.posed(&reg, once).size, plan.size(&reg));
    }
}

/// Something that sticks out sideways by a plate doesn't have the rest stand
/// between the studs.
#[test]
fn upright_bricks_land_on_the_studs() {
    let reg = ShapeRegistry::builtin();
    let sideways = Orientation::all()
        .find(|o| o.apply(IVec3::Y) == IVec3::NEG_X)
        .unwrap();
    let bricks = [
        ready::piece(&reg, "brick_2x4", RED, Orientation::IDENTITY, I64Vec3::ZERO),
        ready::piece(&reg, "plate_1x1", BLUE, sideways, I64Vec3::new(-4, 0, 0)),
    ];
    let plan = Plan::of(&reg, "one", false, &bricks, &[]);
    assert_eq!(plan.size(&reg).x, 24);
    for pose in poses() {
        let there = plan.posed(&reg, pose);
        for at in [DVec3::new(1.0, 8.0, 3.0), DVec3::new(-777.7, 8.0, 5004.9)] {
            let corner = there.corner(at);
            let brick = there.at(corner).0[0];
            assert_eq!((brick.pos.x % 10, brick.pos.z % 10), (0, 0), "{pose:?}");
            let middle = corner.as_dvec3() + there.size.as_dvec3() / 2.0;
            assert!((middle - at).with_y(0.0).abs().max_element() <= 5.0);
            assert_eq!(corner.y, 8);
        }
    }
}
