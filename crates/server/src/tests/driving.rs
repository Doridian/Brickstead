//! Vehicles and who drives them.

use brickstead_common::power::Key;

use super::showroom::{showroom, vehicles};
use super::*;

#[test]
fn a_seat_drives_what_is_built_around_it_and_parks_when_left() {
    let mut server = Server::new(1, None);
    let top = ground_top(&mut server) as f64;
    let a = join(&mut server, DVec3::new(5.0, top + 60.0, 60.0));
    server.tick();
    drain(&a);
    // A seat on a one-brick pillar, facing -z.
    let pillar = tower_brick(&mut server, 0);
    let seat = WireBrick {
        shape: server.reg.by_name("seat_2x2").unwrap().0,
        pos: [0, pillar.pos[1] + 12, 0],
        ..pillar
    };
    a.send(ClientMsg::Edit(1, EditOp::Place(pillar))).unwrap();
    a.send(ClientMsg::Edit(2, EditOp::Place(seat))).unwrap();
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 2, "both placed");

    a.send(ClientMsg::Board(seat)).unwrap();
    server.tick();
    let msgs = drain(&a);
    let ride = msgs
        .iter()
        .find_map(|m| match m {
            ServerMsg::Riding(r) => *r,
            _ => None,
        })
        .expect("riding");
    assert_eq!(ride.forward, [0.0, 0.0, -1.0]);
    assert_eq!(edits(&msgs).len(), 2, "both lifted out");
    assert!(
        msgs.iter()
            .any(|m| matches!(m, ServerMsg::Chat(t) if t.starts_with("nothing aboard drives it"))),
        "told it can't go anywhere"
    );
    let body = server.constructs[0].body;
    let (start, _) = server.physics.pose(body);

    // Nothing holds it up, either: it stands as it stood.
    for _ in 0..45 {
        server.tick();
    }
    let (stands, _) = server.physics.pose(body);
    assert!(start.distance(stands) < 2.0, "{start} -> {stands}");

    // Nothing drives it: W does nothing.
    a.send(ClientMsg::Drive(brickstead_common::power::Input::keys(
        brickstead_common::power::Key::W.bit(),
    )))
    .unwrap();
    for _ in 0..45 {
        server.tick();
    }
    let (ahead, _) = server.physics.pose(body);
    assert!(
        (ahead - stands).length() < 2.0,
        "stayed: {stands} -> {ahead}"
    );

    // Getting out leaves it parked, still a body.
    drain(&a);
    a.send(ClientMsg::Leave).unwrap();
    let id = server.constructs[0].id;
    let (msgs, asleep) = rest(&mut server, &a, id, 300);
    assert!(msgs.contains(&ServerMsg::Riding(None)));
    assert!(asleep, "parks");
    assert!(edits(&msgs).is_empty());

    // It can be driven again from where it's parked.
    let (parked, _) = server.physics.pose(body);
    a.send(ClientMsg::Position(parked)).unwrap();
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    assert!(
        drain(&a)
            .iter()
            .any(|m| matches!(m, ServerMsg::Riding(Some(_))))
    );
    a.send(ClientMsg::Leave).unwrap();
    let (_, asleep) = rest(&mut server, &a, id, 300);
    assert!(asleep);

    // Settling sets it back into the world.
    let placed = settle(&mut server, &a, id, parked);
    assert!(server.constructs.is_empty(), "settled");
    assert_eq!(placed.len(), 2);
}

