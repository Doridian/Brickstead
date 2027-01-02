//! Lamps, wires, light pipes, switches, batteries and solar panels.

use super::showroom::showroom;
use super::*;

/// The server lights a city's solar street lights at night and
/// tells the players; at noon they're off (the sun's up, but the lamps
/// are lit then too: they have power all day).
#[test]
fn the_server_lights_street_lights() {
    let mut server = Server::new(1, None);
    let (x, z) = (-30_000, -52_000);
    let a = join(&mut server, DVec3::new(x as f64, 100.0, z as f64));
    a.send(ClientMsg::Chat("/time midnight".into())).unwrap();
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    for _ in 0..200 {
        server.tick();
        lit(&drain(&a), &mut lamps, &mut pipes);
    }
    let city = lamps
        .iter()
        .filter(|p| (p[0] - x).abs() < 1000 && (p[2] - z).abs() < 1000)
        .count();
    assert!(city >= 30, "only {city} city lamps lit");
}

/// A switch on a battery-powered copper plate lights the light pipe
/// beside it once flipped on, for every player, and it stays lit after a
/// restart.
#[test]
fn switches_light_pipes_and_it_lasts() {
    use brickstead_common::colour as c;
    let (dir, saves) = temp_saves("logic");
    let pipe;
    let switch;
    {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
        put(&mut server, "plate_4x4", c::COPPER, [0, 0, 0]);
        put(&mut server, "battery_1x1", c::BLACK, [0, 4, 0]);
        switch = put(&mut server, "switch_off", c::RED, [20, 4, 0]);
        pipe = put(&mut server, "pipe_1x4", c::WHITE, [30, 4, 0])
            .pos
            .to_array();
        let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
        for _ in 0..10 {
            server.tick();
        }
        lit(&drain(&a), &mut lamps, &mut pipes);
        assert!(!pipes.contains(&pipe));
        a.send(ClientMsg::Toggle(WireBrick::new(&switch))).unwrap();
        for _ in 0..10 {
            server.tick();
        }
        lit(&drain(&a), &mut lamps, &mut pipes);
        assert!(pipes.contains(&pipe));
        // A second player is told on joining.
        let b = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
        server.tick();
        let (mut l2, mut p2) = (HashSet::new(), HashSet::new());
        lit(&drain(&b), &mut l2, &mut p2);
        assert!(p2.contains(&pipe));
    }
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    for _ in 0..60 {
        server.tick();
    }
    lit(&drain(&a), &mut lamps, &mut pipes);
    assert!(pipes.contains(&pipe), "lit again after the restart");
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// What goes on and off is told to those near it, and to who's far off how it
/// is by then when they come there: whatever changed meanwhile, or is gone.
#[test]
fn who_comes_back_sees_the_lights_as_they_are_by_then() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let home = DVec3::new(0.0, 3000.0, -300.0);
    let (a, b) = (join(&mut server, home), join(&mut server, home));
    put(&mut server, "plate_4x4", c::COPPER, [0, 0, 0]);
    put(&mut server, "battery_1x1", c::BLACK, [0, 4, 0]);
    let switch = put(&mut server, "switch_off", c::RED, [20, 4, 0]);
    let pipe = put(&mut server, "pipe_1x4", c::WHITE, [30, 4, 0]);
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    let mut seen = |server: &mut Server, ticks: usize| {
        for _ in 0..ticks {
            server.tick();
        }
        let msgs = drain(&b);
        lit(&msgs, &mut lamps, &mut pipes);
        // (Those near it have it each time.)
        let told = |m: &&ServerMsg| {
            matches!(m, ServerMsg::Lit { pipes, .. }
                if pipes.iter().any(|p| p.0 == pipe.pos.to_array()))
        };
        let times = msgs.iter().filter(told).count();
        (times, pipes.contains(&pipe.pos.to_array()))
    };
    seen(&mut server, 10);
    let mut switch = switch;
    let mut flip = |server: &mut Server| {
        a.send(ClientMsg::Toggle(WireBrick::new(&switch))).unwrap();
        switch = brickstead_common::power::flipped(&server.reg, &switch).unwrap();
    };
    flip(&mut server);
    assert_eq!(seen(&mut server, 10), (1, true));
    let go = |to: DVec3| b.send(ClientMsg::Position(to)).unwrap();
    let away = home + DVec3::X * 20_000.0;
    go(away);
    seen(&mut server, 10);
    for _ in 0..3 {
        flip(&mut server);
        assert_eq!(seen(&mut server, 10), (0, true), "nothing of it there");
    }
    go(home);
    assert_eq!(seen(&mut server, 10), (1, false), "off by now");
    // And so if it's been taken away.
    flip(&mut server);
    assert_eq!(seen(&mut server, 10), (1, true));
    go(away);
    seen(&mut server, 10);
    a.send(ClientMsg::Edit(1, EditOp::Remove(WireBrick::new(&pipe))))
        .unwrap();
    assert_eq!(seen(&mut server, 10), (0, true));
    go(home);
    assert_eq!(seen(&mut server, 10), (1, false));
}

