//! Tests of `camera.rs`.

use brickstead_common::colour;
use brickstead_common::lattice::SectionPos;
use brickstead_common::orientation::Orientation;
use brickstead_common::protocol::{ServerMsg, WireBrick};
use brickstead_common::shape::BrickKind;
use brickstead_common::world::Brick;
use glam::I64Vec3;

use super::*;

/// This is looked at every step: heard every step it's a roar.
#[test]
fn clothes_rustle_only_as_one_gets_up_or_down() {
    let t = Terrain::new(1);
    let mut camera = Camera::new(DVec3::Y * 1000.0);
    let mut fly = FlyController::default();
    let mut rustles = |fly: &mut FlyController| {
        for _ in 0..60 {
            fly.pose(&mut camera, &t);
        }
        let all = fly.take_sounds();
        all.iter().filter(|s| s.0 == Sound::Rustle).count()
    };
    assert_eq!(rustles(&mut fly), 0, "standing about");
    fly.down = true;
    assert_eq!(rustles(&mut fly), 1, "crouching, and staying so");
    fly.down = false;
    assert_eq!(rustles(&mut fly), 1, "getting up again");
}

#[test]
fn pressing_forward_twice_and_holding_it_sprints() {
    let mut camera = Camera::new(DVec3::ZERO);
    // How far a second goes after forward's pressed again `after` a tap.
    let mut goes = |after: f32| {
        let mut fly = FlyController::default();
        let from = camera.pos;
        fly.act(Act::Forward, true);
        fly.act(Act::Forward, false);
        fly.update(&mut camera, after, None);
        fly.act(Act::Forward, true);
        // It repeats while it's held.
        fly.act(Act::Forward, true);
        fly.update(&mut camera, 1.0, None);
        let gone = (camera.pos - from).length();
        fly.act(Act::Forward, false);
        assert!(!fly.dash, "letting go ends it");
        gone
    };
    let (slow, quick) = (goes(TWICE * 2.0), goes(TWICE * 0.5));
    assert!((quick / slow - 5.0).abs() < 0.01, "{quick} and {slow}");
}

/// A plate to step onto with a lintel over it just high enough to stand
/// under, as at a shop's door: there's no going up a whole step there.
#[test]
fn a_low_doorway_can_be_stepped_up_into() {
    let mut t = Terrain::new(1);
    let brick = |shape: &str, y: i64| {
        WireBrick::new(&Brick {
            kind: BrickKind {
                shape: t.registry().by_name(shape).unwrap(),
                colour: colour::RED,
            },
            pos: I64Vec3::new(0, 1000 + y, 0),
            orient: Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        })
    };
    let spawn = |rise: i64| ServerMsg::ConstructSpawn {
        id: 1,
        bricks: vec![brick("plate_2x2", rise - 4), brick("brick_2x2", rise + 56)],
        centre: [10, 1000, 10],
        cables: Vec::new(),
    };
    let body = Aabb {
        min: DVec3::new(-10.0, 1000.0, 6.0),
        max: DVec3::new(-2.0, 1000.0 + Posture::Standing.height(), 14.0),
    };
    let messages = [4, 8, 12, 16].map(spawn);
    for (message, goes) in messages.into_iter().zip([true, true, true, false]) {
        t.handle(message, &mut |_| {});
        let step = DVec3::X * 6.0;
        let (moved, _) = physics::sweep(&t, body, step);
        assert!(moved.x < 2.1, "{moved}");
        let over = step_up(&t, body, step, moved);
        assert_eq!(over.is_some_and(|v| v.x > 5.9), goes, "{over:?}");
    }
}

