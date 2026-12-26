use brickstead_common::colour::{BLUE, RED, ROCK};
use brickstead_common::craft::ready::piece;

use super::*;

const FAR: f64 = 3000.0;

fn at(x: i64, y: i64, z: i64) -> I64Vec3 {
    I64Vec3::new(x, y, z)
}

fn brick(reg: &ShapeRegistry, name: &str, turn: u8) -> Brick {
    piece(reg, name, RED, Orientation::yaw(turn), at(100, 40, 200))
}

fn middle(reg: &ShapeRegistry, b: &Brick) -> DVec3 {
    let bounds = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
    b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0
}

/// Looking at `to` from somewhere near `b`, as a player would.
fn looking(reg: &ShapeRegistry, b: &Brick, to: DVec3) -> Aim {
    let eye = middle(reg, b) + DVec3::new(-70.0, 90.0, 160.0);
    Aim {
        eye,
        dir: (to - eye).normalize(),
        far: FAR,
    }
}

/// Ground to build on: big plates whose tops are at y 40, that hold.
fn ground(reg: &ShapeRegistry) -> World {
    let mut world = World::new();
    for x in -8..12 {
        for z in -8..12 {
            let mut b = piece(
                reg,
                "plate_8x8",
                ROCK,
                Orientation::IDENTITY,
                at(x * 80, 36, z * 80),
            );
            b.flags = BrickFlags::NATURAL;
            world.place(reg, b).unwrap();
        }
    }
    world
}

/// They're none in another, nor in the first; and how many of them something
/// holds.
fn sound(reg: &ShapeRegistry, first: &Brick, bricks: &[Brick]) -> usize {
    let mut world = World::new();
    for b in std::iter::once(first).chain(bricks) {
        world.place(reg, *b).unwrap();
    }
    let fits = fitting(reg, &ground(reg), Some(first), bricks);
    fits.into_iter().filter(|f| *f == Fit::Yes).count()
}

#[test]
fn a_row_goes_to_where_one_looks() {
    let reg = ShapeRegistry::builtin();
    let b = brick(&reg, "brick_2x4", 0);
    let from = middle(&reg, &b);
    let steps = [(20.0, DVec3::X), (40.0, DVec3::Z), (12.0, DVec3::Y)];
    for (size, way) in steps {
        for (n, way) in [(3.0, way), (7.0, way), (4.0, -way)] {
            let to = from + way * n * size;
            let row = pull(&reg, Way::Row, &b, &looking(&reg, &b, to), 0, 500).bricks;
            assert_eq!(row.len(), n as usize, "{way}");
            let last = middle(&reg, row.last().unwrap());
            assert!(last.distance(to) < 1e-6, "{last} {to}");
        }
    }
    // A click alone is one piece: wherever on it one looks.
    for off in [DVec3::ZERO, DVec3::new(8.0, 5.0, 0.0), DVec3::Y * -5.0] {
        for way in Way::ALL {
            let aim = looking(&reg, &b, from + off);
            assert_eq!(pull(&reg, way, &b, &aim, 0, 500), Pulled::default());
        }
    }
}

#[test]
fn looking_past_the_end_of_a_row_goes_as_far_as_one_reaches() {
    let reg = ShapeRegistry::builtin();
    let b = brick(&reg, "brick_1x1", 0);
    let eye = middle(&reg, &b) + DVec3::new(0.0, 60.0, 5.0);
    // Along +x: at the horizon, and a little over it.
    for up in [-0.01, 0.0, 0.05] {
        let aim = Aim {
            eye,
            dir: DVec3::new(1.0, up, 0.0).normalize(),
            far: 800.0,
        };
        let row = pull(&reg, Way::Row, &b, &aim, 0, 5000);
        assert!(
            (78..=80).contains(&row.bricks.len()),
            "{}",
            row.bricks.len()
        );
        assert!(
            row.bricks
                .iter()
                .all(|r| r.pos.z == b.pos.z && r.pos.y == b.pos.y)
        );
    }
}

