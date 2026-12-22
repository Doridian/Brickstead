use std::collections::HashSet;

use glam::{DVec2, DVec3, I64Vec3};
use superbrick_common::protocol::WireBrick;
use superbrick_common::region::FsBackend;
use superbrick_common::world::Brick;

use super::*;

fn drain(end: &ClientEnd) -> Vec<ServerMsg> {
    std::iter::from_fn(|| end.try_recv().unwrap()).collect()
}

fn join(server: &mut Server, at: DVec3) -> ClientEnd {
    static NEXT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    join_as(server, at, [n; 16])
}

fn join_as(server: &mut Server, at: DVec3, player: PlayerId) -> ClientEnd {
    let client = server.connect();
    client
        .send(ClientMsg::Hello {
            gen_version: GEN_VERSION,
            player,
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
    assert!(matches!(msgs[1], ServerMsg::Weather { forced: None, .. }));
    assert!(matches!(msgs[2], ServerMsg::Lit { reset: true, .. }));
    assert!(matches!(&msgs[3], ServerMsg::Names(names) if names.len() == 1));
    assert!(matches!(&msgs[4], ServerMsg::Chat(line) if line == "player 1 joined"));
    assert!(matches!(msgs[5], ServerMsg::Column { x: 0, z: 0, .. }));
    assert!(matches!(
        msgs[6],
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
/// The top of the natural terrain in the stud column at x, z in 0..10.
fn ground_top(server: &mut Server) -> i64 {
    let probe = WorldBox {
        min: I64Vec3::new(5, -10_000, 5),
        max: I64Vec3::new(6, 10_000, 6),
    };
    let h = server.wg.surface_height(5, 5);
    server.load_around(WorldBox {
        min: I64Vec3::new(0, h - 100, 0),
        max: I64Vec3::new(10, h + 100, 10),
    });
    let mut top = i64::MIN;
    let reg = &server.reg;
    server.world.query(reg, probe, |_, b| {
        if !b
            .flags
            .contains(superbrick_common::section::BrickFlags::NATURAL)
        {
            return;
        }
        let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max;
        top = top.max(b.pos.y + size.y as i64);
    });
    top
}

/// A 1×1 brick in a stack on the ground at x, z in 0..10: `n` bricks up
/// (0 sits on the ground).
fn tower_brick(server: &mut Server, n: i64) -> WireBrick {
    let y = ground_top(server) + 12 * n;
    brick_at(server, y)
}

fn brick_at(server: &Server, y: i64) -> WireBrick {
    let reg = &server.reg;
    WireBrick::new(&Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: reg.by_name("brick_1x1").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: I64Vec3::new(0, y, 0),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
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
    let brick = tower_brick(&mut server, 0);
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
    let y = ground_top(&mut server) - 200;
    let brick = brick_at(&server, y);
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
        let brick = tower_brick(&mut server, 0);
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
    let brick = tower_brick(&mut server, 0);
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

    // Turning is seen too.
    b.send(ClientMsg::Look {
        yaw: 1.5,
        pitch: 0.25,
    })
    .unwrap();
    for _ in 0..3 {
        server.tick();
    }
    assert_eq!(players(&drain(&a)).unwrap()[0].yaw, 1.5);

    // And what's in their hand, unless it reaches further than it could.
    let near = Holding::Hook(Some(DVec3::new(300.0, 200.0, 0.0)));
    let said_and_seen = [
        (near, near),
        (Holding::Hook(Some(DVec3::splat(1e6))), near),
        (Holding::Picks(Some(DVec3::NAN)), near),
        (Holding::Glider(true), Holding::Glider(true)),
    ];
    for (k, (said, seen)) in said_and_seen.into_iter().enumerate() {
        b.send(ClientMsg::Hold(said)).unwrap();
        // (Told again of everyone when anything about them changes.)
        b.send(ClientMsg::Position(DVec3::new(101.0 + k as f64, 0.0, 0.0)))
            .unwrap();
        for _ in 0..3 {
            server.tick();
        }
        assert_eq!(players(&drain(&a)).unwrap()[0].holding, seen);
    }

    // And that they're crawling. Whoever leaves lying down comes back
    // standing where they lay, not with their feet in the ground.
    b.send(ClientMsg::Pose(Posture::Prone)).unwrap();
    b.send(ClientMsg::Position(DVec3::new(110.0, 14.0, 0.0)))
        .unwrap();
    for _ in 0..3 {
        server.tick();
    }
    let seen = players(&drain(&a)).unwrap()[0];
    assert_eq!((seen.posture, seen.pos.y), (Posture::Prone, 14.0));
    let kept = |p: &Seen| p.pos == [110.0, 50.0, 0.0];
    assert!(server.seen.values().any(kept));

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

#[test]
fn floating_bricks_are_refused() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    let y = ground_top(&mut server) + 4;
    a.send(ClientMsg::Edit(5, EditOp::Place(brick_at(&server, y))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(edits(&msgs).is_empty());
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 5 }));
}

/// Tick until construct `id` is asleep (at most `ticks`), passing on the
/// messages `a` gets. Returns them and whether it fell asleep.
fn rest(server: &mut Server, a: &ClientEnd, id: u32, ticks: u32) -> (Vec<ServerMsg>, bool) {
    let mut msgs = Vec::new();
    for _ in 0..ticks {
        server.tick();
        msgs.extend(drain(a));
        let c = server
            .constructs
            .iter()
            .find(|c| c.id == id)
            .expect("still a construct");
        if c.asleep {
            return (msgs, true);
        }
    }
    (msgs, false)
}

/// Settle construct `id` from `at`; returns the bricks it placed.
fn settle(server: &mut Server, a: &ClientEnd, id: u32, at: DVec3) -> Vec<WireBrick> {
    let (built, centre) = server
        .constructs
        .iter()
        .find(|c| c.id == id)
        .map(|c| (c.bricks.clone(), c.centre))
        .expect("a construct");
    a.send(ClientMsg::Position(at)).unwrap();
    a.send(ClientMsg::Settle { id }).unwrap();
    server.tick();
    let msgs = drain(a);
    let landed = msgs.iter().find_map(|m| match m {
        ServerMsg::ConstructGone { id: i, landed } if *i == id => Some(*landed),
        _ => None,
    });
    let Some(Some((offset, rot))) = landed else {
        panic!("settled, saying where: {landed:?}");
    };
    // Drawn at that pose, each brick's middle is where it was placed.
    let reg = &server.reg;
    let middle = |b: &Brick| {
        let bounds = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
        b.pos.as_dvec3() + (bounds.min + bounds.max).as_dvec3() / 2.0
    };
    let rot = glam::Quat::from_array(rot).as_dquat();
    let placed: Vec<Brick> = edits(&msgs)
        .into_iter()
        .filter_map(|(_, _, op)| match op {
            EditOp::Place(w) => w.brick(reg),
            _ => None,
        })
        .collect();
    // (Some may be lost landing, but each placed is one of them.)
    let c = centre.as_dvec3();
    for p in &placed {
        assert!(
            built.iter().any(|b| b.kind.shape == p.kind.shape
                && (c + offset + rot * (middle(b) - c)).distance(middle(p)) < 0.5),
            "{:?} placed at {}, drawn landing elsewhere",
            p.kind,
            middle(p)
        );
    }
    // Each section's edits follow on from each other, or clients would
    // have to fetch the section again.
    let mut last: HashMap<SectionPos, u64> = HashMap::new();
    for (section, from, _) in edits(&msgs) {
        if let Some(prev) = last.insert(section, from) {
            assert_eq!(from, prev + 1, "edits in {section:?} skip a version");
        }
    }
    edits(&msgs)
        .into_iter()
        .filter_map(|(_, _, op)| match op {
            EditOp::Place(w) => Some(w),
            _ => None,
        })
        .collect()
}

#[test]
fn a_cut_tower_falls_and_lands_on_its_stump() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    let tower: Vec<_> = (0..5).map(|k| tower_brick(&mut server, k)).collect();
    for b in &tower {
        a.send(ClientMsg::Edit(0, EditOp::Place(*b))).unwrap();
    }
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 5);

    // Knock out the second brick from straight above, so nothing pushes
    // it over: the three above come loose together.
    a.send(ClientMsg::Position(DVec3::new(5.0, 1000.0, 5.0)))
        .unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(tower[1])))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    let removed: Vec<_> = edits(&msgs).into_iter().map(|(_, _, op)| op).collect();
    assert_eq!(removed.len(), 4, "the cut brick and the three above");
    let spawned = msgs.iter().find_map(|m| match m {
        ServerMsg::ConstructSpawn { id, bricks, .. } => Some((*id, bricks.clone())),
        _ => None,
    });
    let (id, bricks) = spawned.expect("a construct");
    assert_eq!(bricks.len(), 3);

    // It falls one brick's height onto the stump and stays a body there,
    // asleep, until settled back into the world.
    let (msgs, asleep) = rest(&mut server, &a, id, 120);
    assert!(asleep, "comes to rest");
    assert!(
        edits(&msgs).is_empty(),
        "doesn't rejoin the world by itself"
    );
    for _ in 0..30 {
        server.tick();
    }
    assert!(
        !drain(&a)
            .iter()
            .any(|m| matches!(m, ServerMsg::ConstructMove { .. })),
        "nothing sent while it sleeps"
    );
    let top = tower[0].pos[1] as f64;
    let landed = settle(&mut server, &a, id, DVec3::new(5.0, top + 100.0, 60.0));
    let mut ys: Vec<i64> = landed.iter().map(|w| w.pos[1]).collect();
    ys.sort();
    let base = tower[0].pos[1];
    assert_eq!(ys, vec![base + 12, base + 24, base + 36]);
    assert!(server.constructs.is_empty());
}

#[test]
fn a_felled_tree_falls() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    // Find the foot of a tree near the spawn: the lowest brick of a trunk.
    let h = server.wg.surface_height(0, 0);
    let area = WorldBox {
        min: I64Vec3::new(-640, h - 400, -640),
        max: I64Vec3::new(640, h + 400, 640),
    };
    server.load_around(area);
    let trunk = server.reg.by_name("trunk_2x2").unwrap();
    let mut feet = Vec::new();
    server.world.query(&server.reg, area, |_, b| {
        if b.kind.shape == trunk
            && b.kind.colour == superbrick_common::colour::BARK
            && !b
                .flags
                .contains(superbrick_common::section::BrickFlags::NATURAL)
        {
            feet.push(b);
        }
    });
    feet.sort_by_key(|b| b.pos.y);
    // Not by water, where it would fall in and float off.
    let dry = |f: &Brick| {
        [I64Vec3::X, I64Vec3::NEG_X, I64Vec3::Z, I64Vec3::NEG_Z]
            .iter()
            .all(|d| {
                let p = f.pos + d * 250;
                server.wg.surface_height(p.x, p.z) > superbrick_common::worldgen::SEA_LEVEL + 40
            })
    };
    let foot = *feet
        .iter()
        .find(|f| {
            !feet.iter().any(|o| o.pos == f.pos - I64Vec3::new(0, 12, 0))
                && server.wg.river(f.pos.x, f.pos.z).is_none()
                && dry(f)
        })
        .expect("a tree near the spawn");

    // Cut it above the stump, from the uphill side, so it falls downhill.
    let foot = Brick {
        pos: foot.pos + I64Vec3::new(0, 12, 0),
        ..foot
    };
    let dirs = [I64Vec3::X, I64Vec3::NEG_X, I64Vec3::Z, I64Vec3::NEG_Z];
    let down = *dirs
        .iter()
        .min_by_key(|d| {
            let p = foot.pos + **d * 200;
            server.wg.surface_height(p.x, p.z)
        })
        .unwrap();
    let trunk_middle = foot.pos.as_dvec3() + DVec3::new(10.0, 50.0, 10.0);
    a.send(ClientMsg::Position(trunk_middle - down.as_dvec3() * 150.0))
        .unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(WireBrick::new(&foot))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    let (id, bricks) = msgs
        .iter()
        .find_map(|m| match m {
            ServerMsg::ConstructSpawn { id, bricks, .. } => Some((*id, bricks.len())),
            _ => None,
        })
        .expect("the tree comes loose");
    // At least the top of a three-brick trunk and three canopy layers.
    assert!(bricks >= 4, "{bricks}");

    // It topples over, away from the cutter, and lies where it fell.
    let (msgs, asleep) = rest(&mut server, &a, id, TICK_HZ * 20);
    let moves = msgs
        .iter()
        .filter(|m| matches!(m, ServerMsg::ConstructMove { .. }))
        .count();
    assert!(asleep, "still falling after {moves} moves");
    let landed = settle(&mut server, &a, id, trunk_middle);
    assert!(server.constructs.is_empty());
    assert!(
        landed.len() >= bricks - 1,
        "{} of {bricks} landed",
        landed.len()
    );
    let lying = landed.iter().filter(|w| {
        let o = superbrick_common::orientation::Orientation::new(w.orient).unwrap();
        o.apply(IVec3::Y) != IVec3::Y
    });
    assert_eq!(lying.count(), landed.len(), "the whole tree lies down");
    let beyond = landed
        .iter()
        .filter(|w| (w.position() - foot.pos).dot(down) > 20)
        .count();
    let rel: Vec<_> = landed.iter().map(|w| w.position() - foot.pos).collect();
    assert!(beyond > landed.len() / 2, "it fell towards {down}: {rel:?}");
}

/// Grass is built over, each tuft in the way taken out by an edit of its
/// own before the brick's; and it goes with the ground it stands on,
/// rather than coming loose.
#[test]
fn grass_gives_way_to_bricks_and_goes_with_its_ground() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let base = tower_brick(&mut server, 0);
    let mut tuft = tower_brick(&mut server, 1).brick(&server.reg).unwrap();
    tuft.kind.shape = server.reg.by_name("grass_tall").unwrap();
    let tuft = WireBrick::new(&tuft);
    a.send(ClientMsg::Edit(0, EditOp::Place(base))).unwrap();
    a.send(ClientMsg::Edit(1, EditOp::Place(tuft))).unwrap();
    server.tick();
    drain(&a);
    let over = tower_brick(&mut server, 1);
    a.send(ClientMsg::Edit(2, EditOp::Place(over))).unwrap();
    server.tick();
    let e: Vec<EditOp> = edits(&drain(&a)).iter().map(|e| e.2).collect();
    assert_eq!(e, [EditOp::Remove(tuft), EditOp::Place(over)]);
    // Grass doesn't grow through a brick.
    a.send(ClientMsg::Edit(3, EditOp::Place(tuft))).unwrap();
    server.tick();
    assert!(!edits(&drain(&a)).iter().any(|e| e.2 == EditOp::Place(tuft)));

    a.send(ClientMsg::Edit(4, EditOp::Remove(over))).unwrap();
    a.send(ClientMsg::Edit(5, EditOp::Place(tuft))).unwrap();
    server.tick();
    drain(&a);
    a.send(ClientMsg::Edit(6, EditOp::Remove(base))).unwrap();
    server.tick();
    let e: Vec<EditOp> = edits(&drain(&a)).iter().map(|e| e.2).collect();
    assert_eq!(e, [EditOp::Remove(base), EditOp::Remove(tuft)]);
    assert!(server.constructs.is_empty());
}

#[test]
fn days_pass() {
    let mut server = Server::new(1, None);
    assert!((server.day() - START_OF_DAY).abs() < 1e-9);
    let per_day = (protocol::DAY_SECONDS * TICK_HZ as f64) as u64;
    server.ticks = per_day / 2;
    assert!((server.day() - (START_OF_DAY + 0.5).fract()).abs() < 1e-6);
    server.ticks = per_day * 3;
    assert!((server.day() - START_OF_DAY).abs() < 1e-6);
}