/// Dev aid: builds a small logic demo near spawn into a save, for
/// screenshots: `BRICKSTEAD_DEMO=dir cargo test -p brickstead-server
/// logic_demo -- --ignored`, then run the client with
/// `BRICKSTEAD_SAVES=dir`. Two switches feed an AND gate, then a NOT gate
/// and a lamp, all on a powered copper deck.
#[test]
#[ignore]
fn logic_demo() {
    use brickstead_common::orientation::{Dir, Orientation};
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let seed: u64 = std::env::var("BRICKSTEAD_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x5eed);
    let dir = root.join(format!("seed-{seed}"));
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let spawn = server.spawn();
    let (x0, z0) = (0i64, -300i64);
    let top = (0..=24)
        .flat_map(|i| (0..=12).map(move |j| (i, j)))
        .map(|(i, j)| server.wg.surface_height(x0 + i * 10, z0 + j * 10))
        .max()
        .unwrap();
    let y = (top + 40).div_euclid(4) * 4;
    eprintln!("spawn {spawn:?}, deck at y {y}");
    let east = (0..4)
        .map(Orientation::yaw)
        .find(|o| o.apply_dir(Dir::PosZ) == Dir::PosX)
        .unwrap();
    let mut put =
        |name: &str, colour: brickstead_common::shape::Colour, p: [i64; 3], orient: Orientation| {
            let b = Brick {
                kind: brickstead_common::shape::BrickKind {
                    shape: server.reg.by_name(name).unwrap(),
                    colour,
                },
                pos: I64Vec3::new(x0 + p[0], y + p[1], z0 + p[2]),
                orient,
                flags: Default::default(),
                state: 0,
            };
            server.load_around(WorldBox {
                min: b.pos - 400,
                max: b.pos + 400,
            });
            let r = server
                .world
                .place(&server.reg, b)
                .unwrap_or_else(|e| panic!("{name} at {p:?}: {e:?}"));
            server.touched(r.section);
            b
        };
    use brickstead_common::colour as c;
    let flat = Orientation::IDENTITY;
    for i in 0..6 {
        for j in 0..3 {
            put("plate_4x4", c::COPPER, [i * 40, 0, j * 40 + 10], flat);
        }
    }
    put("battery_2x2", c::BLACK, [0, 4, 10], flat);
    // Apart, a panel charging two batteries that keep a lamp lit: their
    // gauges show how full they are over the day.
    put("plate_4x4", c::COPPER, [-60, 0, 10], flat);
    put("solar_panel_2x2", c::DARK_BLUE, [-60, 4, 10], flat);
    put("battery_2x2", c::BLACK, [-40, 4, 10], flat);
    put("battery_1x1", c::BLACK, [-60, 4, 30], flat);
    put("round_brick_1x1", c::LAMP, [-30, 4, 40], flat);
    put("solar_panel_2x2", c::DARK_BLUE, [0, 16, 10], flat);
    // Switches A (on) and B (off), their pipes into the AND's sides.
    put("switch_on", c::RED, [70, 4, 20], flat);
    put("switch_off", c::RED, [70, 4, 60], flat);
    put("pipe_1x4", c::WHITE, [80, 4, 30], east);
    put("pipe_1x4", c::WHITE, [80, 4, 60], east);
    put("gate_and", c::DARK_GREY, [100, 4, 40], east);
    // Its output, a NOT gate, and a lamp on that.
    put("pipe_1x4", c::WHITE, [120, 4, 40], east);
    put("gate_not", c::DARK_GREY, [160, 4, 40], east);
    put("pipe_1x4", c::WHITE, [180, 4, 40], east);
    put("round_brick_1x1", c::LAMP, [220, 4, 40], flat);
    // A daylight sensor straight onto a pipe and a lamp.
    put("daylight_sensor", c::WHITE, [70, 4, 90], flat);
    put("pipe_1x4", c::WHITE, [80, 4, 90], east);
    put("round_brick_1x1", c::LAMP, [120, 4, 90], flat);
    // A lamp on a relay, closed by a switch's pipe.
    put("relay", c::BLACK, [140, 4, 90], flat);
    put("round_brick_1x1", c::LAMP, [150, 8, 100], flat);
    put("pipe_1x2", c::WHITE, [160, 4, 90], east);
    put("switch_on", c::RED, [180, 4, 90], flat);

    // Across a gap, a pad fed by a wire, and a fibre from a switch to a
    // pipe and a lamp there.
    let facing = |d: Dir| {
        (0..4)
            .map(Orientation::yaw)
            .find(|o| o.apply_dir(Dir::NegZ) == d)
            .unwrap()
    };
    for i in 0..2 {
        for j in 0..3 {
            put("plate_4x4", c::COPPER, [440 + i * 40, 0, j * 40 + 10], flat);
        }
    }
    let plug_a = put("wire_connector", c::RED, [220, 4, 60], facing(Dir::PosX));
    let plug_b = put("wire_connector", c::RED, [440, 4, 60], facing(Dir::NegX));
    put("round_brick_1x1", c::LAMP, [490, 4, 60], flat);
    put("switch_on", c::RED, [180, 4, 110], flat);
    let holder_a = put("fiber_hub", c::RED, [190, 4, 110], facing(Dir::PosX));
    let holder_b = put("fiber_hub", c::RED, [440, 4, 110], facing(Dir::NegX));
    put("pipe_1x4", c::WHITE, [460, 4, 110], east);
    put("round_brick_1x1", c::LAMP, [500, 4, 110], flat);
    // A motor on the pad turning an axle, a small gear, a large gear
    // beside it and a wheel on that (§5.5).
    put("motor", c::BLACK, [480, 4, 20], flat);
    put("axle_1", c::BLACK, [480, 4, 0], flat);
    put("gear_small", c::BLACK, [480, 4, -20], flat);
    put("gear_large", c::BLACK, [500, -16, -20], flat);
    put("wheel", c::BLACK, [500, -16, -40], flat);
    // Another with a small pulley, belted to a large one up in the air.
    put("motor", c::BLACK, [440, 4, 20], flat);
    // A wire connector between them, which they take their power from.
    put("wire_connector", c::RED, [460, 4, 20], flat);
    put("axle_1", c::BLACK, [440, 4, 0], flat);
    let pulley_a = put("pulley_small", c::MEDIUM_BLUE, [440, 4, -10], flat);
    let pulley_b = put("pulley_large", c::MEDIUM_BLUE, [430, 64, -10], flat);

    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    let exit = |b: &Brick| {
        let (p, d, _) = brickstead_common::cable::exit(&reg, b).unwrap();
        (p, d)
    };
    use brickstead_common::cable::{Cable, CableKind};
    for cable in [
        Cable::new(exit(&plug_a), exit(&plug_b), CableKind::Wire, c::BLACK),
        Cable::new(
            exit(&holder_a),
            exit(&holder_b),
            CableKind::Fiber,
            c::LIGHT_GREY,
        ),
        Cable::new(
            exit(&pulley_a),
            exit(&pulley_b),
            CableKind::Belt,
            c::DARK_GREY,
        ),
    ] {
        assert!(cable.valid());
        let section = server.world.add_cable(&cable).unwrap();
        server.touched(section);
    }
    // And a wire along the ground in front, which lies on it.
    let mut ground = |name: &str, x: i64, d: Dir| {
        let (gx, gz) = (x0 + x, z0 - 60);
        let gy = server.wg.surface_height(gx, gz);
        let b = Brick {
            kind: brickstead_common::shape::BrickKind {
                shape: server.reg.by_name(name).unwrap(),
                colour: c::RED,
            },
            pos: I64Vec3::new(gx, gy, gz),
            orient: facing(d),
            flags: Default::default(),
            state: 0,
        };
        server.load_around(WorldBox {
            min: b.pos - 400,
            max: b.pos + 400,
        });
        // Up from there to where it fits, on the ground.
        let (b, r) = (0..40)
            .find_map(|k| {
                let b = Brick {
                    pos: b.pos + I64Vec3::Y * 4 * k,
                    ..b
                };
                Some((b, server.world.place(&server.reg, b).ok()?))
            })
            .unwrap_or_else(|| panic!("{name}: nowhere to put it"));
        server.touched(r.section);
        eprintln!("{name} on the ground at {:?}", b.pos);
        b
    };
    let g_a = ground("wire_connector", 60, Dir::PosX);
    // Facing away: the wire leaves by a side.
    let g_b = ground("wire_connector", 220, Dir::PosX);
    let ex = |b: &Brick| brickstead_common::cable::exits(&server.reg, b).unwrap().0;
    let wire = brickstead_common::cable::string(
        &ex(&g_a),
        &ex(&g_b),
        CableKind::Wire,
        c::BLACK,
        |x, z, lo, hi| {
            brickstead_common::cable::column_top(&server.reg, &server.world, x, z, lo, hi)
        },
    )
    .unwrap();
    let section = server.world.add_cable(&wire).unwrap();
    server.touched(section);
    drop(server);
}

/// A lamp by the player lights from a battery 40 m away, along copper,
/// though after a restart nothing there has been loaded or streamed: the
/// server follows the network into the saves.
#[test]
fn power_reaches_past_what_is_loaded() {
    use brickstead_common::colour as c;
    let (dir, saves) = temp_saves("far-power");
    let lamp;
    {
        let mut server = Server::new(1, Some(saves()));
        lamp = put(&mut server, "round_brick_1x1", c::LAMP, [0, 4, 0])
            .pos
            .to_array();
        for k in 0..50 {
            put(&mut server, "plate_1x8", c::COPPER, [0, 0, -80 * k]);
        }
        put(&mut server, "battery_2x2", c::BLACK, [0, 4, -3920]);
    }
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    a.send(ClientMsg::Chat("/time midnight".into())).unwrap();
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    for _ in 0..120 {
        server.tick();
        lit(&drain(&a), &mut lamps, &mut pipes);
    }
    assert!(lamps.contains(&lamp));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A wire strung between two connectors carries power from a battery to a
/// lamp on copper apart from it, and a fibre between two hubs carries a
/// switch's signal to a light pipe. Cables not plugged into connectors are
/// refused, and taking a connector away takes its cable down.
#[test]
fn cables_carry_power_and_signals() {
    use brickstead_common::cable::{self, Cable, CableKind};
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(150.0, 3100.0, -300.0));
    a.send(ClientMsg::Chat("/time midnight".into())).unwrap();
    put_with(
        &mut server,
        "plate_4x4",
        c::COPPER,
        [0, 0, 0],
        BrickFlags::NATURAL,
    );
    for z in [0, 10, 20, 30] {
        put(&mut server, "battery_1x1", c::BLACK, [0, 4, z]);
    }
    let plug_a = put(&mut server, "wire_connector", c::RED, [20, 4, 20]);
    put(&mut server, "switch_on", c::RED, [10, 4, 0]);
    let holder_a = put(&mut server, "fiber_hub", c::RED, [20, 4, 0]);
    put_with(
        &mut server,
        "plate_4x4",
        c::COPPER,
        [300, 0, 0],
        BrickFlags::NATURAL,
    );
    let lamp = put(&mut server, "round_brick_1x1", c::LAMP, [300, 4, 30])
        .pos
        .to_array();
    let plug_b = put(&mut server, "wire_connector", c::RED, [320, 4, 20]);
    let holder_b = put(&mut server, "fiber_hub", c::RED, [310, 4, 0]);
    let pipe = put(&mut server, "pipe_1x2", c::WHITE, [330, 4, 0])
        .pos
        .to_array();
    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    let exit = |b: &Brick| {
        let (p, d, _) = cable::exit(&reg, b).unwrap();
        (p, d)
    };
    let wire = Cable::new(exit(&plug_a), exit(&plug_b), CableKind::Wire, c::BLACK);
    // From the sides that face each other.
    let side = |b: &Brick, d: Dir| {
        let (all, _) = cable::exits(&reg, b).unwrap();
        all.into_iter().find(|e| e.1 == d).unwrap()
    };
    let fibre = Cable::new(
        side(&holder_a, Dir::PosX),
        side(&holder_b, Dir::NegX),
        CableKind::Fiber,
        c::LIGHT_GREY,
    );
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    let run =
        |server: &mut Server, lamps: &mut HashSet<[i64; 3]>, pipes: &mut HashSet<[i64; 3]>| {
            let mut msgs = Vec::new();
            for _ in 0..20 {
                server.tick();
                msgs.extend(drain(&a));
            }
            lit(&msgs, lamps, pipes);
            msgs
        };
    run(&mut server, &mut lamps, &mut pipes);
    assert!(!lamps.contains(&lamp) && !pipes.contains(&pipe));
    // Not at a connector: refused.
    let loose = Cable::new(
        (exit(&plug_a).0 + I64Vec3::X * 10, exit(&plug_a).1),
        exit(&plug_b),
        CableKind::Wire,
        c::BLACK,
    );
    a.send(ClientMsg::Edit(1, EditOp::Cable(loose))).unwrap();
    // A wire between hubs: refused too.
    let crossed = Cable::new(exit(&holder_a), exit(&holder_b), CableKind::Wire, c::BLACK);
    a.send(ClientMsg::Edit(2, EditOp::Cable(crossed))).unwrap();
    a.send(ClientMsg::Edit(3, EditOp::Cable(wire))).unwrap();
    a.send(ClientMsg::Edit(4, EditOp::Cable(fibre))).unwrap();
    let msgs = run(&mut server, &mut lamps, &mut pipes);
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 1 }));
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 2 }));
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, ServerMsg::Rejected { seq: 3 | 4 }))
    );
    assert!(lamps.contains(&lamp), "the wire carries power");
    assert!(pipes.contains(&pipe), "the fibre carries the signal");
    // Again: refused, it's there.
    a.send(ClientMsg::Edit(5, EditOp::Cable(wire))).unwrap();
    let msgs = run(&mut server, &mut lamps, &mut pipes);
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 5 }));
    // Pulling the far connector takes the wire down with it.
    a.send(ClientMsg::Edit(6, EditOp::Remove(WireBrick::new(&plug_b))))
        .unwrap();
    let msgs = run(&mut server, &mut lamps, &mut pipes);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, ServerMsg::Edit { op: EditOp::Uncable(c), .. } if c.same(&wire)))
    );
    // The cable's edit comes first, then the brick's, each from the
    // version the last left.
    let versions: Vec<_> = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Edit {
                from_version, op, ..
            } => Some((*from_version, *op)),
            _ => None,
        })
        .collect();
    assert!(
        matches!(versions[..], [(v, EditOp::Uncable(_)), (w, EditOp::Remove(_))] if w == v + 1)
    );
    assert!(!lamps.contains(&lamp));
    assert!(pipes.contains(&pipe));
    assert!(
        server
            .world
            .cables_near(wire.section(), 1)
            .iter()
            .all(|c| !c.same(&wire))
    );
}

