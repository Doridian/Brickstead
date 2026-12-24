use glam::I64Vec3;
use superbrick_common::colour;
use superbrick_common::shape::{BrickKind, Colour};
use superbrick_common::world::Brick;

use super::*;

fn put(world: &mut World, reg: &ShapeRegistry, at: [i64; 3], colour: Colour) {
    let brick = Brick {
        kind: BrickKind {
            shape: reg.by_name("brick_2x4").unwrap(),
            colour,
        },
        pos: I64Vec3::from_array(at),
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    world.place(reg, brick).unwrap();
}

/// A floor with a wall of `colour` across it, from x = 1300 to 1320.
fn walled(reg: &ShapeRegistry, colour: Colour) -> World {
    let mut world = World::new();
    let (long, wide) = {
        let shape = reg.get(reg.by_name("brick_2x4").unwrap()).unwrap();
        let b = shape.placed_bounds(Default::default());
        ((b.max.x - b.min.x) as i64, (b.max.z - b.min.z) as i64)
    };
    for x in 0..2000 / long {
        for z in 0..2000 / wide {
            put(&mut world, reg, [x * long, 100, z * wide], colour::ROCK);
        }
    }
    for y in 0..40 {
        for z in 0..2000 / wide {
            put(
                &mut world,
                reg,
                [1300 / long * long, 112 + 12 * y, z * wide],
                colour,
            );
        }
    }
    world
}

fn torch(at: DVec3, by: DVec3) -> Light {
    Light {
        whose: Whose::Player(1),
        shines: Shines {
            what: Source::Torch,
            at,
            dir: DVec3::X,
        },
        by,
    }
}

fn traced(reg: &ShapeRegistry, world: &World, light: Light) -> Traced {
    let ask = Ask {
        slot: 0,
        ticket: 1,
        world: about(world, &light.shines),
        light,
    };
    trace(reg, &Cache::default(), ask)
}

/// How far it is in the direction of a map nearest `d`.
fn along_way(t: &Traced, d: Vec3, beam: Option<Vec3>) -> f32 {
    let near = |i: usize| way(i % SIDE, i / SIDE, beam).dot(d.normalize());
    let i = (0..SIDE * SIDE).max_by(|&a, &b| near(a).total_cmp(&near(b)));
    t.map[i.unwrap()]
}

#[test]
fn a_wall_hides_a_torch_and_glass_does_not() {
    let reg = ShapeRegistry::builtin();
    let at = DVec3::new(1000.0, 250.0, 1000.0);
    let t = traced(&reg, &walled(&reg, colour::ROCK), torch(at, at));
    let wall = along_way(&t, Vec3::X, None);
    assert!((250.0..330.0).contains(&wall), "{wall}");
    assert_eq!(along_way(&t, Vec3::NEG_X, None), OPEN);
    let floor = along_way(&t, Vec3::NEG_Y, None);
    assert!((floor - 138.0).abs() < 8.0, "{floor}");
    let glass = colour::COLOURS.iter().zip(0..).map(|(_, i)| Colour(i));
    let glass = glass.into_iter().find(|&c| colour::is_glass(c)).unwrap();
    let t = traced(&reg, &walled(&reg, glass), torch(at, at));
    assert_eq!(along_way(&t, Vec3::X, None), OPEN);
}

/// Someone close to a wall holds their hand through it.
#[test]
fn a_hand_through_a_wall_lights_nothing_beyond() {
    let reg = ShapeRegistry::builtin();
    let by = DVec3::new(1270.0, 250.0, 1000.0);
    let beyond = by + DVec3::X * 90.0;
    let t = traced(&reg, &walled(&reg, colour::ROCK), torch(beyond, by));
    assert!(t.look.from.x < 1300.0, "{:?}", t.look);
    assert!(along_way(&t, Vec3::X, None) < 100.0);
}

#[test]
fn a_flashlights_map_is_of_what_its_before() {
    let reg = ShapeRegistry::builtin();
    let at = DVec3::new(700.0, 250.0, 1000.0);
    let mut light = torch(at, at);
    light.shines.what = Source::Flashlight;
    let t = traced(&reg, &walled(&reg, colour::ROCK), light);
    let wall = along_way(&t, Vec3::X, Some(Vec3::X));
    assert!((550.0..630.0).contains(&wall), "{wall}");
}

#[test]
fn a_light_keeps_its_place_and_goes_with_it() {
    let world = World::new();
    let mut sights = Sights::default();
    let at = DVec3::ZERO;
    let mut asked = Vec::new();
    let two = [torch(at, at), {
        Light {
            whose: Whose::Player(2),
            ..torch(at, at)
        }
    }];
    assert_eq!(sights.show(&two, &world, |a| asked.push(a)), [None; MOST]);
    assert_eq!(asked.len(), 2);
    let reg = ShapeRegistry::builtin();
    for a in asked {
        sights.traced(trace(&reg, &Cache::default(), a));
    }
    assert_eq!(sights.take_fresh().len(), 2);
    // The other way round, they're where they were.
    let turned = [two[1], two[0]];
    let shown = sights.show(&turned, &world, |_| panic!("nothing's changed"));
    assert!(shown[0].is_some() && shown[1].is_some() && shown[2].is_none());
    let shown = sights.show(&two[1..], &world, |_| panic!("nothing's changed"));
    assert!(shown[0].is_none() && shown[1].is_some());
}

/// `cargo test --release sights_take -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn how_long_sights_take() {
    let reg = ShapeRegistry::builtin();
    let world = walled(&reg, colour::ROCK);
    let at = DVec3::new(1000.0, 250.0, 1000.0);
    for what in [Source::Torch, Source::Lamp(1.0, 0.5), Source::Flashlight] {
        let mut light = torch(at, at);
        light.shines.what = what;
        let cache = Cache::default();
        for _ in 0..3 {
            let start = Instant::now();
            let ask = Ask {
                slot: 0,
                ticket: 1,
                world: about(&world, &light.shines),
                light,
            };
            std::hint::black_box(trace(&reg, &cache, ask));
            println!("{what:?}: {:?}", start.elapsed());
        }
    }
}