/// Standing on a deck that heaves, slides and turns, one goes along with
/// it; and one that comes up from under the feet lifts them, however
/// far it jumps.
#[test]
fn nobody_falls_through_a_heaving_deck() {
    let mut t = Terrain::new(1);
    let brick = WireBrick::new(&Brick {
        kind: BrickKind {
            shape: t.registry().by_name("plate_4x4").unwrap(),
            colour: colour::RED,
        },
        pos: I64Vec3::new(0, 1000, 0),
        orient: Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    });
    t.handle(
        ServerMsg::ConstructSpawn {
            id: 3,
            bricks: vec![brick],
            centre: [20, 1002, 20],
            cables: Vec::new(),
        },
        &mut |_| {},
    );
    let deck = 1004.0;
    let mut camera = Camera::new(DVec3::new(26.0, deck + EYE, 20.0));
    let mut fly = FlyController {
        walking: true,
        on_ground: true,
        ..Default::default()
    };
    let point = camera.pos - DVec3::Y * EYE;
    fly.aboard = Some((3, point, glam::DQuat::IDENTITY));
    let turned = glam::DQuat::from_rotation_y(0.5);
    t.drawn_at(3, DVec3::new(9.0, -6.0, 4.0), turned);
    fly.go_along(&mut camera, &t);
    let to = DVec3::new(20.0, 1002.0, 20.0)
        + DVec3::new(9.0, -6.0, 4.0)
        + turned * DVec3::new(6.0, 2.0, 0.0);
    assert!(
        (camera.pos - DVec3::Y * EYE).distance(to) < 1e-6,
        "{}",
        camera.pos
    );
    assert!((camera.yaw - 0.5).abs() < 1e-4, "{}", camera.yaw);
    // A quarter of a second at full speed in one go, as when something
    // holds up the game.
    fly.aboard = t.of_construct(3, to).map(|p| (3, p, turned));
    let was = camera.pos;
    t.drawn_at(3, DVec3::new(309.0, -6.0, 4.0), turned);
    fly.go_along(&mut camera, &t);
    assert!((camera.pos - was).distance(DVec3::X * 300.0) < 1e-6);
    camera.pos = was;
    // Not standing on it, and it comes up past them.
    fly.aboard = None;
    for up in [0.0, 5.0, 11.0, 3.0, 12.0] {
        t.drawn_at(3, DVec3::new(9.0, up, 4.0), turned);
        fly.go_along(&mut camera, &t);
        assert!(
            camera.pos.y - EYE >= deck + up - 1e-6,
            "{up}: {}",
            camera.pos
        );
    }
}

/// Standing on a vehicle as it speeds up, brakes, turns and rocks, one stays
/// where one stood on it, and is there in the frame it's drawn in.
#[test]
fn whoever_stands_aboard_stays_there_as_it_drives() {
    let mut t = Terrain::new(1);
    let brick = WireBrick::new(&Brick {
        kind: BrickKind {
            shape: t.registry().by_name("plate_8x8").unwrap(),
            colour: colour::RED,
        },
        pos: I64Vec3::new(0, 1000, 0),
        orient: Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    });
    let centre = I64Vec3::new(40, 1002, 40);
    t.handle(
        ServerMsg::ConstructSpawn {
            id: 3,
            bricks: vec![brick],
            centre: centre.to_array(),
            cables: Vec::new(),
        },
        &mut |_| {},
    );
    let mut camera = Camera::new(DVec3::new(52.0, 1004.0 + EYE, 60.0));
    let mut fly = FlyController {
        walking: true,
        ..Default::default()
    };
    let (mut at, mut frames, mut worst) = (DVec3::ZERO, Vec::new(), 0.0f64);
    for frame in 0..600 {
        let secs = frame as f64 / 60.0;
        let feet = camera.pos - DVec3::Y * EYE;
        for x in -1..=1 {
            for z in -1..=1 {
                t.know(feet.as_i64vec3() + I64Vec3::new(x, 0, z) * 160);
            }
        }
        fly.update(&mut camera, 1.0 / 60.0, Some(&t));
        if frame > 0 && fly.aboard.is_none() {
            frames.push(frame);
        }
        // Up to 20 m/s, and never quite level.
        let heading = glam::DQuat::from_rotation_y(0.4 * secs);
        let speed = 1000.0 * (1.0 - (0.8 * secs).cos());
        at += heading * DVec3::NEG_Z * speed / 60.0;
        let rock = glam::DQuat::from_rotation_x(0.002 * (9.0 * secs).sin());
        t.drawn_at(3, at, heading * rock);
        fly.ride_along(&mut camera, &t);
        let on_it = t.of_construct(3, camera.pos - DVec3::Y * EYE).unwrap();
        worst = worst.max((on_it - DVec3::new(52.0, 1004.0, 60.0)).length());
    }
    assert!(frames.is_empty(), "not standing on it: {frames:?}");
    assert!(worst < 1.0, "{worst} from where they stood");
    let turned = camera.yaw - 0.4 * 599.0 / 60.0;
    assert!(turned.abs() < 0.02, "faces {turned} off");
}