/// A panel charging a battery with nothing to run: players are told
/// it's full, so its gauge shows all its segments.
#[test]
fn players_see_how_full_batteries_are() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    put_piece(&mut server, "plate_4x4", c::COPPER, id, at, true);
    put_piece(
        &mut server,
        "solar_panel_2x2",
        c::DARK_BLUE,
        id,
        at + I64Vec3::new(0, 4, 0),
        false,
    );
    let battery = put_piece(
        &mut server,
        "battery_2x2",
        c::BLACK,
        id,
        at + I64Vec3::new(20, 4, 0),
        false,
    );
    for _ in 0..10 {
        server.tick();
    }
    let levels: Vec<([i64; 3], u8)> = drain(&a)
        .into_iter()
        .flat_map(|m| match m {
            ServerMsg::Lit { batteries, .. } => batteries,
            _ => Vec::new(),
        })
        .collect();
    assert!(
        levels.contains(&(battery.pos.to_array(), brickstead_common::power::GAUGE)),
        "{levels:?}"
    );
}

/// Key sensors set to their keys keep them when what they're on is set
/// back into the world with G.
#[test]
fn settled_key_sensors_keep_their_keys() {
    use brickstead_common::power::Key;
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    let sensor = server.reg.by_name("key_sensor").unwrap().0;
    let keys = |bricks: &mut dyn Iterator<Item = (u16, u32)>| {
        let mut k: Vec<u32> = bricks.filter(|b| b.0 == sensor).map(|b| b.1).collect();
        k.sort();
        k
    };
    // The helicopter: Space and Shift.
    let c = server
        .constructs
        .iter()
        .find(|c| {
            keys(&mut c.bricks.iter().map(|b| (b.kind.shape.0, b.state)))
                == vec![
                    Key::SPACE.code(),
                    brickstead_common::power::key_state(Key::SHIFT, -1.0),
                ]
        })
        .expect("the helicopter");
    let (id, at) = (c.id, server.physics.pose(c.body).0);
    drain(&a);
    let placed = settle(&mut server, &a, id, at);
    assert_eq!(
        keys(&mut placed.iter().map(|w| (w.shape, w.state))),
        vec![
            Key::SPACE.code(),
            brickstead_common::power::key_state(Key::SHIFT, -1.0)
        ],
        "as told to players"
    );
    for w in placed.iter().filter(|w| w.shape == sensor) {
        let b = w.brick(&server.reg).unwrap();
        let r = server.world.find(&server.reg, b.key()).unwrap();
        assert_eq!(server.world.get(r).unwrap().state, w.state, "in the world");
    }
}

