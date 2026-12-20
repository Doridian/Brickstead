use glam::DVec3;
use superbrick_common::protocol::WireBrick;
use superbrick_common::region::FsBackend;
use superbrick_common::world::Brick;

use super::*;

fn drain(end: &ClientEnd) -> Vec<ServerMsg> {
    std::iter::from_fn(|| end.try_recv().unwrap()).collect()
}

fn join(server: &mut Server, at: DVec3) -> ClientEnd {
    let client = server.connect();
    client
        .send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
        })
        .unwrap();
    client.send(ClientMsg::Position(at)).unwrap();
    client
}

fn columns_within(r: i32) -> usize {
    (-r..=r)
        .flat_map(|z| (-r..=r).map(move |x| (x, z)))
        .filter(|(x, z)| x * x + z * z <= r * r)
        .count()
}

#[test]
fn streams_nearest_columns_and_forgets_far_ones() {
    let mut server = Server::new(1, None);
    let client = join(&mut server, DVec3::new(10.0, 0.0, 10.0));
    server.tick();
    let msgs = drain(&client);
    assert!(matches!(msgs[0], ServerMsg::Welcome { seed: 1, .. }));
    assert!(matches!(msgs[1], ServerMsg::Column { x: 0, z: 0, .. }));
    assert!(matches!(
        msgs[2],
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
fn disconnected_clients_are_dropped() {
    let mut server = Server::new(1, None);
    drop(server.connect());
    server.tick();
    assert!(!server.has_clients());
}

/// A red 2x2 brick standing on the terrain at spawn.
fn tower_brick(server: &Server, height: i64) -> WireBrick {
    let ground = server.wg.surface_height(0, 0) + 2 * 12;
    let reg = &server.reg;
    WireBrick::new(&Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: reg.by_name("brick_2x2").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: I64Vec3::new(0, ground + height, 0),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
    })
}

fn edits(msgs: &[ServerMsg]) -> Vec<(SectionPos, u64, EditOp)> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Edit {
                section,
                from_version,
                op,
                ..
            } => Some((*section, *from_version, *op)),
            _ => None,
        })
        .collect()
}

#[test]
fn edits_reach_every_client_that_has_the_section() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    let b = join(&mut server, DVec3::new(100.0, 0.0, 0.0));
    let far = join(&mut server, DVec3::new(1e6, 0.0, 0.0));
    for _ in 0..5 {
        server.tick();
    }
    for c in [&a, &b, &far] {
        drain(c);
    }

    // Placing in free air works; placing into the same space doesn't.
    let brick = tower_brick(&server, 200);
    a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
    server.tick();
    let (ea, eb) = (edits(&drain(&a)), edits(&drain(&b)));
    assert_eq!(ea.len(), 1);
    assert_eq!(ea, eb);
    assert!(edits(&drain(&far)).is_empty());
    let (section, v0, _) = ea[0];

    // Removing it again bumps the version once more.
    b.send(ClientMsg::Edit(0, EditOp::Remove(brick))).unwrap();
    server.tick();
    let ea = edits(&drain(&a));
    assert_eq!(ea, vec![(section, v0 + 1, EditOp::Remove(brick))]);
    // Gone: a second removal is ignored.
    b.send(ClientMsg::Edit(0, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert!(edits(&drain(&a)).is_empty());
}

#[test]
fn bricks_overlapping_terrain_are_refused() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    // Well inside the ground.
    let brick = tower_brick(&server, -200);
    a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
    server.tick();
    assert!(edits(&drain(&a)).is_empty());
}

