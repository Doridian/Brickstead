//! The showroom: a vehicle of each kind and some machines, which other
//! tests drive too.

use super::*;
use brickstead_common::colour as c;

pub use brickstead_common::craft::ready::vehicles;

/// Build the showroom in front of spawn: a flat floor of natural plates
/// high over the hillside (clear of trees, so how the vehicles drive
/// doesn't hang on where they land), each vehicle dropped onto it as a
/// loose construct, settled. Returns their construct ids and seats.
pub fn showroom(server: &mut Server) -> Vec<(&'static str, u32, Brick)> {
    showroom_on(server, true)
}

/// The showroom, on its floor or (`floor` false) on the ground, as for a
/// world to play in.
fn showroom_on(server: &mut Server, floor: bool) -> Vec<(&'static str, u32, Brick)> {
    let spawn = server.spawn().as_i64vec3();
    let reg = ShapeRegistry::builtin();
    if !floor {
        return place_showroom(server, None);
    }
    let (lo, hi) = (
        spawn + I64Vec3::new(-1140, 0, -1320),
        spawn + I64Vec3::new(660, 0, -60),
    );
    let ground = (lo.x..hi.x)
        .step_by(30)
        .flat_map(|x| (lo.z..hi.z).step_by(30).map(move |z| (x, z)))
        .map(|(x, z)| server.wg.surface_height(x, z))
        .max()
        .unwrap();
    let floor = ground + 300;
    server.load_around(WorldBox {
        min: I64Vec3::new(lo.x, floor - 100, lo.z),
        max: I64Vec3::new(hi.x, floor + 300, hi.z),
    });
    for x in (lo.x..hi.x).step_by(60) {
        for z in (lo.z..hi.z).step_by(60) {
            let mut b = piece(
                &reg,
                "plate_6x6",
                brickstead_common::colour::GREEN,
                Default::default(),
                I64Vec3::new(x, floor, z),
            );
            b.flags = BrickFlags::NATURAL;
            let r = server.world.place(&server.reg, b).expect("floor");
            server.touched(r.section);
        }
    }
    place_showroom(server, Some(floor + 4))
}

/// Each showroom vehicle dropped onto `top`, or (None) the ground under
/// it, as a loose construct, settled.
fn place_showroom(server: &mut Server, top: Option<i64>) -> Vec<(&'static str, u32, Brick)> {
    let spawn = server.spawn().as_i64vec3();
    let reg = ShapeRegistry::builtin();
    let mut out = Vec::new();
    // (The jet has nowhere to go on that floor: `a_jet_takes_off_and_lands`.)
    let places = [-250i64, 0, 250, -750, 700];
    let places = &places[..if top.is_some() { 4 } else { 5 }];
    for (k, &x) in places.iter().enumerate() {
        let corner = I64Vec3::new(spawn.x + x - 40, 0, spawn.z - 260);
        let top = top.unwrap_or_else(|| {
            (-6..20)
                .flat_map(|i| (-4..18).map(move |j| (i, j)))
                .map(|(i, j)| {
                    server
                        .wg
                        .surface_height(corner.x + i * 10, corner.z + j * 10)
                })
                .max()
                .unwrap()
        });
        server.load_around(WorldBox {
            min: I64Vec3::new(corner.x, top, corner.z) - 300,
            max: I64Vec3::new(corner.x, top, corner.z) + 600,
        });
        // Up from just over the ground until it's clear of trees and all.
        let (name, bricks, cables, seat) = (0..40)
            .map(|n| {
                vehicles(&reg, I64Vec3::new(corner.x, top + 24 + 12 * n, corner.z)).swap_remove(k)
            })
            .find(|(_, bricks, _, _)| {
                bricks
                    .iter()
                    .all(|b| server.world.overlapping(&reg, b).is_empty())
            })
            .expect("room above");
        for b in &bricks {
            server
                .world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
        }
        for c in &cables {
            server.world.add_cable(c).expect("strung");
        }
        let i = server.lift_out(bricks, None);
        assert_eq!(
            server.constructs[i].cables.len(),
            cables.len(),
            "{name}'s fibres go with it"
        );
        out.push((name, server.constructs[i].id, seat));
    }
    out
}