/// A battery's charge goes with it into a construct and back into the
/// world where that's set down, and is saved with the construct.
#[test]
fn batteries_keep_their_charge_on_the_move() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    let under = at - I64Vec3::Y * 4;
    put_piece(&mut server, "tile_2x2", c::ROCK, id, under, true);
    let plate = put_piece(&mut server, "plate_4x4", c::COPPER, id, at, false);
    let battery = put_piece(
        &mut server,
        "battery_2x2",
        c::BLACK,
        id,
        at + I64Vec3::new(0, 4, 0),
        false,
    );
    server.grid.put_fill(battery.pos, 0.25);
    for _ in 0..5 {
        server.tick();
    }
    assert_eq!(server.grid.levels().get(&battery.pos), Some(&1));
    // Lifted out, it takes its charge.
    let k = server.lift_out(vec![plate, battery], None);
    let fill = server.constructs[k].fills.get(&battery.pos).copied();
    assert!(fill.is_some_and(|f| (f - 0.25).abs() < 0.01), "{fill:?}");
    server.send_all();
    let told = drain(&a).into_iter().find_map(|m| match m {
        ServerMsg::ConstructLit { batteries, .. } => Some(batteries),
        _ => None,
    });
    assert_eq!(
        told,
        Some(vec![(battery.pos.to_array(), 1)]),
        "players see it"
    );
    // Set down, it keeps it there.
    server.land(k);
    server.send_all();
    let landed = edits(&drain(&a))
        .into_iter()
        .find_map(|(_, _, op)| match op {
            EditOp::Place(w) if w.shape == battery.kind.shape.0 => Some(w.position()),
            _ => None,
        })
        .expect("the battery's set down");
    for _ in 0..5 {
        server.tick();
    }
    assert_eq!(server.grid.levels().get(&landed), Some(&1));
}