#[test]
fn a_car_rolls_on_wheels_its_motor_turns() {
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    // On a flat floor of its own high over the hillside (clear of trees),
    // where a round wheel
    // would have it roll away downhill.
    let floor = server.wg.surface_height(5, 5) + 400;
    for i in -4..4 {
        for j in -5..3 {
            put_piece(
                &mut server,
                "plate_6x6",
                brickstead_common::colour::GREEN,
                Orientation::IDENTITY,
                I64Vec3::new(i * 60, floor, j * 60),
                true,
            );
        }
    }
    let g = ground_top(&mut server);
    assert_eq!(g, floor + 4);
    let a = join(&mut server, DVec3::new(5.0, g as f64 + 100.0, 60.0));
    server.tick();
    drain(&a);
    // A copper plate on a two-brick pillar (its wheel's bottom just over
    // the ground, so it drops without tipping over); on it a motor
    // turning an axle along z with a wheel on it, a panel, and a seat
    // facing -x, so the wheel rolls it forwards.
    let pillar: Vec<_> = (0..2).map(|k| tower_brick(&mut server, k)).collect();
    let p = g + 24;

    let reg = &server.reg;
    let at = |name: &str, colour, orient: Orientation, min: [i64; 3]| {
        let shape = reg.by_name(name).unwrap();
        let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
        WireBrick::new(&Brick {
            kind: brickstead_common::shape::BrickKind { shape, colour },
            pos: I64Vec3::from_array(min) - lo.as_i64vec3(),
            orient,
            flags: Default::default(),
            state: 0,
        })
    };
    use brickstead_common::colour::{BLACK, COPPER};
    let id = Orientation::IDENTITY;
    let seat_orient = Orientation::yaw(1);
    let car = [
        at("plate_4x4", COPPER, id, [0, p, 0]),
        at("motor", BLACK, id, [0, p + 4, 0]),
        at("axle_2", BLACK, id, [0, p + 4, -40]),
        at("wheel", BLACK, id, [-20, p - 16, -60]),
        at("wire_connector", BLACK, id, [20, p + 4, 0]),
        at("seat_2x2", BLACK, seat_orient, [20, p + 4, 20]),
        at("solar_panel_2x2", BLACK, id, [20, p + 12, 0]),
    ];
    let seat = car[5];
    for (k, b) in pillar.iter().chain(&car).enumerate() {
        a.send(ClientMsg::Edit(k as u32, EditOp::Place(*b)))
            .unwrap();
    }
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 9, "all placed");
    // Take the pillar away: the car drops and comes to rest.
    for b in pillar.iter().rev() {
        a.send(ClientMsg::Edit(0, EditOp::Remove(*b))).unwrap();
    }
    server.tick();

    assert_eq!(server.constructs.len(), 1, "the car is loose");
    let cid = server.constructs[0].id;

    let (_, asleep) = rest(&mut server, &a, cid, 300);
    assert!(asleep);
    let body = server.constructs[0].body;
    let (start, _) = server.physics.pose(body);
    a.send(ClientMsg::Position(start)).unwrap();
    a.send(ClientMsg::BoardConstruct { id: cid, seat }).unwrap();
    server.tick();
    let ride = drain(&a)
        .iter()
        .find_map(|m| match m {
            ServerMsg::Riding(r) => *r,
            _ => None,
        })
        .expect("riding");
    assert_eq!(ride.forward, [-1.0, 0.0, 0.0]);
    // Its motor isn't wired to anything, so it runs on its own.
    for _ in 0..60 {
        server.tick();
    }
    let (ahead, _) = server.physics.pose(body);
    // At most as fast as its wheel turns: 1.5 turns a second on a 30
    // unit wheel is about 280 units a second. On one wheel at a corner,
    // the rest of its plate dragging on the ground, it scrapes along much
    // slower, swinging round (the showroom's vehicles drive properly).
    let moved = (ahead - start).with_y(0.0).length();
    assert!(moved > 5.0, "rolled: {start} -> {ahead}");
    assert!(
        moved < 2.0 * 283.0 + 20.0,
        "no faster than its wheel: {start} -> {ahead}"
    );
}