#[test]
fn building_in_water_takes_the_water_out() {
    use superbrick_common::colour::{RED, WATER};
    use superbrick_common::worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let at = DVec3::new(x as f64, 0.0, z as f64);
    let mut server = Server::new(1, None);
    let a = join(&mut server, at);
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    // The top of the lake bed, under the water.
    let h = server.wg.surface_height(x, z);
    server.load_around(WorldBox {
        min: I64Vec3::new(x, h - 100, z),
        max: I64Vec3::new(x + 10, SEA_LEVEL + 100, z + 10),
    });
    let mut bed = i64::MIN;
    let reg = &server.reg;
    let probe = WorldBox {
        min: I64Vec3::new(x + 5, h - 100, z + 5),
        max: I64Vec3::new(x + 6, SEA_LEVEL + 100, z + 6),
    };
    server.world.query(reg, probe, |_, b| {
        if b.kind.colour != WATER {
            let top = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max.y as i64;
            bed = bed.max(b.pos.y + top);
        }
    });
    assert!(bed < SEA_LEVEL - 12, "a lake here: bed {bed}");

    let brick = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: reg.by_name("brick_1x1").unwrap(),
            colour: RED,
        },
        pos: I64Vec3::new(x, bed, z),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    // Not on the water's surface, though: water holds nothing up.
    let afloat = Brick {
        pos: I64Vec3::new(x, SEA_LEVEL, z),
        ..brick
    };
    a.send(ClientMsg::Edit(1, EditOp::Place(WireBrick::new(&afloat))))
        .unwrap();
    a.send(ClientMsg::Edit(2, EditOp::Place(WireBrick::new(&brick))))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(msgs.contains(&ServerMsg::Rejected { seq: 1 }));
    let ops: Vec<EditOp> = edits(&msgs).into_iter().map(|(_, _, op)| op).collect();
    assert_eq!(ops, vec![EditOp::Place(WireBrick::new(&brick))]);
    assert!(server.world.find(&server.reg, brick.key()).is_some());
    // Its water is gone, and players are told.
    let q = superbrick_common::water::Q;
    let (cx, cz) = (x / 10, z / 10);
    assert!(
        server
            .world
            .water_spans(cx, cz, bed * q, (bed + 12) * q)
            .is_empty(),
        "dry where it is"
    );
    assert!(
        msgs.iter().any(|m| matches!(m, ServerMsg::Water { columns, .. }
            if columns.iter().any(|c| c.index as i64 == cx.rem_euclid(64) + cz.rem_euclid(64) * 64))),
        "players see it go"
    );
    // Above it the lake stays.
    assert!(
        !server
            .world
            .water_spans(cx, cz, (bed + 12) * q, SEA_LEVEL * q)
            .is_empty()
    );
}

#[test]
fn players_come_back_where_they_left() {
    let dir = std::env::temp_dir().join(format!("superbrick-seen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Option<Box<dyn Saves>> {
        Some(Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())))
    };
    let there = DVec3::new(1234.5, 300.0, -77.0);
    {
        let mut server = Server::new(1, saves());
        let a = join_as(&mut server, DVec3::ZERO, [9; 16]);
        server.tick();
        a.send(ClientMsg::Look {
            yaw: 2.0,
            pitch: 0.0,
        })
        .unwrap();
        a.send(ClientMsg::Position(there)).unwrap();
        server.tick();
        // Dropping the server saves.
    }
    let mut server = Server::new(1, saves());
    let mut welcome = |player| {
        let c = join_as(&mut server, DVec3::ZERO, player);
        server.tick();
        drain(&c).into_iter().find_map(|m| match m {
            ServerMsg::Welcome { spawn, yaw, .. } => Some((spawn, yaw)),
            _ => None,
        })
    };
    assert_eq!(welcome([9; 16]), Some((there, Some(2.0))));
    let fresh = welcome([10; 16]).unwrap();
    assert_eq!(fresh.1, None);
    assert_ne!(fresh.0, there);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn players_keep_their_hotbar_and_the_world_its_clock() {
    let dir = std::env::temp_dir().join(format!("superbrick-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Option<Box<dyn Saves>> {
        Some(Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())))
    };
    let kept = protocol::Kept {
        pitch: -0.5,
        walking: true,
        speed: 77.0,
        hotbar: protocol::Hotbar {
            pages: vec![vec![("brick_2x4".into(), 5)]],
            page: 2,
            selected: 3,
            empty: false,
            orient: 4,
        },
    };
    let (day, weather_secs) = {
        let mut server = Server::new(1, saves());
        let a = join_as(&mut server, DVec3::ZERO, [9; 16]);
        server.tick();
        a.send(ClientMsg::Keep(kept.clone())).unwrap();
        // Nonsense isn't kept.
        a.send(ClientMsg::Keep(protocol::Kept {
            pitch: f32::NAN,
            ..kept.clone()
        }))
        .unwrap();
        a.send(ClientMsg::Position(DVec3::new(5.0, 300.0, 5.0)))
            .unwrap();
        server.set_day(0.8);
        server.forced = Some((Weather::Rain, server.ticks + 100));
        for _ in 0..30 {
            server.tick();
        }
        (server.day(), server.weather_secs())
    };
    let mut server = Server::new(1, saves());
    assert!((server.day() - day).abs() < 1e-9, "the time of day goes on");
    assert_eq!(server.weather_secs(), weather_secs, "and the weather");
    assert_eq!(
        server.forced.map(|f| (f.0, f.1 - server.ticks)),
        Some((Weather::Rain, 70))
    );
    let c = join_as(&mut server, DVec3::ZERO, [9; 16]);
    server.tick();
    let back = drain(&c).into_iter().find_map(|m| match m {
        ServerMsg::Welcome { kept, .. } => Some(kept),
        _ => None,
    });
    assert_eq!(back, Some(Some(kept)));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn players_saved_before_they_kept_more_still_load() {
    let old: Vec<(PlayerId, Seen)> = vec![(
        [3; 16],
        Seen {
            pos: [1.0, 2.0, 3.0],
            yaw: 0.5,
        },
    )];
    let read = read_players(&bitcode::encode(&old)).unwrap();
    assert_eq!(
        read,
        vec![SavedPlayer {
            id: [3; 16],
            seen: old[0].1,
            kept: None
        }]
    );
}

#[test]
fn spilt_water_runs_on_after_loading() {
    let dir = std::env::temp_dir().join(format!("superbrick-spill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Option<Box<dyn Saves>> {
        Some(Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())))
    };
    let mut server = Server::new(1, saves());
    let _a = join_as(&mut server, DVec3::ZERO, [9; 16]);
    server.tick();
    // Loose water high in the air, saved before it has fallen.
    let (x, z) = (3, 4);
    let y = (server.spawn().y as i64).div_euclid(UNITS_PER_PLATE as i64) + 40;
    let q = superbrick_common::water::CELL;
    let pos = SectionPos::containing(I64Vec3::new(x * 20, y * 8, z * 20));
    server.load_around(WorldBox {
        min: pos.origin(),
        max: pos.origin() + I64Vec3::splat(1),
    });
    let changed = server
        .world
        .set_water(x, z, y * q, (y + 1) * q, &[(y * q, (y + 1) * q, false)]);
    server.water_changed(x, z, changed);
    // Sent (and so saved) with the tick, but not woken: still there.
    server.tick();
    assert!(
        !server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty()
    );
    drop(server);
    let mut server = Server::new(1, saves());
    let _a = join_as(&mut server, DVec3::ZERO, [9; 16]);
    server.tick();
    server.load_around(WorldBox {
        min: pos.origin(),
        max: pos.origin() + I64Vec3::splat(1),
    });
    assert!(
        !server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty(),
        "saved where it was"
    );
    for _ in 0..20 {
        server.tick();
    }
    assert!(
        server
            .world
            .water_spans(x, z, y * q, (y + 1) * q)
            .is_empty(),
        "and it falls on"
    );
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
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

/// Players who arrive while others are still where they did don't start
/// inside them.
#[test]
fn newcomers_spawn_beside_each_other() {
    let mut server = Server::new(1, None);
    let mut at: Vec<DVec3> = Vec::new();
    for n in 0..6u8 {
        let client = server.connect();
        client
            .send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player: [n + 1; 16],
            })
            .unwrap();
        server.tick();
        let spawn = drain(&client)
            .into_iter()
            .find_map(|m| match m {
                ServerMsg::Welcome { spawn, .. } => Some(spawn),
                _ => None,
            })
            .unwrap();
        assert!(at.iter().all(|p| p.distance(spawn) >= 60.0), "{n}: {spawn}");
        client.send(ClientMsg::Position(spawn)).unwrap();
        server.tick();
        at.push(spawn);
        std::mem::forget(client);
    }
    assert_eq!(at[0], server.spawn());
}

#[test]
fn chat_reaches_every_player_and_floods_are_cut() {
    let mut server = Server::new(1, None);
    let a = join_as(&mut server, DVec3::ZERO, [1; 16]);
    let b = join_as(&mut server, DVec3::ZERO, [2; 16]);
    server.tick();
    let chat = |end: &ClientEnd| -> Vec<String> {
        drain(end)
            .into_iter()
            .filter_map(|m| match m {
                ServerMsg::Chat(line) => Some(line),
                _ => None,
            })
            .collect()
    };
    assert_eq!(chat(&a), ["player 1 joined", "player 2 joined"]);
    // Player 2 wasn't in yet when player 1 joined.
    assert_eq!(chat(&b), ["player 2 joined"]);
    a.send(ClientMsg::Chat("  hi\u{7}  there ".into())).unwrap();
    a.send(ClientMsg::Chat("again".into())).unwrap();
    let too_long = "x".repeat(protocol::CHAT_MAX + 500);
    b.send(ClientMsg::Chat(too_long)).unwrap();
    server.tick();
    let long = format!("player 2: {}", "x".repeat(protocol::CHAT_MAX));
    assert_eq!(chat(&a), ["player 1: hi  there".to_string(), long.clone()]);
    assert_eq!(chat(&b), ["player 1: hi  there".to_string(), long]);
    drop(b);
    server.tick();
    assert_eq!(chat(&a), ["player 2 left"]);
}

#[test]
fn chat_commands_answer_the_asker_and_set_the_time_for_all() {
    let mut server = Server::new(1, None);
    let a = join_as(&mut server, DVec3::ZERO, [1; 16]);
    let b = join_as(&mut server, DVec3::ZERO, [2; 16]);
    server.tick();
    drain(&a);
    drain(&b);
    a.send(ClientMsg::Chat("/who".into())).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(msgs.contains(&ServerMsg::Chat("here: player 1, player 2".into())));
    // (Lamps may come on meanwhile: that isn't chat.)
    assert!(drain(&b).iter().all(|m| matches!(m, ServerMsg::Lit { .. })));
    for _ in 0..CHAT_TICKS {
        server.tick();
    }
    b.send(ClientMsg::Chat("/time noon".into())).unwrap();
    server.tick();
    for end in [&a, &b] {
        let msgs = drain(end);
        let day = msgs.iter().find_map(|m| match m {
            ServerMsg::Day(d) => Some(*d),
            _ => None,
        });
        assert!((day.unwrap() - 0.5).abs() < 1e-9);
        assert!(msgs.contains(&ServerMsg::Chat("player 2 set the time to noon".into())));
    }
    assert!((server.day() - 0.5).abs() < 1e-3);
    for _ in 0..CHAT_TICKS {
        server.tick();
    }
    a.send(ClientMsg::Chat("/fly".into())).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Chat("unknown command /fly; try /help".into())));
}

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

    // It rises onto its springs and hovers.
    for _ in 0..45 {
        server.tick();
    }
    let (hover, _) = server.physics.pose(body);
    assert!(hover.y > start.y + 5.0, "hovers: {start} -> {hover}");
    assert!(
        hover.y < start.y + 60.0,
        "not flying off: {start} -> {hover}"
    );

    // Nothing drives it: W does nothing.
    a.send(ClientMsg::Drive(superbrick_common::power::Input::keys(
        superbrick_common::power::Key::W.bit(),
    )))
    .unwrap();
    for _ in 0..45 {
        server.tick();
    }
    let (ahead, _) = server.physics.pose(body);
    assert!(
        (ahead - hover).length() < 30.0,
        "stayed: {hover} -> {ahead}"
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
    use superbrick_common::orientation::Orientation;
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
                superbrick_common::colour::GREEN,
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
            kind: superbrick_common::shape::BrickKind { shape, colour },
            pos: I64Vec3::from_array(min) - lo.as_i64vec3(),
            orient,
            flags: Default::default(),
            state: 0,
        })
    };
    use superbrick_common::colour::{BLACK, COPPER};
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

#[test]
fn constructs_survive_a_restart() {
    let (dir, saves) = temp_saves("constructs");
    let (id, before) = {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::ZERO);
        server.tick();
        let tower: Vec<_> = (0..3).map(|k| tower_brick(&mut server, k)).collect();
        for b in &tower {
            a.send(ClientMsg::Edit(0, EditOp::Place(*b))).unwrap();
        }
        server.tick();
        a.send(ClientMsg::Position(DVec3::new(5.0, 1000.0, 5.0)))
            .unwrap();
        a.send(ClientMsg::Edit(0, EditOp::Remove(tower[1])))
            .unwrap();
        server.tick();
        let id = server.constructs[0].id;
        let (_, asleep) = rest(&mut server, &a, id, 120);
        assert!(asleep);
        (id, server.physics.pose(server.constructs[0].body))
    };
    let mut server = Server::new(1, Some(saves()));
    assert_eq!(server.constructs.len(), 1);
    let c = &server.constructs[0];
    assert_eq!((c.id, c.bricks.len()), (id, 1));
    let after = server.physics.pose(c.body);
    assert!(after.0.distance(before.0) < 1e-3, "{after:?} {before:?}");
    // A joining client is told about it.
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    let msgs = drain(&a);
    assert!(
        msgs.iter()
            .any(|m| matches!(m, ServerMsg::ConstructSpawn { id: i, .. } if *i == id))
    );
    // Still asleep: nothing to simulate.
    assert!(server.physics.asleep(server.constructs[0].body));
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settled_bricks_fall_again_when_their_support_goes() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    server.tick();
    drain(&a);
    // A tower of four; cut the second so the top two fall onto the stump,
    // and settle them there, unconnected: they rest on it.
    let tower: Vec<_> = (0..4).map(|k| tower_brick(&mut server, k)).collect();
    for b in &tower {
        a.send(ClientMsg::Edit(0, EditOp::Place(*b))).unwrap();
    }
    server.tick();
    a.send(ClientMsg::Position(DVec3::new(5.0, 1000.0, 5.0)))
        .unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(tower[1])))
        .unwrap();
    server.tick();
    let id = server.constructs[0].id;
    assert!(rest(&mut server, &a, id, 120).1);
    let top = tower[0].pos[1] as f64;
    let landed = settle(&mut server, &a, id, DVec3::new(5.0, top + 100.0, 60.0));
    assert_eq!(landed.len(), 2);
    assert!(server.constructs.is_empty(), "held up by resting");

    // Taking the stump away leaves them resting on nothing: they fall.
    a.send(ClientMsg::Edit(0, EditOp::Remove(tower[0])))
        .unwrap();
    server.tick();
    let msgs = drain(&a);
    let spawned = msgs.iter().find_map(|m| match m {
        ServerMsg::ConstructSpawn { bricks, .. } => Some(bricks.len()),
        _ => None,
    });
    assert_eq!(spawned, Some(2), "the two fall again");
}

