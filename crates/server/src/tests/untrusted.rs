//! What a client says that the game never would: none of it gets them
//! anything, or anyone else into trouble.

use superbrick_common::auth::Player;
use superbrick_common::colour::{GOLD, RED};
use superbrick_common::rules::{Mode, Rules};
use superbrick_common::shape::ShapeId;
use superbrick_common::survival::health::{Harm, MOST};

use super::*;

/// A world by `mode` with somebody in it, whom things hurt.
fn world(mode: Mode) -> (Server, ClientEnd) {
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(mode));
    let spawn = server.spawn();
    let a = join(&mut server, spawn);
    for _ in 0..100 {
        server.tick();
    }
    drain(&a);
    (server, a)
}

/// Seat and all, straight into the world by whoever's at the spawn.
fn seat_near(server: &mut Server) -> Brick {
    let at = server.spawn().as_i64vec3();
    let p = at.div_euclid(I64Vec3::new(10, 4, 10)) * I64Vec3::new(10, 4, 10);
    let kinds = (0..server.reg.len()).map(|k| ShapeId(k as u16));
    let seat = (kinds.filter_map(|k| server.reg.get(k)))
        .find(|s| s.is_seat())
        .map(|s| s.name.clone())
        .unwrap();
    put(server, &seat, RED, [p.x + 100, p.y - 3000 + 40, p.z + 300])
}

#[test]
fn many_small_steps_at_once_get_nobody_far() {
    let (mut server, a) = world(Mode::Survival);
    let from = server.clients[0].pos.unwrap();
    // However long they stood still before.
    server.ticks += 100_000;
    a.send(ClientMsg::Position(from + DVec3::X * 1e6)).unwrap();
    for k in 1..=1000 {
        let at = from + DVec3::X * 450.0 * k as f64;
        a.send(ClientMsg::Position(at)).unwrap();
    }
    for _ in 0..10 {
        server.tick();
    }
    let far = server.clients[0].pos.unwrap().distance(from);
    assert!(far < 40_000.0, "{far}");
}

#[test]
fn whoever_comes_is_where_they_left() {
    let mut server = Server::new(1, None);
    server.set_rules(Rules::new(Mode::Survival));
    let left = DVec3::new(300_000.0, 1500.0, -40_000.0);
    let seen = Seen {
        pos: left.to_array(),
        yaw: 1.0,
    };
    server.seen.insert([9; 16], seen);
    let a = server.connect();
    a.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [9; 16],
    })
    .unwrap();
    // (A game says where its view is before it's heard where that should
    // be.)
    a.send(ClientMsg::Position(DVec3::Y * 2000.0)).unwrap();
    server.tick();
    a.send(ClientMsg::Position(left + DVec3::X * 20.0)).unwrap();
    server.tick();
    assert_eq!(server.clients[0].pos, Some(left + DVec3::X * 20.0));
    assert_eq!(server.seen[&[9; 16]].yaw, 1.0);
    let puts: Vec<_> = (drain(&a).into_iter())
        .filter(|m| matches!(m, ServerMsg::Place(p) if *p != left))
        .collect();
    assert_eq!(puts, []);
}

#[test]
fn whoever_drives_is_by_their_vehicle() {
    let (mut server, a) = world(Mode::Survival);
    let seat = seat_near(&mut server);
    a.send(ClientMsg::Board(WireBrick::new(&seat))).unwrap();
    server.tick();
    assert!(server.constructs[0].ride.is_some());
    let by = seat.pos.as_dvec3() + DVec3::Y * 40.0;
    a.send(ClientMsg::Position(by)).unwrap();
    server.tick();
    assert_eq!(server.clients[0].pos, Some(by));
    a.send(ClientMsg::Position(by + DVec3::X * 100_000.0))
        .unwrap();
    server.tick();
    assert!(server.clients[0].pos.unwrap().distance(by) < 500.0);
    // Nor once they're out.
    a.send(ClientMsg::Leave).unwrap();
    a.send(ClientMsg::Position(by + DVec3::X * 100_000.0))
        .unwrap();
    server.tick();
    assert!(server.clients[0].pos.unwrap().distance(by) < 500.0);
}

#[test]
fn a_seat_boarded_stays_as_it_was_built() {
    let (mut server, a) = world(Mode::Survival);
    let seat = seat_near(&mut server);
    let golden = WireBrick {
        colour: GOLD.0,
        ..WireBrick::new(&seat)
    };
    a.send(ClientMsg::Board(golden)).unwrap();
    server.tick();
    assert_eq!(server.constructs[0].bricks[0].kind.colour, RED);
    assert_eq!(
        server.constructs[0].ride.as_ref().unwrap().seat.kind.colour,
        RED
    );
}

#[test]
fn a_seat_far_off_is_not_even_looked_for() {
    let (mut server, a) = world(Mode::Survival);
    let shape = seat_near(&mut server).kind.shape.0;
    let before = server.loaded.len();
    for k in 1..20 {
        let seat = WireBrick {
            shape,
            colour: 0,
            pos: [k * 1_000_000, 0, 0],
            orient: 0,
            state: 0,
        };
        a.send(ClientMsg::Board(seat)).unwrap();
    }
    server.tick();
    assert_eq!(server.loaded.len(), before);
}