/// A buggy whose tyres stand on steps by their outer edges (the ground
/// under their middles a step lower: stepped hillsides do this) still has
/// its wheels' grip and drives, not resting on its frictionless tyres.
#[test]
fn a_buggy_astride_steps_still_drives() {
    use brickstead_common::kinetic::KineticKind;
    let mut server = Server::new(1, None);
    let spawn = server.spawn().as_i64vec3();
    let reg = ShapeRegistry::builtin();
    let at = spawn + I64Vec3::new(0, 0, -300);
    let floor = (-300..300)
        .step_by(20)
        .flat_map(|x| (-400..200).step_by(20).map(move |z| (x, z)))
        .map(|(x, z)| server.wg.surface_height(at.x + x, at.z + z))
        .max()
        .unwrap()
        + 300;
    server.load_around(WorldBox {
        min: at + I64Vec3::new(-300, floor - at.y - 100, -900),
        max: at + I64Vec3::new(300, floor - at.y + 300, 300),
    });
    let mut natural = |name: &str, pos: I64Vec3| {
        let mut b = piece(
            &reg,
            name,
            brickstead_common::colour::GREEN,
            Default::default(),
            pos,
        );
        b.flags = BrickFlags::NATURAL;
        let r = server
            .world
            .place(&server.reg, b)
            .unwrap_or_else(|e| panic!("{name} at {pos}: {e:?}"));
        server.touched(r.section);
    };
    for x in (-180..180).step_by(60) {
        for z in (-840..240).step_by(60) {
            natural("plate_6x6", I64Vec3::new(at.x + x, floor, at.z + z));
        }
    }
    let top = floor + 4;
    let (_, bricks, cables, seat) =
        vehicles(&reg, I64Vec3::new(at.x, top + 24, at.z)).swap_remove(1);
    // Under each wheel's outer half, from 4 past its middle, a step two
    // plates high, all the way along.
    let wheels: Vec<(i64, i64)> = bricks
        .iter()
        .filter(|b| {
            reg.get(b.kind.shape)
                .and_then(|s| s.kinetic)
                .is_some_and(|k| matches!(k.kind, KineticKind::Wheel(_)))
        })
        .map(|b| {
            let s = reg.get(b.kind.shape).unwrap();
            let (lo, hi) = s
                .placed_boxes(b.orient)
                .map(|x| x.to_world(b.pos))
                .fold((i64::MAX, i64::MIN), |(lo, hi), x| {
                    (lo.min(x.min.x), hi.max(x.max.x))
                });
            (lo, hi)
        })
        .collect();
    assert_eq!(wheels.len(), 4);
    let middle = wheels.iter().map(|&(lo, hi)| lo + hi).sum::<i64>() / 8;
    let mut steps: Vec<i64> = wheels
        .iter()
        .map(|&(lo, hi)| {
            let mid = (lo + hi) / 2;
            if mid > middle { mid + 4 } else { mid - 4 - 40 }
        })
        .collect();
    steps.sort_unstable();
    steps.dedup();
    assert_eq!(steps.len(), 2, "{wheels:?}");
    for x in steps {
        for z in (-800..200).step_by(40) {
            for k in 0..2 {
                natural("plate_4x4", I64Vec3::new(x, top + 4 * k, at.z + z));
            }
        }
    }
    for b in &bricks {
        server
            .world
            .place(&reg, *b)
            .unwrap_or_else(|e| panic!("{b:?}: {e:?}"));
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let here = server.physics.pose(body).0;
    let a = join(&mut server, here);
    for _ in 0..90 {
        server.tick();
    }
    let (start, rot) = server.physics.pose(body);
    assert!(
        start.y > (top + 8) as f64,
        "on its tyres, on the steps: {start} over {top}"
    );
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&seat),
    })
    .unwrap();
    for _ in 0..30 {
        server.tick();
    }
    a.send(ClientMsg::Drive(brickstead_common::power::Input::keys(
        brickstead_common::power::Key::W.bit(),
    )))
    .unwrap();
    for _ in 0..60 {
        server.tick();
    }
    let (now, _) = server.physics.pose(body);
    let gone = (now - start).dot(rot * DVec3::NEG_Z);
    assert!(gone > 100.0, "drives on: {gone} from {start} to {now}");
}