#[test]
fn water_flows_back_into_holes_dug_under_it() {
    use superbrick_common::colour::WATER;
    use superbrick_common::worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    let h = server.wg.surface_height(x, z);
    let area = WorldBox {
        min: I64Vec3::new(x - 100, h - 200, z - 100),
        max: I64Vec3::new(x + 100, SEA_LEVEL + 100, z + 100),
    };
    server.load_around(area);
    // The highest non-water brick under (x + 5, z + 5): the lake bed.
    let probe = WorldBox {
        min: I64Vec3::new(x + 5, h - 200, z + 5),
        max: I64Vec3::new(x + 6, SEA_LEVEL, z + 6),
    };
    let mut bed: Option<Brick> = None;
    server.world.query(&server.reg, probe, |_, b| {
        if b.kind.colour != WATER && bed.is_none_or(|o| b.pos.y > o.pos.y) {
            bed = Some(b);
        }
    });
    let bed = bed.expect("a lake bed");
    // In quarter-unit columns.
    let q = superbrick_common::water::Q;
    let water_volume = |server: &Server| {
        let mut v = 0;
        for cz in area.min.z / 10..area.max.z / 10 {
            for cx in area.min.x / 10..area.max.x / 10 {
                for (lo, hi, _) in server
                    .world
                    .water_spans(cx, cz, area.min.y * q, area.max.y * q)
                {
                    v += hi - lo;
                }
            }
        }
        v
    };
    let before = water_volume(&server);
    a.send(ClientMsg::Position(
        bed.pos.as_dvec3() + DVec3::new(0.0, 100.0, 0.0),
    ))
    .unwrap();
    a.send(ClientMsg::Edit(1, EditOp::Remove(WireBrick::new(&bed))))
        .unwrap();
    server.tick();
    assert!(server.world.find(&server.reg, bed.key()).is_none(), "dug");
    for _ in 0..200 {
        server.tick();
        if server.flow.is_empty() {
            break;
        }
    }
    assert!(server.flow.is_empty(), "the water settles");
    let size = server.boxes_of(&bed)[0];
    let d = size.max - size.min;
    let hole = d.x / 10 * d.z / 10 * d.y * q;
    // The hole is under water now, and nothing more: the lake stays as
    // it was, its own water made good.
    assert_eq!(water_volume(&server), before + hole);
    let msgs = drain(&a);
    assert!(
        msgs.iter().any(|m| matches!(m, ServerMsg::Water { .. })),
        "clients see it fill"
    );
}

#[test]
fn bricks_dropped_in_water_float() {
    use superbrick_common::worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    assert!(
        server.wg.surface_height(x, z) < SEA_LEVEL - 30,
        "deep enough"
    );
    let raft = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: server.reg.by_name("brick_4x4").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: I64Vec3::new(x, SEA_LEVEL + 60, z),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    let k = server.lift_out(vec![raft], None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let mut lowest = f64::MAX;
    for _ in 0..TICK_HZ * 10 {
        server.tick();
        lowest = lowest.min(server.physics.pose(body).0.y);
        if server.constructs.iter().any(|c| c.id == id && c.asleep) {
            break;
        }
    }
    let (at, rot) = server.physics.pose(body);
    // Its centre is 6 above its bottom: half under, the centre near the
    // surface; and level.
    assert!(
        (at.y - SEA_LEVEL as f64).abs() < 4.0,
        "floats at the surface: {at} (dipped to {lowest})"
    );
    assert!(lowest > SEA_LEVEL as f64 - 30.0, "didn't sink: {lowest}");
    assert!((rot * DVec3::Y).y > 0.99, "level");
}

/// What a client has been told is lit: lamps and light pipes (carrying
/// any signal, of either sign).
fn lit(msgs: &[ServerMsg], lamps: &mut HashSet<[i64; 3]>, pipes: &mut HashSet<[i64; 3]>) {
    for m in msgs {
        if let ServerMsg::Lit {
            reset,
            lamps_on,
            lamps_off,
            pipes: levels,
            ..
        } = m
        {
            if *reset {
                lamps.clear();
                pipes.clear();
            }
            lamps.extend(lamps_on);
            for p in lamps_off {
                lamps.remove(p);
            }
            for &(p, l) in levels {
                if l == 0 {
                    pipes.remove(&p);
                } else {
                    pipes.insert(p);
                }
            }
        }
    }
}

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

/// Build `name` straight into the world at `p` (in front of spawn, up in
/// the air), as the demo does.
fn put(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    p: [i64; 3],
) -> Brick {
    put_with(server, name, colour, p, Default::default())
}

/// As [`put`], with these flags (natural, to hold up what's on it).
fn put_with(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    p: [i64; 3],
    flags: BrickFlags,
) -> Brick {
    let b = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: server.reg.by_name(name).unwrap(),
            colour,
        },
        pos: I64Vec3::new(p[0], 3000 + p[1], p[2] - 300),
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags,
        state: 0,
    };
    server.load_around(WorldBox {
        min: b.pos - 400,
        max: b.pos + 400,
    });
    let r = server.world.place(&server.reg, b).unwrap();
    server.touched(r.section);
    b
}