#[test]
fn stairs_hold_all_the_way_up() {
    let reg = ShapeRegistry::builtin();
    for (name, turn) in [
        ("brick_2x4", 0),
        ("brick_2x2", 0),
        ("slope_2x2", 1),
        ("brick_1x1", 0),
        ("brick_1x4", 1),
        ("plate_2x4", 2),
    ] {
        let b = brick(&reg, name, turn);
        let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
        let size = size.size().as_dvec3();
        for way in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
            // (A slope only has studs to go on from at its upper side.)
            if name == "slope_2x2" && way != DVec3::NEG_X {
                continue;
            }
            let long = (size * way.abs()).element_sum();
            let step = way * (long - 10.0).max(10.0) + DVec3::Y * size.y;
            let to = middle(&reg, &b) + step * 5.0;
            for wide in [0, 2] {
                let aim = looking(&reg, &b, to);
                let up = pull(&reg, Way::Stairs, &b, &aim, wide, 500).bricks;
                let solid = if long <= 10.0 { 20 } else { 5 };
                assert!(up.len() >= solid, "{name} {way}: {}", up.len());
                assert_eq!(sound(&reg, &b, &up), up.len(), "{name} {way} {wide}");
                let last = middle(&reg, up.last().unwrap());
                assert_eq!(last.y, to.y);
            }
        }
    }
}

#[test]
fn a_wall_stands_across_the_view_and_a_floor_lies_flat() {
    let reg = ShapeRegistry::builtin();
    let b = brick(&reg, "brick_2x4", 1);
    let from = middle(&reg, &b);
    let to = from + DVec3::new(4.0 * 40.0, 3.0 * 12.0, 0.0);
    let wall = pull(&reg, Way::Wall, &b, &looking(&reg, &b, to), 0, 500).bricks;
    // (Every other course has a half more.)
    assert_eq!(wall.len(), 5 * 4 + 2 - 1);
    assert!(wall.iter().all(|w| w.pos.z == b.pos.z));
    assert_eq!(sound(&reg, &b, &wall), wall.len());
    let to = from + DVec3::new(-3.0 * 40.0, 0.0, 6.0 * 20.0);
    let floor = pull(&reg, Way::Floor, &b, &looking(&reg, &b, to), 0, 500).bricks;
    assert_eq!(floor.len(), 4 * 7 - 1);
    assert!(floor.iter().all(|w| w.pos.y == b.pos.y));
    // And one more layer.
    let two = pull(&reg, Way::Floor, &b, &looking(&reg, &b, to), 1, 500).bricks;
    assert_eq!(two.len(), 2 * 4 * 7 - 1);
}

#[test]
fn a_wall_holds_together_with_nothing_under_most_of_it() {
    let reg = ShapeRegistry::builtin();
    for (name, turn) in [
        ("brick_2x4", 1),
        ("brick_2x4", 0),
        ("brick_1x2", 1),
        ("plate_1x4", 1),
        ("brick_2x2", 0),
    ] {
        let b = brick(&reg, name, turn);
        for x in [-160.0, 160.0] {
            let to = middle(&reg, &b) + DVec3::new(x, 40.0, 0.0);
            let wall = pull(&reg, Way::Wall, &b, &looking(&reg, &b, to), 0, 500).bricks;
            assert_eq!(sound(&reg, &b, &wall), wall.len());
            let mut world = World::new();
            for r in wall.iter().chain([&b]) {
                world.place(&reg, *r).unwrap();
            }
            let (whole, _) = alike(&reg, &world, b, false, 5000);
            assert_eq!(whole.len(), wall.len() + 1, "{name} {turn} {x}");
        }
    }
}

