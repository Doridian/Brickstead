//! Turntables and servos.

use super::*;

/// A turntable on a motor stood on end, powered by a solar panel, on a
/// natural plate at `at`; on it an arm, a 2 × 4 brick along z. Returns
/// the panel and the arm.
fn turntable_rig(server: &mut Server, at: I64Vec3) -> (Brick, Brick) {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use std::f64::consts::FRAC_PI_2;
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(FRAC_PI_2));
    let face_up = Orientation::nearest(glam::DQuat::from_rotation_x(-FRAC_PI_2));
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    put_piece(server, "plate_4x4", c::COPPER, id, v(0, 0, 0), true);
    let panel = put_piece(
        server,
        "solar_panel_2x2",
        c::DARK_BLUE,
        id,
        v(0, 4, 0),
        false,
    );
    put_piece(
        server,
        "wire_connector",
        c::DARK_GREY,
        id,
        v(0, 4, 20),
        false,
    );
    put_piece(server, "motor", c::DARK_GREY, up, v(20, 4, 20), false);
    put_piece(
        server,
        "turntable",
        c::YELLOW,
        face_up,
        v(20, 44, 20),
        false,
    );
    let arm = put_piece(server, "brick_2x4", c::RED, id, v(20, 64, 10), false);
    (panel, arm)
}

/// A servo set by a switch through an attenuator (75% off: +25%) turns
/// the arm built on it a quarter turn anticlockwise and holds it there;
/// switched off, it turns it back and sets it down where it was built.
#[test]
fn servos_turn_what_is_on_them_to_their_level() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::{Dir, Orientation};
    use brickstead_common::power::Gain;
    use std::f64::consts::FRAC_PI_2;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let reg = ShapeRegistry::builtin();
    let face_up = Orientation::nearest(glam::DQuat::from_rotation_x(-FRAC_PI_2));
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    put_piece(&mut server, "plate_6x6", c::COPPER, id, v(0, 0, 0), true);
    put_piece(
        &mut server,
        "solar_panel_2x2",
        c::DARK_BLUE,
        id,
        v(0, 4, 0),
        false,
    );
    put_piece(
        &mut server,
        "wire_connector",
        c::DARK_GREY,
        id,
        v(0, 4, 20),
        false,
    );
    let servo = put_piece(
        &mut server,
        "servo",
        c::ORANGE,
        face_up,
        v(20, 4, 20),
        false,
    );
    let arm = put_piece(&mut server, "brick_2x4", c::RED, id, v(20, 24, 10), false);
    let switch = put_piece(
        &mut server,
        "switch_on",
        c::DARK_GREY,
        id,
        v(40, 4, 40),
        false,
    );
    let mut att = piece(&reg, "attenuator", c::DARK_BLUE, id, v(40, 4, 0));
    att.state = Gain {
        fixed: false,
        step: 15,
    }
    .state();
    let r = server.world.place(&server.reg, att).unwrap();
    server.touched(r.section);
    for cable in [
        fiber(
            exit_of(&reg, &switch, Dir::NegZ, 0),
            exit_of(&reg, &att, Dir::NegZ, 0),
        ),
        fiber(
            exit_of(&reg, &att, Dir::PosZ, 0),
            exit_of(&reg, &servo, Dir::PosX, 0),
        ),
    ] {
        assert!(cable.valid(), "{cable:?}");
        let section = server.world.add_cable(&cable).unwrap();
        server.touched(section);
    }
    for _ in 0..60 {
        server.tick();
    }
    let (_, r) = turning_construct(&server).expect("the arm turns");
    assert_eq!(r.axis, 1);
    assert!(
        (r.angle - FRAC_PI_2).abs() < 1e-6,
        "a quarter turn: {}",
        r.angle
    );
    assert!(
        server.world.find(&reg, arm.key()).is_none(),
        "out of the world while held"
    );
    // Held there.
    for _ in 0..30 {
        server.tick();
    }
    let (_, r) = turning_construct(&server).expect("still held");
    assert!((r.angle - FRAC_PI_2).abs() < 1e-6, "held: {}", r.angle);
    // Off: back, and set down as built.
    a.send(ClientMsg::Toggle(WireBrick::new(&switch))).unwrap();
    for _ in 0..60 {
        server.tick();
    }
    assert!(turning_construct(&server).is_none(), "set down");
    let back = server
        .world
        .find(&reg, arm.key())
        .and_then(|r| server.world.get(r));
    assert_eq!(
        back.map(|b| (b.pos, b.orient)),
        Some((arm.pos, arm.orient)),
        "where it was built"
    );
}

/// The construct turning on a turntable, if any.
fn turning_construct(s: &Server) -> Option<(u32, rotor::Rotor)> {
    s.constructs.iter().find_map(|c| c.rotor.map(|r| (c.id, r)))
}