/// A switch on a battery-powered copper plate lights the light pipe
/// beside it once flipped on, for every player, and it stays lit after a
/// restart.
#[test]
fn switches_light_pipes_and_it_lasts() {
    use superbrick_common::colour as c;
    let (dir, saves) = temp_saves("logic");
    let pipe;
    let switch;
    {
        let mut server = Server::new(1, Some(saves()));
        let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
        put(&mut server, "plate_4x4", c::COPPER, [0, 0, 0]);
        put(&mut server, "battery_1x1", c::BLACK, [0, 4, 0]);
        switch = put(&mut server, "switch_off", c::RED, [20, 4, 0]);
        pipe = put(&mut server, "light_pipe_1x4", c::WHITE, [30, 4, 0])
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

/// `/weather storm` makes it storm everywhere for a while, for everyone,
/// then the weather goes back to the field's.
#[test]
fn weather_can_be_forced_for_a_while() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    let b = join(&mut server, DVec3::new(1e6, 0.0, 0.0));
    server.tick();
    drain(&a);
    drain(&b);
    let forced = |msgs: Vec<ServerMsg>| {
        msgs.into_iter()
            .filter_map(|m| match m {
                ServerMsg::Weather { forced, .. } => Some(forced),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    a.send(ClientMsg::Chat("/weather storm".into())).unwrap();
    server.tick();
    assert_eq!(forced(drain(&a)), vec![Some(Weather::Storm)]);
    assert_eq!(forced(drain(&b)), vec![Some(Weather::Storm)]);
    for _ in 0..FORCED_SECS * TICK_HZ as u64 {
        server.tick();
    }
    assert_eq!(forced(drain(&b)), vec![None]);
}

/// Toggling a switch swaps it for the other state in place, for everyone
/// who has it; toggling anything else does nothing.
#[test]
fn switches_toggle_in_place() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    // On a brick standing on the ground, so it's clear of plants.
    let base = tower_brick(&mut server, 0);
    a.send(ClientMsg::Edit(0, EditOp::Place(base))).unwrap();
    server.tick();
    drain(&a);
    let mut w = tower_brick(&mut server, 1);
    let mut b = w.brick(&server.reg).unwrap();
    b.kind.shape = server.reg.by_name("switch_off").unwrap();
    w = WireBrick::new(&b);
    a.send(ClientMsg::Edit(0, EditOp::Place(w))).unwrap();
    server.tick();
    assert_eq!(edits(&drain(&a)).len(), 1);
    a.send(ClientMsg::Toggle(w)).unwrap();
    server.tick();
    let e = edits(&drain(&a));
    let on = server.reg.by_name("switch_on").unwrap();
    assert_eq!(e.len(), 2);
    assert!(matches!(e[0].2, EditOp::Remove(_)));
    assert!(matches!(e[1].2, EditOp::Place(p) if p.brick(&server.reg).unwrap().kind.shape == on));
    // A plain brick isn't a switch.
    a.send(ClientMsg::Toggle(base)).unwrap();
    server.tick();
    assert!(edits(&drain(&a)).is_empty());
}

/// Dev aid: builds a small logic demo near spawn into a save, for
/// screenshots: `SUPERBRICK_DEMO=dir cargo test -p superbrick-server
/// logic_demo -- --ignored`, then run the client with
/// `SUPERBRICK_SAVES=dir`. Two switches feed an AND gate, then a NOT gate
/// and a lamp, all on a powered copper deck.
#[test]
#[ignore]
fn logic_demo() {
    use superbrick_common::orientation::{Dir, Orientation};
    let root = std::path::PathBuf::from(std::env::var("SUPERBRICK_DEMO").unwrap());
    let seed: u64 = std::env::var("SUPERBRICK_SEED")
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
        |name: &str, colour: superbrick_common::shape::Colour, p: [i64; 3], orient: Orientation| {
            let b = Brick {
                kind: superbrick_common::shape::BrickKind {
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
    use superbrick_common::colour as c;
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
    put("light_pipe_1x4", c::WHITE, [80, 4, 30], east);
    put("light_pipe_1x4", c::WHITE, [80, 4, 60], east);
    put("gate_and", c::DARK_GREY, [100, 4, 40], east);
    // Its output, a NOT gate, and a lamp on that.
    put("light_pipe_1x4", c::WHITE, [120, 4, 40], east);
    put("gate_not", c::DARK_GREY, [160, 4, 40], east);
    put("light_pipe_1x4", c::WHITE, [180, 4, 40], east);
    put("round_brick_1x1", c::LAMP, [220, 4, 40], flat);
    // A daylight sensor straight onto a pipe and a lamp.
    put("daylight_sensor", c::WHITE, [70, 4, 90], flat);
    put("light_pipe_1x4", c::WHITE, [80, 4, 90], east);
    put("round_brick_1x1", c::LAMP, [120, 4, 90], flat);
    // A lamp on a relay, closed by a switch's pipe.
    put("relay", c::BLACK, [140, 4, 90], flat);
    put("round_brick_1x1", c::LAMP, [150, 8, 100], flat);
    put("light_pipe_1x2", c::WHITE, [160, 4, 90], east);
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
    let holder_a = put("fiber_holder", c::RED, [190, 4, 110], facing(Dir::PosX));
    let holder_b = put("fiber_holder", c::RED, [450, 4, 110], facing(Dir::NegX));
    put("light_pipe_1x4", c::WHITE, [460, 4, 110], east);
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

    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let exit = |b: &Brick| {
        let (p, d, _) = superbrick_common::cable::exit(&reg, b).unwrap();
        (p, d)
    };
    use superbrick_common::cable::{Cable, CableKind};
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
            kind: superbrick_common::shape::BrickKind {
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
    let ex = |b: &Brick| superbrick_common::cable::exits(&server.reg, b).unwrap().0;
    let wire = superbrick_common::cable::string(
        &ex(&g_a),
        &ex(&g_b),
        CableKind::Wire,
        c::BLACK,
        |x, z, lo, hi| {
            superbrick_common::cable::column_top(&server.reg, &server.world, x, z, lo, hi)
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
    use superbrick_common::colour as c;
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
/// lamp on copper apart from it, and a fibre between two holders carries a
/// switch's signal to a light pipe. Cables not plugged into connectors are
/// refused, and taking a connector away takes its cable down.
#[test]
fn cables_carry_power_and_signals() {
    use superbrick_common::cable::{self, Cable, CableKind};
    use superbrick_common::colour as c;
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
    let holder_a = put(&mut server, "fiber_holder", c::RED, [20, 4, 0]);
    put_with(
        &mut server,
        "plate_4x4",
        c::COPPER,
        [300, 0, 0],
        BrickFlags::NATURAL,
    );
    let lamp = put(&mut server, "round_brick_1x1", c::LAMP, [300, 4, 0])
        .pos
        .to_array();
    let plug_b = put(&mut server, "wire_connector", c::RED, [320, 4, 20]);
    let holder_b = put(&mut server, "fiber_holder", c::RED, [320, 4, 0]);
    let pipe = put(&mut server, "light_pipe_1x2", c::WHITE, [330, 4, 0])
        .pos
        .to_array();
    let reg = superbrick_common::shape::ShapeRegistry::builtin();
    let exit = |b: &Brick| {
        let (p, d, _) = cable::exit(&reg, b).unwrap();
        (p, d)
    };
    let wire = Cable::new(exit(&plug_a), exit(&plug_b), CableKind::Wire, c::BLACK);
    let fibre = Cable::new(
        exit(&holder_a),
        exit(&holder_b),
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
    // A wire between holders: refused too.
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

/// A piece turned by `orient` whose bounds start at `min`.
fn piece(
    reg: &ShapeRegistry,
    name: &str,
    colour: superbrick_common::shape::Colour,
    orient: superbrick_common::orientation::Orientation,
    min: I64Vec3,
) -> Brick {
    // "key_w" and the like: a key sensor set to that key; "key_w-" one
    // driving at -100%.
    let (name, back) = name.strip_suffix('-').map_or((name, false), |n| (n, true));
    let (shape, mut state) = reg
        .by_name(name)
        .map(|s| (s, 0))
        .or_else(|| superbrick_common::migrate::shape(reg, name))
        .unwrap_or_else(|| panic!("{name}"));
    if back {
        use superbrick_common::power::{Key, key_state};
        state = key_state(Key::of_state(state), -1.0);
    }
    let lo = reg.get(shape).unwrap().placed_bounds(orient).min;
    Brick {
        kind: superbrick_common::shape::BrickKind { shape, colour },
        pos: min - lo.as_i64vec3(),
        orient,
        flags: Default::default(),
        state,
    }
}

/// The turn that points a piece's front (-z) along `d`.
fn facing(d: superbrick_common::orientation::Dir) -> superbrick_common::orientation::Orientation {
    use superbrick_common::orientation::{Dir, Orientation};
    (0..4)
        .map(Orientation::yaw)
        .find(|o| o.apply_dir(Dir::NegZ) == d)
        .unwrap()
}

/// The `k`-th of `b`'s cable exits facing `d`: for a motor facing that
/// way, 0 is its forward input and 1 its backward.
fn exit_of(
    reg: &ShapeRegistry,
    b: &Brick,
    d: superbrick_common::orientation::Dir,
    k: usize,
) -> (I64Vec3, superbrick_common::orientation::Dir) {
    cable::exits(reg, b)
        .unwrap_or_else(|| panic!("{b:?} takes no cable"))
        .0
        .into_iter()
        .filter(|e| e.1 == d)
        .nth(k)
        .unwrap_or_else(|| panic!("{b:?} has no exit {k} facing {d:?}"))
}

/// A fibre between two exits.
fn fiber(
    a: (I64Vec3, superbrick_common::orientation::Dir),
    b: (I64Vec3, superbrick_common::orientation::Dir),
) -> Cable {
    Cable::new(
        a,
        b,
        cable::CableKind::Fiber,
        superbrick_common::colour::WHITE,
    )
}

/// A showroom vehicle: its name, bricks, the fibres between them, and its
/// seat.
type Vehicle = (&'static str, Vec<Brick>, Vec<Cable>, Brick);

/// The vehicles of the showroom, each its bricks with `at` the bottom
/// corner of its footprint (where its wheels or plates meet the ground),
/// and its seat. All face -z, and are driven by key sensors (§5.3) wired
/// to their motors: W and S forwards and back, A and D turning by running
/// their sides against each other, and the helicopter's Space and Shift
/// up and down.
fn vehicles(reg: &ShapeRegistry, at: I64Vec3) -> Vec<Vehicle> {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    let id = Orientation::IDENTITY;
    let v = |x: i64, y: i64, z: i64| at + I64Vec3::new(x, y, z);
    let key = |name: &str, x: i64, y: i64, z: i64| piece(reg, name, c::DARK_GREY, id, v(x, y, z));
    let mut out = Vec::new();

    // A hovercraft: a copper deck with a seat and a windscreen, and at its
    // back two motors on pillars, each turning a propeller that pushes it.
    // Each pillar is copper, topped with a wire connector the motor takes
    // its power from.
    // Forwards they push it forwards; one each way turns it.
    {
        let mut b = vec![
            piece(reg, "plate_8x8", c::COPPER, id, v(0, 0, 0)),
            piece(reg, "plate_4x8", c::COPPER, facing(Dir::NegX), v(0, 0, 80)),
        ];
        let seat = piece(reg, "seat_2x2", c::BLACK, id, v(30, 4, 50));
        b.push(seat);
        b.push(piece(reg, "slope_2x2", c::WHITE, id, v(30, 4, 30)));
        b.push(piece(reg, "battery_2x2", c::BLACK, id, v(30, 4, 10)));
        let mut motors = Vec::new();
        for x in [0, 60] {
            // Across the deck's seam, holding it together.
            b.push(piece(reg, "brick_2x4", c::COPPER, id, v(x, 4, 70)));
            b.push(piece(reg, "plate_2x4", c::COPPER, id, v(x, 16, 70)));
            b.push(piece(reg, "wire_connector", c::DARK_GREY, id, v(x, 20, 70)));
            let m = piece(reg, "motor", c::DARK_GREY, facing(Dir::PosZ), v(x, 28, 70));
            b.push(m);
            motors.push(m);
            b.push(piece(reg, "propeller", c::WHITE, id, v(x - 20, 8, 110)));
        }
        // Key sensors up on copper stacks before the motors (a motor
        // passes no power on, so they can't sit on it), level with the
        // motors' sides. Each wires to both motors, which add up what
        // they're sent: W forwards (+100%), S back (-100%), A (+100%) and
        // D (-100%) straight to the right motor, and to the left one
        // added up and turned the other way by an inverter on a little
        // tower beside it.
        for x in [0, 60] {
            for y in [4, 16, 28] {
                b.push(piece(reg, "brick_2x4", c::COPPER, id, v(x, y, 30)));
            }
        }
        let (w, s, a, d) = (
            key("key_w", 0, 40, 50),
            key("key_s-", 0, 40, 30),
            key("key_a", 60, 40, 50),
            key("key_d-", 60, 40, 30),
        );
        b.extend([w, s, a, d]);
        b.push(piece(reg, "brick_2x2", c::COPPER, id, v(20, 4, 70)));
        b.push(piece(reg, "brick_2x2", c::COPPER, id, v(20, 16, 70)));
        b.push(piece(reg, "plate_2x2", c::COPPER, id, v(20, 28, 70)));
        let inv = piece(reg, "inverter", c::PURPLE, id, v(20, 32, 70));
        b.push(inv);
        let (left, right) = (motors[0], motors[1]);
        let input = |m: &Brick, d: Dir, k| exit_of(reg, m, d, k);
        let side = |k: &Brick, d: Dir| exit_of(reg, k, d, 0);
        let (out_l, in_l) = (Dir::NegX, Dir::PosX);
        let (inv_in, inv_out) = (Dir::NegZ, Dir::PosZ);
        let cables = vec![
            fiber(side(&w, out_l), input(&left, out_l, 0)),
            fiber(side(&w, in_l), input(&right, out_l, 0)),
            fiber(side(&s, out_l), input(&left, out_l, 1)),
            fiber(side(&s, in_l), input(&right, out_l, 1)),
            fiber(side(&a, in_l), input(&right, in_l, 0)),
            fiber(side(&d, in_l), input(&right, in_l, 1)),
            fiber(side(&a, out_l), side(&inv, inv_in)),
            fiber(side(&d, out_l), side(&inv, inv_in)),
            fiber(side(&inv, inv_out), input(&left, in_l, 0)),
        ];
        out.push(("hovercraft", b, cables, seat));
    }

    // A copper chassis on which motors at its corners turn wheels.
    let chassis = |b: &mut Vec<Brick>| {
        b.push(piece(reg, "plate_8x8", c::COPPER, id, v(0, 16, 0)));
        b.push(piece(
            reg,
            "plate_4x8",
            c::COPPER,
            facing(Dir::NegX),
            v(0, 16, 80),
        ));
        // Under the seam, holding them together.
        b.push(piece(
            reg,
            "plate_2x8",
            c::COPPER,
            facing(Dir::NegX),
            v(0, 12, 70),
        ));
    };
    // Wheels on axles out of either side at axle height (30, z + 10): the
    // part at the side `x` (its face there), looking out along `d`.
    let side = |b: &mut Vec<Brick>, x: i64, z: i64, d: Dir| {
        let (ax, wx) = if d == Dir::NegX {
            (x - 20, x - 40)
        } else {
            (x, x + 20)
        };
        b.push(piece(reg, "axle_1", c::BLACK, facing(d), v(ax, 20, z)));
        b.push(piece(reg, "wheel", c::BLACK, facing(d), v(wx, 0, z - 20)));
    };
    // The motors on the left are the right's mirror image: running
    // forwards, they'd roll it back. So W runs the left ones backwards
    // and the right ones forwards; A runs both forwards, turning it left.
    // Each key sensor drives a motor's side through fibres, the key
    // sensors in a row in front of the motors they drive; `row` is the
    // keys at two of the left motor's inputs, then two of the right's
    // (a "-" after one: it drives at -100%). A motor adds up what all its
    // inputs carry.
    let keys = |b: &mut Vec<Brick>,
                cables: &mut Vec<Cable>,
                z: i64,
                row: [&str; 4],
                toward: Dir,
                left: Brick,
                right: Brick| {
        for (n, name) in row.into_iter().enumerate() {
            let k = key(name, 20 * n as i64, 20, z);
            b.push(k);
            let back = superbrick_common::orientation::Dir::from_vec(-toward.vec()).unwrap();
            let input = match n {
                0 => exit_of(reg, &left, back, 0),
                1 => exit_of(reg, &left, back, 1),
                2 => exit_of(reg, &right, back, 1),
                _ => exit_of(reg, &right, back, 0),
            };
            cables.push(fiber(exit_of(reg, &k, toward, 0), input));
        }
    };

    // A buggy: a motor turning each wheel, two rows of key sensors
    // between, the seat and battery up on the motors. A wire connector on
    // each motor: the back ones beside the battery, wired to the front.
    {
        let mut b = Vec::new();
        let mut cables = Vec::new();
        chassis(&mut b);
        let mut m = Vec::new();
        for z in [0, 100] {
            let (l, r) = (
                piece(reg, "motor", c::DARK_GREY, facing(Dir::NegX), v(0, 20, z)),
                piece(reg, "motor", c::DARK_GREY, facing(Dir::PosX), v(40, 20, z)),
            );
            b.extend([l, r]);
            m.push((l, r));
            side(&mut b, 0, z, Dir::NegX);
            side(&mut b, 80, z, Dir::PosX);
        }
        let ((lf, rf), (lr, rr)) = (m[0], m[1]);
        keys(
            &mut b,
            &mut cables,
            30,
            ["key_w-", "key_s", "key_w", "key_s-"],
            Dir::NegZ,
            lf,
            rf,
        );
        keys(
            &mut b,
            &mut cables,
            70,
            ["key_a", "key_d-", "key_d-", "key_a"],
            Dir::PosZ,
            lr,
            rr,
        );
        // The front motors' inputs joined to the back ones'.
        for k in 0..2 {
            cables.push(fiber(
                exit_of(reg, &lf, Dir::PosZ, k),
                exit_of(reg, &lr, Dir::NegZ, k),
            ));
            cables.push(fiber(
                exit_of(reg, &rf, Dir::PosZ, k),
                exit_of(reg, &rr, Dir::NegZ, k),
            ));
        }
        let seat = piece(reg, "seat_2x2", c::BLACK, id, v(30, 40, 0));
        b.push(seat);
        b.push(piece(reg, "battery_2x2", c::BLACK, id, v(30, 40, 100)));
        for x in [10, 50] {
            let (front, back) = (
                piece(reg, "wire_connector", c::DARK_GREY, id, v(x, 40, 0)),
                piece(reg, "wire_connector", c::DARK_GREY, id, v(x, 40, 100)),
            );
            b.extend([front, back]);
            cables.push(Cable::new(
                exit_of(reg, &front, Dir::PosZ, 0),
                exit_of(reg, &back, Dir::NegZ, 0),
                cable::CableKind::Wire,
                c::BLACK,
            ));
        }
        b.push(piece(reg, "slope_2x2", c::YELLOW, id, v(10, 48, 0)));
        // And one on the chassis, for the key sensors.
        b.push(piece(reg, "battery_2x2", c::BLACK, id, v(30, 20, 50)));
        out.push(("buggy", b, cables, seat));
    }

    // A cart: motors on its back wheels only; its front wheels turn
    // freely in bearings. A connector on each motor, a solar panel on
    // that: it runs on sunshine.
    {
        let mut b = Vec::new();
        let mut cables = Vec::new();
        chassis(&mut b);
        b.push(piece(
            reg,
            "bearing",
            c::LIGHT_GREY,
            facing(Dir::NegX),
            v(0, 20, 0),
        ));
        b.push(piece(
            reg,
            "bearing",
            c::LIGHT_GREY,
            facing(Dir::PosX),
            v(60, 20, 0),
        ));
        side(&mut b, 0, 0, Dir::NegX);
        side(&mut b, 80, 0, Dir::PosX);
        let (l, r) = (
            piece(reg, "motor", c::DARK_GREY, facing(Dir::NegX), v(0, 20, 100)),
            piece(
                reg,
                "motor",
                c::DARK_GREY,
                facing(Dir::PosX),
                v(40, 20, 100),
            ),
        );
        b.extend([l, r]);
        side(&mut b, 0, 100, Dir::NegX);
        side(&mut b, 80, 100, Dir::PosX);
        // Two rows of key sensors before the motors: the near row wired
        // from their backs to the motors in front of them, the far row
        // from their tops, each to the motor that sends that way (a motor
        // adds up the inputs it shares).
        keys(
            &mut b,
            &mut cables,
            60,
            ["key_s", "key_w-", "key_d-", "key_a"],
            Dir::PosZ,
            l,
            r,
        );
        let ins = |m: &Brick, k| exit_of(reg, m, Dir::NegZ, k);
        for (n, (name, to)) in ["key_a", "key_d-", "key_s-", "key_w"]
            .into_iter()
            .zip([ins(&l, 0), ins(&l, 1), ins(&r, 1), ins(&r, 0)])
            .enumerate()
        {
            let k = key(name, 20 * n as i64, 20, 40);
            b.push(k);
            cables.push(fiber(exit_of(reg, &k, Dir::PosY, 0), to));
        }
        let seat = piece(reg, "seat_2x2", c::BLACK, id, v(30, 20, 20));
        b.push(seat);
        for x in [0, 60] {
            b.push(piece(
                reg,
                "wire_connector",
                c::DARK_GREY,
                id,
                v(x, 40, 100),
            ));
            b.push(piece(reg, "solar_panel_2x2", c::BLACK, id, v(x, 48, 100)));
            // And on the chassis, for the key sensors.
            b.push(piece(reg, "solar_panel_2x2", c::BLACK, id, v(x, 20, 20)));
        }
        out.push(("cart", b, cables, seat));
    }

    // A helicopter: a motor stood on end on a copper deck, with a battery,
    // turning a rotor over the seat (on a wire connector, which powers the
    // motor). Space runs it forwards, lifting it;
    // Shift backwards, letting it down; neither holds it where it is.
    {
        let up = Orientation::nearest(glam::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2));
        let seat = piece(reg, "seat_2x2", c::RED, id, v(30, 12, 50));
        let motor = piece(reg, "motor", c::DARK_GREY, up, v(30, 4, 30));
        let (space, shift) = (key("key_space", 10, 4, 30), key("key_shift-", 50, 4, 30));
        let b = vec![
            piece(reg, "plate_8x8", c::COPPER, id, v(0, 0, 0)),
            motor,
            piece(reg, "rotor", c::DARK_GREY, up, v(-20, 44, -20)),
            piece(reg, "battery_2x2", c::BLACK, id, v(0, 4, 0)),
            piece(reg, "wire_connector", c::DARK_GREY, id, v(30, 4, 50)),
            seat,
            piece(reg, "slope_2x2", c::RED, id, v(30, 4, 0)),
            space,
            shift,
        ];
        let cables = vec![
            fiber(
                exit_of(reg, &space, Dir::PosY, 0),
                exit_of(reg, &motor, Dir::NegX, 0),
            ),
            fiber(
                exit_of(reg, &shift, Dir::PosY, 0),
                exit_of(reg, &motor, Dir::PosX, 1),
            ),
        ];
        out.push(("helicopter", b, cables, seat));
    }
    out
}

/// Build the showroom in front of spawn: a flat floor of natural plates
/// high over the hillside (clear of trees, so how the vehicles drive
/// doesn't hang on where they land), each vehicle dropped onto it as a
/// loose construct, settled. Returns their construct ids and seats.
fn showroom(server: &mut Server) -> Vec<(&'static str, u32, Brick)> {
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
                superbrick_common::colour::GREEN,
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
    for (k, x) in [-250i64, 0, 250, -750].into_iter().enumerate() {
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

/// The showroom's machines, built on the ground behind spawn: a crane
/// (a turntable on a motor stood on end, a jib on that) and a windmill (a
/// copper tower, a motor on top driving a turntable that faces out, two
/// sails across it), each on a natural plate with a solar panel. Returns
/// each one's bricks, as placed.
fn machines(server: &mut Server) -> Vec<(&'static str, Vec<Brick>)> {
    use std::f64::consts::FRAC_PI_2;
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    let reg = ShapeRegistry::builtin();
    let spawn = server.spawn().as_i64vec3();
    let up = Orientation::nearest(glam::DQuat::from_rotation_x(FRAC_PI_2));
    let face_up = Orientation::nearest(glam::DQuat::from_rotation_x(-FRAC_PI_2));
    let across = Orientation::nearest(
        glam::DQuat::from_rotation_z(FRAC_PI_2) * glam::DQuat::from_rotation_x(FRAC_PI_2),
    );
    let id = Orientation::IDENTITY;
    let crane = |at: I64Vec3| {
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let mut b = vec![
            piece(&reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
            piece(&reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
            piece(&reg, "wire_connector", c::DARK_GREY, id, v(0, 4, 20)),
            piece(&reg, "motor", c::DARK_GREY, up, v(20, 4, 20)),
            piece(&reg, "turntable", c::YELLOW, face_up, v(20, 44, 20)),
            piece(&reg, "brick_2x4", c::YELLOW, id, v(20, 64, 10)),
            piece(&reg, "plate_2x8", c::YELLOW, id, v(20, 76, -30)),
            piece(&reg, "brick_1x1", c::DARK_GREY, id, v(20, 64, -30)),
        ];
        b[0].flags = BrickFlags::NATURAL;
        b
    };
    let windmill = |at: I64Vec3| {
        let v = |x, y, z| at + I64Vec3::new(x, y, z);
        let mut b = vec![
            piece(&reg, "plate_4x4", c::COPPER, id, v(0, 0, 0)),
            piece(&reg, "solar_panel_2x2", c::DARK_BLUE, id, v(0, 4, 0)),
        ];
        // A copper pillar, a connector on top for the motor.
        for k in 0..5 {
            b.push(piece(
                &reg,
                "brick_2x2",
                c::COPPER,
                id,
                v(20, 4 + 12 * k, 0),
            ));
        }
        b.push(piece(&reg, "plate_2x2", c::COPPER, id, v(20, 64, 0)));
        b.push(piece(
            &reg,
            "wire_connector",
            c::DARK_GREY,
            id,
            v(20, 68, 0),
        ));
        b.extend([
            piece(&reg, "motor", c::DARK_GREY, facing(Dir::PosZ), v(20, 76, 0)),
            piece(&reg, "turntable", c::YELLOW, id, v(20, 76, 40)),
            piece(&reg, "plate_2x8", c::WHITE, up, v(20, 46, 60)),
            piece(&reg, "plate_2x8", c::WHITE, across, v(-10, 76, 64)),
        ]);
        b[0].flags = BrickFlags::NATURAL;
        b
    };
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
                crane(at)
            } else {
                windmill(at)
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
    use superbrick_common::kinetic;
    use superbrick_common::power::Key;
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
            "hovercraft" | "helicopter" => (0, 0),
            "buggy" => (4, 4),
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
        ClientMsg::Drive(superbrick_common::power::Input::keys(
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
        assert_eq!(
            lit(&a, id),
            Some(Vec::new()),
            "{name}'s fibres go dark when left"
        );
        drain(&a);
    }
}

/// A buggy whose tyres stand on steps by their outer edges (the ground
/// under their middles a step lower: stepped hillsides do this) still has
/// its wheels' grip and drives, not resting on its frictionless tyres.
#[test]
fn a_buggy_astride_steps_still_drives() {
    use superbrick_common::kinetic::KineticKind;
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
            superbrick_common::colour::GREEN,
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
    a.send(ClientMsg::Drive(superbrick_common::power::Input::keys(
        superbrick_common::power::Key::W.bit(),
    )))
    .unwrap();
    for _ in 0..60 {
        server.tick();
    }
    let (now, _) = server.physics.pose(body);
    let gone = (now - start).dot(rot * DVec3::NEG_Z);
    assert!(gone > 100.0, "drives on: {gone} from {start} to {now}");
}

/// Writes a world with the showroom's vehicles parked on the ground near
/// spawn to `$SUPERBRICK_SAVES/seed-<SUPERBRICK_SEED>` (default 2): run with
/// `--ignored`. It won't touch a world that's already there.
#[test]
#[ignore]
fn showroom_world() {
    let root = std::path::PathBuf::from(std::env::var("SUPERBRICK_SAVES").unwrap());
    let seed: u64 = std::env::var("SUPERBRICK_SEED")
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

/// A raft dropped on the sea floats upright without rocking over (its
/// lift is spread over its hull, so it's righted wherever it dips), and
/// rises and falls with the swell, kept awake by it.
#[test]
fn a_raft_drifts_down_a_river() {
    use superbrick_common::worldgen::{SEA_LEVEL, WorldGen};
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    // A wide, straight-ish stretch of river above the sea.
    let (x, z, river) = (0..40000)
        .map(|i| (-10000 + (i % 200) * 101, -10000 + (i / 200) * 103))
        .find_map(|(x, z)| {
            let r = wg.river(x, z)?;
            (r.wet()
                && r.off < 5.0
                && r.width > 30.0
                && (40.0..70.0).contains(&r.speed)
                && r.level > SEA_LEVEL
                && wg.water_level(x, z) == r.level)
                .then_some((x, z, r))
        })
        .expect("a running river");
    let mut server = Server::new(1, None);
    // Watching from the bank, out of the way.
    let side = DVec2::new(-river.dir.y, river.dir.x) * 150.0;
    let a = join(
        &mut server,
        DVec3::new(x as f64 + side.x, 0.0, z as f64 + side.y),
    );
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let deck = I64Vec3::new(x - 20, river.level + 10, z - 20);
    let k = server.lift_out(
        vec![piece(
            &reg,
            "plate_4x4",
            c::MEDIUM_BLUE,
            Orientation::IDENTITY,
            deck,
        )],
        None,
    );
    let body = server.constructs[k].body;
    let (start, _) = server.physics.pose(body);
    for _ in 0..TICK_HZ * 3 {
        server.tick();
    }
    let (end, _) = server.physics.pose(body);
    let moved = DVec2::new(end.x - start.x, end.z - start.z);
    let along = moved.dot(river.dir);
    eprintln!(
        "drifted {moved:?}, {along:.0} downstream at {:.0}/s",
        river.speed
    );
    assert!(along > river.speed * 0.5, "carried downstream: {along}");
    assert!((end.y - river.level as f64).abs() < 30.0, "afloat: {end}");
    drain(&a);
}

#[test]
fn a_raft_floats_upright_and_rides_the_swell() {
    use superbrick_common::worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    // A raft: a deck of plates, a seat, a windscreen.
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    let reg = ShapeRegistry::builtin();
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 30 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let bricks = vec![
        piece(&reg, "plate_8x8", c::MEDIUM_BLUE, id, v(0, 0, 0)),
        piece(
            &reg,
            "plate_4x8",
            c::MEDIUM_BLUE,
            facing(Dir::NegX),
            v(0, 0, 80),
        ),
        piece(&reg, "seat_2x2", c::BLACK, id, v(30, 4, 50)),
        piece(&reg, "slope_2x2", c::WHITE, id, v(30, 4, 30)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(0, 4, 70)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(40, 4, 70)),
    ];
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let mut least_up = 1.0f64;
    // Settling, then riding the swell: its height against the swell's
    // where it is.
    let mut ride = Vec::new();
    for t in 0..TICK_HZ * 20 {
        server.tick();
        let (at, rot) = server.physics.pose(body);
        least_up = least_up.min((rot * DVec3::Y).y);
        if t >= TICK_HZ * 8 {
            let look = superbrick_common::weather::at(1, at.x, at.z, server.weather_secs(), None);
            let sea = superbrick_common::swell::Sea::at(1, at.x, at.z, look);
            ride.push((at.y, sea.height(at.x, at.z, server.weather_secs())));
        }
    }
    let (at, rot) = server.physics.pose(body);
    assert!(least_up > 0.8, "rocked over: up dipped to {least_up}");
    assert!((rot * DVec3::Y).y > 0.97, "level: {:?}", rot * DVec3::Y);
    assert!(
        (at.y - SEA_LEVEL as f64).abs() < 30.0,
        "floats at the surface: {at}"
    );
    assert!(
        !server.constructs.iter().any(|c| c.id == id && c.asleep),
        "awake on the swell"
    );
    // It rises and falls with the swell.
    let n = ride.len() as f64;
    let (my, ms) = (
        ride.iter().map(|r| r.0).sum::<f64>() / n,
        ride.iter().map(|r| r.1).sum::<f64>() / n,
    );
    let cov: f64 = ride.iter().map(|r| (r.0 - my) * (r.1 - ms)).sum();
    let (vy, vs): (f64, f64) = (
        ride.iter().map(|r| (r.0 - my).powi(2)).sum(),
        ride.iter().map(|r| (r.1 - ms).powi(2)).sum(),
    );
    let corr = cov / (vy * vs).sqrt();
    let swing = vy.sqrt() / vs.sqrt();
    eprintln!("ride: correlation {corr:.2}, swing {swing:.2}of the swell's");
    assert!(
        corr > 0.7 && swing > 0.5 && swing < 1.5,
        "rides the swell: {corr} {swing}"
    );
    drain(&a);
}

/// How a ship fares out on a great ocean in `weather`: the least its mast
/// pointed up (1 upright, 0 on its side, -1 over) and how far it went up and
/// down (units), in a minute (or until it's over).
fn voyage(weather: superbrick_common::weather::Weather) -> (f64, f64) {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::worldgen::SEA_LEVEL;
    use superbrick_common::worldgen::biome::Ocean;
    let (x, z) = Ocean::Any.nearest(1, 0.0, 0.0).unwrap();
    let (x, z) = ((x as i64 / 10) * 10, (z as i64 / 10) * 10);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    server.forced = Some((weather, u64::MAX));
    for _ in 0..5 {
        server.tick();
    }
    let reg = ShapeRegistry::builtin();
    // 2.4 m by 6.4 m: a hull two bricks deep, a cabin and a mast.
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 10 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let mut bricks = Vec::new();
    for j in 0..8 {
        for i in 0..3 {
            for k in 0..2 {
                let at = v(i * 80, k * 12, j * 80);
                bricks.push(piece(&reg, "brick_8x8", c::BROWN, id, at));
            }
        }
    }
    bricks.push(piece(&reg, "brick_8x8", c::WHITE, id, v(80, 24, 160)));
    for k in 0..6 {
        bricks.push(piece(
            &reg,
            "brick_2x2",
            c::BROWN,
            id,
            v(110, 24 + 12 * k, 320),
        ));
    }
    let k = server.lift_out(bricks, None);
    let body = server.constructs[k].body;
    let (mut least, mut low, mut high) = (1.0f64, f64::MAX, f64::MIN);
    for t in 0..TICK_HZ * 60 {
        server.tick();
        drain(&a);
        let (at, rot) = server.physics.pose(body);
        if least < 0.0 {
            break;
        }
        if t > TICK_HZ * 5 {
            least = least.min((rot * DVec3::Y).y);
            (low, high) = (low.min(at.y), high.max(at.y));
        }
    }
    eprintln!("{weather:?}: up {least:.2}, from {low:.0} to {high:.0}");
    (least, high - low)
}

/// Out on a great ocean a good ship rides it out in fair weather, but a
/// storm's waves throw it on its side.
#[test]
fn ocean_storms_roll_ships_over() {
    use superbrick_common::weather::Weather;
    let (up, swing) = voyage(Weather::Clear);
    assert!(up > 0.9 && swing < 100.0, "{up} {swing}");
    let (up, swing) = voyage(Weather::Storm);
    assert!(up < 0.3 && swing > 200.0, "{up} {swing}");
}

/// A raft like the one above (a deck, a seat, a windscreen) with its
/// corner at (x, z), lifted out over the sea to fall in.
fn raft(server: &mut Server, x: i64, z: i64) -> (u32, rapier3d::prelude::RigidBodyHandle) {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    use superbrick_common::worldgen::SEA_LEVEL;
    let reg = ShapeRegistry::builtin();
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 30 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let bricks = vec![
        piece(&reg, "plate_8x8", c::MEDIUM_BLUE, id, v(0, 0, 0)),
        piece(
            &reg,
            "plate_4x8",
            c::MEDIUM_BLUE,
            facing(Dir::NegX),
            v(0, 0, 80),
        ),
        piece(&reg, "seat_2x2", c::BLACK, id, v(30, 4, 50)),
        piece(&reg, "slope_2x2", c::WHITE, id, v(30, 4, 30)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(0, 4, 70)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(40, 4, 70)),
    ];
    let k = server.lift_out(bricks, None);
    (server.constructs[k].id, server.constructs[k].body)
}

/// A raft sent along past another leaves a wake that rocks it, more than
/// the swell alone does; and the server tells the client how it stirred
/// the water.
#[test]
fn a_moving_raft_leaves_a_wake_that_rocks_another() {
    let (x, z) = (-1900, -600);
    // How much the still raft rocks (its tilting speed, root mean
    // square, rad/s) while the other passes, or sits still, beside it.
    let rocking = |moves: bool| {
        let mut server = Server::new(1, None);
        let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
        for _ in 0..5 {
            server.tick();
        }
        drain(&a);
        let (_, still) = raft(&mut server, x, z);
        let (_, mover) = raft(&mut server, x - 700, z + 160);
        // Settle.
        for _ in 0..TICK_HZ * 6 {
            server.tick();
        }
        let mut stirred = 0;
        let mut sum = 0.0;
        let mut n = 0;
        for t in 0..TICK_HZ * 8 {
            if moves && t < TICK_HZ * 5 {
                server
                    .physics
                    .set_course(mover, DVec3::new(280.0, 0.0, 0.0));
            }
            server.tick();
            let w = server.physics.spin(still);
            // While its wake goes by.
            if (TICK_HZ * 2..TICK_HZ * 6).contains(&t) {
                sum += w.x * w.x + w.z * w.z;
                n += 1;
            }
            stirred += drain(&a)
                .iter()
                .filter(|m| matches!(m, ServerMsg::Waves(p) if !p.is_empty()))
                .count();
        }
        let (at, _) = server.physics.pose(mover);
        ((sum / n as f64).sqrt(), stirred, at)
    };
    let (calm, calm_stirs, _) = rocking(false);
    let (wake, stirs, end) = rocking(true);
    eprintln!(
        "rocking: {calm:.4} still, {wake:.4} in the wake; {calm_stirs} / {stirs} ticks stirred; mover ended at {end}"
    );
    assert!(end.x > (x + 400) as f64, "it went past: {end}");
    assert!(
        stirs > TICK_HZ as usize * 3,
        "the client heard of the stirring: {stirs}"
    );
    assert!(
        wake > calm * 1.5,
        "rocked by the wake: {wake} against {calm}"
    );
    // Gently.
    assert!(wake < 0.5, "{wake}");
}

/// A hovercraft driven over the sea presses a wake into it, the client is
/// told, and it rides over it as it did; parked, it stirs nothing.
#[test]
fn a_hovercraft_leaves_a_wake() {
    use superbrick_common::power::Key;
    use superbrick_common::worldgen::SEA_LEVEL;
    // Open sea for a good way ahead (-z).
    let (x, z) = (3000, -3000);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) =
        vehicles(&reg, I64Vec3::new(x, SEA_LEVEL + 20, z)).swap_remove(0);
    let at = I64Vec3::new(x, SEA_LEVEL, z);
    server.load_around(WorldBox {
        min: at - 400,
        max: at + 400,
    });
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    for _ in 0..TICK_HZ * 3 {
        server.tick();
    }
    let (start, _) = server.physics.pose(body);
    a.send(ClientMsg::Position(start)).unwrap();
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&seat),
    })
    .unwrap();
    // Sitting still on its cushion.
    for _ in 0..TICK_HZ * 8 {
        server.tick();
    }
    drain(&a);
    for _ in 0..TICK_HZ {
        server.tick();
    }
    let parked: usize = drain(&a)
        .iter()
        .map(|m| match m {
            ServerMsg::Waves(p) => p.len(),
            _ => 0,
        })
        .sum();
    let (hovering, _) = server.physics.pose(body);
    // Off it goes.
    a.send(ClientMsg::Drive(superbrick_common::power::Input::keys(
        Key::W.bit(),
    )))
    .unwrap();
    let mut pushes = 0;
    let mut deepest: f64 = 0.0;
    let mut low: f64 = 0.0;
    for _ in 0..TICK_HZ * 4 {
        server.tick();
        for m in drain(&a) {
            if let ServerMsg::Waves(p) = m {
                pushes += p.len();
                deepest = p.iter().map(|p| p.height()).fold(deepest, f64::min);
            }
        }
        let (at, _) = server.physics.pose(body);
        low = low.min(at.y - hovering.y);
    }
    let (end, _) = server.physics.pose(body);
    eprintln!(
        "parked {parked} pushes; driving {pushes}, deepest {deepest:.2}; moved {:.0}; lowest {low:.1}",
        (end - start).length()
    );
    assert!((end - start).length() > 300.0, "it drove: {start} to {end}");
    assert!(parked < 20, "parked, it hardly stirs: {parked}");
    assert!(
        pushes > 200 && deepest < -0.1,
        "a wake: {pushes} pushes, deepest {deepest}"
    );
    assert!(deepest > -waves_most(), "gently: {deepest}");
    assert!(low > -15.0, "rides over it: {low}");
}

fn waves_most() -> f64 {
    superbrick_common::waves::MOST
}

/// Place `name` with its lowest corner at `min`, straight into the world
/// (natural, to hold up what's on it, if asked).
fn put_piece(
    server: &mut Server,
    name: &str,
    colour: superbrick_common::shape::Colour,
    orient: superbrick_common::orientation::Orientation,
    min: I64Vec3,
    natural: bool,
) -> Brick {
    let reg = ShapeRegistry::builtin();
    let mut b = piece(&reg, name, colour, orient, min);
    if natural {
        b.flags = BrickFlags::NATURAL;
    }
    server.load_around(WorldBox {
        min: b.pos - 400,
        max: b.pos + 400,
    });
    let r = server
        .world
        .place(&server.reg, b)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    server.touched(r.section);
    b
}

/// A turntable on a motor stood on end, powered by a solar panel, on a
/// natural plate at `at`; on it an arm, a 2 × 4 brick along z. Returns
/// the panel and the arm.
fn turntable_rig(server: &mut Server, at: I64Vec3) -> (Brick, Brick) {
    use std::f64::consts::FRAC_PI_2;
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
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
    use std::f64::consts::FRAC_PI_2;
    use superbrick_common::colour as c;
    use superbrick_common::orientation::{Dir, Orientation};
    use superbrick_common::power::Gain;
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
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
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
/// on its turntable after a restart; constructs saved before turning
/// structures still load.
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

    // The old form: a bare list, with shapes numbered as they were before
    // propellers came in among them.
    let reg = ShapeRegistry::builtin();
    let id = |name: &str| reg.by_name(name).unwrap().0;
    let brick = |shape| crate::OldBrick {
        shape,
        colour: 1,
        pos: [0, 0, 0],
        orient: 0,
    };
    let old = vec![crate::SavedConstructV1 {
        id: 7,
        bricks: vec![brick(id("motor")), brick(id("fiber_holder") - 3)],
        centre: [1, 2, 3],
        at: [0.0; 3],
        rot: [0.0, 0.0, 0.0, 1.0],
    }];
    let (read, _) = crate::read_constructs(&bitcode::encode(&old), &reg).unwrap();
    assert_eq!(
        (read[0].id, read[0].centre, read[0].rotor),
        (7, [1, 2, 3], None)
    );
    let shapes: Vec<u16> = read[0].bricks.iter().map(|b| b.shape).collect();
    assert_eq!(shapes, vec![id("motor"), id("fiber_holder")]);

    // Before settings, with a key sensor for each key: it comes back as
    // the one key sensor, set to its key.
    let names = ["motor", "key_space", "key_w"].map(String::from).to_vec();
    let old = crate::SavedConstructsV3 {
        shapes: names,
        list: vec![crate::SavedConstructV3 {
            id: 8,
            bricks: vec![brick(0), brick(1), brick(2)],
            centre: [0; 3],
            at: [0.0; 3],
            rot: [0.0, 0.0, 0.0, 1.0],
            rotor: None,
            cables: Vec::new(),
        }],
    };
    let mut data = b"SBC3".to_vec();
    data.extend(bitcode::encode(&old));
    let (read, _) = crate::read_constructs(&data, &reg).unwrap();
    let got: Vec<(u16, u32)> = read[0].bricks.iter().map(|b| (b.shape, b.state)).collect();
    use superbrick_common::power::Key;
    assert_eq!(
        got,
        vec![
            (id("motor"), 0),
            (id("key_sensor"), Key::SPACE.code()),
            (id("key_sensor"), Key::W.code())
        ]
    );
}

/// Fibres strung between bricks that come loose go with them, are saved
/// with them, and are strung again where they're set back down.
#[test]
fn fibres_go_with_what_they_join() {
    let dir = std::env::temp_dir().join(format!("superbrick-fibres-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let saves = || -> Box<dyn Saves> { Box::new(RegionStore::new(FsBackend::new(&dir).unwrap())) };
    let mut server = Server::new(1, Some(saves()));
    let spawn = server.spawn();
    let _a = join(&mut server, spawn);
    server.tick();
    showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    let carried: Vec<usize> = server.constructs.iter().map(|c| c.cables.len()).collect();
    assert!(carried.iter().all(|&n| n > 0), "{carried:?}");
    server.save();
    drop(server);

    let mut server = Server::new(1, Some(saves()));
    let again: Vec<usize> = server.constructs.iter().map(|c| c.cables.len()).collect();
    assert_eq!(carried, again, "saved");
    let _a = join(&mut server, spawn);
    server.tick();
    // The buggy, set down: its fibres strung in the world again.
    let k = 1;
    let want = server.constructs[k].cables.len();
    let (at, _) = server.physics.pose(server.constructs[k].body);
    server.land(k);
    let strung = server
        .world
        .cables_near(SectionPos::containing(at.as_i64vec3()), 2)
        .len();
    assert_eq!(strung, want, "strung again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A panel charging a battery with nothing to run: players are told
/// it's full, so its gauge shows all its segments.
#[test]
fn players_see_how_full_batteries_are() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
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
        levels.contains(&(battery.pos.to_array(), superbrick_common::power::GAUGE)),
        "{levels:?}"
    );
}

/// Using a key sensor sets the key it reads: everyone is told, it's
/// kept, and an edit made from what it was before someone else's change
/// is refused.
#[test]
fn key_sensors_are_set_to_a_key() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::power::Key;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let b = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    put_piece(&mut server, "plate_4x4", c::COPPER, id, at, true);
    let sensor = put_piece(
        &mut server,
        "key_sensor",
        c::DARK_GREY,
        id,
        at + I64Vec3::new(0, 4, 0),
        false,
    );
    server.tick();
    drain(&a);
    drain(&b);

    let set = |state, from| EditOp::Configure {
        brick: WireBrick {
            state,
            ..WireBrick::new(&sensor)
        },
        from,
    };
    a.send(ClientMsg::Edit(1, set(Key::UP.code(), 0))).unwrap();
    server.tick();
    let now = |server: &Server| {
        let r = server.world.find(&server.reg, sensor.key()).unwrap();
        server.world.get(r).unwrap().state
    };
    assert_eq!(now(&server), Key::UP.code());
    let seen = edits(&drain(&b));
    assert!(
        seen.iter().any(|(_, _, op)| *op == set(Key::UP.code(), 0)),
        "{seen:?}"
    );

    // From what it was before: refused, and it stays.
    a.send(ClientMsg::Edit(2, set(Key::D.code(), 0))).unwrap();
    // A setting it can't have is none, so not a change of setting.
    a.send(ClientMsg::Edit(3, set(5, Key::UP.code()))).unwrap();
    server.tick();
    assert_eq!(now(&server), Key::UP.code());
    let back = drain(&a);
    let refused: Vec<u32> = back
        .iter()
        .filter_map(|m| match m {
            ServerMsg::Rejected { seq } => Some(*seq),
            _ => None,
        })
        .collect();
    assert_eq!(refused, vec![2, 3]);

    // Only things with settings have them.
    let plate = WireBrick::new(&piece(&server.reg, "plate_4x4", c::COPPER, id, at));
    a.send(ClientMsg::Edit(
        4,
        EditOp::Configure {
            brick: WireBrick { state: 1, ..plate },
            from: 0,
        },
    ))
    .unwrap();
    server.tick();
    assert!(
        drain(&a)
            .iter()
            .any(|m| matches!(m, ServerMsg::Rejected { seq: 4 }))
    );
}

/// Key sensors set to their keys keep them when what they're on is set
/// back into the world with G.
#[test]
fn settled_key_sensors_keep_their_keys() {
    use superbrick_common::power::Key;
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
                    superbrick_common::power::key_state(Key::SHIFT, -1.0),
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
            superbrick_common::power::key_state(Key::SHIFT, -1.0)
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
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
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
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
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
    let gauge = superbrick_common::power::GAUGE as f32;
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
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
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

/// A vehicle's panels are looked over as it's driven: under a roof they
/// charge nothing.
#[test]
fn a_vehicles_panels_need_the_sky() {
    use superbrick_common::colour as c;
    use superbrick_common::machine::Machine;
    use superbrick_common::orientation::Orientation;
    let id = Orientation::IDENTITY;
    let charge = |roof: bool| {
        let mut server = Server::new(1, None);
        server.set_day(0.45);
        let at = I64Vec3::new(0, 3000, -300);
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
        con.machine = Some(Machine::new(&server.reg, &con.bricks, &[], &empty));
        // (The first moments, before it's been looked over, don't count.)
        for _ in 0..40 {
            server.tick();
        }
        let fill = |server: &Server| {
            let con = server.constructs.iter().find(|c| c.id == k_id).unwrap();
            con.machine.as_ref().unwrap().fills()[0].1
        };
        let was = fill(&server);
        for _ in 0..60 {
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
const TUNNEL: (i64, i64, i64, f64) = (17560, 14400, 6240, 350.0);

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

/// A player walking into a loose construct pushes it: a light one slides
/// along the ground; a heavy one (the buggy) holds them back.
#[test]
fn players_push_light_things_not_heavy_ones() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    server.tick();
    let cars = showroom(&mut server);
    for _ in 0..200 {
        server.tick();
    }
    let shove = |server: &mut Server, id: u32| -> f64 {
        let k = server.constructs.iter().position(|c| c.id == id).unwrap();
        let body = server.constructs[k].body;
        let (start, _) = server.physics.pose(body);
        let b = server.physics.bounds(body);
        // From the +x side, at its middle's height, pushing towards -x.
        let at = DVec3::new(b.max.x as f64, (b.min.y + b.max.y) as f64 / 2.0, start.z);
        a.send(ClientMsg::Position(at + DVec3::new(20.0, 0.0, 0.0)))
            .unwrap();
        for _ in 0..60 {
            a.send(ClientMsg::Push {
                id,
                at: at.to_array(),
                dir: [-1.0, 0.0, 0.0],
                speed: 120.0,
            })
            .unwrap();
            server.tick();
        }
        let (end, _) = server.physics.pose(body);
        start.x - end.x
    };
    let id = |name: &str| cars.iter().find(|c| c.0 == name).unwrap().1;
    // On the showroom's flat floor, against the friction of its plate.
    let light = shove(&mut server, id("helicopter"));
    assert!(light > 10.0, "the helicopter slides: {light}");
    let heavy = shove(&mut server, id("buggy"));

    assert!(heavy.abs() < 10.0, "the buggy holds: {heavy}");
}

/// Loose water poured on a walled floor runs out flat and settles, none
/// of it lost or made; poured over the edge of a ledge, it falls.
#[test]
fn spilt_water_spreads_level_and_keeps_its_volume() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    // A floor 16 studs square, walled a plate high.
    for i in 0..2 {
        for j in 0..2 {
            put_piece(
                &mut server,
                "plate_8x8",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(i * 80, 0, j * 80),
                true,
            );
        }
    }
    let q = superbrick_common::water::Q;
    let floor = at.y + 4;
    for k in 0..16 {
        for (x, z) in [(k, -1), (k, 16), (-1, k), (16, k)] {
            put_piece(
                &mut server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 0, z * 10),
                true,
            );
            put_piece(
                &mut server,
                "brick_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 4, z * 10),
                true,
            );
        }
    }
    // A column of water 4 × 4 studs, 12 plates high, in the middle.
    let (cx, cz) = (at.x / 10 + 6, at.z / 10 + 6);
    let volume = |server: &Server| -> i64 {
        (cz - 10..cz + 14)
            .flat_map(|z| (cx - 10..cx + 14).map(move |x| (x, z)))
            .flat_map(|(x, z)| {
                server
                    .world
                    .water_spans(x, z, (floor - 40) * q, (floor + 200) * q)
            })
            .map(|(lo, hi, _)| hi - lo)
            .sum()
    };
    for z in cz..cz + 4 {
        for x in cx..cx + 4 {
            server.world.set_water(
                x,
                z,
                floor * q,
                (floor + 48) * q,
                &[(floor * q, (floor + 48) * q, false)],
            );
        }
    }
    server.stir(WorldBox {
        min: I64Vec3::new(cx * 10, floor, cz * 10),
        max: I64Vec3::new(cx * 10 + 40, floor + 48, cz * 10 + 40),
    });
    let poured = volume(&server);
    assert_eq!(poured, 16 * 48 * q);
    let mut ticks = 0;
    while !server.flow.is_empty() && ticks < 3000 {
        server.tick();
        ticks += 1;
    }
    assert!(server.flow.is_empty(), "settles");
    assert_eq!(volume(&server), poured, "none lost or made");
    // Spread over the floor: 16 × 48 units over 256 columns is 3 units
    // deep, give or take the film where it stops.
    let levels: Vec<i64> = (0..16)
        .flat_map(|z| (0..16).map(move |x| (x, z)))
        .map(|(x, z)| {
            let s = server.world.water_spans(
                at.x / 10 + x,
                at.z / 10 + z,
                floor * q,
                (floor + 200) * q,
            );
            s.iter().map(|(lo, hi, _)| hi - lo).sum::<i64>()
        })
        .collect();
    let (lo, hi) = (*levels.iter().min().unwrap(), *levels.iter().max().unwrap());
    eprintln!("levels {lo}..{hi} steps after {ticks} ticks");
    assert!(lo > 0, "reaches the walls");
    assert!(hi - lo <= 2 * q, "level to within two units: {lo}..{hi}");

    // A plate of natural water under a film of loose: the loose sinks
    // in, and the natural stays as it was.
    for z in 0..16 {
        for x in 0..16 {
            let (x, z) = (at.x / 10 + x, at.z / 10 + z);
            let (a, b, c) = (floor * q, (floor + 4) * q, (floor + 6) * q);
            server
                .world
                .set_water(x, z, a, (floor + 200) * q, &[(a, b, true), (b, c, false)]);
        }
    }
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, floor, at.z),
        max: I64Vec3::new(at.x + 160, floor + 8, at.z + 160),
    });
    let mut ticks = 0;
    while !server.flow.is_empty() && ticks < 3000 {
        server.tick();
        ticks += 1;
    }
    let (mut natural, mut loose) = (0, 0);
    for z in 0..16 {
        for x in 0..16 {
            for (lo, hi, n) in
                server
                    .world
                    .water_spans(at.x / 10 + x, at.z / 10 + z, floor * q, (floor + 200) * q)
            {
                *if n { &mut natural } else { &mut loose } += hi - lo;
            }
        }
    }
    assert_eq!((natural, loose), (256 * 4 * q, 0), "after {ticks} ticks");
}

/// A pool up in the sky at `at`: a floor `n` × `n` studs of natural
/// plates, but for the studs in `holes` (from `at`, for a spring or drain
/// set in it), walled a plate and a brick high. Returns the floor's top.
fn walled_pool(server: &mut Server, at: I64Vec3, n: i64, holes: &[(i64, i64)]) -> i64 {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let id = Orientation::IDENTITY;
    for x in 0..n {
        for z in 0..n {
            // A hole has a plate under it.
            let y = if holes.contains(&(x, z)) { -4 } else { 0 };
            put_piece(
                server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, y, z * 10),
                true,
            );
        }
    }
    for k in 0..n {
        for (x, z) in [(k, -1), (k, n), (-1, k), (n, k)] {
            put_piece(
                server,
                "plate_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 0, z * 10),
                true,
            );
            put_piece(
                server,
                "brick_1x1",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x * 10, 4, z * 10),
                true,
            );
        }
    }
    at.y + 4
}

/// How deep the water over stud column (x, z) is above `floor`, in steps
/// (all of it, wherever it is up to 200 units over).
fn wet(server: &Server, x: i64, z: i64, floor: i64) -> i64 {
    let q = superbrick_common::water::Q;
    server
        .world
        .water_spans(x, z, floor * q, (floor + 200) * q)
        .iter()
        .map(|(lo, hi, _)| hi - lo)
        .sum()
}

/// Ticks until the water's still (at most `max`): nothing waits to run
/// and a tick changes none. Returns how many.
fn still_water(server: &mut Server, max: u32) -> u32 {
    let mut ticks = 0;
    loop {
        let sent = server.flow.sent;
        server.tick();
        ticks += 1;
        if ticks >= max || (ticks > 5 && server.flow.is_empty() && server.flow.sent == sent) {
            return ticks;
        }
    }
}

#[test]
fn a_spring_fills_a_walled_pool_a_plate_over_it_and_stops() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let q = superbrick_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[]);
    let (sx, sz) = (at.x / 10 + 3, at.z / 10 + 3);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        Orientation::IDENTITY,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let ticks = still_water(&mut server, 5000);
    assert!(ticks < 5000, "settles");
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    for &(x, z) in &columns {
        let w = wet(&server, x, z, floor);
        if (x, z) == (sx, sz) {
            // Over the spring, its cell: a plate.
            assert_eq!(w, 4 * q);
        } else {
            // Two plates deep, give or take the slope of a step a column
            // it settles at.
            assert!(
                (8 * q - 16..=8 * q).contains(&w),
                "{x},{z}: {w} after {ticks} ticks"
            );
        }
        assert!(
            server
                .world
                .water_spans(x, z, (floor + 8) * q, (floor + 200) * q)
                .is_empty(),
            "none over the spring's cell"
        );
    }
    eprintln!("filled in {ticks} ticks");
    // Full, it rests.
    let full = volume(&server);
    let sent = server.flow.sent;
    for _ in 0..200 {
        server.tick();
        assert!(server.flow.is_empty());
    }
    assert_eq!(server.flow.sent, sent, "nothing changes");
    assert_eq!(volume(&server), full);
}

/// On open ground, what a spring makes runs out to a film a step a column
/// thinner (or more) as it goes, and stops: a long trough a stud wide has
/// water up to 128 studs (two plates of steps) either side of the spring,
/// and none at its ends.
#[test]
fn what_a_spring_makes_stops_as_a_film() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let q = superbrick_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -1000);
    let _a = join(&mut server, (at + I64Vec3::new(0, 0, 1000)).as_dvec3());
    let id = Orientation::IDENTITY;
    let len = 320;
    for k in 0..len / 8 {
        put_piece(
            &mut server,
            "plate_1x8",
            c::DARK_GREY,
            id,
            at + I64Vec3::new(0, 0, k * 80),
            true,
        );
        for x in [-10, 10] {
            put_piece(
                &mut server,
                "brick_1x8",
                c::DARK_GREY,
                id,
                at + I64Vec3::new(x, 0, k * 80),
                true,
            );
        }
    }
    let floor = at.y + 4;
    let mid = len / 2;
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(0, 4, mid * 10),
        false,
    );
    let ticks = still_water(&mut server, 20_000);
    let levels: Vec<i64> = (0..len)
        .map(|k| wet(&server, at.x / 10, at.z / 10 + k, floor))
        .collect();
    assert!(ticks < 20_000, "settles");
    let reach = levels
        .iter()
        .enumerate()
        .filter(|(_, w)| **w > 0)
        .map(|(k, _)| (k as i64 - mid).abs())
        .max()
        .unwrap();
    let volume: i64 = levels.iter().sum();
    eprintln!(
        "reaches {reach} studs, {} units of water, after {ticks} ticks",
        volume / q
    );
    // Its floor's layer full beside it, and the next layer nearly.
    assert!(levels[mid as usize - 1] > 4 * q, "full beside the spring");
    // A step a column thinner (or more) from two plates' head.
    assert!(reach <= 8 * q + 8, "stops: reaches {reach}");
    assert!(
        levels[0] == 0 && levels[len as usize - 1] == 0,
        "dry at the ends"
    );
    let sent = server.flow.sent;
    for _ in 0..200 {
        server.tick();
        assert!(server.flow.is_empty());
    }
    assert_eq!(server.flow.sent, sent, "nothing changes");
    let again: i64 = (0..len)
        .map(|k| wet(&server, at.x / 10, at.z / 10 + k, floor))
        .sum();
    assert_eq!(again, volume, "stays put");
}

#[test]
fn a_drain_empties_a_pool_to_a_film() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let q = superbrick_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[(0, 0)]);
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        Orientation::IDENTITY,
        at,
        false,
    );
    // Two plates of loose water over the floor, and over the drain set in
    // it.
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    for &(x, z) in &columns {
        server.world.set_water(
            x,
            z,
            floor * q,
            (floor + 8) * q,
            &[(floor * q, (floor + 8) * q, false)],
        );
    }
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, floor, at.z),
        max: I64Vec3::new(at.x + 80, floor + 8, at.z + 80),
    });
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    let poured = volume(&server);
    let ticks = still_water(&mut server, 20_000);
    assert!(ticks < 20_000, "settles");
    let left = volume(&server);
    let most = columns
        .iter()
        .map(|&(x, z)| wet(&server, x, z, floor))
        .max()
        .unwrap();
    eprintln!("{left} of {poured} steps left, at most {most} a column, after {ticks} ticks");
    // At most a step a column further from the drain.
    assert!(left * 10 < poured, "drained: {left} of {poured}");
    assert!(most <= q, "a film: {most}");
}