/// The walls of a room close all the way round, on every course, and hold
/// together at the corners.
#[test]
fn a_room_is_closed_and_its_corners_are_bonded() {
    let reg = ShapeRegistry::builtin();
    for (name, turn) in [("brick_2x4", 0), ("brick_1x4", 1), ("brick_2x2", 0)] {
        let b = brick(&reg, name, turn);
        for (x, z) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            let to = middle(&reg, &b) + DVec3::new(x * 150.0, 0.0, z * 230.0);
            let aim = looking(&reg, &b, to);
            let room = pull(&reg, Way::Room, &b, &aim, 2, 5000).bricks;
            assert_eq!(sound(&reg, &b, &room), room.len(), "{name} {x} {z}");
            let mut world = World::new();
            for r in room.iter().chain([&b]) {
                world.place(&reg, *r).unwrap();
            }
            let (whole, _) = alike(&reg, &world, b, true, 5000);
            // (Square ones have nothing to be bonded with.)
            if name != "brick_2x2" {
                assert_eq!(whole.len(), room.len() + 1, "{name}: in one piece");
            }
            // Each course is as long as the next, and goes right round.
            let course = |k: i64| {
                let of = |r: &&Brick| r.pos.y == b.pos.y + 12 * k;
                room.iter().chain([&b]).filter(of).count()
            };
            assert!(course(0) >= 8 && course(0) == course(1) && course(1) == course(2));
            let box_of = brickstead_common::craft::around(&reg, &room).unwrap();
            for (x, z) in [
                (box_of.min.x, box_of.min.z),
                (box_of.max.x - 10, box_of.min.z),
                (box_of.min.x, box_of.max.z - 10),
                (box_of.max.x - 10, box_of.max.z - 10),
            ] {
                let corner = piece(&reg, "brick_1x1", BLUE, Orientation::IDENTITY, at(x, 40, z));
                assert_eq!(world.overlapping(&reg, &corner).len(), 1, "{name}");
            }
        }
    }
}

#[test]
fn nothing_pulled_is_more_than_may_be_or_in_its_own_way() {
    let reg = ShapeRegistry::builtin();
    let mut seed = 7u64;
    let mut next = || {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as f64 / (1u64 << 31) as f64 * 2.0 - 1.0
    };
    let names = [
        "brick_2x4",
        "plate_1x2",
        "slope_2x2",
        "brick_1x1",
        "pipe_1x4",
    ];
    for k in 0..600 {
        let b = brick(&reg, names[k % names.len()], (k / 7 % 4) as u8);
        let way = Way::ALL[1 + k % 5];
        let eye = middle(&reg, &b) + DVec3::new(next(), next(), next()) * 300.0;
        let dir = DVec3::new(next(), next(), next()).normalize();
        let (more, most) = ((next() * 4.0) as i64, 1 + ((next() + 1.0) * 200.0) as usize);
        let aim = Aim {
            eye,
            dir,
            far: 900.0,
        };
        let made = pull(&reg, way, &b, &aim, more, most);
        assert!(made.bricks.len() <= most, "{way:?}");
        sound(&reg, &b, &made.bricks);
        for r in &made.bricks {
            let far = middle(&reg, r).distance(eye);
            assert!(far < 3000.0, "{way:?}: {far}");
        }
    }
}

#[test]
fn what_nothing_holds_does_not_fit_nor_what_is_in_the_way() {
    let reg = ShapeRegistry::builtin();
    let mut world = ground(&reg);
    let b = brick(&reg, "brick_2x2", 0);
    let up = |x: i64, y: i64| Brick {
        pos: b.pos + at(x, y, 0),
        ..b
    };
    world.place(&reg, up(60, 0)).unwrap();
    world
        .place(
            &reg,
            Brick {
                pos: b.pos + at(90, 0, 0),
                ..b
            },
        )
        .unwrap();
    let bricks = [
        // (Said before what it stands on.)
        up(0, 24),
        up(0, 12),
        up(20, 24),
        // There already, and half in something.
        up(60, 0),
        up(100, 0),
    ];
    let fits = fitting(&reg, &world, Some(&b), &bricks);
    use Fit::*;
    assert_eq!(fits, [Yes, Yes, Hangs, Yes, Blocked]);
}

