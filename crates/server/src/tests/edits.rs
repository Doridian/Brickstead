//! Building and breaking a brick at a time.

use super::*;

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

/// A door opens and shuts in its frame, unless something or somebody's in
/// its way.
#[test]
fn doors_open_and_shut_unless_something_is_in_the_way() {
    use brickstead_common::shape::DOORS;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 3000, -300);
    let a = join(&mut server, at.as_dvec3());
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    let piece = |server: &Server, name: &str, pos: I64Vec3| Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: server.reg.by_name(name).unwrap(),
            colour: brickstead_common::colour::RED,
        },
        pos,
        orient: Default::default(),
        flags: Default::default(),
        state: 0,
    };
    // Turned every way about the vertical, the frame stays where it is.
    let reg = brickstead_common::shape::ShapeRegistry::builtin();
    for quarter in 0..4 {
        let shut = Brick {
            orient: brickstead_common::orientation::Orientation::yaw(quarter),
            ..piece(&server, DOORS[0], at)
        };
        let open = brickstead_common::power::flipped(&reg, &shut).unwrap();
        let studs = |b: &Brick| {
            let mut all: Vec<_> = (brickstead_common::connect::connectors(&reg, b).iter())
                .map(|c| (c.pos.to_array(), c.dir as u8))
                .collect();
            all.sort_unstable();
            all
        };
        assert_eq!(studs(&open), studs(&shut));
        let again = brickstead_common::power::flipped(&reg, &open).unwrap();
        assert_eq!(again.key(), shut.key());
    }
    let shut = piece(&server, DOORS[0], at);
    let open = brickstead_common::power::flipped(&reg, &shut).unwrap();
    server.load_around(server.reach(&open));
    server.world.place(&reg, shut).unwrap();
    // It has a floor of plates before it, and a path behind.
    for z in [10, -40] {
        let floor = piece(&server, "plate_4x4", at + I64Vec3::new(0, 0, z));
        server.world.place(&reg, floor).unwrap();
    }
    let is_open = |s: &Server| s.world.find(&s.reg, open.key()).is_some();
    let toggle = |server: &mut Server, b: &Brick| {
        a.send(ClientMsg::Toggle(WireBrick::new(b))).unwrap();
        server.tick();
        edits(&drain(&a)).len()
    };
    assert_eq!(toggle(&mut server, &shut), 2);
    assert!(is_open(&server));
    assert_eq!(toggle(&mut server, &open), 2);
    assert!(!is_open(&server));
    // Somebody stands in front of it, by the hinge.
    let feet = (at + I64Vec3::new(4, 2, 25)).as_dvec3();
    let eye = brickstead_common::protocol::Posture::Standing.eye();
    server.clients[0].pos = Some(feet + DVec3::Y * eye);
    assert_eq!(toggle(&mut server, &shut), 0);
    server.clients[0].pos = Some(feet + DVec3::new(0.0, eye, 60.0));
    // Or a brick does.
    let brick = piece(&server, "brick_1x1", at + I64Vec3::new(0, 4, 30));
    let there = server.world.place(&reg, brick).unwrap();
    assert_eq!(toggle(&mut server, &shut), 0);
    server.world.remove(&reg, there).unwrap();
    assert_eq!(toggle(&mut server, &shut), 2);
}

/// Using a key sensor sets the key it reads: everyone is told, it's
/// kept, and an edit made from what it was before someone else's change
/// is refused.
#[test]
fn key_sensors_are_set_to_a_key() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::power::Key;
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

/// A big brick over a section's border: a rope from its far side may be
/// kept two sections from where its first stud is.
#[test]
fn ropes_come_down_with_a_brick_that_reaches_over_a_border() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::{Dir, Orientation};
    let mut server = Server::new(1, None);
    let id = Orientation::IDENTITY;
    // (Below the origin too, where sections are counted down.)
    for border in [640, -640] {
        let y = 6400;
        let at = I64Vec3::new(border - 40, y, 0);
        let plate = put_piece(&mut server, "plate_8x8", c::RED, id, at, true);
        let far = I64Vec3::new(border + 640, y, 0);
        let post = put_piece(&mut server, "brick_1x1", c::RED, id, far, true);
        let ends = |b: &Brick| {
            cable::exits_of(&server.reg, b, cable::CableKind::Rope)
                .unwrap()
                .to_vec()
        };
        let up = |e: &&(I64Vec3, Dir)| e.1 == Dir::PosY;
        let from = *ends(&post).iter().find(up).unwrap();
        let all = ends(&plate);
        let to = *(all.iter().filter(up)).max_by_key(|e| e.0.x).unwrap();
        let rope = Cable::new(from, to, cable::CableKind::Rope, c::TAN);
        assert!(server.can_string(&rope));
        server.world.add_cable(&rope).unwrap();
        let (kept, first) = (rope.section(), SectionPos::containing(all[0].0));
        assert_eq!(kept.0.x - first.0.x, 2, "this far apart");
        let op = EditOp::Remove(WireBrick::new(&plate));
        server.apply(op, &mut Vec::new()).unwrap();
        assert!(server.world.cables_near(kept, 0).is_empty());
    }
}
