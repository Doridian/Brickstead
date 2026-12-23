//! Hard blows: machines coming apart, the world breaking, people hurt.

use superbrick_common::rules::{Crashes, Mode, Rules};
use superbrick_common::survival::health::Harm;

use super::showroom::showroom;
use super::*;
use crate::physics::Motion;

/// The showroom's vehicles standing on its floor, by `rules`.
fn standing(rules: Rules) -> (Server, ClientEnd, Vec<(&'static str, u32, Brick)>) {
    let mut server = Server::new(1, None);
    server.set_rules(rules);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    let cars = showroom(&mut server);
    for _ in 0..150 {
        server.tick();
    }
    drain(&a);
    (server, a, cars)
}

fn index(server: &Server, id: u32) -> Option<usize> {
    server.constructs.iter().position(|c| c.id == id)
}

/// Send construct `id` off from `up` (units) higher, at `speed` (metres a
/// second).
fn send_off(server: &mut Server, id: u32, up: f64, speed: glam::Vec3) {
    let body = server.constructs[index(server, id).unwrap()].body;
    let (at, rot) = server.physics.pose(body);
    let mut motion = Motion {
        at,
        speed,
        spin: glam::Vec3::ZERO,
    };
    motion.at += DVec3::Y * up;
    server.physics.go_on(body, at + DVec3::Y * up, rot, motion);
}

/// What's left of each vehicle dropped from `up` (units), most bricks first.
fn dropped(up: f64, toughness: f32) -> Vec<(&'static str, Vec<usize>)> {
    let rules = Rules {
        toughness,
        ..Rules::new(Mode::Creative)
    };
    let (mut server, _a, cars) = standing(rules);
    let of = |server: &Server| -> Vec<usize> {
        server.constructs.iter().map(|c| c.bricks.len()).collect()
    };
    let mut out = Vec::new();
    for (name, id, _) in cars {
        let before = server.constructs.len() - 1;
        send_off(&mut server, id, up, glam::Vec3::ZERO);
        for _ in 0..120 {
            server.tick();
        }
        let left = match index(&server, id) {
            Some(k) => vec![server.constructs[k].bricks.len()],
            None => of(&server)[before..].to_vec(),
        };
        out.push((name, left));
    }
    out
}

#[test]
fn vehicles_land_whole_from_five_metres_and_lose_parts_from_ten() {
    for (name, left) in dropped(500.0, 1.0) {
        assert_eq!(left.len(), 1, "{name}: {left:?}");
    }
    let hard = dropped(1000.0, 1.0);
    let all = |v: &str| hard.iter().find(|c| c.0 == v).unwrap().1.clone();
    let buggy = all("buggy");
    assert!(buggy.len() > 1 && buggy[0] > 20, "{buggy:?}");
    assert_eq!(buggy.iter().sum::<usize>(), 31, "none are lost");
    // The better they hold, the less that does.
    let tough = dropped(1000.0, 4.0);
    assert!(tough.iter().all(|c| c.1.len() == 1), "{tough:?}");
}

#[test]
fn nothing_comes_apart_where_the_rules_say_so() {
    let rules = Rules {
        breaking: false,
        ..Rules::new(Mode::Survival)
    };
    let (mut server, _a, cars) = standing(rules);
    let n = server.constructs.len();
    for &(_, id, _) in &cars {
        send_off(&mut server, id, 2000.0, glam::Vec3::ZERO);
    }
    for _ in 0..120 {
        server.tick();
    }
    assert_eq!(server.constructs.len(), n);
}

/// Somebody aboard the buggy, having been told so.
fn aboard(server: &mut Server, a: &ClientEnd, cars: &[(&str, u32, Brick)]) -> u32 {
    let &(_, id, seat) = cars.iter().find(|c| c.0 == "buggy").unwrap();
    let body = server.constructs[index(server, id).unwrap()].body;
    let (at, _) = server.physics.pose(body);
    a.send(ClientMsg::Position(at + DVec3::Y * 60.0)).unwrap();
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&seat),
    })
    .unwrap();
    server.tick();
    assert!(server.constructs[index(server, id).unwrap()].ride.is_some());
    drain(a);
    id
}