#[test]
fn a_brush_goes_over_what_is_joined_and_alike() {
    let reg = ShapeRegistry::builtin();
    let mut world = ground(&reg);
    let b = brick(&reg, "brick_2x2", 0);
    let put = |world: &mut World, name: &str, colour, up: i64| {
        let p = b.pos + at(0, up, 0);
        let b = piece(&reg, name, colour, Orientation::IDENTITY, p);
        world.place(&reg, b).unwrap();
    };
    put(&mut world, "brick_2x2", RED, 0);
    put(&mut world, "plate_2x2", RED, 12);
    put(&mut world, "brick_2x2", RED, 16);
    put(&mut world, "brick_2x2", BLUE, 28);
    put(&mut world, "brick_2x2", RED, 40);
    let count = |shape, most| {
        let (all, whole) = alike(&reg, &world, b, shape, most);
        (all.len(), whole)
    };
    assert_eq!(count(false, 100), (3, true), "not through the blue one");
    assert_eq!(count(true, 100), (1, true));
    assert_eq!(count(false, 2), (2, false));
    let land = world.overlapping(
        &reg,
        &Brick {
            pos: b.pos - at(0, 4, 0),
            ..b
        },
    );
    assert_eq!(alike(&reg, &world, land[0], false, 100).0.len(), 1);
}

#[test]
fn a_piece_is_swapped_only_for_one_that_fills_its_box() {
    let reg = ShapeRegistry::builtin();
    let old = brick(&reg, "brick_2x4", 1);
    let kind = |name: &str| BrickKind {
        shape: reg.by_name(name).unwrap(),
        colour: BLUE,
    };
    let up = Orientation::IDENTITY;
    let new = instead(&reg, &old, kind("slope_4x2"), up).unwrap();
    let bounds = |b: &Brick| {
        let b2 = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
        b2.to_world(b.pos)
    };
    assert_eq!(bounds(&new), bounds(&old));
    assert_eq!(instead(&reg, &old, kind("brick_2x2"), up), None);
}

#[test]
fn a_mirror_has_both_sides_alike() {
    let reg = ShapeRegistry::builtin();
    let b = brick(&reg, "slope_2x2", 1);
    for (dir, axis) in [(DVec3::X, 2), (DVec3::Z, 0)] {
        let mut here = DVec3::new(151.0, 40.0, 254.0);
        let m = Mirror::at(here, dir);
        assert_eq!((m.axis, m.twice % 10), (axis, 0));
        let other = m.image(&reg, &b).unwrap();
        assert_eq!(m.image(&reg, &other), Some(b), "and back");
        let mid = middle(&reg, &b)[axis] + middle(&reg, &other)[axis];
        assert_eq!(mid as i64, m.twice);
        // One that stands in it has none.
        here[axis] = middle(&reg, &b)[axis];
        assert_eq!(Mirror::at(here, dir).image(&reg, &b), None);
    }
    // A slope along the mirror's way turns about; one across it doesn't.
    let turned = |axis| {
        let m = Mirror { axis, twice: 0 };
        m.image(&reg, &b).unwrap().orient != b.orient
    };
    assert!(turned(0) != turned(2));
}

/// How long the most that can be pulled at once takes: the pull each frame,
/// which fit on a thread. `cargo test --release -- --ignored --nocapture
/// the_most_pulled`.
#[test]
#[ignore]
fn the_most_pulled_is_worked_out_in() {
    let reg = ShapeRegistry::builtin();
    let world = ground(&reg);
    let b = brick(&reg, "brick_2x4", 0);
    for way in [Way::Row, Way::Stairs, Way::Wall, Way::Floor, Way::Room] {
        let to = middle(&reg, &b) + DVec3::new(2000.0, 900.0, 1200.0);
        let from = std::time::Instant::now();
        let mut all = pull(&reg, way, &b, &looking(&reg, &b, to), 20, 2047).bricks;
        let pulled = from.elapsed();
        let mirror = Mirror {
            axis: 0,
            twice: -4000,
        };
        mirror.both(&reg, &mut all);
        let both = from.elapsed();
        fitting(&reg, &world, Some(&b), &all);
        let fits = from.elapsed() - both;
        println!(
            "{way:?}: {} pieces, pulled {pulled:.1?}, with a mirror {both:.1?}, fitting {fits:.1?}",
            all.len()
        );
    }
}