/// A battery a player builds starts empty; the world's come charged.
#[test]
fn built_batteries_start_empty() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    put_piece(&mut server, "plate_4x4", c::COPPER, id, at, true);
    // One as the world builds it, one by a player.
    let world = put_piece(
        &mut server,
        "battery_1x1",
        c::BLACK,
        id,
        at + I64Vec3::new(30, 4, 30),
        true,
    );
    let reg = ShapeRegistry::builtin();
    let built = piece(
        &reg,
        "battery_2x2",
        c::BLACK,
        id,
        at + I64Vec3::new(0, 4, 0),
    );
    a.send(ClientMsg::Edit(1, EditOp::Place(WireBrick::new(&built))))
        .unwrap();
    for _ in 0..5 {
        server.tick();
    }
    assert!(
        edits(&drain(&a))
            .iter()
            .any(|e| e.2 == EditOp::Place(WireBrick::new(&built)))
    );
    // One network now, as one store: the world's 1 watt-day of the 5
    // both can hold, a fifth full.
    let gauge = brickstead_common::power::GAUGE as f32;
    let want = (gauge / 5.0).round() as u8;
    assert_eq!(server.grid.levels().get(&built.pos), Some(&want));
    assert_eq!(server.grid.levels().get(&world.pos), Some(&want));
    let fills = server.grid.saved_fills();
    let fill = fills.iter().find(|f| f.0 == built.pos).unwrap().1;
    assert!((fill - 0.2).abs() < 0.01, "{fill}");
}