/// It's set upright under them: they aren't spun round.
#[test]
fn what_tips_over_underfoot_doesnt_turn_the_view() {
    let mut t = Terrain::new(1);
    let brick = WireBrick::new(&Brick {
        kind: BrickKind {
            shape: t.registry().by_name("plate_4x4").unwrap(),
            colour: colour::RED,
        },
        pos: I64Vec3::new(0, 1000, 0),
        orient: Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    });
    t.handle(
        ServerMsg::ConstructSpawn {
            id: 3,
            bricks: vec![brick],
            centre: [20, 1002, 20],
            cables: Vec::new(),
        },
        &mut |_| {},
    );
    let mut camera = Camera::new(DVec3::new(20.0, 1004.0 + EYE, 20.0));
    let mut fly = FlyController {
        walking: true,
        ..Default::default()
    };
    for axis in [DVec3::X, DVec3::Z] {
        let point = camera.pos - DVec3::Y * EYE;
        fly.aboard = Some((3, point, glam::DQuat::IDENTITY));
        let over = glam::DQuat::from_axis_angle(axis, 1.7);
        t.drawn_at(3, DVec3::ZERO, over);
        fly.ride_along(&mut camera, &t);
        assert!(camera.yaw.abs() < 1e-4, "{axis}: {}", camera.yaw);
    }
}

/// A blow sends someone walking off a few steps and no further, and
/// someone flying nowhere.
#[test]
fn a_shove_wears_off_and_doesnt_reach_those_who_fly() {
    let push = DVec3::new(400.0, 200.0, 0.0);
    let mut fly = FlyController::default();
    fly.shove(push);
    assert_eq!((fly.thrown, fly.fall), (DVec3::ZERO, 0.0));
    fly.walking = true;
    fly.shove(push);
    assert_eq!(fly.fall, 200.0);
    let mut far = 0.0;
    for k in 0..240 {
        // (Down again after a third of a second.)
        fly.on_ground = k > 20;
        far += fly.thrown(1.0 / 60.0, false).x;
    }
    assert!((100.0..260.0).contains(&far), "{far}");
    assert_eq!(fly.thrown, DVec3::ZERO);
    fly.shove(DVec3::X * 1e9);
    assert!(fly.thrown.length() <= MOST_SHOVE);
    fly.shove(DVec3::NAN);
    assert!(fly.thrown.is_finite());
}

#[test]
fn the_frustum_sees_ahead_not_behind_or_aside() {
    let cam = Camera::new(DVec3::ZERO);
    let f = Frustum::new(cam.view_proj(1.0));
    let cube = |c: Vec3| f.sees(c - 5.0, c + 5.0);
    assert!(cube(Vec3::new(0.0, 0.0, -100.0)));
    assert!(!cube(Vec3::new(0.0, 0.0, 100.0)));
    assert!(!cube(Vec3::new(500.0, 0.0, -100.0)));
    assert!(!cube(Vec3::new(0.0, -500.0, -100.0)));
    // Around the camera, it's seen.
    assert!(f.sees(Vec3::splat(-10.0), Vec3::splat(10.0)));
}