/// Whatever's pulled lies apart; and with studs over all of its foot, a row
/// and a floor of it hold.
#[test]
fn every_piece_is_pulled_with_none_in_another() {
    let reg = ShapeRegistry::builtin();
    let pieces = (0..reg.len() as u16).map(ShapeId);
    let offered = |name: &str| {
        let names = [
            "brick_", "plate_", "tile_", "slope_", "arch_", "window_", "door_",
        ];
        let more = ["panel_", "fence_", "round_", "cone_"];
        names.iter().chain(&more).any(|n| name.starts_with(n))
    };
    for k in pieces {
        let name = &reg.get(k).unwrap().name;
        if !offered(name) {
            continue;
        }
        for turn in [0, 1] {
            let b = brick(&reg, name, turn);
            let from = middle(&reg, &b);
            for (way, to, holds) in [
                (Way::Row, DVec3::X * 200.0, true),
                (Way::Row, DVec3::Z * 200.0, true),
                (Way::Row, DVec3::Y * 100.0, false),
                (Way::Stairs, DVec3::new(100.0, 100.0, 0.0), false),
                (Way::Wall, DVec3::new(200.0, 60.0, 0.0), false),
                (Way::Floor, DVec3::new(200.0, 0.0, 200.0), true),
                (Way::Room, DVec3::new(300.0, 0.0, 300.0), false),
            ] {
                let aim = looking(&reg, &b, from + to);
                let all = pull(&reg, way, &b, &aim, 0, 500).bricks;
                let fit = sound(&reg, &b, &all);
                // (These hang over what's under them, which flat ground isn't.)
                if holds && !name.ends_with("_down") {
                    assert_eq!(fit, all.len(), "{name} {way:?} {turn}");
                }
            }
        }
    }
}

/// What has no image there isn't mirrored; the rest is just as far off, and
/// a door that's open is none of either.
#[test]
fn new_pieces_are_mirrored_or_left_out() {
    let reg = ShapeRegistry::builtin();
    let mirror = Mirror { axis: 0, twice: 0 };
    let image = |name: &str| {
        let b = brick(&reg, name, 1);
        mirror.image(&reg, &b).map(|i| {
            assert_eq!(middle(&reg, &i).x, -middle(&reg, &b).x, "{name}");
            assert_eq!(
                mirror.image(&reg, &i).map(|b| b.key()),
                Some(b.key()),
                "{name}"
            );
            reg.get(i.kind.shape).unwrap().name.clone()
        })
    };
    for same in [
        "door_1x4x6",
        "slope_corner_2x2",
        "plate_bracket_1x2_up",
        "plate_cut_4x4",
    ] {
        assert_eq!(image(same).as_deref(), Some(same));
    }
    assert_eq!(
        image("plate_wing_2x3_left").as_deref(),
        Some("plate_wing_2x3_right")
    );
    assert_eq!(image("door_1x4x6_open"), None);
}

#[test]
fn windows_and_doors_are_swapped_for_what_fills_their_box() {
    let reg = ShapeRegistry::builtin();
    let kind = |name: &str| BrickKind {
        shape: reg.by_name(name).unwrap(),
        colour: BLUE,
    };
    let swap = |old: &str, new: &str| {
        instead(&reg, &brick(&reg, old, 1), kind(new), Orientation::IDENTITY)
    };
    assert!(swap("door_1x4x6", "door_frame_1x4x6").is_some());
    assert!(swap("brick_1x2x2", "window_1x2x2").is_some());
    assert!(swap("slope_2x2", "slope_corner_2x2").is_some());
    // (It fills more than when it's shut.)
    assert!(swap("door_1x4x6_open", "door_frame_1x4x6").is_none());
}