/// Every showroom vehicle, set into the world with G, can be boarded
/// again from its seat there.
#[test]
fn settled_vehicles_can_be_boarded_again() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let cars = showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    let seat_shape = server.reg.by_name("seat_2x2").unwrap().0;
    for (name, id, _) in cars {
        let k = server.constructs.iter().position(|c| c.id == id).unwrap();
        let at = server.physics.pose(server.constructs[k].body).0;
        drain(&a);
        let placed = settle(&mut server, &a, id, at);
        let seat = *placed
            .iter()
            .find(|w| w.shape == seat_shape)
            .unwrap_or_else(|| panic!("{name}'s seat is set down"));
        for _ in 0..3 {
            server.tick();
        }
        a.send(ClientMsg::Position(
            seat.position().as_dvec3() + DVec3::new(0.0, 100.0, 0.0),
        ))
        .unwrap();
        a.send(ClientMsg::Board(seat)).unwrap();
        server.tick();
        let msgs = drain(&a);
        assert!(
            msgs.iter().any(|m| matches!(m, ServerMsg::Riding(Some(_)))),
            "{name} boards again: {:?}",
            msgs.iter()
                .filter(|m| matches!(m, ServerMsg::Chat(_)))
                .collect::<Vec<_>>()
        );
        // All of it, not just the seat.
        let lifted = msgs.iter().find_map(|m| match m {
            ServerMsg::ConstructSpawn { bricks, .. } => Some(bricks.len()),
            _ => None,
        });
        assert_eq!(lifted, Some(placed.len()), "all of {name} comes");
        a.send(ClientMsg::Leave).unwrap();
        server.tick();
    }
}

/// The showroom's vehicle `k` with what `more` adds (from the corner of its
/// footprint), loose on a floor a long way either way with its top at
/// `floor` + 4; and somebody by it.
fn on_a_floor(
    server: &mut Server,
    floor: I64Vec3,
    k: usize,
    more: &[(&str, Orientation, I64Vec3)],
) -> (ClientEnd, u32, Brick) {
    let green = brickstead_common::colour::GREEN;
    for x in -4..4 {
        for z in -12..4 {
            let at = floor + I64Vec3::new(x * 60, 0, z * 60);
            let level = Default::default();
            put_piece(server, "plate_6x6", green, level, at, true);
        }
    }
    let reg = ShapeRegistry::builtin();
    let corner = floor + I64Vec3::Y * 28;
    let (_, mut bricks, cables, seat) = vehicles(&reg, corner).swap_remove(k);
    let black = brickstead_common::colour::BLACK;
    let more = more.iter();
    bricks.extend(more.map(|&(name, orient, at)| piece(&reg, name, black, orient, corner + at)));
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    let id = server.constructs[k].id;
    let a = join(server, floor.as_dvec3() + DVec3::Y * 80.0);
    for _ in 0..60 {
        server.tick();
    }
    (a, id, seat)
}

/// Where construct `id` goes from where it is in the next `ticks`, a tick
/// at a time, `a` driving it from `seat` and holding `key`.
fn driven(
    server: &mut Server,
    a: &ClientEnd,
    (id, seat): (u32, Brick),
    key: brickstead_common::power::Key,
    ticks: usize,
) -> Vec<DVec3> {
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let body = c.body;
    let start = server.physics.pose(body).0;
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let input = brickstead_common::power::Input::keys(key.bit());
    a.send(ClientMsg::Drive(input)).unwrap();
    let mut track = Vec::new();
    for _ in 0..ticks {
        server.tick();
        track.push(server.physics.pose(body).0 - start);
    }
    track
}