#[test]
fn whoever_drives_stays_in_their_seat_but_is_hurt() {
    let (mut server, a, cars) = standing(Rules::new(Mode::Survival));
    // (Just come, one's safe for a while.)
    for _ in 0..150 {
        server.tick();
    }
    let id = aboard(&mut server, &a, &cars);
    send_off(&mut server, id, 1000.0, glam::Vec3::ZERO);
    for _ in 0..90 {
        server.tick();
    }
    let msgs = drain(&a);
    assert!(index(&server, id).is_none(), "it broke");
    let hurt = msgs
        .iter()
        .any(|m| matches!(m, ServerMsg::Health(h, Some(Harm::Crash)) if *h < 20 && *h > 0));
    assert!(hurt, "a crash hurts");
    let bits = |m: &ServerMsg| matches!(m, ServerMsg::Crash(c) if c.bits.is_some());
    assert!(msgs.iter().any(bits), "and is heard");
    let rides: Vec<_> = (msgs.iter())
        .filter_map(|m| match m {
            ServerMsg::Riding(r) => Some(r.map(|r| r.id)),
            _ => None,
        })
        .collect();
    let on = rides.last().unwrap().expect("aboard what's left");
    let left = &server.constructs[index(&server, on).unwrap()];
    assert!(left.bricks.len() > 10 && left.crumb.is_none());
    assert_eq!(left.ride.as_ref().unwrap().client, server.clients[0].id);
}

#[test]
fn small_bits_are_cleared_away_after_a_while() {
    let (mut server, _a, cars) = standing(Rules::new(Mode::Creative));
    let n = server.constructs.len();
    let id = cars.iter().find(|c| c.0 == "buggy").unwrap().1;
    send_off(&mut server, id, 1000.0, glam::Vec3::ZERO);
    for _ in 0..120 {
        server.tick();
    }
    assert!(server.constructs.len() > n);
    for _ in 0..TICK_HZ * 121 {
        server.tick();
    }
    assert_eq!(server.constructs.len(), n, "what's left of it stays");
}

/// How much of the floor and of a wall on it is gone after the cart hits
/// them, with these `crashes`.
fn crashed(crashes: Crashes) -> (usize, usize) {
    let rules = Rules {
        crashes,
        ..Rules::new(Mode::Creative)
    };
    let (mut server, _a, cars) = standing(rules);
    let id = cars.iter().find(|c| c.0 == "cart").unwrap().1;
    let body = server.constructs[index(&server, id).unwrap()].body;
    let b = server.physics.bounds(body);
    // A wall of plain bricks right in front of it, on the floor's studs.
    let floor = (b.min.y + 2).div_euclid(4) * 4;
    let corner = I64Vec3::new(
        b.min.x.div_euclid(10) * 10,
        floor,
        b.min.z.div_euclid(10) * 10 - 80,
    );
    let mut wall = 0;
    for up in 0..5 {
        for along in 0..6 {
            let at = corner + I64Vec3::new(along * 20, up * 12, 0);
            let brick = piece(
                &ShapeRegistry::builtin(),
                "brick_2x2",
                superbrick_common::colour::RED,
                Default::default(),
                at,
            );
            if let Ok(r) = server.world.place(&server.reg, brick) {
                server.touched(r.section);
                wall += 1;
            }
        }
    }
    assert_eq!(wall, 30, "room for it");
    let area = WorldBox {
        min: b.min - 400,
        max: b.max + 400,
    };
    let count = |server: &Server| {
        let mut n = (0, 0);
        server.world.query(&server.reg, area, |_, b| {
            if b.flags.contains(BrickFlags::NATURAL) {
                n.0 += 1;
            } else {
                n.1 += 1;
            }
        });
        n
    };
    let before = count(&server);
    send_off(&mut server, id, 2.0, glam::Vec3::new(0.0, -8.0, -25.0));
    for _ in 0..60 {
        server.tick();
    }
    let after = count(&server);
    (before.0 - after.0, before.1 - after.1)
}

#[test]
fn a_crash_breaks_of_the_world_what_the_rules_let_it() {
    assert_eq!(crashed(Crashes::Nothing), (0, 0));
    let (land, wall) = crashed(Crashes::Builds);
    assert!(land == 0 && wall > 0, "{land} {wall}");
    let (land, wall) = crashed(Crashes::Everything);
    assert!(land > 0, "{land} {wall}");
}

