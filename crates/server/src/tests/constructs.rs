//! What comes loose: falling, resting, being pushed and set back.

use super::showroom::showroom;
use super::*;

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
            .any(|m| matches!(m, ServerMsg::ConstructsMove(_))),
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
            && b.kind.colour == brickstead_common::colour::BARK
            && !b
                .flags
                .contains(brickstead_common::section::BrickFlags::NATURAL)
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
                server.wg.surface_height(p.x, p.z) > brickstead_worldgen::SEA_LEVEL + 40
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
        .filter(|m| matches!(m, ServerMsg::ConstructsMove(_)))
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
        let o = brickstead_common::orientation::Orientation::new(w.orient).unwrap();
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
    server.fetch_all();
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
    // It's looked at whether it still lies on something, and rests again
    // where it was.
    for _ in 0..90 {
        server.tick();
    }
    let body = server.constructs[0].body;
    assert!(server.physics.asleep(body));
    let after = server.physics.pose(body);
    assert!(after.0.distance(before.0) < 1.0, "{after:?} {before:?}");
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

/// Fibres strung between bricks that come loose go with them, are saved
/// with them, and are strung again where they're set back down.
#[test]
fn fibres_go_with_what_they_join() {
    let dir = std::env::temp_dir().join(format!("brickstead-fibres-{}", std::process::id()));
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
    server.fetch_all();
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

/// Those far off are told less often where something is, but all of them
/// where it comes to rest.
#[test]
fn far_players_hear_less_of_what_moves_but_learn_where_it_rests() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let off = |by: f64| spawn + DVec3::X * by * crate::constructs::WATCHED;
    let ends = [0.0, 2.0, 6.0].map(|by| join(&mut server, off(by)));
    server.tick();
    let id = showroom(&mut server)[1].1;
    let body = server.constructs.iter().find(|c| c.id == id).unwrap().body;
    server.tick();
    let told = |ends: &[ClientEnd; 3]| {
        ends.each_ref().map(|a| {
            let moves = drain(a).into_iter().filter_map(|m| match m {
                ServerMsg::ConstructsMove(all) => Some(all),
                _ => None,
            });
            let its = moves.flatten().filter(|m| m.id == id);
            its.map(|m| m.offset()).collect::<Vec<_>>()
        })
    };
    told(&ends);
    for _ in 0..128 {
        server.physics.set_course(body, DVec3::X * 20.0);
        server.tick();
    }
    assert_eq!(told(&ends).map(|t| t.len()), [128, 16, 2]);
    let mut last = [DVec3::ZERO; 3];
    for _ in 0..600 {
        server.tick();
        for (last, t) in last.iter_mut().zip(told(&ends)) {
            *last = t.last().copied().unwrap_or(*last);
        }
    }
    assert!(server.physics.asleep(body));
    assert_eq!(last, [last[0]; 3]);
}

/// Held still in the air when everyone left, and saved so, it falls the
/// rest of the way once somebody comes.
#[test]
fn what_was_falling_when_saved_falls_on_after_loading() {
    let (dir, saves) = temp_saves("falling");
    let reg = ShapeRegistry::builtin();
    let up = {
        let mut server = Server::new(1, Some(saves()));
        let at = server.spawn().as_i64vec3() + I64Vec3::Y * 400;
        let at = at / 20 * 20;
        let red = brickstead_common::colour::RED;
        let b = piece(&reg, "brick_2x4", red, Default::default(), at);
        server.lift_out(vec![b], None);
        for _ in 0..30 {
            server.tick();
        }
        server.save();
        server.physics.pose(server.constructs[0].body).0.y
    };
    let mut server = Server::new(1, Some(saves()));
    let at = server.spawn();
    let _a = join(&mut server, at);
    for _ in 0..150 {
        server.tick();
    }
    let body = server.constructs[0].body;
    let y = server.physics.pose(body).0.y;
    assert!(y < up - 300.0, "from {up} to {y}");
    assert!(server.physics.asleep(body), "and lies still");
    let _ = std::fs::remove_dir_all(dir);
}

