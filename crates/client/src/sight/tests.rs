use brickstead_common::colour;
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::world::Brick;
use glam::I64Vec3;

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
        soon: DVec3::X,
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
    let beam = beam.map(|b| (b, t.look.wide));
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

/// How long a lighthouse's beam going round takes to trace, over a city that's
/// all loaded: `cargo test --release -p brickstead-client a_turn_of_a_beam --
/// --ignored --nocapture`.
#[test]
#[ignore]
fn a_turn_of_a_beam_over_a_city() {
    let reg = ShapeRegistry::builtin();
    let wg = brickstead_worldgen::WorldGen::new(4, &reg);
    let at = DVec3::new(7880.0, 94.0, -25_200.0);
    let home = SectionPos::containing(at.as_i64vec3()).0;
    let mut world = World::new();
    for k in 0..11 * 5 * 11 {
        let d = IVec3::new(k % 11 - 5, k / 11 % 5 - 1, k / 55 - 5);
        let pos = SectionPos(home + d);
        world.insert_section(pos, wg.generate(&reg, pos));
    }
    let cache = Cache::default();
    for turn in 0..2 {
        let (mut most, mut sum) = (Duration::ZERO, Duration::ZERO);
        let mut gather = Duration::ZERO;
        for k in 0..51 {
            let dir = glam::DQuat::from_rotation_y(k as f64 * 0.1225) * DVec3::Z;
            let what = Source::Beam {
                reach: 9192.0,
                mirror: true,
                turns: true,
            };
            let shines = Shines { what, at, dir };
            let start = Instant::now();
            let world = about(&world, &shines);
            gather += start.elapsed();
            let light = Light {
                whose: Whose::Own,
                shines,
                soon: dir,
                by: at + dir * 45.0,
            };
            let start = Instant::now();
            trace(
                &reg,
                &cache,
                Ask {
                    slot: 0,
                    ticket: 1,
                    light,
                    world,
                },
            );
            sum += start.elapsed();
            most = most.max(start.elapsed());
        }
        println!(
            "turn {turn}: {:?} each, {most:?} at most; {:?} on the main thread",
            sum / 51,
            gather / 51
        );
    }
}

#[test]
fn a_gap_has_the_directions_round_it_over_the_edges_too() {
    // (Each direction's number for how far it is there.)
    let map: Map = Box::new(std::array::from_fn(|i| i as f32));
    let goes = |i: f32, beam| way(i as usize % SIDE, i as usize / SIDE, beam);
    for beam in [None, Some((Vec3::X, 1.0))] {
        let gaps = gaps(&map, beam.is_some());
        assert_eq!(gaps.len(), GAPS);
        for (k, round) in gaps.iter().enumerate() {
            let ways = round.map(|i| goes(i, beam));
            let wide = ways.iter().map(|w| w.angle_between(ways[0]));
            let wide = wide.fold(0.0, f32::max);
            // (A gap is 0.133 across where the map's most stretched.)
            assert!(wide < 0.135, "gap {k}: {wide} radians between {round:?}");
            // All round there are no ends, where one would be its own neighbour.
            let beside = [(0, 1), (2, 3), (0, 2), (1, 3)];
            let goes_on = beside.iter().all(|&(a, b)| round[a] != round[b]);
            assert!(goes_on || beam.is_some(), "gap {k}: {round:?}");
        }
        // The first one within the map.
        let side = SIDE as f32;
        assert_eq!(gaps[SIDE + 2], [0.0, 1.0, side, side + 1.0]);
    }
}
