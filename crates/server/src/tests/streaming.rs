//! Which parts of the world clients are sent.

use super::*;

#[test]
fn streams_nearest_columns_and_forgets_far_ones() {
    let mut server = Server::new(1, None);
    let client = join(&mut server, DVec3::new(10.0, 0.0, 10.0));
    server.tick();
    let msgs = drain(&client);
    assert!(matches!(msgs[0], ServerMsg::Welcome { seed: 1, .. }));
    assert!(matches!(msgs[1], ServerMsg::Rules(_)));
    assert!(matches!(msgs[2], ServerMsg::Standing(_)));
    assert!(matches!(msgs[3], ServerMsg::Weather { forced: None, .. }));
    assert!(matches!(msgs[4], ServerMsg::Lit { reset: true, .. }));
    assert!(matches!(&msgs[5], ServerMsg::Beams(b) if b.is_empty()));
    assert!(matches!(&msgs[6], ServerMsg::Circuits { dead, .. } if dead.is_empty()));
    assert!(matches!(&msgs[7], ServerMsg::Names(names) if names.len() == 1));
    assert!(matches!(&msgs[8], ServerMsg::Chat(line) if line == "player 1 joined"));
    assert!(matches!(msgs[9], ServerMsg::Column { x: 0, z: 0, .. }));
    assert!(matches!(
        msgs[10],
        ServerMsg::Section {
            data: SectionData::Pristine { .. },
            ..
        }
    ));
    for _ in 0..20 {
        server.tick();
    }
    let columns = drain(&client)
        .iter()
        .chain(&msgs)
        .filter(|m| matches!(m, ServerMsg::Column { .. }))
        .count();
    // Every column within the radius, once.
    assert_eq!(columns, columns_within(STREAM_RADIUS));

    // Moving far away forgets everything sent.
    client
        .send(ClientMsg::Position(DVec3::new(1e6, 0.0, 0.0)))
        .unwrap();
    server.tick();
    let forgot = drain(&client)
        .iter()
        .filter(|m| matches!(m, ServerMsg::ForgetColumn { .. }))
        .count();
    assert_eq!(forgot, columns_within(STREAM_RADIUS));
}

#[test]
fn going_very_far_at_once_forgets_everything_too() {
    let mut server = Server::new(1, None);
    let client = join(&mut server, DVec3::ZERO);
    for _ in 0..20 {
        server.tick();
    }
    drain(&client);
    // (So many sections that their square is more than an i32 holds.)
    let far = DVec3::X * 50_000.0 * SECTION_SIZE as f64;
    client.send(ClientMsg::Position(far)).unwrap();
    server.tick();
    let forgot = drain(&client)
        .iter()
        .filter(|m| matches!(m, ServerMsg::ForgetColumn { .. }))
        .count();
    assert_eq!(forgot, columns_within(STREAM_RADIUS));
}

#[test]
fn digging_down_streams_the_sections_below() {
    let mut server = Server::new(2, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let sections = |msgs: &[ServerMsg]| -> HashSet<SectionPos> {
        let pos = msgs.iter().filter_map(|m| match m {
            ServerMsg::Section { pos, .. } => Some(*pos),
            _ => None,
        });
        pos.collect()
    };
    let had = sections(&drain(&a));
    let own = had.iter().filter(|pos| pos.0.x == 0 && pos.0.z == 0);
    let lowest = own.map(|pos| pos.0.y).min().unwrap();
    let first = brickstead_common::layer::Layer::of(lowest).span().0;
    assert!(lowest - 2 >= first, "a cave goes down to the bottom here");

    // Remove a natural brick from the lowest section sent.
    let pos = protocol::section_in(0, lowest, 0);
    server.load(pos);
    let (_, brick) = {
        let section = server
            .world
            .section(pos)
            .expect("buried sections are solid");
        let (slot, _) = section.iter().next().unwrap();
        let r = brickstead_common::world::BrickRef { section: pos, slot };
        (r, server.world.get(r).unwrap())
    };
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&brick))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!(edits(&msgs).len(), 1);
    // Two more sections below, in all nine columns around it.
    // (Where a cave goes down there, they had them.)
    let below = sections(&msgs);
    for dz in -1..=1 {
        for dx in -1..=1 {
            for y in [lowest - 2, lowest - 1] {
                let pos = protocol::section_in(dx, y, dz);
                assert!(below.contains(&pos) != had.contains(&pos), "{dx},{y},{dz}");
            }
        }
    }
    // Not sent twice.
    a.send(ClientMsg::Edit(0, EditOp::Place(WireBrick::new(&brick))))
        .unwrap();
    server.tick();
    let again = drain(&a)
        .iter()
        .filter(|m| matches!(m, ServerMsg::Section { .. }))
        .count();
    assert_eq!(again, 0);
}

