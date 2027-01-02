//! Boats: what floats by its hull and is driven by propellers.

use super::hovering::{after, press};
use super::showroom::vehicles;
use super::*;
use brickstead_common::colour as c;
use brickstead_common::craft::ready::Vehicle;
use brickstead_common::power::Key;
use brickstead_worldgen::SEA_LEVEL;

/// Open sea for a good way ahead (-z).
const SEA: (i64, i64) = (3000, -3000);

/// `boat` afloat there, its batteries `full`, with somebody at its wheel, once
/// it lies still. It's vehicle 0.
pub(super) fn afloat((_, bricks, cables, seat): Vehicle, full: f32) -> (Server, ClientEnd) {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(SEA.0 as f64, 0.0, SEA.1 as f64));
    let (_, id) = server.set_loose(&bricks, &cables, I64Vec3::ZERO, full);
    after(&mut server, 90);
    let at = after(&mut server, 0);
    a.send(ClientMsg::Position(at)).unwrap();
    let seat = WireBrick::new(&seat);
    a.send(ClientMsg::BoardConstruct { id, seat }).unwrap();
    server.tick();
    assert!(server.constructs[0].ride.is_some(), "aboard");
    (server, a)
}

/// The ready-made boat: its propellers are under water.
pub(super) fn boat() -> Vehicle {
    let reg = ShapeRegistry::builtin();
    let at = I64Vec3::new(SEA.0, SEA_LEVEL - 35, SEA.1);
    vehicles(&reg, at).swap_remove(5)
}

/// A raft with one propeller, over the water behind it.
fn raft() -> Vehicle {
    let reg = ShapeRegistry::builtin();
    let (level, across) = (Orientation::IDENTITY, facing(Dir::NegX));
    let mut bricks = Vec::new();
    let mut put = |name: &str, colour, orient, x, y, z| {
        let at = I64Vec3::new(SEA.0 + x, SEA_LEVEL - 12 + y, SEA.1 + z);
        let b = piece(&reg, name, colour, orient, at);
        bricks.push(b);
        b
    };
    for z in [0, 40, 80] {
        put("brick_4x8", c::RED, across, 0, 0, z);
    }
    for z in [20, 60] {
        put("brick_4x8", c::WHITE, across, 0, 12, z);
    }
    put("plate_8x8", c::COPPER, level, 0, 24, 20);
    put("wire_connector", c::DARK_GREY, level, 30, 28, 80);
    let motor = put("motor", c::DARK_GREY, facing(Dir::PosZ), 30, 36, 80);
    put("propeller", c::WHITE, level, 10, 16, 120);
    put("battery_2x2", c::BLACK, level, 30, 28, 60);
    let seat = put("seat_2x2", c::BLACK, level, 30, 28, 20);
    let keys = [("key_w", 0), ("key_s-", 60)].map(|(name, x)| {
        let side = if x == 0 { Dir::NegX } else { Dir::PosX };
        (put(name, c::DARK_GREY, level, x, 28, 40), side)
    });
    let cables = keys.map(|(k, side)| {
        fiber(
            exit_of(&reg, &k, Dir::PosY, 0),
            exit_of(&reg, &motor, side, 0),
        )
    });
    ("raft", bricks, cables.to_vec(), seat)
}

/// Which way it faces.
fn ahead(server: &Server) -> DVec3 {
    let (_, rot) = server.physics.pose(server.constructs[0].body);
    rot * DVec3::NEG_Z
}

/// How far along `way` it gets in 4 s of `keys`.
fn goes(server: &mut Server, a: &ClientEnd, keys: &[Key], way: DVec3) -> f64 {
    press(a, keys);
    let from = after(server, 0);
    (after(server, 4 * TICK_HZ as usize) - from).dot(way)
}

#[test]
fn a_boat_goes_forwards_and_backwards_and_is_steered() {
    let (mut server, a) = afloat(boat(), 1.0);
    let way = ahead(&server);
    let on = goes(&mut server, &a, &[Key::W], way);
    let slows = goes(&mut server, &a, &[Key::S], way);
    let back = goes(&mut server, &a, &[Key::S], way);
    println!("forwards {on:.0}, then S {slows:.0}, {back:.0}");
    assert!(on > 500.0 && back < -200.0, "{on} {slows} {back}");
    let side = way.cross(DVec3::Y);
    press(&a, &[Key::D]);
    after(&mut server, 45);
    let right = ahead(&server).dot(side);
    press(&a, &[Key::A]);
    after(&mut server, 120);
    let left = ahead(&server).dot(side);
    println!("D turns it {right:.2} right, A back to {left:.2}");
    assert!(right > 0.2 && left < right - 0.2, "{right} {left}");
}

#[test]
fn a_propeller_over_the_water_drives_a_boat_too() {
    let (mut server, a) = afloat(raft(), 1.0);
    let way = ahead(&server);
    let on = goes(&mut server, &a, &[Key::W], way);
    let (at, rot) = server.physics.pose(server.constructs[0].body);
    println!("a raft with one propeller over the water: {on:.0} to {at}");
    assert!(on > 200.0, "{on}");
    assert!((rot * DVec3::Y).y > 0.95, "upright");
    goes(&mut server, &a, &[Key::S], way);
    let back = goes(&mut server, &a, &[Key::S], way);
    assert!(back < -100.0, "{back}");
}

#[test]
fn a_boat_without_power_floats_and_only_drifts() {
    for full in [0.0, 1.0] {
        let (mut server, a) = afloat(boat(), full);
        let way = ahead(&server);
        let keys: &[Key] = if full > 0.0 { &[] } else { &[Key::W] };
        let on = goes(&mut server, &a, keys, way);
        assert!(on.abs() < 60.0, "{full}: {on}");
        let (at, rot) = server.physics.pose(server.constructs[0].body);
        assert!((at.y - SEA_LEVEL as f64).abs() < 40.0, "afloat: {at}");
        assert!((rot * DVec3::Y).y > 0.95, "upright");
    }
    // Its motors stopped under way, it slows down by itself.
    let (mut server, a) = afloat(boat(), 1.0);
    let way = ahead(&server);
    goes(&mut server, &a, &[Key::W], way);
    let first = goes(&mut server, &a, &[], way);
    let later = goes(&mut server, &a, &[], way);
    println!("let go: {first:.0} on, then {later:.0}");
    assert!(first > 20.0 && later < first * 0.5, "{first} {later}");
}

#[test]
fn a_boat_driven_through_a_swell_stays_upright() {
    let (mut server, a) = afloat(boat(), 1.0);
    let mut leans: f64 = 1.0;
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for k in 0..12 {
        press(
            &a,
            if k % 4 == 3 {
                &[Key::W, Key::A]
            } else {
                &[Key::W]
            },
        );
        for _ in 0..TICK_HZ {
            let at = after(&mut server, 1);
            let (_, rot) = server.physics.pose(server.constructs[0].body);
            leans = leans.min((rot * DVec3::Y).y);
            (lo, hi) = (lo.min(at.y), hi.max(at.y));
        }
    }
    println!("leans to {leans:.3}, between {lo:.0} and {hi:.0}");
    assert!(leans > 0.9, "{leans}");
    assert!(hi - lo > 4.0, "there is a swell: {lo} to {hi}");
    let deep = SEA_LEVEL as f64 - lo;
    assert!(deep < 60.0 && hi < SEA_LEVEL as f64 + 60.0, "{lo} to {hi}");
}