/// Whatever way it goes: mined, torn off by a storm or knocked out.
#[test]
fn what_rested_on_something_that_is_gone_falls() {
    let mut server = Server::new(1, None);
    let spawn = server.spawn();
    let _a = join(&mut server, spawn);
    let p = spawn.as_i64vec3().div_euclid(I64Vec3::new(10, 4, 10)) * I64Vec3::new(10, 4, 10);
    let under = [p.x + 200, p.y + 400, p.z];
    let held = put(
        &mut server,
        "brick_2x4",
        brickstead_common::colour::RED,
        under,
    );
    let on = Brick {
        pos: held.pos + I64Vec3::Y * 12,
        ..held
    };
    let k = server.add_construct(vec![on], Vec::new(), HashMap::new(), None);
    let body = server.constructs[k].body;
    for _ in 0..300 {
        server.tick();
    }
    let y = server.physics.pose(body).0.y;
    assert!(y > held.pos.y as f64 && server.physics.asleep(body));
    server.lift_out(vec![held], None);
    for _ in 0..60 {
        server.tick();
    }
    let fell = y - server.physics.pose(body).0.y;
    assert!(fell > 100.0, "{fell}");
}

/// A stack of `n` bricks set down on a smooth tile up in the air: held by
/// nothing but lying there. The tile, and the stack from the bottom.
fn set_down_on_a_tile(server: &mut Server, n: i64) -> (Brick, Vec<Brick>) {
    use brickstead_common::colour as c;
    let tile = put_with(server, "tile_2x2", c::ROCK, [0; 3], BrickFlags::NATURAL);
    let bricks: Vec<_> = (0..n)
        .map(|k| {
            let at = tile.pos + I64Vec3::Y * (4 + 12 * k);
            piece(&server.reg, "brick_2x2", c::RED, tile.orient, at)
        })
        .collect();
    let k = server.add_construct(bricks.clone(), Vec::new(), HashMap::new(), None);
    assert!(server.land(k));
    assert!(server.constructs.is_empty(), "it stays where it's set down");
    (tile, bricks)
}

#[test]
fn a_stack_set_down_falls_when_its_lowest_brick_goes() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    let (_, stack) = set_down_on_a_tile(&mut server, 4);
    a.send(ClientMsg::Edit(
        0,
        EditOp::Remove(WireBrick::new(&stack[0])),
    ))
    .unwrap();
    server.tick();
    assert_eq!(server.constructs.len(), 1);
    assert_eq!(server.constructs[0].bricks.len(), 3);
}

/// Worlds are saved in which each brick of such a stack counts as lying
/// on something.
#[test]
fn a_stack_saved_as_lying_on_itself_falls_too() {
    let mut server = Server::new(1, None);
    let (_, stack) = set_down_on_a_tile(&mut server, 4);
    for b in &stack {
        server.reflag(*b, BrickFlags::RESTING);
    }
    let mut freed = Vec::new();
    let op = EditOp::Remove(WireBrick::new(&stack[0]));
    server.apply(op, &mut freed).unwrap();
    server.detach_unsupported(freed, None);
    server.all_fall();
    assert_eq!(server.constructs.len(), 1);
    assert_eq!(server.constructs[0].bricks.len(), 3);
}

#[test]
fn what_lies_on_something_that_falls_falls_as_well() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    // A post with a tile on top, on which a stack lies.
    let foot = put_with(
        &mut server,
        "brick_2x2",
        c::ROCK,
        [0; 3],
        BrickFlags::NATURAL,
    );
    let post = put(&mut server, "brick_2x2", c::RED, [0, 12, 0]);
    let tile = put(&mut server, "tile_2x2", c::RED, [0, 24, 0]);
    let on = piece(
        &server.reg,
        "brick_2x2",
        c::BLUE,
        foot.orient,
        tile.pos + I64Vec3::Y * 4,
    );
    let k = server.add_construct(vec![on], Vec::new(), HashMap::new(), None);
    server.land(k);
    assert!(server.constructs.is_empty());
    let mut freed = Vec::new();
    let op = EditOp::Remove(WireBrick::new(&post));
    server.apply(op, &mut freed).unwrap();
    server.detach_unsupported(freed, None);
    server.all_fall();
    let mut parts: Vec<_> = (server.constructs.iter())
        .map(|c| c.bricks.iter().map(|b| b.pos).collect::<Vec<_>>())
        .collect();
    parts.sort_by_key(|p| p[0].y);
    assert_eq!(parts, [vec![tile.pos], vec![on.pos]]);
}