/// A spring on a pool's floor and a drain set in it at the opposite
/// corner: the water runs from one to the other and its level stays put,
/// never over the spring's cell.
#[test]
fn a_spring_and_a_drain_keep_a_pool_steady() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let q = superbrick_common::water::Q;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let floor = walled_pool(&mut server, at, 8, &[(7, 7)]);
    let id = Orientation::IDENTITY;
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(0, 4, 0),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        at + I64Vec3::new(70, 0, 70),
        false,
    );
    let columns: Vec<(i64, i64)> = (0..8)
        .flat_map(|z| (0..8).map(move |x| (at.x / 10 + x, at.z / 10 + z)))
        .collect();
    let volume = |server: &Server| {
        columns
            .iter()
            .map(|&(x, z)| wet(server, x, z, floor))
            .sum::<i64>()
    };
    let mut seen = Vec::new();
    for t in 1..=3000 {
        server.tick();
        if t % 500 == 0 {
            seen.push(volume(&server));
        }
    }
    eprintln!("volume every 500 ticks: {seen:?}");
    for &(x, z) in &columns {
        assert!(
            server
                .world
                .water_spans(x, z, (floor + 8) * q, (floor + 200) * q)
                .is_empty(),
            "none over the spring's cell"
        );
    }
    let (a, b) = (seen[2], seen[5]);
    assert!(a > 0, "the spring runs");
    assert!((a - b).abs() * 10 <= a, "steady: {seen:?}");
    // The drain's column has less over it than the spring's.
    assert!(
        wet(&server, at.x / 10 + 7, at.z / 10 + 7, floor)
            < wet(&server, at.x / 10 + 1, at.z / 10, floor)
    );
}