/// A motor stood on end turns a turntable, and the arm built on it turns
/// round with it, slowly; when the motor stops the arm carries on to the
/// next quarter turn and is set back into the world there, turned.
#[test]
fn turntables_turn_what_is_built_on_them() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let _a = join(&mut server, at.as_dvec3());
    let reg = ShapeRegistry::builtin();
    let (panel, arm) = turntable_rig(&mut server, at);
    for _ in 0..10 {
        server.tick();
    }
    let (_, r) = turning_construct(&server).expect("the arm turns");
    assert!(
        r.angle.abs() > 0.0 && r.angle.abs() < 0.5,
        "slowly: {}",
        r.angle
    );
    assert_eq!(r.axis, 1);
    assert!(
        server.world.overlapping(&reg, &arm).is_empty(),
        "it's out of the world while it turns"
    );
    // A little more, then the power goes.
    for _ in 0..20 {
        server.tick();
    }
    let rr = server.world.find(&server.reg, panel.key()).unwrap();
    server.world.remove(&server.reg, rr);
    server.touched(rr.section);
    for _ in 0..TICK_HZ * 5 {
        server.tick();
    }
    assert!(turning_construct(&server).is_none(), "set down");
    // Turned a quarter: now 4 studs along x, 2 along z, round the
    // turntable's middle (30, 30).
    let mut found = Vec::new();
    server.world.query(
        &server.reg,
        WorldBox {
            min: at + I64Vec3::new(-100, 60, -100),
            max: at + I64Vec3::new(200, 80, 200),
        },
        |_, b| {
            if b.kind.shape == arm.kind.shape {
                found.push(server.boxes_of(&b)[0]);
            }
        },
    );
    assert_eq!(found.len(), 1, "{found:?}");
    let b = found[0];
    assert_eq!(
        (b.min - at, b.max - at),
        (I64Vec3::new(10, 64, 20), I64Vec3::new(50, 76, 40)),
        "turned a quarter about the turntable"
    );
}

/// An arm that's held by something else too (here, built on down to the
/// natural plate) can't turn: the turntable turns alone.
#[test]
fn turntables_cant_turn_what_is_held() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let _a = join(&mut server, at.as_dvec3());
    turntable_rig(&mut server, at);
    // A post from the plate's corner up under the arm's end.
    let id = Orientation::IDENTITY;
    for k in 0..5 {
        put_piece(
            &mut server,
            "brick_1x1",
            c::WHITE,
            id,
            at + I64Vec3::new(30, 4 + 12 * k, 10),
            false,
        );
    }
    for _ in 0..20 {
        server.tick();
    }
    assert!(server.grid.turntables().len() == 1, "the turntable turns");
    assert!(turning_construct(&server).is_none(), "the arm doesn't");
}

/// A structure part way round when the server saves comes back turning
/// on its turntable after a restart.
#[test]
fn turning_structures_survive_a_restart() {
    let (dir, saves) = temp_saves("rotor");
    let at = I64Vec3::new(0, 3000, -300);
    let (id, angle) = {
        let mut server = Server::new(1, Some(saves()));
        let _a = join(&mut server, at.as_dvec3());
        turntable_rig(&mut server, at);
        for _ in 0..20 {
            server.tick();
        }
        server.save();
        let (id, r) = turning_construct(&server).expect("turning");
        (id, r.angle)
    };
    let mut server = Server::new(1, Some(saves()));
    let (again, r) = turning_construct(&server).expect("turning after the restart");
    assert_eq!(again, id);
    assert!((r.angle - angle).abs() < 1e-9);
    let _a = join(&mut server, at.as_dvec3());
    for _ in 0..10 {
        server.tick();
    }
    let (_, r) = turning_construct(&server).expect("still turning");
    assert!(
        r.angle.abs() > angle.abs(),
        "on round: {angle} -> {}",
        r.angle
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where a town's turntables all start at once, a few do in each tick, and
/// before long all turn.
#[test]
fn many_turntables_start_a_few_at_a_time() {
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let _a = join(&mut server, at.as_dvec3());
    const N: i64 = 30;
    for k in 0..N {
        turntable_rig(&mut server, at + I64Vec3::new(k % 6 * 200, 0, k / 6 * 200));
    }
    let turning = |s: &Server| s.constructs.iter().filter(|c| c.rotor.is_some()).count();
    let mut was = 0;
    for _ in 0..30 {
        server.tick();
        let now = turning(&server);
        assert!(now >= was && now - was <= 8, "{was}, then {now}");
        was = now;
    }
    assert_eq!(was, N as usize);
}

/// A structure part way round waits for the land to be made, after a restart,
/// before it's set down or turns on: no tick makes it.
#[test]
fn turning_structures_wait_for_the_land() {
    let (dir, saves) = temp_saves("turning-land");
    let at = I64Vec3::new(0, 3000, -300);
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, at.as_dvec3());
    turntable_rig(&mut server, at);
    for _ in 0..20 {
        server.tick();
    }
    assert!(turning_construct(&server).is_some());
    drop((a, server));
    let mut server = Server::new(1, Some(saves()));
    server.work_ahead();
    assert!(turning_construct(&server).is_some(), "as it was saved");
    let _a = join(&mut server, at.as_dvec3());
    let mut turned = 0;
    for _ in 0..600 {
        server.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
        // (Set down for want of power at first, perhaps, then off again.)
        let fast = |(_, r): (u32, rotor::Rotor)| server.grid.spinning().contains_key(&r.hub);
        turned += turning_construct(&server).is_some_and(fast) as u32;
        if turned > 20 {
            break;
        }
    }
    assert!(turned > 20, "it turns again");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