#[test]
fn what_there_is_no_room_for_stays_whole_and_loose() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(0.0, 3000.0, -300.0));
    server.tick();
    // Where it is, a wall higher than it's lifted.
    for k in 0..8 {
        let at = [0, 12 * k, 0];
        put_with(&mut server, "brick_2x2", c::ROCK, at, BrickFlags::NATURAL);
    }
    let on = Default::default();
    let at = I64Vec3::new(10, 3012, -300);
    let bricks = (0..2)
        .map(|k| {
            piece(
                &server.reg,
                "brick_2x2",
                c::RED,
                on,
                at + I64Vec3::Y * 12 * k,
            )
        })
        .collect();
    let k = server.add_construct(bricks, Vec::new(), HashMap::new(), None);
    let id = server.constructs[k].id;
    drain(&a);
    server.settle(0, id);
    let left = server.constructs.iter().find(|c| c.id == id);
    assert_eq!(left.map(|c| c.bricks.len()), Some(2));
    server.send_all();
    let msgs = drain(&a);
    assert!(edits(&msgs).is_empty());
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Chat(s) if s.contains("no room"));
    assert!(msgs.iter().any(told));
}

#[test]
fn what_is_set_down_a_little_over_the_ground_comes_down_on_it() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let tile = put_with(
        &mut server,
        "tile_2x2",
        c::ROCK,
        [0; 3],
        BrickFlags::NATURAL,
    );
    let at = tile.pos + I64Vec3::Y * (4 + 16);
    let bricks = (0..2)
        .map(|k| {
            let at = at + I64Vec3::Y * 12 * k;
            piece(&server.reg, "brick_2x2", c::RED, tile.orient, at)
        })
        .collect();
    let k = server.add_construct(bricks, Vec::new(), HashMap::new(), None);
    assert!(server.land(k));
    assert!(server.constructs.is_empty());
    let low = Brick {
        pos: tile.pos + I64Vec3::Y * 4,
        ..piece(&server.reg, "brick_2x2", c::RED, tile.orient, at)
    };
    assert!(server.world.find(&server.reg, low.key()).is_some());
}

#[test]
fn a_cable_built_over_is_still_there_when_it_is_set_down() {
    use brickstead_common::colour as c;
    let mut server = Server::new(1, None);
    let tile = put_with(
        &mut server,
        "tile_2x2",
        c::ROCK,
        [0; 3],
        BrickFlags::NATURAL,
    );
    let red = |name, y: i64, z: i64| {
        let at = tile.pos + I64Vec3::new(0, 4 + y, z);
        piece(&server.reg, name, c::RED, tile.orient, at)
    };
    let mut bricks = vec![
        red("plate_2x8", 0, 0),
        red("brick_2x2", 4, 0),
        red("brick_2x2", 4, 60),
    ];
    bricks.extend((0..4).map(|k| red("brick_2x2", 4 + 12 * k, 30)));
    let stud = |b: &Brick| {
        let all = cable::exits_of(&server.reg, b, cable::CableKind::Rope).unwrap();
        *all.iter().find(|e| e.1 == Dir::PosY).unwrap()
    };
    let (a, b) = (stud(&bricks[1]), stud(&bricks[2]));
    let rope = Cable::new(a, b, cable::CableKind::Rope, c::TAN);
    let k = server.add_construct(bricks, vec![rope], HashMap::new(), None);
    assert!(server.land(k));
    assert_eq!(server.world.cables_near(rope.section(), 1).len(), 1);
}