#[test]
fn a_fast_vehicle_hurts_who_it_runs_over_and_a_slow_one_does_not() {
    for (speed, hurts) in [(2.0, false), (15.0, true)] {
        let (mut server, a, cars) = standing(Rules::new(Mode::Survival));
        for _ in 0..150 {
            server.tick();
        }
        let id = cars.iter().find(|c| c.0 == "cart").unwrap().1;
        let body = server.constructs[index(&server, id).unwrap()].body;
        let b = server.physics.bounds(body);
        let mid = (b.min + b.max).as_dvec3() / 2.0;
        let feet = DVec3::new(mid.x, b.min.y as f64, b.min.z as f64 - 40.0);
        let eye = server.clients[0].posture.eye();
        a.send(ClientMsg::Position(feet + DVec3::Y * eye)).unwrap();
        server.tick();
        drain(&a);
        send_off(&mut server, id, 2.0, glam::Vec3::new(0.0, 0.0, -speed));
        for _ in 0..30 {
            server.tick();
        }
        let msgs = drain(&a);
        let hurt = msgs
            .iter()
            .any(|m| matches!(m, ServerMsg::Health(_, Some(Harm::Crash))));
        assert_eq!(hurt, hurts, "at {speed} m/s");
    }
}

/// How long the worst single tick is when a great slab of 2000 bricks falls.
#[test]
#[ignore = "to measure"]
fn how_long_a_big_crash_takes() {
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(Mode::Creative));
    let _a = join(&mut server, DVec3::ZERO);
    for _ in 0..60 {
        server.tick();
    }
    let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 1200;
    let reg = ShapeRegistry::builtin();
    let mut bricks = Vec::new();
    for y in 0..5 {
        for x in 0..20 {
            for z in 0..20 {
                let odd = (y % 2) * 10;
                bricks.push(piece(
                    &reg,
                    "brick_2x2",
                    superbrick_common::colour::RED,
                    Default::default(),
                    I64Vec3::new(x * 20 + odd, up + y * 12, z * 20 + odd),
                ));
            }
        }
    }
    server.add_construct(bricks, Vec::new(), HashMap::new(), None);
    let mut slow: Vec<_> = (0..200)
        .map(|_| {
            let t = std::time::Instant::now();
            server.tick();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    slow.sort_by(|a, b| b.total_cmp(a));
    println!("{:.1?} ms; {} parts", &slow[..5], server.constructs.len());
}

/// What a seat is noted to have lain on (or grown on) is no part of which
/// seat it is.
#[test]
fn whoever_drives_from_a_seat_that_lay_on_the_ground_stays_in_it_too() {
    let (mut server, a, cars) = standing(Rules::new(Mode::Creative));
    for b in server.constructs.iter_mut().flat_map(|c| &mut c.bricks) {
        b.flags = BrickFlags::RESTING;
    }
    let id = aboard(&mut server, &a, &cars);
    send_off(&mut server, id, 1000.0, glam::Vec3::ZERO);
    for _ in 0..90 {
        server.tick();
    }
    assert!(index(&server, id).is_none(), "it broke");
    assert!(server.constructs.iter().any(|c| c.ride.is_some()));
}

/// A boat that breaks up at its jetty doesn't all drift off.
#[test]
fn ropes_hold_on_to_the_part_they_are_tied_to() {
    let (mut server, a, cars) = standing(Rules::new(Mode::Creative));
    let id = cars.iter().find(|c| c.0 == "buggy").unwrap().1;
    let k = index(&server, id).unwrap();
    let stud = |b: &Brick| cable::exits_of(&server.reg, b, cable::CableKind::Rope);
    let (at, dir) = (server.constructs[k].bricks.iter())
        .find_map(|b| stud(b)?.first().copied())
        .unwrap();
    let rope = Cable::new(
        (at + I64Vec3::Y * 100, Dir::ALL[0]),
        (at, dir),
        cable::CableKind::Rope,
        superbrick_common::colour::TAN,
    );
    let ropes = vec![cable::Mooring {
        rope,
        length: 5000.0,
    }];
    server.moor(k, ropes.clone());
    send_off(&mut server, id, 1000.0, glam::Vec3::ZERO);
    for _ in 0..120 {
        server.tick();
    }
    assert!(index(&server, id).is_none(), "it broke");
    let tied: Vec<_> = (server.constructs.iter())
        .filter(|c| !c.ropes.is_empty())
        .collect();
    assert_eq!(tied.len(), 1);
    assert_eq!(tied[0].ropes, ropes);
    let has = |b: &Brick| cable::all_exits(&server.reg, b).iter().any(|e| e.0 == at);
    assert!(tied[0].bricks.iter().any(has));
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Moored { id, .. } if *id == tied[0].id);
    assert!(drain(&a).iter().any(told));
}