/// A spring with a light pipe beside it runs only while the pipe is on: a
/// switch turns it on and off.
#[test]
fn a_switch_turns_a_spring_on_and_off() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::water::CELL;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    let v = |x, y, z| at + I64Vec3::new(x, y, z);
    put_piece(&mut server, "plate_4x4", c::COPPER, id, v(0, 0, 0), true);
    put_piece(&mut server, "battery_1x1", c::BLACK, id, v(0, 4, 0), false);
    let switch = put_piece(&mut server, "switch_off", c::RED, id, v(10, 4, 0), false);
    put_piece(
        &mut server,
        "light_pipe_1x4",
        c::WHITE,
        id,
        v(20, 4, 0),
        false,
    );
    let spring = put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        v(30, 4, 10),
        false,
    );
    // A cup on top of it, so what it makes stays there.
    for (x, z) in [(20, 10), (40, 10), (30, 0), (30, 20)] {
        put_piece(
            &mut server,
            "plate_1x1",
            c::DARK_GREY,
            id,
            v(x, 8, z),
            false,
        );
    }
    let cell = (spring.pos.x / 10, (spring.pos.y + 4) / 4, spring.pos.z / 10);
    let held = |server: &Server| {
        let q = superbrick_common::water::Q;
        let base = cell.1 * 4 * q;
        server
            .world
            .water_spans(cell.0, cell.2, base, base + CELL)
            .iter()
            .map(|(lo, hi, _)| hi - lo)
            .sum::<i64>()
    };
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), 0, "off while its pipe is");
    assert!(server.grid.taps().is_empty());
    a.send(ClientMsg::Toggle(WireBrick::new(&switch))).unwrap();
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), CELL, "on with its pipe");
    assert_eq!(server.grid.taps().len(), 1);
    // Off again, it makes no more: take its water out and it stays dry.
    let mut on = switch;
    on.kind.shape = server.reg.by_name("switch_on").unwrap();
    a.send(ClientMsg::Toggle(WireBrick::new(&on))).unwrap();
    for _ in 0..30 {
        server.tick();
    }
    assert!(server.grid.taps().is_empty());
    let q = superbrick_common::water::Q;
    let base = cell.1 * 4 * q;
    server
        .world
        .set_water(cell.0, cell.2, base, base + CELL, &[]);
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(held(&server), 0, "off again");
}

