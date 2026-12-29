use super::*;
use crate::colour as c;
use crate::orientation::Orientation;
use crate::shape::BrickKind;

fn brick(reg: &ShapeRegistry, name: &str, colour: Colour, at: [i64; 3]) -> Brick {
    Brick {
        kind: BrickKind {
            shape: reg.by_name(name).unwrap(),
            colour,
        },
        pos: I64Vec3::from_array(at),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    }
}

/// The lamp at (20, 12, 20) in a box of `colour`, but for the sides `open`.
fn boxed(colour: Colour, behind: Colour, open: &[[i64; 3]]) -> Option<Beam> {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for d in Dir::ALL.map(|d| d.vec().as_i64vec3().to_array()) {
        if open.contains(&d) {
            continue;
        }
        let at = [20 + 20 * d[0], 12 + 12 * d[1], 20 + 20 * d[2]];
        let colour = if d == [-1, 0, 0] { behind } else { colour };
        world
            .place(&reg, brick(&reg, "brick_2x2", colour, at))
            .unwrap();
    }
    let lamp = brick(&reg, "brick_2x2", c::LAMP, [20, 12, 20]);
    world.place(&reg, lamp).unwrap();
    thrown(&reg, &world, &lamp).map(|b| b.0)
}

const AHEAD: [i64; 3] = [1, 0, 0];

#[test]
fn a_lamp_open_on_one_side_throws_a_beam_there() {
    let b = boxed(c::ROCK, c::ROCK, &[AHEAD]).expect("a beam");
    assert_eq!(
        (b.at, b.along, b.turn),
        ([40.0, 18.0, 30.0], [1.0, 0.0, 0.0], None)
    );
    assert!(b.sane());
    assert_eq!(boxed(c::ROCK, c::ROCK, &[]), None);
    assert_eq!(boxed(c::ROCK, c::ROCK, &[AHEAD, [0, 1, 0]]), None);
    assert_eq!(boxed(c::ROCK, c::ROCK, &[AHEAD, [-1, 0, 0]]), None);
}

#[test]
fn glass_shuts_nothing_in_and_a_mirror_throws_it_further() {
    assert_eq!(boxed(c::GLASS, c::ROCK, &[AHEAD]), None);
    let (plain, mirror) = (
        boxed(c::ROCK, c::ROCK, &[AHEAD]).unwrap(),
        boxed(c::ROCK, c::METAL, &[AHEAD]).unwrap(),
    );
    assert!(mirror.reach > 2 * plain.reach);
}

/// What's in front of it matters no less than what's round it.
#[test]
fn a_wall_right_before_it_leaves_no_beam() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for d in Dir::ALL.map(|d| d.vec().as_i64vec3()) {
        let gap = if d == I64Vec3::X { 30 } else { 20 };
        let at = I64Vec3::new(20, 12, 20) + d * I64Vec3::new(gap, 12, 20);
        world
            .place(&reg, brick(&reg, "brick_2x2", c::ROCK, at.to_array()))
            .unwrap();
    }
    let lamp = brick(&reg, "brick_2x2", c::LAMP, [20, 12, 20]);
    world.place(&reg, lamp).unwrap();
    assert_eq!(thrown(&reg, &world, &lamp), None);
}

/// Stood up with a lamp hung into it from a lid.
#[test]
fn a_hood_turns_the_beam_of_the_lamp_in_it() {
    let reg = ShapeRegistry::builtin();
    let up = Orientation::all()
        .find(|o| o.apply_dir(Dir::PosZ) == Dir::PosY && o.apply_dir(Dir::PosY) == Dir::PosZ)
        .or_else(|| Orientation::all().find(|o| o.apply_dir(Dir::PosZ) == Dir::PosY))
        .unwrap();
    let mut world = World::new();
    let hood = Brick {
        orient: up,
        ..brick(&reg, "lamp_hood", c::METAL, [0, 0, 0])
    };
    world.place(&reg, hood).unwrap();
    let lid = brick(&reg, "brick_2x2", c::COPPER, [10, 28, 10]);
    world.place(&reg, lid).unwrap();
    let lamp = brick(&reg, "round_brick_2x2", c::LAMP, [10, 16, 10]);
    world.place(&reg, lamp).unwrap();
    let (b, by) = thrown(&reg, &world, &lamp).expect("a beam");
    assert_eq!(by, Some(hood.pos));
    assert_eq!(b.at, [20.0, 22.0, 20.0]);
    let open = up.apply_dir(Dir::PosY).vec().as_vec3().to_array();
    assert_eq!(b.along, open);
    assert_eq!(
        b.turn,
        Some(Turn {
            axis: 1,
            speed: 0.0
        })
    );
    assert!(b.reach > 4000);
    // A quarter of its turn later it points a quarter of the way round.
    let speed = std::f32::consts::TAU / 8.0;
    let b = Beam {
        turn: Some(Turn { axis: 1, speed }),
        ..b
    };
    let (was, is) = (b.along(1e6), b.along(1e6 + 2.0));
    assert!(was.dot(is).abs() < 1e-6 && was.y.abs() < 1e-9);
}