#[test]
fn edits_survive_a_restart_and_stream_as_full_sections() {
    let dir = std::env::temp_dir().join(format!("superbrick-server-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Box<dyn Saves> { Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())) };

    let section = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        drain(&a);
        let brick = tower_brick(&server, 0);
        a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
        server.tick();
        edits(&drain(&a))[0].0
        // Dropping the server saves.
    };

    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let full: Vec<_> = drain(&a)
        .into_iter()
        .filter_map(|m| match m {
            ServerMsg::Section {
                pos,
                data: SectionData::Full(blob),
            } => Some((pos, blob)),
            _ => None,
        })
        .collect();
    assert_eq!(full.len(), 1);
    assert_eq!(full[0].0, section);
    let raw = compress::decompress(&full[0].1).unwrap();
    let (decoded, meta) = encode::decode(&raw, &server.reg).unwrap();
    assert!(!meta.pristine);
    let pristine = server.wg.generate(&server.reg, section);
    assert_eq!(decoded.len(), pristine.len() + 1);

    // And the brick is still there to be removed.
    let brick = tower_brick(&server, 0);
    a.send(ClientMsg::Edit(0, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 1);
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn digging_down_streams_the_sections_below() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let lowest = drain(&a)
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Section { pos, .. } if pos.0.x == 0 && pos.0.z == 0 => Some(pos.0.y),
            _ => None,
        })
        .min()
        .unwrap();

    // Remove a natural brick from the lowest section sent.
    let pos = protocol::section_in(0, lowest, 0);
    server.load(pos);
    let (_, brick) = {
        let section = server
            .world
            .section(pos)
            .expect("buried sections are solid");
        let (slot, _) = section.iter().next().unwrap();
        let r = superbrick_common::world::BrickRef { section: pos, slot };
        (r, server.world.get(r).unwrap())
    };
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&brick))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!(edits(&msgs).len(), 1);
    // Two more sections below, in all nine columns around it.
    let below: HashSet<_> = msgs
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Section { pos, .. } => Some(*pos),
            _ => None,
        })
        .collect();
    for dz in -1..=1 {
        for dx in -1..=1 {
            for y in [lowest - 2, lowest - 1] {
                assert!(
                    below.contains(&protocol::section_in(dx, y, dz)),
                    "{dx},{y},{dz}"
                );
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
fn players_see_each_other() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    let b = join(&mut server, DVec3::new(100.0, 0.0, 0.0));
    let players = |msgs: &[ServerMsg]| {
        msgs.iter()
            .filter_map(|m| match m {
                ServerMsg::Players(p) => Some(p.clone()),
                _ => None,
            })
            .next_back()
    };
    for _ in 0..3 {
        server.tick();
    }
    let seen_by_a = players(&drain(&a)).unwrap();
    assert_eq!(seen_by_a.len(), 1);
    assert_eq!(seen_by_a[0].pos, DVec3::new(100.0, 0.0, 0.0));
    let seen_by_b = players(&drain(&b)).unwrap();
    assert_eq!(seen_by_b[0].pos, DVec3::ZERO);
    assert_ne!(seen_by_a[0].id, seen_by_b[0].id);

    // Nothing new while nobody moves.
    for _ in 0..3 {
        server.tick();
    }
    assert!(players(&drain(&a)).is_none());

    // A leaving player disappears from the list.
    drop(b);
    for _ in 0..3 {
        server.tick();
    }
    assert_eq!(players(&drain(&a)), Some(vec![]));
}

fn temp_saves(name: &str) -> (std::path::PathBuf, impl Fn() -> Box<dyn Saves>) {
    let dir = std::env::temp_dir().join(format!("superbrick-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let d = dir.clone();
    (dir, move || -> Box<dyn Saves> {
        Box::new(RegionStore::new(FsBackend::new(&d).unwrap()))
    })
}

fn sections_sent(msgs: &[ServerMsg]) -> HashMap<SectionPos, SectionData> {
    msgs.iter()
        .filter_map(|m| match m {
            ServerMsg::Section { pos, data } => Some((*pos, data.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn towers_above_the_surface_stream_after_a_restart() {
    let (dir, saves) = temp_saves("tower");
    // A brick two sections above the ground: a floating build is enough,
    // since nothing checks support yet.
    let high = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        drain(&a);
        let brick = tower_brick(&server, 2 * SECTION_SIZE as i64);
        a.send(ClientMsg::Edit(0, EditOp::Place(brick))).unwrap();
        server.tick();
        edits(&drain(&a))[0].0
    };
    let mut server = Server::new(1, Some(saves()));
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let msgs = drain(&a);
    let top = msgs.iter().find_map(|m| match m {
        ServerMsg::Column { x: 0, z: 0, top } => Some(*top),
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
    let brick = tower_brick(&server, 0);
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