/// A solar panel makes power only while it sees the sky: not under the
/// ground or with something solid built over it, however far up, but
/// under glass, and again once what's over it goes.
#[test]
fn panels_need_the_sky() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let id = Orientation::IDENTITY;
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    let top = wg.surface_height(200, -300).div_euclid(4) * 4;
    // As generated (deep in the ground, cleared round it, no one's looked
    // at), in the open, and with threads working ahead.
    for (y, threads) in [(top - 600, false), (top + 900, false), (top - 600, true)] {
        let mut server = Server::new(1, None);
        if threads {
            server.work_ahead();
        }
        server.set_day(0.5);
        let at = I64Vec3::new(200, y, -300);
        let hole = WorldBox {
            min: at,
            max: at + I64Vec3::new(40, 40, 40),
        };
        server.load_around(hole);
        let mut dug = Vec::new();
        server.world.query(&reg, hole, |r, _| dug.push(r));
        for r in dug {
            server.world.remove(&reg, r);
        }
        put_piece(&mut server, "plate_4x4", c::COPPER, id, at, true);
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let panel = "solar_panel_2x2";
        put_piece(&mut server, panel, c::DARK_BLUE, id, v(0, 4, 0), false);
        let lamp = "round_brick_1x1";
        let lamp = put_piece(&mut server, lamp, c::LAMP, id, v(20, 4, 20), false);
        let lit = |server: &mut Server| {
            for _ in 0..if threads { 400 } else { 5 } {
                server.tick();
                if threads {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            server.grid.lit_lamps().contains(&lamp.pos)
        };
        if y < top {
            assert!(!lit(&mut server), "under the ground, threads: {threads}");
            continue;
        }
        assert!(lit(&mut server), "in the open");
        let over = |server: &mut Server, colour, up| {
            put_piece(server, "plate_4x4", colour, id, v(0, up, 0), true)
        };
        over(&mut server, c::GLASS, 100);
        assert!(lit(&mut server), "under glass");
        // (In a section of its own, a long way up.)
        let roof = over(&mut server, c::RED, 2000);
        assert!(!lit(&mut server), "roofed over");
        let r = server.world.find(&reg, roof.key()).unwrap();
        server.world.remove(&reg, r);
        server.touched(r.section);
        assert!(lit(&mut server), "the roof's gone");
    }
}

/// A vehicle's panels charge it as it stands, but under a roof they charge
/// nothing.
#[test]
fn a_vehicles_panels_need_the_sky() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let id = Orientation::IDENTITY;
    let charge = |roof: bool| {
        let mut server = Server::new(1, None);
        server.set_day(0.45);
        let at = I64Vec3::new(0, 3000, -300);
        // (Somebody by it, or it's put away.)
        let _a = join(&mut server, at.as_dvec3() + DVec3::new(20.0, 60.0, 100.0));
        // A floor for it to stand on.
        put_piece(&mut server, "plate_8x8", c::RED, id, at, true);
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let mut put = |name, colour, p| put_piece(&mut server, name, colour, id, p, false);
        let plate = put("plate_4x4", c::COPPER, v(20, 4, 20));
        let panel = put("solar_panel_2x2", c::DARK_BLUE, v(20, 8, 20));
        let battery = put("battery_1x1", c::BLACK, v(40, 8, 40));
        if roof {
            put_piece(&mut server, "plate_8x8", c::RED, id, v(0, 600, 0), true);
        }
        let k = server.lift_out(vec![plate, panel, battery], None);
        let k_id = server.constructs[k].id;
        let con = &mut server.constructs[k];
        let empty = HashMap::from([(battery.pos, 0.0)]);
        con.fills = empty;
        // (What it's done before it's been looked over doesn't count.)
        for _ in 0..310 {
            server.tick();
        }
        let fill = |server: &Server| {
            let con = server.constructs.iter().find(|c| c.id == k_id).unwrap();
            con.machine.as_ref().unwrap().fills()[0].1
        };
        let was = fill(&server);
        for _ in 0..330 {
            server.tick();
        }
        fill(&server) - was
    };
    assert!(charge(false) > 0.0, "in the open");
    assert_eq!(charge(true), 0.0, "under a roof");
}