/// Dev aid: builds springs and drains near spawn into a save, for
/// screenshots: `SUPERBRICK_DEMO=dir cargo test -p superbrick-server
/// water_demo -- --ignored`, then run the client with
/// `SUPERBRICK_SAVES=dir`. Up in the air 30 studs past spawn (towards
/// -z): a pool a spring fills, one a spring runs down to a drain set in
/// its floor, and a spring and drain at rest (a dark pipe beside the
/// spring) on a deck between.
#[test]
#[ignore]
fn water_demo() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let root = std::path::PathBuf::from(std::env::var("SUPERBRICK_DEMO").unwrap());
    let seed: u64 = std::env::var("SUPERBRICK_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let dir = root.join(format!("seed-{seed}"));
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(seed, Some(saves));
    let spawn = server.spawn().floor().as_i64vec3();
    let (x0, z0) = (
        spawn.x.div_euclid(10) * 10 - 120,
        spawn.z.div_euclid(10) * 10 - 300,
    );
    let top = (0..=26)
        .flat_map(|i| (0..=8).map(move |j| (i, j)))
        .map(|(i, j)| server.wg.surface_height(x0 + i * 10, z0 + j * 10))
        .max()
        .unwrap();
    let y = (top.max(spawn.y) + 40).div_euclid(4) * 4;
    eprintln!("spawn {spawn:?}, pools at {x0},{y},{z0}");
    let at = I64Vec3::new(x0, y, z0);
    let id = Orientation::IDENTITY;
    walled_pool(&mut server, at, 8, &[]);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let b = at + I64Vec3::new(180, 0, 0);
    walled_pool(&mut server, b, 8, &[(7, 7)]);
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        b + I64Vec3::new(0, 4, 0),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        b + I64Vec3::new(70, 0, 70),
        false,
    );
    // Between them, a deck with a spring held off and a drain.
    put_piece(
        &mut server,
        "plate_6x6",
        c::LIGHT_GREY,
        id,
        at + I64Vec3::new(100, 0, 10),
        true,
    );
    put_piece(
        &mut server,
        "spring",
        c::MEDIUM_BLUE,
        id,
        at + I64Vec3::new(120, 4, 30),
        false,
    );
    put_piece(
        &mut server,
        "light_pipe_1x2",
        c::WHITE,
        id,
        at + I64Vec3::new(110, 4, 30),
        false,
    );
    put_piece(
        &mut server,
        "drain",
        c::DARK_BLUE,
        id,
        at + I64Vec3::new(130, 4, 30),
        false,
    );
    for _ in 0..1500 {
        server.tick();
    }
    server.save();
    std::fs::write(
        dir.join("world.txt"),
        format!("name=Water (seed {seed})\nseed={seed}\n"),
    )
    .unwrap();
}

/// Not a test: a world for trying out wakes, in `SUPERBRICK_DEMO`/seed-1:
/// the showroom's hovercraft parked on open sea. Prints where to put the
/// camera (relative to spawn) to look down on its seat.
#[test]
#[ignore]
fn wake_demo() {
    use superbrick_common::worldgen::SEA_LEVEL;
    let root = std::path::PathBuf::from(std::env::var("SUPERBRICK_DEMO").unwrap());
    let dir = root.join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let (x, z) = (3200, -1900);
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) =
        vehicles(&reg, I64Vec3::new(x, SEA_LEVEL + 20, z)).swap_remove(0);
    let at = I64Vec3::new(x, SEA_LEVEL, z);
    server.load_around(WorldBox {
        min: at - 400,
        max: at + 400,
    });
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    for _ in 0..TICK_HZ * 10 {
        server.tick();
    }
    let c = &server.constructs[k];
    let (pos, rot) = server.physics.pose(c.body);
    let b = reg
        .get(seat.kind.shape)
        .unwrap()
        .placed_bounds(seat.orient)
        .to_world(seat.pos);
    let mid = (b.min + b.max).as_dvec3() / 2.0;
    let seat_at = pos + rot * (mid - c.centre.as_dvec3());
    let rel = seat_at - server.spawn();
    let f = rot * DVec3::NEG_Z;
    let yaw = (-f.x).atan2(-f.z).to_degrees();
    eprintln!(
        "seat at {seat_at:.1}, facing {yaw:.0}°; camera \"{:.0},{:.0},{:.0},{yaw:.0},-89\"",
        rel.x,
        rel.y + 120.0,
        rel.z
    );
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Wakes (seed 1)\nseed=1\n").unwrap();
}

/// A river let out over a beach into the sea: the water runs on for ever,
/// but steadily, so what's drawn of it (each column's water to the
/// nearest unit) soon stops changing, and none hangs at the sea's edge.
#[test]
fn water_running_out_of_a_river_runs_steadily() {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -400);
    let _a = join(&mut server, at.as_dvec3());
    let id = Orientation::IDENTITY;
    let q = superbrick_common::water::Q;
    // Along x: the river (0..4), two plates up, the beach (4..14) and the
    // sea (14..20), 4 studs wide, walled round. The beach's floor tops out
    // at `f`, then
    // a plate lower from 9 on; the sea's lies two plates lower still,
    // full of natural water up to the beach's.
    let f = at.y + 4;
    for x in -1..21 {
        for z in -1..5 {
            let wall = x == -1 || x == 20 || z == -1 || z == 4;
            let y = match x {
                _ if wall => at.y + 8,
                ..4 => at.y + 8,
                9..14 => at.y - 4,
                14.. => at.y - 12,
                _ => at.y,
            };
            // Solid down to the sea's floor.
            for y in (at.y - 12..=y).step_by(4) {
                put_piece(
                    &mut server,
                    "plate_1x1",
                    c::DARK_GREY,
                    id,
                    at + I64Vec3::new(x * 10, y - at.y, z * 10),
                    true,
                );
            }
            if wall {
                for k in 0..3 {
                    put_piece(
                        &mut server,
                        "brick_1x1",
                        c::DARK_GREY,
                        id,
                        at + I64Vec3::new(x * 10, 12 + 12 * k, z * 10),
                        true,
                    );
                }
            }
        }
    }
    server.world.flood(WorldBox {
        min: I64Vec3::new(at.x + 140, f - 12, at.z),
        max: I64Vec3::new(at.x + 200, f - 4, at.z + 40),
    });
    server.world.flood(WorldBox {
        min: I64Vec3::new(at.x, f + 8, at.z),
        max: I64Vec3::new(at.x + 40, f + 16, at.z + 40),
    });
    server.stir(WorldBox {
        min: I64Vec3::new(at.x, f - 12, at.z),
        max: I64Vec3::new(at.x + 200, f + 16, at.z + 40),
    });
    // As a client has it (`water::steady`) and draws it: each span's ends
    // to the nearest unit.
    use superbrick_common::water::{Span, steady};
    let base = (f - 40) * q;
    let column = |server: &Server, x: i64, z: i64| -> Vec<Span> {
        server
            .world
            .water_spans(at.x / 10 + x, at.z / 10 + z, base, (f + 40) * q)
            .iter()
            .map(|&(lo, hi, natural)| Span {
                lo: (lo - base) as u16,
                hi: (hi - base) as u16,
                natural,
                fluid: Default::default(),
            })
            .collect()
    };
    let cols: Vec<(i64, i64)> = (0..4).flat_map(|z| (0..20).map(move |x| (x, z))).collect();
    let mut client: Vec<Vec<Span>> = vec![Vec::new(); cols.len()];
    let see = |server: &Server, client: &mut Vec<Vec<Span>>| -> Vec<Vec<(i64, i64)>> {
        cols.iter()
            .zip(client.iter_mut())
            .map(|(&(x, z), have)| {
                *have = steady(have, &column(server, x, z));
                have.iter()
                    .map(|s| {
                        (
                            (s.lo as i64 + q / 2).div_euclid(q),
                            (s.hi as i64 + q / 2).div_euclid(q),
                        )
                    })
                    .filter(|(lo, hi)| hi > lo)
                    .collect()
            })
            .collect()
    };
    for _ in 0..600 {
        server.tick();
        see(&server, &mut client);
    }
    let settled = see(&server, &mut client);
    let mut changes = 0;
    for _ in 0..60 {
        server.tick();
        let now = see(&server, &mut client);
        changes += settled.iter().zip(&now).filter(|(a, b)| a != b).count();
    }
    // It reaches the sea.
    let reached = (0..4).any(|z| !settled[(z * 20 + 13) as usize].is_empty());
    assert!(reached, "runs over the beach: {:?}", &settled[..20]);
    assert_eq!(
        changes,
        0,
        "column-ticks drawn differently once running: {:?}",
        &settled[..20]
    );
}

/// A shaft of open air over a plate, `w` studs square inside, walled in,
/// `h` plates tall and open at the top: the lowest open cell's corner.
fn shaft(server: &mut Server, at: I64Vec3, w: i64, h: i64) {
    use superbrick_common::colour as c;
    let id = superbrick_common::orientation::Orientation::IDENTITY;
    for y in 0..h {
        for z in -1..=w {
            for x in -1..=w {
                let wall = x < 0 || z < 0 || x == w || z == w;
                if wall || y == 0 {
                    let p = at + I64Vec3::new(x * 10, (y - 1) * 4, z * 10);
                    put_piece(server, "plate_1x1", c::DARK_GREY, id, p, true);
                }
            }
        }
    }
}