#[test]
fn the_dead_neither_drive_nor_set_anything_down() {
    let (mut server, a) = world(Mode::Survival);
    let seat = seat_near(&mut server);
    let loose = Brick {
        pos: seat.pos + I64Vec3::Y * 40,
        ..seat
    };
    let k = server.add_construct(vec![loose], Vec::new(), HashMap::new(), None);
    let id = server.constructs[k].id;
    a.send(ClientMsg::Hurt(Harm::Fall, MOST)).unwrap();
    a.send(ClientMsg::Board(WireBrick::new(&seat))).unwrap();
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&loose),
    })
    .unwrap();
    a.send(ClientMsg::Settle { id }).unwrap();
    server.tick();
    assert_eq!(server.constructs.len(), 1);
    assert!(server.constructs[0].ride.is_none());
}

/// Those there aren't would have games that look them up fall over.
#[test]
fn a_colour_there_is_none_of_is_not_built_with() {
    let (mut server, a) = world(Mode::Creative);
    let brick = tower_brick(&mut server, 0);
    let odd = WireBrick {
        colour: 60_000,
        ..brick
    };
    a.send(ClientMsg::Edit(1, EditOp::Place(odd))).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 1 }));
}

/// Everything a client can say about places there can't be.
fn nonsense(reg: &ShapeRegistry, seat: ShapeId, at: i64) -> Vec<ClientMsg> {
    let w = |name: &str| WireBrick {
        shape: reg.by_name(name).unwrap().0,
        colour: 1,
        pos: [at, at, at],
        orient: 0,
        state: 0,
    };
    let kinds = [cable::CableKind::Wire, cable::CableKind::Rope];
    let cables = kinds.into_iter().flat_map(|k| {
        let end = |x: i64| (I64Vec3::new(x, at, at), Dir::ALL[0]);
        [
            Cable::new(end(at), end(at.wrapping_sub(100)), k, RED),
            Cable::new(end(at), end(at.wrapping_neg()), k, RED),
        ]
    });
    let mut out = vec![
        ClientMsg::Position(DVec3::splat(at as f64)),
        ClientMsg::Position(DVec3::splat(at as f64 * 1e200)),
        ClientMsg::Edit(1, EditOp::Place(w("brick_2x4"))),
        ClientMsg::Mine(Some(w("brick_2x4"))),
        ClientMsg::Edit(2, EditOp::Remove(w("brick_2x4"))),
        ClientMsg::Edit(
            3,
            EditOp::Configure {
                brick: w("key_sensor"),
                from: 0,
            },
        ),
        ClientMsg::Toggle(w("switch_off")),
        ClientMsg::Board(WireBrick {
            shape: seat.0,
            ..w("brick_2x4")
        }),
        ClientMsg::Rest(w("bed_2x6")),
        ClientMsg::Resend {
            x: at as i32,
            z: at as i32,
            layer: superbrick_common::layer::Layer::Ground,
        },
        ClientMsg::Push {
            id: 1,
            at: [at as f64; 3],
            dir: [f32::MAX; 3],
            speed: f32::MAX,
        },
        ClientMsg::Make(u16::MAX),
        ClientMsg::Hit(u32::MAX),
    ];
    for c in cables {
        out.push(ClientMsg::Edit(4, EditOp::Cable(c)));
        out.push(ClientMsg::Edit(5, EditOp::Uncable(c)));
        out.push(ClientMsg::Untie { id: 1, rope: c });
    }
    out
}

#[test]
fn places_there_can_not_be_are_nothing_to_the_server() {
    for mode in [Mode::Creative, Mode::Survival] {
        let (mut server, a) = world(mode);
        let seat = seat_near(&mut server);
        server.add_construct(vec![seat], Vec::new(), HashMap::new(), None);
        let reg = ShapeRegistry::builtin();
        for at in [i64::MAX, i64::MIN, i64::MIN + 1, 1 << 50, -(1 << 40)] {
            for msg in nonsense(&reg, seat.kind.shape, at) {
                a.send(msg).unwrap();
                server.tick();
            }
        }
        assert!(!drain(&a).is_empty());
        assert!(server.clients[0].pos.unwrap().length() < 1e12);
    }
}

#[test]
fn one_who_says_a_great_deal_is_heard_a_bit_at_a_time() {
    let mut server = Server::new(1, None);
    let who = Player {
        id: [5; 16],
        name: "Chatty".into(),
    };
    let a = server.join(who, [127, 0, 0, 1].into()).unwrap();
    a.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    server.tick();
    drain(&a);
    for _ in 0..5000 {
        a.send(ClientMsg::Mine(None)).unwrap();
    }
    a.send(ClientMsg::Chat("done".into())).unwrap();
    let done = |a: &ClientEnd| {
        // (What a tick says to them is sent by another thread.)
        std::thread::sleep(std::time::Duration::from_millis(20));
        let said = |m: &ServerMsg| matches!(m, ServerMsg::Chat(l) if l.ends_with("done"));
        drain(a).iter().any(said)
    };
    server.tick();
    assert!(!done(&a));
    let heard = (0..30).any(|_| {
        server.tick();
        done(&a)
    });
    assert!(heard, "but all of it");
}

/// (They'd be out of animals' reach.)
#[test]
fn nobody_flies_in_survival_whatever_they_say() {
    let (mut server, a) = world(Mode::Survival);
    server.fauna.on = true;
    a.send(ClientMsg::Keep(protocol::Kept {
        pitch: 0.0,
        walking: false,
        speed: 77.0,
        hotbar: protocol::Hotbar::default(),
    }))
    .unwrap();
    for _ in 0..10 {
        server.tick();
    }
    assert!(!server.kept[&server.clients[0].player.unwrap()].walking);
    assert!(server.fauna.watchers[0].afoot);
}