/// A crane on a corner at `at`: a turntable on a motor stood on end, a jib
/// on that; on a natural plate, with a solar panel.
pub fn crane(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Brick> {
    use std::f64::consts::FRAC_PI_2;
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(FRAC_PI_2));
    let face_up = Orientation::nearest(glam::DQuat::from_rotation_x(-FRAC_PI_2));
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    let mut b = vec![
        piece(reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
        piece(reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
        piece(reg, "wire_connector", c::DARK_GREY, id, v(0, 4, 20)),
        piece(reg, "motor", c::DARK_GREY, up, v(20, 4, 20)),
        piece(reg, "turntable", c::YELLOW, face_up, v(20, 44, 20)),
        piece(reg, "brick_2x4", c::YELLOW, id, v(20, 64, 10)),
        piece(reg, "plate_2x8", c::YELLOW, id, v(20, 76, -30)),
        piece(reg, "brick_1x1", c::DARK_GREY, id, v(20, 64, -30)),
    ];
    b[0].flags = BrickFlags::NATURAL;
    b
}

/// A windmill, likewise: a copper tower, a motor on top driving a turntable
/// that faces out, two sails across it.
pub fn windmill(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Brick> {
    use std::f64::consts::FRAC_PI_2;
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(FRAC_PI_2));
    let across = Orientation::nearest(
        glam::DQuat::from_rotation_z(FRAC_PI_2) * glam::DQuat::from_rotation_x(FRAC_PI_2),
    );
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    let mut b = vec![
        piece(reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
        piece(reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
    ];
    // A copper pillar, a connector on top for the motor.
    for k in 0..5 {
        b.push(piece(reg, "brick_2x2", c::COPPER, id, v(20, 4 + 12 * k, 0)));
    }
    b.push(piece(reg, "plate_2x2", c::COPPER, id, v(20, 64, 0)));
    b.push(piece(reg, "wire_connector", c::DARK_GREY, id, v(20, 68, 0)));
    b.extend([
        piece(reg, "motor", c::DARK_GREY, facing(Dir::PosZ), v(20, 76, 0)),
        piece(reg, "turntable", c::YELLOW, id, v(20, 76, 40)),
        piece(reg, "plate_2x8", c::WHITE, up, v(20, 46, 60)),
        piece(reg, "plate_2x8", c::WHITE, across, v(-10, 76, 64)),
    ]);
    b[0].flags = BrickFlags::NATURAL;
    b
}

/// The showroom's machines, built on the ground behind spawn: a crane and a
/// windmill. Returns each one's bricks, as placed.
fn machines(server: &mut Server) -> Vec<(&'static str, Vec<Brick>)> {
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn().as_i64vec3();
    let mut out = Vec::new();
    for (name, x) in [("crane", -150i64), ("windmill", 150)] {
        let corner = I64Vec3::new(spawn.x + x, 0, spawn.z + 250);
        let top = (0..4)
            .flat_map(|i| (0..4).map(move |j| (i, j)))
            .map(|(i, j)| {
                server
                    .wg
                    .surface_height(corner.x + i * 10, corner.z + j * 10)
            })
            .max()
            .unwrap();
        server.load_around(WorldBox {
            min: I64Vec3::new(corner.x, top, corner.z) - 300,
            max: I64Vec3::new(corner.x, top, corner.z) + 600,
        });
        let build = |at| {
            if name == "crane" {
                crane(&reg, at)
            } else {
                windmill(&reg, at)
            }
        };
        let bricks = (0..40)
            .map(|n| build(I64Vec3::new(corner.x, top + 12 * n, corner.z)))
            .find(|bricks| {
                bricks
                    .iter()
                    .all(|b| server.world.overlapping(&reg, b).is_empty())
            })
            .expect("room above");
        for b in &bricks {
            let r = server
                .world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
            server.touched(r.section);
        }
        out.push((name, bricks));
    }
    out
}

/// The showroom's crane and windmill turn in the sun.
#[test]
fn the_showroom_machines_turn() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let _a = join(&mut server, spawn);
    let built = machines(&mut server);
    let reg = ShapeRegistry::builtin();
    for (name, bricks) in &built {
        let mut world = World::new();
        for b in bricks {
            world.place(&reg, *b).unwrap();
        }
        let mut seen = HashSet::from([bricks[0].key()]);
        let mut todo = vec![bricks[0]];
        while let Some(b) = todo.pop() {
            for n in connect::connected(&reg, &world, &b) {
                if seen.insert(n.key()) {
                    todo.push(n);
                }
            }
        }
        assert_eq!(seen.len(), bricks.len(), "{name} holds together");
    }
    for _ in 0..30 {
        server.tick();
    }
    let turning: Vec<f64> = server
        .constructs
        .iter()
        .filter_map(|c| c.rotor.map(|r| r.angle))
        .collect();
    assert_eq!(turning.len(), 2, "both turn: {turning:?}");
    assert!(turning.iter().all(|a| a.abs() > 0.3), "{turning:?}");
}

#[test]
fn the_showroom_vehicles_drive() {
    use brickstead_common::kinetic;
    use brickstead_common::power::Key;
    let reg = ShapeRegistry::builtin();
    // Each whole: one connected piece, its fibres strung clear, its wheels
    // driven.
    for (name, bricks, cables, seat) in vehicles(&reg, I64Vec3::ZERO) {
        let mut world = World::new();
        for b in &bricks {
            world
                .place(&reg, *b)
                .unwrap_or_else(|e| panic!("{name}: {b:?}: {e:?}"));
        }
        let mut seen = HashSet::from([seat.key()]);
        let mut todo = vec![seat];
        while let Some(b) = todo.pop() {
            for n in connect::connected(&reg, &world, &b) {
                if seen.insert(n.key()) {
                    todo.push(n);
                }
            }
        }
        assert_eq!(seen.len(), bricks.len(), "{name} holds together");
        for c in &cables {
            assert!(c.valid(), "{name}: {c:?}");
            let (_, clear) = c.path(I64Vec3::ZERO, |x, z, lo, hi| {
                cable::column_top(&reg, &world, x, z, lo, hi)
            });

            assert!(clear, "{name}: {c:?} goes through something");
        }
        let wheels = kinetic::wheels(&reg, &bricks);
        let driven = wheels.iter().filter(|w| w.driven).count();
        let want = match name {
            "hovercraft" | "helicopter" | "boat" => (0, 0),
            "buggy" => (4, 4),
            "jet" | "wagon" => (4, 0),
            _ => (4, 2),
        };
        assert_eq!((wheels.len(), driven), want, "{name}: {wheels:?}");
    }

    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let cars = showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    assert!(server.constructs.iter().all(|c| c.asleep), "all park");
    for c in &server.constructs {
        let (_, rot) = server.physics.pose(c.body);
        assert!((rot * DVec3::Y).y > 0.9, "construct {} parks upright", c.id);
    }
    drain(&a);
    let keys = |keys: &[Key]| {
        ClientMsg::Drive(brickstead_common::power::Input::keys(
            keys.iter().fold(0, |k, key| k | key.bit()),
        ))
    };
    // What players were last told is lit on construct `id`.
    let lit = |a: &ClientEnd, id: u32| {
        drain(a)
            .into_iter()
            .filter_map(|m| match m {
                ServerMsg::ConstructLit { id: i, pipes, .. } if i == id => Some(pipes),
                _ => None,
            })
            .next_back()
    };
    for (name, id, seat) in cars {
        let k = server.constructs.iter().position(|c| c.id == id).unwrap();
        let body = server.constructs[k].body;
        let (start, rot) = server.physics.pose(body);
        a.send(ClientMsg::Position(start)).unwrap();
        a.send(ClientMsg::BoardConstruct {
            id,
            seat: WireBrick::new(&seat),
        })
        .unwrap();
        // Nothing held: it stays put (the helicopter, its weight held up
        // by its rotor, slides a little).
        for _ in 0..30 {
            server.tick();
        }
        let (still, _) = server.physics.pose(body);
        let drift = DVec3::new(still.x - start.x, 0.0, still.z - start.z).length();
        let most = if name == "helicopter" { 100.0 } else { 40.0 };
        assert!(drift < most, "{name} waits: {start} -> {still}");
        if name == "helicopter" {
            // Up, then holding its height, then down.
            a.send(keys(&[Key::SPACE])).unwrap();
            for _ in 0..60 {
                server.tick();
            }
            let (high, _) = server.physics.pose(body);
            assert!(high.y > still.y + 250.0, "climbed: {still} -> {high}");
            a.send(keys(&[])).unwrap();
            for _ in 0..30 {
                server.tick();
            }
            let (held, rot) = server.physics.pose(body);
            for _ in 0..60 {
                server.tick();
            }
            let (kept, _) = server.physics.pose(body);
            assert!((kept.y - held.y).abs() < 20.0, "hovers: {held} -> {kept}");
            assert!((rot * DVec3::Y).y > 0.95, "level");
            a.send(keys(&[Key::SHIFT])).unwrap();
            for _ in 0..30 {
                server.tick();
            }
            let (low, _) = server.physics.pose(body);
            assert!(low.y < kept.y - 100.0, "sank: {kept} -> {low}");
        } else {
            // W: along the way it faces.
            let ahead = rot * DVec3::NEG_Z;
            a.send(keys(&[Key::W])).unwrap();
            for _ in 0..60 {
                server.tick();
            }
            let (went, _) = server.physics.pose(body);
            let moved = (went - still).dot(ahead);
            // Its fibres from W glow for everyone.
            let on = lit(&a, id).unwrap_or_default();

            assert!(moved > 200.0, "{name} drove: {still} -> {went}");
            assert!(!on.is_empty(), "{name}'s fibres light up");
            // S: back the way it came (once it's stopped going forwards,
            // which takes a hovercraft a while, and until it backs into
            // something): over a second at some point.
            a.send(keys(&[Key::S])).unwrap();
            let mut track = Vec::new();
            for _ in 0..75 {
                server.tick();
                track.push(server.physics.pose(body).0);
            }
            let back = track
                .windows(31)
                .map(|w| (w[30] - w[0]).dot(-ahead))
                .fold(f64::MIN, f64::max);
            assert!(back > 40.0, "{name} backed: {track:?}");
            // Clear of whatever it backed into...
            a.send(keys(&[Key::W])).unwrap();
            for _ in 0..15 {
                server.tick();
            }
            // ...A: round to the left (anticlockwise from above).
            a.send(keys(&[Key::A])).unwrap();
            // Added up a tick at a time, so a whole spin counts.
            let (_, mut was) = server.physics.pose(body);
            let mut turned = 0.0;
            for _ in 0..45 {
                server.tick();
                let (_, now) = server.physics.pose(body);
                let (f0, f1) = (was * DVec3::NEG_Z, now * DVec3::NEG_Z);
                turned += f0.cross(f1).y.atan2(f0.dot(f1));
                was = now;
            }
            assert!(turned > 0.3, "{name} turned left: {turned}");
        }
        a.send(ClientMsg::Leave).unwrap();
        for _ in 0..60 {
            server.tick();
        }
        // (All but what its headlamps' NOT gate makes of L not being pressed.)
        let logic = matches!(name, "hovercraft" | "buggy") as usize;
        let left = lit(&a, id).map(|pipes| pipes.len());
        assert_eq!(left, Some(logic), "{name}'s fibres go dark when left");
        // Out of the next one's way.
        let (at, rot) = server.physics.pose(body);
        let away = crate::physics::Motion {
            at: at + DVec3::new(2000.0, 400.0, 0.0),
            speed: glam::Vec3::ZERO,
            spin: glam::Vec3::ZERO,
        };
        server.physics.go_on(body, away.at, rot, away);
        drain(&a);
    }
}

/// Writes a world with the showroom's vehicles parked on the ground near
/// spawn to `$BRICKSTEAD_SAVES/seed-<BRICKSTEAD_SEED>` (default 2): run with
/// `--ignored`. It won't touch a world that's already there.
#[test]
#[ignore]
fn showroom_world() {
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_SAVES").unwrap());
    let seed: u64 = std::env::var("BRICKSTEAD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    let dir = root.join(format!("seed-{seed}"));
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    for (name, id, _) in showroom_on(&mut server, false) {
        eprintln!("{name} is construct {id}");
    }
    machines(&mut server);
    for _ in 0..300 {
        server.tick();
    }
    assert!(
        server
            .constructs
            .iter()
            .all(|c| c.asleep || c.rotor.is_some()),
        "all parked"
    );
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Showroom (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
}
