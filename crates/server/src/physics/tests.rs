//! Tests of the physics alone.

use brickstead_common::shape::{BrickKind, Colour};

use std::ops::{Deref, DerefMut};

use brickstead_common::water::Fluid;

use super::drive::WHEEL_GIVE;
use super::pools::{Pool, Pools};
use super::solid::merged;
use super::*;

mod steady;

/// A world, and the physics in it.
struct Scene {
    p: Physics,
    world: World,
}

impl Scene {
    fn new(world: World) -> Self {
        Self {
            p: Physics::new(30),
            world,
        }
    }

    fn step(&mut self) {
        if self.p.arrange().is_some() {
            self.p.step(&self.world);
        }
    }
}

impl Deref for Scene {
    type Target = Physics;

    fn deref(&self) -> &Physics {
        &self.p
    }
}

impl DerefMut for Scene {
    fn deref_mut(&mut self) -> &mut Physics {
        &mut self.p
    }
}

/// A cave's water under the ground isn't one with a pond over it, and
/// only the pond's is found from in it.
#[test]
fn pools_over_one_another_are_apart() {
    let pool = |bottom, top, fluid| Pool {
        bottom,
        top,
        fluid,
        runs: [0; 2],
    };
    let (cave, pond) = (pool(-500, -400, Fluid::Water), pool(-20, 0, Fluid::Water));
    let lava = pool(-900, -800, Fluid::Lava);
    let columns = (0..256).map(|k| {
        if k == 0 {
            vec![lava, cave, pond]
        } else {
            Vec::new()
        }
    });
    let tile = Arc::new(ground::Wet::new(columns, None));
    let fluids = Pools::new(Map::from_iter([((0, 0), tile)]), None);
    let at = |y: f64| fluids.pool_at(DVec3::new(5.0, y, 5.0));
    assert_eq!(at(50.0), Some(pond));
    assert_eq!(at(-10.0), Some(pond));
    assert_eq!(at(-200.0), Some(cave));
    assert_eq!(at(-450.0), Some(cave));
    assert_eq!(at(-700.0), Some(lava));
    assert_eq!(at(-1000.0), None);
    assert_eq!(fluids.pool_at(DVec3::new(15.0, 0.0, 5.0)), None);
}

/// A wall of bricks in a bond is one box, one with a window a few, and
/// what they fill stays the same.
#[test]
fn boxes_that_make_up_a_bigger_one_are_one() {
    let bx = |x: i64, y: i64, w: i64| WorldBox {
        min: I64Vec3::new(x, y, 0),
        max: I64Vec3::new(x + w, y + 12, 20),
    };
    let volume =
        |b: &[WorldBox]| -> i64 { (b.iter().map(|b| (b.max - b.min).element_product())).sum() };
    let mut wall = Vec::new();
    for y in 0..6 {
        let shift = y % 2 * 20;
        wall.extend((0..5).map(|x| bx(x * 40 + shift, y * 12, 40)));
        wall.push(bx(if shift > 0 { 0 } else { 200 }, y * 12, 20));
    }
    let whole = merged(wall.clone());
    assert_eq!(whole.len(), 1, "{whole:?}");
    assert_eq!(volume(&whole), volume(&wall));
    wall.retain(|b| b.min.y != 24 || b.min.x != 80);
    let holed = merged(wall.clone());
    assert!((4..=5).contains(&holed.len()), "{holed:?}");
    assert_eq!(volume(&holed), volume(&wall));
    for (i, a) in holed.iter().enumerate() {
        let on = |b: &WorldBox| a.min.cmplt(b.max).all() && b.min.cmplt(a.max).all();
        assert!(!holed[i + 1..].iter().any(on));
    }
}