/// Vehicles go as they do by the origin wherever they are (`/tp` takes
/// players anywhere): a buggy on a floor, and as far along each time.
#[test]
fn vehicles_drive_the_same_however_far_out() {
    let drive = |far: i64| {
        let mut server = Server::new(1, None);
        let floor = I64Vec3::new(far, server.wg.surface_height(far, far) + 1500, far);
        let (a, id, seat) = on_a_floor(&mut server, floor, 1, &[]);
        driven(&mut server, &a, (id, seat), Key::W, 60)
    };
    let near = drive(0);
    assert!(near[59].length() > 300.0, "it drives: {}", near[59]);
    // 100 km and 10,000 km.
    for far in [10_000_000, 1_000_000_000] {
        for (a, b) in near.iter().zip(drive(far)) {
            assert!(a.distance(b) < 1.0, "{far} out: {b}, not {a}");
        }
    }
}

/// A propeller standing on a buggy's roof that lifts a little of its weight
/// doesn't take it off its wheels: it drives on.
#[test]
fn a_buggy_with_a_fan_on_its_roof_drives() {
    let mut server = Server::new(1, None);
    let floor = I64Vec3::Y * (server.wg.surface_height(0, 0) + 1500);
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2));
    let fan = [
        ("motor", up, I64Vec3::new(10, 48, 100)),
        ("propeller", up, I64Vec3::new(-10, 88, 80)),
    ];
    let (a, id, seat) = on_a_floor(&mut server, floor, 1, &fan);
    let went = driven(&mut server, &a, (id, seat), Key::W, 60)[59];
    let said = drain(&a);
    let lifts = |m: &ServerMsg| matches!(m, ServerMsg::Chat(t) if t.starts_with("its propellers lift only"));
    assert!(said.iter().any(lifts), "{said:?}");
    assert!(went.length() > 300.0, "it drives: {went}");
}

/// The showroom's jet runs along until its wings carry it, goes up when it's
/// pulled up and not before, holds its height with nothing held, turns with
/// one engine, and comes down and stands again.
#[test]
fn a_jet_takes_off_and_lands() {
    let mut server = Server::new(1, None);
    let floor = I64Vec3::Y * (server.wg.surface_height(0, 0) + 3000);
    let (a, id, seat) = on_a_floor(&mut server, floor, 4, &[]);
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let (body, parked) = (c.body, server.physics.pose(c.body).0);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    // How it goes with `keys` held for `ticks`: where it is, how fast it
    // goes (units a second) and which way it faces, at the end.
    let mut fly = |keys: &[Key], ticks: usize| {
        let bits = keys.iter().fold(0, |k, key| k | key.bit());
        let input = brickstead_common::power::Input::keys(bits);
        a.send(ClientMsg::Drive(input)).unwrap();
        let mut at = server.physics.pose(body).0;
        let mut v = DVec3::ZERO;
        for _ in 0..ticks {
            server.tick();
            let now = server.physics.pose(body).0;
            (at, v) = (now, (now - at) * crate::TICK_HZ as f64);
        }
        let rot = server.physics.pose(body).1;
        (at - parked, v, rot * DVec3::NEG_Z)
    };
    let (ran, v, _) = fly(&[Key::W], 30);
    assert!(ran.y.abs() < 10.0 && v.z < -500.0, "it runs: {ran} at {v}");
    let (up, _, _) = fly(&[Key::W, Key::SPACE], 60);
    assert!(up.y > 200.0 && up.x.abs() < 60.0, "it climbs: {up}");
    let (level, _, _) = fly(&[Key::W], 30);
    let (kept, _, ahead) = fly(&[Key::W], 60);
    assert!((kept.y - level.y).abs() < 30.0, "holds: {level}, {kept}");
    assert!(ahead.z < -0.99, "straight on: {ahead}");
    let (_, v, ahead) = fly(&[Key::W, Key::A], 45);
    assert!(ahead.x < -0.5, "it turns left: {ahead}");
    assert!(v.with_y(0.0).normalize().dot(ahead) > 0.8, "and goes there");
    let said = drain(&a);
    let wings = |m: &ServerMsg| matches!(m, ServerMsg::Chat(t) if t.contains("its wings carry it"));
    assert!(said.iter().any(wings), "{said:?}");
    // Engines off it slows and sinks, no faster than that.
    let (_, v, _) = fly(&[], 240);
    assert!(v.y < -50.0 && v.y > -700.0, "it comes down: {v}");
}