/// Aether rises from where it wells up, stands in a steady column, and is
/// gone twenty bricks up; under a ceiling it pools.
#[test]
fn aether_rises_and_fades_away() {
    use superbrick_common::water::{CELL, Fluid, Q, RISE};
    let mut server = Server::new(1, None);
    let spawn = server.spawn().floor().as_i64vec3();
    let _a = join(&mut server, spawn.as_dvec3());
    let at = I64Vec3::new(
        spawn.x.div_euclid(10) * 10,
        spawn.y.div_euclid(4) * 4 + 400,
        spawn.z.div_euclid(10) * 10,
    );
    shaft(&mut server, at, 1, 3);
    let (x, z, base) = (at.x / 10, at.z / 10, at.y * Q);
    // Everything up there is loaded.
    server.load_around(WorldBox {
        min: at - 50,
        max: at + I64Vec3::new(50, 2 * RISE, 50),
    });
    let source = [(base, base + CELL, true, Fluid::Aether)];
    server.world.set_fluid(x, z, base, base + CELL, &source);
    server.stir(WorldBox {
        min: at,
        max: at + I64Vec3::new(10, 4, 10),
    });
    let spans = |server: &Server, x: i64, z: i64| {
        server
            .world
            .fluid_spans(x, z, base - 100 * Q, base + 2 * RISE * Q)
    };
    let mut tops = Vec::new();
    for t in 0..600 {
        server.tick();
        if t >= 500 {
            tops.push(spans(&server, x, z).last().unwrap().1 - base);
        }
    }
    let (lo, hi) = (*tops.iter().min().unwrap(), *tops.iter().max().unwrap());
    assert!(hi <= RISE * Q, "gone by {}: {}", RISE, hi / Q);
    assert!(lo >= (RISE - 8) * Q, "and gets there: {}", lo / Q);
    let gap = spans(&server, x, z)
        .windows(2)
        .map(|w| w[1].0 - w[0].1)
        .max();
    assert!(gap < Some(CELL), "in a whole column: {gap:?}");
    let beside: usize = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .iter()
        .map(|d| spans(&server, x + d.0, z + d.1).len())
        .sum();
    assert_eq!(beside, 0, "straight up");
}

/// Lava runs, slower than water, and the two don't mix.
#[test]
fn lava_runs_slowly_and_keeps_apart_from_water() {
    use superbrick_common::water::{Fluid, Q};
    let run = |fluid: Fluid, other: bool| {
        let mut server = Server::new(1, None);
        let spawn = server.spawn().floor().as_i64vec3();
        let _a = join(&mut server, spawn.as_dvec3());
        let at = I64Vec3::new(
            spawn.x.div_euclid(10) * 10,
            spawn.y.div_euclid(4) * 4 + 400,
            spawn.z.div_euclid(10) * 10,
        );
        shaft(&mut server, at, 4, 8);
        let (x, z, b) = (at.x / 10, at.z / 10, at.y * Q);
        let mut put = |x: i64, f: Fluid| {
            let s = [(b, b + 16 * Q, false, f)];
            server.world.set_fluid(x, z, b, b + 16 * Q, &s);
        };
        put(x, fluid);
        if other {
            put(x + 3, Fluid::Water);
        }
        server.stir(WorldBox {
            min: at,
            max: at + I64Vec3::new(40, 32, 40),
        });
        let mut ticks = 0;
        while !server.flow.is_empty() && ticks < 4000 {
            server.tick();
            ticks += 1;
        }
        assert!(server.flow.is_empty(), "{fluid:?} settles");
        let mut sums = [0; 3];
        for (i, j) in (0..16).map(|k| (k % 4, k / 4)) {
            for s in server.world.fluid_spans(x + i, z + j, b, b + 32 * Q) {
                sums[s.3.index() as usize] += s.1 - s.0;
            }
        }
        (ticks, sums)
    };
    let (water, _) = run(Fluid::Water, false);
    let (lava, sums) = run(Fluid::Lava, false);
    assert_eq!(sums, [0, 16 * Q, 0]);
    assert!(lava > 3 * water, "{lava} ticks to {water}");
    let (_, sums) = run(Fluid::Lava, true);
    assert_eq!(sums, [16 * Q, 16 * Q, 0], "none of either lost");
}

/// It's one world up to the islands and down to the depths: what's near is
/// streamed, up and down as sideways, so something built right up through
/// the air is always there on both sides of whoever climbs it.
#[test]
fn climbing_streams_whats_near() {
    use superbrick_common::worldgen::realms::Layer;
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
        for l in Layer::ALL {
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

/// Put a red 1x1 brick at `at` as if a player had.
fn put_at(server: &mut Server, at: I64Vec3) -> SectionPos {
    let pos = SectionPos::containing(at);
    server.load(pos);
    let brick = Brick {
        kind: superbrick_common::shape::BrickKind {
            shape: server.reg.by_name("brick_1x1").unwrap(),
            colour: superbrick_common::colour::RED,
        },
        pos: at,
        orient: superbrick_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    server.world.place(&server.reg, brick).unwrap();
    server.touched(pos);
    pos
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
            layer: superbrick_common::worldgen::realms::Layer::Air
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

/// A saved section that can't be read isn't lost when what took its place
/// is saved.
#[test]
fn unreadable_sections_are_kept() {
    let (dir, saves) = temp_saves("unreadable");
    let pos = protocol::section_in(0, 0, 0);
    let bad = vec![1u8, 2, 3, 4, 5];
    saves().save(&[(pos, bad.clone(), 1)]).unwrap();
    for _ in 0..2 {
        let mut server = Server::new(1, Some(saves()));
        server.load(pos);
        server.touched(pos);
    }
    assert_eq!(
        std::fs::read(dir.join("unreadable.0.0.0.bin")).unwrap(),
        bad
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A harbour town's jetties (seed 55), where someone reported its boats
/// standing on posts.
const HARBOUR: DVec3 = DVec3::new(-117526.0, -58.0, 279672.0);

/// A server with boats at `HARBOUR`, and someone there to see them.
fn harbour(saves: Option<Box<dyn Saves>>) -> (Server, ClientEnd) {
    let mut server = Server::new(55, saves);
    server.berths.on = true;
    let a = join(&mut server, HARBOUR);
    wait_for_boats(&mut server, &a);
    (server, a)
}

/// Tick until the boats round `HARBOUR` are out, or away.
fn wait_for_boats(server: &mut Server, a: &ClientEnd) -> Vec<ServerMsg> {
    let mut msgs = Vec::new();
    for _ in 0..berths::INTERVAL * 4 {
        server.tick();
        msgs.extend(drain(a));
    }
    msgs
}

/// The berths whose boats lie there now, in order.
fn at_berths(server: &Server) -> Vec<(i64, i64)> {
    let mut all: Vec<_> = server.constructs.iter().filter_map(|c| c.berth).collect();
    all.sort_unstable();
    all
}

/// How the boats at `HARBOUR` fare in `weather` for a minute and a half:
/// how upright the worst of them stays (1 is quite), how far the furthest
/// gets, and how much further than its rope lets it (units).
fn moored(weather: superbrick_common::weather::Weather) -> (f64, f64, f64) {
    let (mut server, a) = harbour(None);
    server.forced = Some((weather, u64::MAX));
    let start: HashMap<u32, DVec3> = (server.constructs.iter())
        .map(|c| (c.id, server.physics.pose(c.body).0))
        .collect();
    assert!(start.len() >= 6, "{} boats", start.len());
    let (mut upright, mut far, mut over) = (1.0f64, 0.0f64, 0.0f64);
    let mut took = Vec::new();
    for _ in 0..TICK_HZ * 90 {
        let began = std::time::Instant::now();
        server.tick();
        took.push(began.elapsed().as_secs_f64() * 1e3);
        drain(&a);
        assert_eq!(server.constructs.len(), start.len(), "none lost");
        for c in &server.constructs {
            let (at, rot) = server.physics.pose(c.body);
            upright = upright.min((rot * DVec3::Y).y);
            far = far.max((at - start[&c.id]).with_y(0.0).length());
            for t in berths::ties(&c.ropes, c.centre) {
                over = over.max((at + rot * t.at).distance(t.to) - t.length);
            }
        }
    }
    took.sort_by(f64::total_cmp);
    eprintln!(
        "{weather:?}: {} boats, a tick takes {:.2} ms (at worst {:.1}); up {upright:.3}, {far:.0} off, ropes {over:.1} over",
        start.len(),
        took[took.len() / 2],
        took[took.len() - 1],
    );
    (upright, far, over)
}

/// Boats at jetties ride the swell on their ropes: upright, near where they
/// were put, and even a storm neither tips them over nor pulls them loose.
#[test]
fn harbour_boats_float_upright_and_stay_moored() {
    use superbrick_common::weather::Weather;
    let (upright, far, over) = moored(Weather::Clear);
    assert!(upright > 0.93 && far < 60.0 && over < 5.0);
    let (upright, far, over) = moored(Weather::Storm);
    assert!(upright > 0.4 && far < 160.0 && over < 10.0);
}

/// Boats nobody has touched are put away once everyone's gone, not saved,
/// and there again (once each) for whoever comes next.
#[test]
fn untouched_harbour_boats_are_put_away_and_come_back() {
    let (dir, saves) = temp_saves("boats-away");
    let (mut server, a) = harbour(Some(saves()));
    let there = at_berths(&server);
    assert!(there.len() >= 6);
    a.send(ClientMsg::Position(HARBOUR + DVec3::X * 40_000.0))
        .unwrap();
    let msgs = wait_for_boats(&mut server, &a);
    assert!(at_berths(&server).iter().all(|b| !there.contains(b)));
    let gone = |m: &&ServerMsg| matches!(m, ServerMsg::ConstructGone { landed: None, .. });
    assert_eq!(msgs.iter().filter(gone).count(), there.len());
    a.send(ClientMsg::Position(HARBOUR)).unwrap();
    wait_for_boats(&mut server, &a);
    assert_eq!(at_berths(&server), there);
    drop((server, a));
    let (server, _a) = harbour(Some(saves()));
    assert_eq!(at_berths(&server), there);
    assert_eq!(server.constructs.len(), there.len());
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// A boat someone unties is theirs: it's saved, and its berth stays empty.
#[test]
fn a_boat_taken_from_its_berth_is_never_made_again() {
    let (dir, saves) = temp_saves("boats-taken");
    let (mut server, a) = harbour(Some(saves()));
    let there = at_berths(&server);
    let boat = &server.constructs[0];
    let (id, berth, ropes) = (boat.id, boat.berth.unwrap(), boat.ropes.clone());
    let at = server.physics.pose(boat.body).0;
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    for m in &ropes {
        a.send(ClientMsg::Untie { id, rope: m.rope }).unwrap();
    }
    server.tick();
    let last = drain(&a).into_iter().rev().find_map(|m| match m {
        ServerMsg::Moored { id: i, ropes } if i == id => Some(ropes),
        _ => None,
    });
    assert_eq!(last, Some(Vec::new()), "players are told");
    let left: Vec<_> = there.iter().copied().filter(|b| *b != berth).collect();
    wait_for_boats(&mut server, &a);
    assert_eq!(at_berths(&server), left);
    drop((server, a));

    let (server, _a) = harbour(Some(saves()));
    assert_eq!(at_berths(&server), left);
    let mine: Vec<_> = (server.constructs.iter())
        .filter(|c| c.berth.is_none())
        .collect();
    assert_eq!(mine.len(), 1, "the one taken's still there");
    assert_eq!((mine[0].id, mine[0].ropes.len()), (id, 0));
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}

/// Set into the world, a boat's bricks like any others: its berth's taken,
/// and stays so.
#[test]
fn a_boat_set_into_the_world_is_not_made_again() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, berth, bricks) = (boat.id, boat.berth.unwrap(), boat.bricks.len());
    let (at, n) = (server.physics.pose(boat.body).0, server.constructs.len());
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    a.send(ClientMsg::Settle { id }).unwrap();
    server.tick();
    let placed = edits(&drain(&a))
        .into_iter()
        .filter(|(_, _, op)| matches!(op, EditOp::Place(_)))
        .count();
    assert_eq!(placed, bricks);
    wait_for_boats(&mut server, &a);
    assert_eq!(server.constructs.len(), n - 1);
    assert!(!at_berths(&server).contains(&berth));
}

/// With its bollard broken, a boat comes off that.
#[test]
fn breaking_a_bollard_lets_go_what_is_tied_to_it() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, ropes) = (boat.id, boat.ropes.clone());
    let post = ropes[0].rope;
    let min = post.a() - I64Vec3::Y;
    let mut bollard = None;
    let at = WorldBox { min, max: min + 1 };
    server
        .world
        .query(&server.reg, at, |_, b| bollard = Some(b));
    let bollard = WireBrick::new(&bollard.expect("tied to something"));
    a.send(ClientMsg::Position(post.a().as_dvec3() + DVec3::Y * 100.0))
        .unwrap();
    a.send(ClientMsg::Edit(0, EditOp::Remove(bollard))).unwrap();
    server.tick();
    let boat = server.constructs.iter().find(|c| c.id == id).unwrap();
    assert_eq!(boat.ropes, ropes[1..]);
    assert_eq!(boat.berth, None, "someone's");
}

/// Land saved when boats were still built into it gets no others.
#[test]
fn harbours_saved_with_boats_built_in_get_no_more() {
    let (dir, saves) = temp_saves("boats-old");
    let all = {
        let (server, _a) = harbour(None);
        let boat = &server.constructs[0];
        let pos = SectionPos::containing(boat.bricks[0].pos);
        let meta = encode::SectionMeta {
            gen_version: superbrick_common::worldgen::BOATS_SINCE - 1,
            pristine: false,
        };
        let section = server.wg.generate(&server.reg, pos);
        let blob = compress::compress(&encode::encode(&section, &server.reg, meta));
        saves().save(&[(pos, blob, 1)]).unwrap();
        let berth = boat.berth.unwrap();
        (at_berths(&server), berth)
    };
    for _ in 0..2 {
        // (The second time, as saved.)
        let (server, _a) = harbour(Some(saves()));
        let now = at_berths(&server);
        assert!(!now.contains(&all.1) && now.len() < all.0.len());
        assert_eq!(server.constructs.len(), now.len());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Boats left floating where nobody is lie still, and cost next to nothing.
#[test]
fn a_loose_boat_far_from_everyone_is_held_still() {
    let (mut server, a) = harbour(None);
    let boat = &server.constructs[0];
    let (id, rope) = (boat.id, boat.ropes[0].rope);
    let at = server.physics.pose(boat.body).0;
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    a.send(ClientMsg::Untie { id, rope }).unwrap();
    wait_for_boats(&mut server, &a);
    a.send(ClientMsg::Position(HARBOUR + DVec3::X * 40_000.0))
        .unwrap();
    wait_for_boats(&mut server, &a);
    let where_is = |s: &Server| {
        let c = s.constructs.iter().find(|c| c.id == id).unwrap();
        (s.physics.pose(c.body), s.physics.asleep(c.body))
    };
    let before = where_is(&server);
    assert!(before.1);
    let mut took = Vec::new();
    for _ in 0..TICK_HZ {
        let began = std::time::Instant::now();
        server.step_constructs();
        took.push(began.elapsed().as_secs_f64() * 1e6);
        drain(&a);
    }
    took.sort_by(f64::total_cmp);
    eprintln!("stepping it takes {:.1} us", took[took.len() / 2]);
    assert_eq!(where_is(&server), before);
    a.send(ClientMsg::Position(at + DVec3::Y * 100.0)).unwrap();
    wait_for_boats(&mut server, &a);
    let after = where_is(&server);
    assert!(!after.1 && after.0 != before.0, "afloat again");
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