#[test]
fn a_spun_body_turns_the_right_way() {
    let reg = ShapeRegistry::builtin();
    let mut p = Scene::new(World::new());
    let b = Brick {
        kind: BrickKind {
            shape: reg.by_name("brick_2x2").unwrap(),
            colour: Colour(1),
        },
        pos: I64Vec3::new(0, 1000, 0),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    let centre = I64Vec3::new(10, 1006, 10);
    // Spinning about -z: +y turns towards +x.
    let h = p.add_body(&reg, &[b], centre, DVec3::new(0.0, 0.0, -1.0), DVec3::ZERO);
    for _ in 0..10 {
        p.step();
    }
    let (_, rot) = p.pose(h);
    let up = rot * DVec3::Y;
    assert!(up.x > 0.2, "{up}");
}

fn plate(reg: &ShapeRegistry, at: [i64; 3]) -> Brick {
    Brick {
        kind: BrickKind {
            shape: reg.by_name("plate_6x6").unwrap(),
            colour: Colour(1),
        },
        pos: I64Vec3::from_array(at),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    }
}

/// A 6 × 6 plate on four wheels at its corners (none of them turning
/// it: their motors stand), dropped onto ground a step higher on its
/// left than its right.
fn on_a_step(speed: Option<f32>) -> (Scene, BodyId) {
    dropped_on_a_step(speed, 70)
}

/// As `on_a_step`, the plate dropped from `height`.The ground runs on
/// a long way ahead and behind, for it to drive along.
fn dropped_on_a_step(speed: Option<f32>, height: i64) -> (Scene, BodyId) {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for i in -3..3 {
        for j in -9..9 {
            world.place(&reg, plate(&reg, [i * 60, 0, j * 60])).unwrap();
            if i < 0 {
                for k in 1..4 {
                    world
                        .place(&reg, plate(&reg, [i * 60, k * 4, j * 60]))
                        .unwrap();
                }
            }
        }
    }
    let mut p = Scene::new(world);
    let centre = I64Vec3::new(0, height + 2, 0);
    let h = p.add_body(
        &reg,
        &[plate(&reg, [-30, height, -30])],
        centre,
        DVec3::ZERO,
        DVec3::ZERO,
    );
    let wheels = [(-25.0, -25.0), (25.0, -25.0), (-25.0, 25.0), (25.0, 25.0)]
        .map(|(x, z)| WheelDrive {
            at: DVec3::new(x, -2.0, z),
            axis: DVec3::X,
            radius: 15.0,
            width: 8.0,
            speed,
            torque: 1.0,
        })
        .to_vec();
    p.drive(
        h,
        Drive {
            wheels,
            ..Default::default()
        },
        DVec3::NEG_Z,
    );
    (p, h)
}

/// A wheel pushes no harder than its motors' torque over its radius:
/// with weak motors a car pulls away slower, getting up to the same
/// speed in the end.
#[test]
fn weak_motors_pull_away_slower() {
    let run = |torque: f32| {
        let (mut p, h) = on_a_step(Some(0.0));
        for _ in 0..90 {
            p.step();
        }
        let (start, _) = p.pose(h);
        let mut drive = p.loose(h).driver.as_ref().unwrap().drive.clone();
        for w in &mut drive.wheels {
            w.speed = Some(4.0);
            w.torque = torque;
        }
        p.drive(h, drive, DVec3::NEG_Z);
        let mut gone = Vec::new();
        for _ in 0..8 {
            for _ in 0..15 {
                p.step();
            }
            gone.push((p.pose(h).0 - start).with_y(0.0).length());
        }
        gone
    };
    // A light plate: its grip is a few hundredths of a newton.
    let (strong, weak) = (run(1.0), run(0.0005));
    assert!(
        weak[0] < strong[0] * 0.5,
        "pulls away slower: {weak:?} {strong:?}"
    );
    // Then rolls on: 4 rad/s at 15 units, 60 a second.
    let speed = |g: &[f64]| (g[7] - g[6]) * 2.0;

    assert!((speed(&strong) - 60.0).abs() < 10.0, "{strong:?}");
    assert!(speed(&weak) > 20.0, "{weak:?}");
}

/// A floor of plates of `colour` a long way ahead, and one of `kind` let go
/// on it.
fn on_a_floor(colour: Colour) -> (Scene, BodyId) {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    for i in -3..3 {
        for j in -14..4 {
            let mut b = plate(&reg, [i * 60, 0, j * 60]);
            b.kind.colour = colour;
            world.place(&reg, b).unwrap();
        }
    }
    let mut p = Scene::new(world);
    let centre = I64Vec3::new(0, 7, 0);
    let bricks = [plate(&reg, [-30, 5, -30])];
    let h = p.add_body(&reg, &bricks, centre, DVec3::ZERO, DVec3::ZERO);
    (p, h)
}

#[test]
fn what_is_pushed_slides_on_over_ice_and_not_over_rock() {
    use brickstead_common::colour::{ICE, ROCK};
    let slides = |colour| {
        let (mut p, h) = on_a_floor(colour);
        for _ in 0..30 {
            p.step();
        }
        let (from, _) = p.pose(h);
        let r = p.loose(h).handle;
        let yard = p.yard_mut(h);
        yard.rapier.bodies[r].set_linvel(Vec3::NEG_Z * 1.5, true);
        for _ in 0..90 {
            p.step();
        }
        from.z - p.pose(h).0.z
    };
    let (ice, rock) = (slides(ICE), slides(ROCK));
    assert!(ice > 80.0 && rock < 20.0, "{ice} on ice, {rock} on rock");
}

/// Ice laid among rock is cut apart from it, and the rest as ever.
#[test]
fn ice_and_rock_side_by_side_stay_two_boxes() {
    let (cell, side) = (super::solid::CELL, 16 * 10);
    let within = WorldBox {
        min: I64Vec3::ZERO,
        max: I64Vec3::splat(side),
    };
    let half = |x: i64| WorldBox {
        min: I64Vec3::new(x, 0, 0),
        max: I64Vec3::new(x + side / 2, cell.y, side),
    };
    let got = super::solid::ground(within, vec![half(0)], vec![half(side / 2)]);
    let icy: Vec<bool> = got.iter().map(|b| b.1 & super::solid::ICY != 0).collect();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(icy.contains(&true) && icy.contains(&false), "{got:?}");
    let both = super::solid::ground(within, vec![half(0), half(side / 2)], Vec::new());
    assert_eq!(both.len(), 1, "{both:?}");
}

/// Each wheel holds up its own corner: a car leans as the ground
/// under it does, and isn't stood level.
#[test]
fn a_car_leans_with_the_ground() {
    let (mut p, h) = on_a_step(Some(0.0));
    for _ in 0..90 {
        p.step();
    }
    let (was, _) = p.pose(h);
    for _ in 0..30 {
        p.step();
    }
    let (at, rot) = p.pose(h);
    let up = rot * DVec3::Y;
    // 12 units higher on its left, 50 between its wheels.
    assert!(up.x > 0.15, "leans to its lower right: {up}");
    // Its wheels touch the ground: each axle a radius (and half its
    // travel) over the ground under it, give or take how far its
    // springs are squeezed by its lean, and never into it.
    for (x, ground) in [(-25.0, 16.0), (25.0, 4.0)] {
        let axle = at + rot * DVec3::new(x, -2.0, 0.0);
        let over = axle.y - ground - 15.0;
        assert!(
            (-0.5..4.0).contains(&over),
            "wheel at {x} {over} over the ground"
        );
    }
    // Settled where it landed, astride the step, not sliding off it.
    assert!(at.distance(was) < 1.0, "at rest: {was} -> {at}");
    assert!(at.x.abs() < 25.0, "astride: {at}");
}

/// A wheel's collider is round about its axle, standing as tall as the
/// wheel: a car rests on its wheels' rims.
#[test]
fn wheels_are_round_about_their_axles() {
    let reg = ShapeRegistry::builtin();
    let mut p = Physics::new(30);
    let wheel = Brick {
        kind: BrickKind {
            shape: reg.by_name("wheel").unwrap(),
            colour: Colour(1),
        },
        pos: I64Vec3::new(0, 1000, 0),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    let h = p.add_body(&reg, &[wheel], wheel.pos, DVec3::ZERO, DVec3::ZERO);
    let b = p.bounds(h);
    let r = match reg.get(wheel.kind.shape).unwrap().kinetic.unwrap().kind {
        brickstead_common::kinetic::KineticKind::Wheel(r) => r as i64,
        _ => unreachable!(),
    };
    let (_, axis) = brickstead_common::kinetic::pivot(&reg, &wheel).unwrap();
    // Across its axle it's its diameter (short of its give) both ways.
    let want = 2 * (r - WHEEL_GIVE as i64);
    for a in 0..3 {
        if axis[a] == 0.0 {
            let size = b.max[a] - b.min[a];
            assert!((size - want).abs() <= 2, "{size} across axis {a}");
        }
    }
}

/// Dropped from high up, its wheels bounce on the ground instead of
/// sinking into it, and it bounces a little and settles.
#[test]
fn wheels_bounce_off_the_ground() {
    let (mut p, h) = dropped_on_a_step(Some(0.0), 300);
    let mut lowest = f64::MAX;
    let mut heights = Vec::new();
    for _ in 0..150 {
        p.step();
        let (at, rot) = p.pose(h);
        let axle = at + rot * DVec3::new(25.0, -2.0, 25.0);
        let over = axle.y - 4.0 - 15.0;
        lowest = lowest.min(over);
        heights.push(over);
    }
    assert!(lowest > -4.0, "a wheel sank {lowest} into the ground");
    let last = heights[heights.len() - 1];
    assert!((0.0..4.0).contains(&last), "settled {last} over it");
}

/// Only a wheel on the ground drives: off it, it turns in the air.
#[test]
fn wheels_drive_only_on_the_ground() {
    let (mut p, h) = on_a_step(Some(10.0));
    // Falling to the ground, they don't push it along...
    for _ in 0..3 {
        p.step();
    }
    let (at, _) = p.pose(h);
    assert!(at.z.abs() < 1.0, "{at}");
    // ...and on it, they do (rolling along axis × up, +z).
    for _ in 0..40 {
        p.step();
    }
    let (at, _) = p.pose(h);
    assert!(at.z > 50.0, "{at}");
}

/// A yard's middle going after what's in it is nothing to that: a car
/// drives on as it did, wheels stuck to the ground where they were, and
/// what's moved by hand gets where it's going.
#[test]
fn a_yard_that_moves_its_middle_changes_nothing() {
    let drive = |moves: bool| {
        let (mut p, h) = on_a_step(Some(4.0));
        let mut track = Vec::new();
        for t in 0..90 {
            if moves && t % 20 == 10 {
                let k = p.of[&h];
                p.move_house(k, DVec3::new(t as f64 * 300.0, 5000.0, -9000.0));
            }
            p.step();
            track.push(p.pose(h).0);
        }
        track
    };
    for (a, b) in drive(false).into_iter().zip(drive(true)) {
        assert!(a.distance(b) < 0.5, "{a} {b}");
    }
    let (mut p, h) = on_a_step(None);
    p.set_kinematic(h);
    let to = DVec3::new(3.0, 90.0, -4.0);
    p.move_to(h, to, DQuat::from_rotation_y(0.1));
    let k = p.of[&h];
    p.move_house(k, DVec3::splat(7000.0));
    p.step();
    let (at, rot) = p.pose(h);
    assert!(at.distance(to) < 0.01, "{at}");
    assert!((rot * DVec3::X).distance(DQuat::from_rotation_y(0.1) * DVec3::X) < 1e-3);
}

/// Something that goes a long way takes its yard's middle with it.
#[test]
fn a_yard_goes_after_what_leaves_it() {
    let reg = ShapeRegistry::builtin();
    let mut p = Scene::new(World::new());
    let push = DVec3::X * 6000.0;
    let h = p.add_body(
        &reg,
        &[plate(&reg, [0, 1000, 0])],
        I64Vec3::new(30, 1002, 30),
        DVec3::ZERO,
        push,
    );
    let mut was = p.pose(h).0;
    for _ in 0..400 {
        p.step();
        let at = p.pose(h).0;
        assert!((at.x - was.x - 200.0).abs() < 0.1, "{was} {at}");
        was = at;
        assert!(p.yard(h).origin.far(at) < ASTRAY + 500.0);
    }
}

/// What's let go of falls as on the ground up among the islands, slower and
/// slower over them, and not at all in space.
#[test]
fn what_is_let_go_falls_less_the_higher_it_is() {
    let reg = ShapeRegistry::builtin();
    let falls = |high: i64| {
        let mut p = Scene::new(World::new());
        let centre = I64Vec3::new(0, high + 2, 0);
        let of = [plate(&reg, [-30, high, -30])];
        let h = p.add_body(&reg, &of, centre, DVec3::ZERO, DVec3::ZERO);
        for _ in 0..30 {
            p.step();
        }
        high as f64 + 2.0 - p.pose(h).0.y
    };
    let ground = falls(3000);
    assert!(ground > 400.0, "{ground}");
    assert!((falls(61_000) - ground).abs() < 1.0);
    let mut was = ground;
    for high in (62_000..78_000).step_by(1000) {
        let here = falls(high);
        assert!(
            here <= was + 0.5 && was - here < 0.2 * ground,
            "{high}: {was}, {here}"
        );
        was = here;
    }
    assert!(was < 1e-3, "{was}");
}

/// A plate that goes where it's put, and one loose over it.
fn one_led(reg: &ShapeRegistry) -> (Scene, BodyId) {
    let mut p = Scene::new(World::new());
    let centre = I64Vec3::new(30, 5002, 30);
    let led = p.add_body(
        reg,
        &[plate(reg, [0, 5000, 0])],
        centre,
        DVec3::ZERO,
        DVec3::ZERO,
    );
    p.set_kinematic(led);
    (p, led)
}

/// What goes where it's put, whatever's there, is there at once, without
/// Rapier being asked; but what comes down on it then lies on it, and is
/// carried.
#[test]
fn what_is_led_alone_still_carries_what_lands_on_it() {
    let reg = ShapeRegistry::builtin();
    let (mut p, led) = one_led(&reg);
    let up = |t: i32| DVec3::new(30.0, 5002.0 + t as f64, 30.0);
    for t in 1..100 {
        p.move_to(led, up(t), DQuat::IDENTITY);
        p.step();
        assert!(p.yard(led).is_led());
        assert!(p.pose(led).0.distance(up(t)) < 0.01);
        assert!((p.bounds(led).max.y - 5004 - t as i64).abs() <= 1);
    }
    let centre = I64Vec3::new(30, 5202, 30);
    let over = [plate(&reg, [0, 5200, 0])];
    let loose = p.add_body(&reg, &over, centre, DVec3::ZERO, DVec3::ZERO);
    for t in 100..220 {
        p.move_to(led, up(t), DQuat::IDENTITY);
        p.step();
    }
    assert!(!p.yard(led).is_led(), "in one yard");
    let gap = p.pose(loose).0.y - p.pose(led).0.y;
    assert!((3.5..8.0).contains(&gap), "lies on it: {gap}");
}

/// There are waves for a player only where something may come to float on
/// them: a windmill's sails don't.
#[test]
fn only_what_could_float_makes_waves() {
    let reg = ShapeRegistry::builtin();
    let (mut p, led) = one_led(&reg);
    let players = [(1, DVec3::new(0.0, 5000.0, 0.0))];
    let patches = |p: &mut Scene| {
        p.move_to(led, DVec3::new(30.0, 5002.0, 30.0), DQuat::IDENTITY);
        p.step();
        p.p.follow(&p.world, &players);
        p.around.waves.len()
    };
    assert_eq!(patches(&mut p), 0);
    let at = I64Vec3::new(2000, 5002, 30);
    let other = [plate(&reg, [1970, 5000, 0])];
    let loose = p.add_body(&reg, &other, at, DVec3::ZERO, DVec3::ZERO);
    assert_eq!(patches(&mut p), 1, "it falls");
    p.place_asleep(loose, DVec3::new(30.0, 5012.0, 30.0), DQuat::IDENTITY);
    assert_eq!(patches(&mut p), 0, "asleep by what turns");
}