/// Off an airstrip and down on it again, on its wheels.
#[test]
fn a_jet_lands_on_an_airstrip() {
    let mut server = Server::new(1, None);
    let floor = I64Vec3::Y * (server.wg.surface_height(0, 0) + 3000);
    let grey = brickstead_common::colour::DARK_GREY;
    for x in -4..4 {
        for z in -180..-12 {
            let at = floor + I64Vec3::new(x * 60, 0, z * 60);
            put_piece(&mut server, "plate_6x6", grey, Default::default(), at, true);
        }
    }
    let (a, id, seat) = on_a_floor(&mut server, floor, 4, &[]);
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let (body, parked) = (c.body, server.physics.pose(c.body).0);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let mut highest = 0.0f64;
    for (keys, ticks) in [
        (&[Key::W][..], 30),
        (&[Key::W, Key::SPACE], 40),
        (&[Key::S, Key::SHIFT], 60),
        (&[Key::SHIFT], 60),
    ] {
        let bits = keys.iter().fold(0, |k, key| k | key.bit());
        let input = brickstead_common::power::Input::keys(bits);
        a.send(ClientMsg::Drive(input)).unwrap();
        for _ in 0..ticks {
            server.tick();
            highest = highest.max(server.physics.pose(body).0.y - parked.y);
        }
    }
    let stopped = server.physics.pose(body).0;
    server.tick();
    let on = server.physics.pose(body).0.distance(stopped);
    assert!(on < 1.0, "it has stopped: {on}");
    assert!(highest > 80.0, "it was off the ground: {highest}");
    let (at, rot) = server.physics.pose(body);
    assert!((at.y - parked.y).abs() < 10.0, "it's down: {}", at - parked);
    assert!((rot * DVec3::Y).y > 0.99, "on its wheels");
    assert!(server.constructs.iter().any(|c| c.id == id), "in one piece");
}

/// Whoever wants to get into something that's being driven is told why not.
#[test]
fn only_one_drives_and_the_other_hears_why() {
    let mut server = Server::new(1, None);
    let floor = I64Vec3::Y * (server.wg.surface_height(0, 0) + 1500);
    let (a, id, seat) = on_a_floor(&mut server, floor, 1, &[]);
    driven(&mut server, &a, (id, seat), Key::S, 1);
    let b = join(&mut server, floor.as_dvec3() + DVec3::Y * 80.0);
    server.tick();
    drain(&b);
    let seat = WireBrick::new(&seat);
    b.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    let said = drain(&b);
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Chat(t) if t.contains("is driving it"));
    assert!(said.iter().any(told), "{said:?}");
    assert!(!said.iter().any(|m| matches!(m, ServerMsg::Riding(_))));
}

/// Out in space the same jet needs no wings: its engines push it on, the
/// stick points its nose, and it doesn't come down.
#[test]
fn a_jet_flies_in_space_and_nothing_falls_there() {
    let mut server = Server::new(1, None);
    let floor = I64Vec3::Y * 90_000;
    let (a, id, seat) = on_a_floor(&mut server, floor, 4, &[]);
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let (body, parked) = (c.body, server.physics.pose(c.body).0);
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let mut fly = |keys: &[Key], ticks: usize| {
        let bits = keys.iter().fold(0, |k, key| k | key.bit());
        let input = brickstead_common::power::Input::keys(bits);
        a.send(ClientMsg::Drive(input)).unwrap();
        for _ in 0..ticks {
            server.tick();
        }
        let (at, rot) = server.physics.pose(body);
        (at - parked, rot * DVec3::NEG_Z)
    };
    let (still, _) = fly(&[], 60);
    assert!(still.length() < 30.0, "it stays: {still}");
    let (_, nose) = fly(&[Key::W, Key::SPACE], 40);
    assert!(nose.y > 0.4, "nose up: {nose}");
    let (gone, _) = fly(&[Key::W], 60);
    let (on, _) = fly(&[Key::W], 60);
    assert!(gone.y > 200.0 && on.y > gone.y + 400.0, "up: {gone}, {on}");
    let (coasts, _) = fly(&[], 30);
    let (later, _) = fly(&[], 60);
    assert!(later.y > coasts.y + 200.0, "and on: {coasts}, {later}");
}