/// Somebody in the middle of a long tunnel, far from its ends, has its
/// lamps on all night, though the panels and batteries they're fed from
/// are in sections that aren't loaded.
#[test]
fn a_long_tunnel_stays_lit_from_inside() {
    let mut server = Server::new(55, None);
    let (x, z) = (TUNNEL.0, TUNNEL.1 + TUNNEL.2 / 2);
    let a = join(&mut server, DVec3::new(x as f64, TUNNEL.3, z as f64));
    server.set_day(0.75);
    let (mut lamps, mut pipes) = (HashSet::new(), HashSet::new());
    for _ in 0..60 {
        server.tick();
        lit(&drain(&a), &mut lamps, &mut pipes);
    }
    let inside =
        |p: &[i64; 3]| (p[0] - x).abs() < 40 && (TUNNEL.1..TUNNEL.1 + TUNNEL.2).contains(&p[2]);
    let on = lamps.iter().filter(|p| inside(p)).count() as i64;
    assert!(on >= TUNNEL.2 / 160 - 1, "only {on} lit");
    let far = SectionPos::containing(I64Vec3::new(x, TUNNEL.3 as i64, TUNNEL.1));
    assert!(!server.loaded.contains(&far), "its end is loaded");
    for k in 0..96 {
        server.set_day(0.75 + k as f64 / 96.0);
        for _ in 0..4 {
            server.tick();
        }
        for m in drain(&a) {
            if let ServerMsg::Lit { lamps_off, .. } = m {
                assert!(!lamps_off.iter().any(inside), "off at {k}");
            }
        }
    }
}

