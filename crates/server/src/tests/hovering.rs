//! Hovercraft: their fans, floors and skirts.

use super::showroom::vehicles;
use super::*;
use brickstead_common::power::{Input, Key};

/// A flat floor high over spawn, and the ready vehicle `n` standing on it with
/// its batteries `full`, with somebody at its wheel. Its index is 0.
pub(super) fn aboard(n: usize, full: f32) -> (Server, ClientEnd, u32) {
    let server = Server::new(1, None);
    let y = server.wg.surface_height(5, 5).div_euclid(4) * 4 + 400;
    aboard_at(server, y, n, full)
}

/// The same with the floor at height `y`.
pub(super) fn aboard_at(
    mut server: Server,
    y: i64,
    n: usize,
    full: f32,
) -> (Server, ClientEnd, u32) {
    for x in -30..30 {
        for z in -40..6 {
            let at = I64Vec3::new(x * 60, y, z * 60);
            let green = brickstead_common::colour::GREEN;
            put_piece(
                &mut server,
                "plate_6x6",
                green,
                Default::default(),
                at,
                true,
            );
        }
    }
    let at = I64Vec3::new(-40, y + 4, -60);
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) = vehicles(&reg, at).swap_remove(n);
    let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, full);
    let a = join(&mut server, at.as_dvec3() + DVec3::Y * 100.0);
    for _ in 0..60 {
        server.tick();
    }
    drain(&a);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    (server, a, id)
}

pub(super) fn press(a: &ClientEnd, keys: &[Key]) {
    let held = keys.iter().fold(0, |k, key| k | key.bit());
    a.send(ClientMsg::Drive(Input::keys(held))).unwrap();
}

/// Where vehicle 0 is after `ticks`.
pub(super) fn after(server: &mut Server, ticks: usize) -> DVec3 {
    for _ in 0..ticks {
        server.tick();
    }
    server.physics.pose(server.constructs[0].body).0
}

#[test]
fn a_hovercraft_rises_on_what_its_fan_blows_and_slides() {
    let (mut server, a, _) = aboard(0, 1.0);
    let start = after(&mut server, 0);
    let up = after(&mut server, 60);
    let rise = up.y - start.y;
    assert!((5.0..30.0).contains(&rise), "on its cushion: {rise}");
    press(&a, &[Key::W]);
    let went = after(&mut server, 60);
    assert!(went.z < up.z - 200.0, "driven: {up} to {went}");
    // Let go, it slides on: nothing but air holds it.
    press(&a, &[]);
    let slid = after(&mut server, 30);
    assert!(slid.z < went.z - 150.0, "{went} to {slid}");
    // Its fan stopped, it settles and stands where it is.
    a.send(ClientMsg::Leave).unwrap();
    let down = after(&mut server, 90);
    let stands = after(&mut server, 30);
    assert!((stands.y - start.y).abs() < 2.0, "{start}, {stands}");
    assert!(down.distance(stands) < 1.0, "{down} to {stands}");
}

#[test]
fn a_hovercraft_with_flat_batteries_lies_where_it_is() {
    let (mut server, a, _) = aboard(0, 0.0);
    let start = after(&mut server, 0);
    press(&a, &[Key::W]);
    let end = after(&mut server, 90);
    assert!(start.distance(end) < 2.0, "{start} to {end}");
}

/// What whoever boards the ready hovercraft without some of its skirt is told
/// its fan carries (percent of its weight), if that isn't enough.
fn told(but: impl Fn(&Brick, &str) -> bool) -> Option<f32> {
    let mut server = Server::new(1, None);
    let reg = ShapeRegistry::builtin();
    let at = I64Vec3::new(0, 3000, 0);
    let (_, mut bricks, cables, seat) = vehicles(&reg, at).swap_remove(0);
    bricks.retain(|b| !but(b, &reg.get(b.kind.shape).unwrap().name));
    let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, 1.0);
    let a = join(&mut server, at.as_dvec3() + DVec3::Y * 50.0);
    server.tick();
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    drain(&a).into_iter().find_map(|m| match m {
        ServerMsg::Chat(t) => {
            let rest = t.strip_prefix("its fans carry only ")?;
            rest.split('%').next()?.parse().ok()
        }
        _ => None,
    })
}

#[test]
fn a_fan_carries_little_with_a_torn_skirt() {
    let skirt = |n: &str| n.starts_with("skirt");
    assert_eq!(told(|_, _| false), None, "whole, it's carried");
    // (All along both sides of it.)
    let torn = told(|b, n| skirt(n) && matches!(b.pos.x, 0 | 70)).expect("not enough");
    assert!((5.0..80.0).contains(&torn), "{torn}");
}