/// How vehicle `k`, driven on at `speed` (metres a second), gets over ground
/// that goes up and down by up to `rough` plates every four studs, or past a
/// post at `post` studs from its middle: how many pieces it's in after, how
/// many bricks the biggest has, and how far it got.
fn off_the_runway(k: usize, rough: u64, speed: f32, post: Option<i64>) -> (usize, usize, i64) {
    let mut server = Server::new(1, None);
    server.set_rules(brickstead_common::rules::Rules {
        breaking: true,
        ..Default::default()
    });
    let floor = I64Vec3::Y * (server.wg.surface_height(0, 0) + 3000);
    let (a, id, seat) = on_a_floor(&mut server, floor, k, &[]);
    let grey = brickstead_common::colour::DARK_GREY;
    let mut seed = 7u64;
    for x in -10..10 {
        for z in -60..-18 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let up = ((seed >> 40) % (rough + 1)) as i64 * 4;
            let at = floor + I64Vec3::new(x * 40, up, z * 40);
            put_piece(&mut server, "plate_4x4", grey, Default::default(), at, true);
        }
    }
    let c = server.constructs.iter().find(|c| c.id == id).unwrap();
    let body = c.body;
    let n = server.constructs.len();
    let (at, rot) = server.physics.pose(body);
    if let Some(x) = post {
        for c in 0..9 {
            let at = floor + I64Vec3::new(at.x as i64 + x * 10, 4 + 12 * c, -800);
            put_piece(
                &mut server,
                "round_brick_1x1",
                grey,
                Default::default(),
                at,
                true,
            );
        }
    }
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    let input = brickstead_common::power::Input::keys(Key::W.bit());
    a.send(ClientMsg::Drive(input)).unwrap();
    server.tick();
    let at = at.with_z(-560.0);
    let motion = crate::physics::Motion {
        at,
        speed: glam::Vec3::NEG_Z * speed,
        spin: glam::Vec3::ZERO,
    };
    server.physics.go_on(body, at, rot, motion);
    let mut far = 0.0f64;
    for _ in 0..150 {
        server.tick();
        if server.constructs.iter().any(|c| c.id == id) {
            far = far.max(at.z - server.physics.pose(body).0.z);
        }
        if far > 1500.0 {
            break;
        }
    }
    let most = (server.constructs.iter()).map(|c| c.bricks.len()).max();
    (server.constructs.len() + 1 - n, most.unwrap(), far as i64)
}

/// Off the runway and over the land beside it nothing comes off a jet, or a
/// buggy; nor when a wing's tip catches a post, taxiing.
#[test]
fn bumps_and_kerbs_break_nothing_off() {
    let whole = |k, rough, speed, post| {
        let (parts, _, far) = off_the_runway(k, rough, speed, post);
        assert_eq!(
            parts, 1,
            "vehicle {k} at {speed} m/s, {rough} rough, {post:?}"
        );
        far
    };
    std::thread::scope(|s| {
        for (k, rough) in [(1, 1), (1, 3), (4, 0), (4, 1)] {
            s.spawn(move || {
                for speed in [2.0, 4.0, 6.0, 8.0, 11.0] {
                    let far = whole(k, rough, speed, None);
                    assert!(far > 1000, "vehicle {k} at {speed} got {far} far");
                }
            });
        }
        s.spawn(move || {
            for speed in [2.0, 4.0] {
                whole(4, 0, speed, Some(15));
                whole(4, 0, speed, Some(19));
            }
        });
        // Into one head on, at speed, is something else.
        s.spawn(|| assert!(off_the_runway(4, 0, 11.0, Some(0)).0 > 1));
    });
}