#[test]
fn towers_above_the_surface_stream_after_a_restart() {
    let (dir, saves) = temp_saves("tower");
    let high = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        drain(&a);
        // A connected tower reaching two sections up.
        let n = 2 * SECTION_SIZE as i64 / 12 + 1;
        for k in 0..=n {
            let brick = tower_brick(&mut server, k);
            a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
        }
        server.tick();
        let placed = edits(&drain(&a));
        assert_eq!(placed.len() as i64, n + 1);
        placed.last().unwrap().0
    };
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let msgs = drain(&a);
    let top = msgs.iter().find_map(|m| match m {
        ServerMsg::Column {
            x: 0, z: 0, top, ..
        } => Some(*top),
        _ => None,
    });
    assert_eq!(top, Some(high.0.y));
    assert!(matches!(
        sections_sent(&msgs).get(&high),
        Some(SectionData::Full(_))
    ));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn far_sections_unload_once_saved() {
    let (dir, saves) = temp_saves("unload");
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    let brick = tower_brick(&mut server, 0);
    a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
    server.tick();
    let section = edits(&drain(&a))[0].0;
    assert!(server.loaded.contains(&section));

    // Nobody near: after the next save it's gone from memory.
    let far = (FORGET_RADIUS + 5) as f64 * SECTION_SIZE as f64;
    a.send(ClientMsg::Position(DVec3::new(far, 0.0, 0.0)))
        .unwrap();
    for _ in 0..SAVE_INTERVAL {
        server.tick();
    }
    drain(&a);
    assert!(!server.loaded.contains(&section));
    assert!(server.world.section(section).is_none());

    // It streams from the saves, with the brick, to whoever comes back.
    let b = join(&mut server, DVec3::ZERO);
    server.tick();
    let Some(SectionData::Full(blob)) = sections_sent(&drain(&b)).remove(&section) else {
        panic!("section not streamed in full");
    };
    let raw = compress::decompress(&blob).unwrap();
    let (decoded, _) = encode::decode(&raw, &server.reg).unwrap();
    let mut world = World::new();
    world.insert_section(section, decoded);
    assert!(
        world
            .find(&server.reg, brick.key(&server.reg).unwrap())
            .is_some()
    );

    // And edits load it again.
    b.send(ClientMsg::Edit(0, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert_eq!(edits(&drain(&b)).len(), 1);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Terrain made ahead comes to the same as terrain made when it's asked
/// for: the same world and the same lamps, and what's changed meanwhile
/// stays changed.
#[test]
fn terrain_made_ahead_is_the_same() {
    let (mut plain, mut ahead) = (Server::new(5, None), Server::new(5, None));
    ahead.work_ahead();
    let at = plain.spawn();
    let here = SectionPos::containing(at.floor().as_i64vec3());
    let _clients = [join(&mut plain, at), join(&mut ahead, at)];
    ahead.tick();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let round = |s: &Server| {
        let near = (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z)));
        near.flat_map(|(x, z)| (-1..=1).map(move |y| IVec3::new(x, y, z)))
            .map(|d| SectionPos(here.0 + d))
            .filter(|p| s.loaded.contains(p))
            .collect::<Vec<_>>()
    };
    while round(&ahead).len() < 27 {
        assert!(std::time::Instant::now() < deadline, "never made");
        ahead.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for p in round(&ahead) {
        plain.load(p);
        let bricks = |s: &Server| s.world.section(p).map(|s| s.iter().count());
        assert_eq!(bricks(&plain), bricks(&ahead), "{p:?}");
        assert_eq!(plain.blob(p), ahead.blob(p), "{p:?}");
    }
}

/// A player whose device can't take as much is sent less, and forgets what
/// it had past that.
#[test]
fn players_can_have_less_sent() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    let mut have = HashSet::new();
    let mut run = |server: &mut Server, reach: u8| {
        a.send(ClientMsg::Reach(reach)).unwrap();
        a.send(ClientMsg::Position(DVec3::ZERO)).unwrap();
        for _ in 0..200 {
            server.tick();
            for m in drain(&a) {
                match m {
                    ServerMsg::Section { pos, .. } => {
                        have.insert((pos.0.x, pos.0.z));
                    }
                    ServerMsg::ForgetColumn { x, z, .. } => {
                        have.remove(&(x, z));
                    }
                    _ => {}
                }
            }
        }
        have.len()
    };
    assert_eq!(run(&mut server, 5), columns_within(5));
    assert_eq!(run(&mut server, 200), columns_within(STREAM_RADIUS));
    assert_eq!(run(&mut server, 0), columns_within(LEAST_RADIUS + 1));
}

/// It's one world up to the islands and down to the depths: what's near is
/// streamed, up and down as sideways, so something built right up through
/// the air is always there on both sides of whoever climbs it.
#[test]
fn climbing_streams_whats_near() {
    use brickstead_common::layer::Layer;
    let mut server = Server::new(1, None);
    let client = join(&mut server, DVec3::new(10.0, 300.0, 10.0));
    let mut have: HashMap<Layer, i32> = HashMap::new();
    let mut y = 300.0;
    let mut seen = std::collections::HashSet::new();
    while y < 54_000.0 {
        client
            .send(ClientMsg::Position(DVec3::new(10.0, y, 10.0)))
            .unwrap();
        server.tick();
        for m in drain(&client) {
            match m {
                ServerMsg::Column { layer, .. } => *have.entry(layer).or_default() += 1,
                ServerMsg::ForgetColumn { layer, .. } => *have.entry(layer).or_default() -= 1,
                _ => {}
            }
        }
        // (A few ticks' climb behind, at worst.)
        for l in Layer::near(y, 2.0 * STREAM_HEIGHT) {
            let n = have.get(&l).copied().unwrap_or(0);
            if l.distance(y) < STREAM_HEIGHT - 700.0 {
                assert_eq!(n as usize, columns_within(STREAM_RADIUS), "{l:?} at {y}");
                seen.insert(l);
            } else if l.distance(y) > STREAM_HEIGHT + 700.0 {
                assert_eq!(n, 0, "{l:?} at {y}");
            }
        }
        y += 20.0;
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

/// Something hung high in the air, with nothing saved for a long way under
/// it, is there again after a restart; and so is something deep down.
#[test]
fn builds_far_from_the_ground_stream_after_a_restart() {
    let (dir, saves) = temp_saves("far-builds");
    let size = SECTION_SIZE as i64;
    let (high, low) = {
        let mut server = Server::new(1, Some(saves()));
        (
            put_at(&mut server, I64Vec3::new(0, 70 * size, 0)),
            put_at(&mut server, I64Vec3::new(0, 200 - 40 * size, 0)),
        )
    };
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::new(0.0, 69.0 * size as f64, 0.0));
    server.tick();
    assert!(matches!(
        sections_sent(&drain(&a)).get(&high),
        Some(SectionData::Full(_))
    ));
    // Someone else, elsewhere: each has what's near them.
    let b = join(&mut server, DVec3::new(0.0, -39.0 * size as f64, 0.0));
    server.tick();
    let sent = sections_sent(&drain(&b));
    assert!(matches!(sent.get(&low), Some(SectionData::Full(_))));
    assert!(!sent.contains_key(&high));
    assert!(sections_sent(&drain(&a)).is_empty());
    // And going straight to where the other is brings it, and has what
    // was left behind forgotten.
    a.send(ClientMsg::Position(DVec3::new(
        0.0,
        -39.0 * size as f64,
        0.0,
    )))
    .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(sections_sent(&msgs).contains_key(&low));
    assert!(msgs.iter().any(|m| matches!(
        m,
        ServerMsg::ForgetColumn {
            x: 0,
            z: 0,
            layer: brickstead_common::layer::Layer::Air
        }
    )));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Whoever is deep underground (in a shaft they dug before a restart, or a
/// cave) is sent what's round them, and more as they go down.
#[test]
fn the_deep_streams_round_whoever_is_there() {
    let mut server = Server::new(1, None);
    let size = SECTION_SIZE as f64;
    let all_round = |sent: &HashMap<SectionPos, SectionData>, y: i32| {
        (-1..=1).all(|z| (-1..=1).all(|x| sent.contains_key(&protocol::section_in(x, y, z))))
    };
    // In at the fourth section down.
    let a = join(&mut server, DVec3::new(10.0, -3.5 * size, 10.0));
    server.tick();
    let sent = sections_sent(&drain(&a));
    for y in -6..=-3 {
        assert!(all_round(&sent, y), "{y}");
    }
    // Down from the top.
    let b = join(&mut server, DVec3::new(10.0, 0.5 * size, 10.0));
    server.tick();
    let mut sent = sections_sent(&drain(&b));
    assert!(!all_round(&sent, -6));
    b.send(ClientMsg::Position(DVec3::new(10.0, -3.5 * size, 10.0)))
        .unwrap();
    server.tick();
    for (p, d) in sections_sent(&drain(&b)) {
        assert!(sent.insert(p, d).is_none(), "{p:?} sent twice");
    }
    assert!(all_round(&sent, -6));
}

/// Terrain made ahead round a player never stands in for what's saved
/// there.
#[test]
fn sections_made_ahead_do_not_replace_saved_ones() {
    let (dir, saves) = temp_saves("ahead-saved");
    let brick = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        let brick = tower_brick(&mut server, 0);
        a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
        server.tick();
        brick
    };
    let mut server = Server::new(1, Some(saves()));
    server.work_ahead();
    let b = brick.brick(&server.reg).unwrap();
    server.make_round(SectionPos::containing(b.pos).0);
    for _ in 0..400 {
        server.take_ahead();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(server.loaded.contains(&SectionPos::containing(b.pos)));
    assert!(server.world.find(&server.reg, b.key()).is_some());
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Sections are encoded once for all who join, but not when they've changed
/// since, or been taken away.
#[test]
fn whoever_joins_is_sent_what_is_built_there_now() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let at = |server: &Server, k: usize| server.clients[k].pos.unwrap();
    let reg = ShapeRegistry::builtin();
    let first = put(&mut server, "brick_2x4", c::RED, [0, 0, 0]);
    let home = first.pos.as_dvec3();
    let pos = SectionPos::containing(first.pos);
    let there = |server: &mut Server| {
        let a = join(server, home);
        server.tick();
        assert_eq!(at(server, server.clients.len() - 1), home);
        match sections_sent(&drain(&a)).remove(&pos) {
            Some(SectionData::Full(blob)) => {
                let raw = compress::decompress(&blob).unwrap();
                encode::decode(&raw, &reg).unwrap().0.iter().count()
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!((there(&mut server), there(&mut server)), (1, 1));
    let second = put(&mut server, "brick_2x4", c::RED, [0, 12, 0]);
    assert_eq!(there(&mut server), 2);
    server.take_out_all(&[first, second]);
    assert_eq!(there(&mut server), 0);
}