/// Not a test: prints what vehicles cost the server. Run it in a release
/// build with `--ignored`.
#[test]
#[ignore]
fn what_vehicles_cost() {
    use std::time::Instant;
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, _) = vehicles(&reg, I64Vec3::ZERO).swap_remove(1);
    let full: HashMap<_, _> = bricks.iter().map(|b| (b.pos, 1.0)).collect();
    let began = Instant::now();
    for _ in 0..200 {
        std::hint::black_box(brickstead_common::machine::Machine::new(
            &reg, &bricks, &cables, &full,
        ));
    }
    println!(
        "a buggy's machine: {:.0?} to put together",
        began.elapsed() / 200
    );
    // Thirty of each, on floors of their own.
    for (what, n, drives) in [
        ("buggies parked, batteries full", 1, false),
        ("hovercraft driven", 0, true),
        ("buggies driven", 1, true),
    ] {
        let mut server = Server::new(1, None);
        let y = server.wg.surface_height(5, 5).div_euclid(4) * 4 + 1000;
        let mut clients = Vec::new();
        for k in 0..30i64 {
            let at = I64Vec3::new(k % 6 * 300 - 900, y, k / 6 * 300 - 750);
            let green = brickstead_common::colour::GREEN;
            for x in 0..4 {
                for z in 0..5 {
                    let p = at + I64Vec3::new(x * 60 - 80, -4, z * 60 - 60);
                    put_piece(&mut server, "plate_6x6", green, Default::default(), p, true);
                }
            }
            let (_, bricks, cables, seat) = vehicles(&reg, at).swap_remove(n);
            let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, 1.0);
            if drives || k == 0 {
                let a = join(&mut server, at.as_dvec3() + DVec3::Y * 60.0);
                clients.push((a, id, WireBrick::new(&seat)));
            }
        }
        for _ in 0..200 {
            server.tick();
        }
        if drives {
            for (a, id, seat) in &clients {
                let (id, seat) = (*id, *seat);
                a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
            }
        }
        for _ in 0..60 {
            server.tick();
        }
        let ridden = server
            .constructs
            .iter()
            .filter(|c| c.ride.is_some())
            .count();
        let mut took: Vec<_> = (0..300)
            .map(|_| {
                clients.iter().for_each(|(a, ..)| _ = drain(a));
                let began = Instant::now();
                server.tick();
                began.elapsed()
            })
            .collect();
        took.sort_unstable();
        println!(
            "30 {what} ({ridden} ridden): a tick takes {:.2?}, the slowest of 300 {:.2?}",
            took[150], took[299]
        );
        if !drives {
            let began = Instant::now();
            for _ in 0..1000 {
                server.tend_parked();
                server.ticks += 1;
            }
            println!("  tending them: {:.2?} a tick", began.elapsed() / 1000);
        } else {
            let began = Instant::now();
            for _ in 0..1000 {
                server.feel_the_road();
                server.ticks += 1;
            }
            println!("  what's under them: {:.2?} a tick", began.elapsed() / 1000);
        }
    }
}

/// Up from the islands into space on its rotor, a helicopter climbs as fast
/// all the way: at no height is it jerked, let go or thrown.
#[test]
fn a_helicopter_climbs_into_space_without_a_jump() {
    use brickstead_worldgen::realms::space::{FLOATS_FROM, WEIGHS_TO};
    let y = WEIGHS_TO as i64 / 4 * 4 - 800;
    let (mut server, a, _) = aboard_at(Server::new(1, None), y, 3, 1.0);
    press(&a, &[Key::SPACE]);
    let mut was = after(&mut server, 60);
    let mut now = after(&mut server, 1);
    let climbs = now.y - was.y;
    assert!((5.0..12.0).contains(&climbs), "up, a tick: {climbs}");
    let body = server.constructs[0].body;
    while now.y < FLOATS_FROM + 500.0 {
        let next = after(&mut server, 1);
        let (before, goes) = (now - was, next - now);
        assert!((goes - before).length() < 0.4, "{now}: {before}, {goes}");
        assert!((goes.y - climbs).abs() < 0.1 * climbs, "{now}: {goes}");
        let up = server.physics.pose(body).1 * DVec3::Y;
        assert!(up.y > 0.998, "{now}: leans {up}");
        (was, now) = (now, next);
    }
    // Let go of, it only drifts.
    press(&a, &[]);
    let there = after(&mut server, 60);
    let still = after(&mut server, 60);
    assert!(
        there.distance(still) < 0.5 * 60.0 * climbs,
        "{there} to {still}"
    );
}

/// What rights it on its rotor is weaker the less it weighs, and gone in
/// space, where it stays as it's turned.
#[test]
fn a_helicopter_is_righted_less_the_less_it_weighs() {
    use brickstead_worldgen::realms::space::FLOATS_FROM;
    let leans = |y: i64| {
        let (mut server, a, _) = aboard_at(Server::new(1, None), y, 3, 1.0);
        press(&a, &[Key::SPACE]);
        let at = after(&mut server, 90);
        press(&a, &[]);
        let body = server.constructs[0].body;
        let motion = server.physics.motion_of(body);
        let turned = glam::DQuat::from_rotation_z(0.6);
        server.physics.go_on(body, at, turned, motion);
        after(&mut server, 20);
        let up = server.physics.pose(body).1 * DVec3::Y;
        up.y.clamp(-1.0, 1.0).acos()
    };
    let [ground, high, space] = [3000, 70_000, FLOATS_FROM as i64 / 4 * 4 + 400].map(leans);
    println!("still leans {ground:.2} by the ground, {high:.2} half way, {space:.2} in it");
    assert!(
        ground < 0.15 && ground + 0.05 < high && high < space,
        "{ground} {high} {space}"
    );
    assert!(space > 0.4, "{space}");
}

/// There's no air in space for a hovercraft to stand on.
#[test]
fn a_hovercraft_has_no_cushion_in_space() {
    let (mut server, a, _) = aboard_at(Server::new(1, None), 90_000, 0, 1.0);
    press(&a, &[]);
    let start = after(&mut server, 0);
    let later = after(&mut server, 60);
    assert!(later.distance(start) < 3.0, "{start} to {later}");
}