/// A long tunnel along z in seed 55: its middle's x, where it starts and
/// how long it is, and a height in it.
const TUNNEL: (i64, i64, i64, f64) = (-35840, -46640, 3960, 340.0);

/// Two lamps: one as if it were the world's own, one a player has built.
#[test]
fn far_off_wiring_is_forgotten_but_what_players_built_goes_on() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let home = DVec3::new(0.0, 3000.0, -300.0);
    let a = join(&mut server, home);
    let lamp_at = |server: &mut Server, x: i64| {
        put(server, "plate_4x4", c::COPPER, [x, 0, 0]);
        put(server, "battery_1x1", c::BLACK, [x, 4, 0]);
        put(server, "brick_1x1", c::LAMP, [x + 20, 4, 0]).pos
    };
    let (theirs, own) = (lamp_at(&mut server, 0), lamp_at(&mut server, 2000));
    server.modified.retain(|p| p.0.x != 0);
    for _ in 0..10 {
        server.tick();
    }
    let lit = |server: &Server| [theirs, own].map(|l| server.grid.lit_lamps().contains(&l));
    assert_eq!(lit(&server), [true, true]);

    let far = home + DVec3::X * 90_000.0;
    a.send(ClientMsg::Position(far)).unwrap();
    server.tick();
    let known = (server.columns.len(), server.grid.len());
    server.unload_far();
    for turn in 0..64 {
        server.forget_far(turn);
    }
    server.tick();
    assert!(server.columns.len() < known.0 && server.grid.len() < known.1);
    assert_eq!(lit(&server), [false, true]);
}

/// A server with threads of its own has them read what's saved.
#[test]
fn a_lamp_saved_far_off_is_lit_without_loading_its_section() {
    use brickstead_common::colour as c;
    let (dir, saves) = temp_saves("saved-lamp");
    let lamp = {
        let mut server = Server::new(1, Some(saves()));
        let _a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
        put(&mut server, "plate_4x4", c::COPPER, [0, 0, 0]);
        put(&mut server, "solar_panel_2x2", c::DARK_BLUE, [0, 4, 0]);
        put(&mut server, "round_brick_1x1", c::LAMP, [20, 4, 0]).pos
    };
    for ahead in [false, true] {
        let mut server = Server::new(1, Some(saves()));
        if ahead {
            server.work_ahead();
        }
        server.set_day(0.5);
        let pos = SectionPos::containing(lamp);
        server.grid.want(pos);
        for _ in 0..2000 {
            server.tick();
            if server.grid.lit_lamps().contains(&lamp) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(server.grid.lit_lamps().contains(&lamp), "ahead: {ahead}");
        assert!(!server.loaded.contains(&pos) && server.modified.contains(&pos));
    }
    // One that can't be read is put aside, and the land's own looked at.
    let pos = SectionPos::containing(lamp);
    saves().save(&[(pos, vec![1, 2, 3], 9)]).unwrap();
    let mut server = Server::new(1, Some(saves()));
    server.work_ahead();
    server.grid.want(pos);
    for _ in 0..2000 {
        server.tick();
        if server.grid.has(pos) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(server.grid.has(pos) && server.grid.is_bare(pos));
    let aside = format!("unreadable.{}.{}.{}.bin", pos.0.x, pos.0.y, pos.0.z);
    assert!(dir.join(aside).exists());
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