/// Something to stand on, `high` up, and someone on it who looks along `look`
/// with keys held.
fn high_up(high: i64) -> (Terrain, Camera, FlyController) {
    let mut t = Terrain::new(1);
    let brick = WireBrick::new(&Brick {
        kind: BrickKind {
            shape: t.registry().by_name("plate_8x8").unwrap(),
            colour: colour::RED,
        },
        pos: I64Vec3::new(0, high, 0),
        orient: Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    });
    t.handle(
        ServerMsg::ConstructSpawn {
            id: 5,
            bricks: vec![brick],
            centre: [40, high + 2, 40],
            cables: Vec::new(),
        },
        &mut |_| {},
    );
    // (Nobody moves where the land isn't here yet.)
    for d in -2..30 {
        let pos = SectionPos::containing(I64Vec3::new(40, high + d * 640, 40));
        t.seem_loaded(pos);
        t.seem_loaded(SectionPos(pos.0 - glam::IVec3::Z));
    }
    let camera = Camera::new(DVec3::new(40.0, high as f64 + 4.0 + EYE, 40.0));
    let fly = FlyController {
        walking: true,
        on_ground: true,
        ..Default::default()
    };
    (t, camera, fly)
}

fn holding(look: DVec3, ahead: f64, jump: bool) -> Holds {
    Holds {
        dir: look.with_y(0.0).normalize_or_zero() * ahead,
        up: jump,
        down: false,
        sprint: false,
        wants: Wants {
            ahead,
            side: 0.0,
            jump,
            sprint: false,
            look,
        },
    }
}

/// Out in space: one stays where one is, kicks off from what's in reach,
/// drifts on, and stops by pushing back.
#[test]
fn one_drifts_where_nothing_weighs_anything() {
    let (t, mut camera, mut fly) = high_up(90_000);
    let mut run = |fly: &mut FlyController, held: Holds, n: usize| {
        for _ in 0..n {
            fly.walk(&mut camera, &held, 1.0 / 60.0, &t);
        }
        camera.pos
    };
    let from = run(&mut fly, holding(DVec3::X, 0.0, false), 120);
    assert!((from.y - 90_004.0 - EYE).abs() < 0.1, "{from}");
    assert_eq!(fly.aboard.map(|a| a.0), Some(5), "it holds on");
    let look = DVec3::new(0.0, 1.0, -1.0).normalize();
    run(&mut fly, holding(look, 0.0, true), 1);
    let up = run(&mut fly, holding(look, 0.0, false), 60) - from;
    assert!(up.y > 200.0 && (up.y + up.z).abs() < 10.0, "{up}");
    let on = run(&mut fly, holding(look, 0.0, false), 60) - from;
    assert!(on.y > 1.7 * up.y, "{on} after {up}");
    run(&mut fly, holding(look, -1.0, false), 60 * 4);
    assert!(fly.fall < 0.0 && fly.skid.z > 0.0, "and back");
}

/// How one gets about changes little by little from the islands up to space:
/// a jump, a second of falling and one of walking on in the air, each a bit
/// different every few metres and never much.
#[test]
fn there_is_no_height_where_walking_turns_into_drifting() {
    let look = DVec3::NEG_Z;
    let (from, to) = (64_400, 76_000);
    let mut was: Option<[f64; 3]> = None;
    let mut first = None;
    for high in (from..to).step_by(100) {
        let does = |jump: bool, ahead: f64| {
            let (t, mut camera, mut fly) = high_up(high);
            let start = camera.pos;
            fly.on_ground = jump;
            if !jump {
                // In the air, clear of it.
                camera.pos.x += 300.0;
            }
            fly.walk(&mut camera, &holding(look, ahead, jump), 1.0 / 60.0, &t);
            for _ in 0..30 {
                fly.walk(&mut camera, &holding(look, ahead, false), 1.0 / 60.0, &t);
            }
            camera.pos - start
        };
        // How high a jump gets, how far one falls, and how far one goes.
        let here = [does(true, 0.0).y, does(false, 0.0).y, does(false, 1.0).z];
        first.get_or_insert(here);
        if let Some(was) = was {
            for (k, (a, b)) in was.into_iter().zip(here).enumerate() {
                assert!((a - b).abs() < 9.0, "{k} at {high}: {a}, then {b}");
            }
            assert!(here[1] >= was[1] - 0.01, "one falls no faster further up");
        }
        was = Some(here);
    }
    let (first, last) = (first.unwrap(), was.unwrap());
    assert!(
        first[1] < -130.0 && last[1].abs() < 0.1,
        "{first:?}, {last:?}"
    );
}
