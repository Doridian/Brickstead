//! Joining, talking, and coming back.

use super::*;
use brickstead_common::protocol::START_OF_DAY;

#[test]
fn disconnected_clients_are_dropped() {
    let mut server = Server::new(1, None);
    drop(server.connect());
    server.tick();
    assert!(!server.has_clients());
}

#[test]
fn players_see_each_other() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    let b = join(&mut server, DVec3::new(100.0, 0.0, 0.0));
    let players = |msgs: &[ServerMsg]| {
        msgs.iter()
            .filter_map(|m| match m {
                ServerMsg::Players(news) => Some(news),
                _ => None,
            })
            .next_back()
            .map(|news| news.here.iter().map(|p| p.state()).collect::<Vec<_>>())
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
    assert!((players(&drain(&a)).unwrap()[0].yaw - 1.5).abs() < 1e-3);

    // And what's in their hand, unless it reaches further than it could.
    let near = Holding::Hook(Some(DVec3::new(300.0, 200.0, 0.0)));
    let said_and_seen = [
        (near, near),
        (Holding::Hook(Some(DVec3::splat(1e6))), near),
        (Holding::Picks(Some(DVec3::NAN)), near),
        (Holding::Glider(true), Holding::Glider(true)),
    ];
    for (k, (said, seen)) in said_and_seen.into_iter().enumerate() {
        b.send(ClientMsg::Hold(said, HandLight::Torch)).unwrap();
        b.send(ClientMsg::Position(DVec3::new(101.0 + k as f64, 0.0, 0.0)))
            .unwrap();
        for _ in 0..3 {
            server.tick();
        }
        let b = players(&drain(&a)).unwrap()[0];
        assert_eq!((b.holding, b.light), (seen, HandLight::Torch));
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

    // A leaving player is gone.
    drop(b);
    for _ in 0..3 {
        server.tick();
    }
    let gone: Vec<u32> = (drain(&a).into_iter())
        .filter_map(|m| match m {
            ServerMsg::Players(news) => Some(news.gone),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(gone, [seen.id]);
}

/// Who's far off is told of less often, but what they do besides moving at
/// once; and where they come to a stop, and that they've come near.
#[test]
fn players_far_off_are_told_of_now_and_then() {
    let mut server = Server::new(1, None);
    let ends = [0.0, 1000.0, 6000.0, 30_000.0].map(|x| join(&mut server, DVec3::X * x));
    let walk = |server: &mut Server, x: f64, turns: usize| {
        for k in 1..=turns {
            let at = DVec3::new(x, k as f64, 0.0);
            ends[0].send(ClientMsg::Position(at)).unwrap();
            for _ in 0..PLAYERS_INTERVAL {
                server.tick();
            }
        }
    };
    let me = server.clients[0].id;
    let told = |k: usize| -> Vec<PlayerState> {
        let all = drain(&ends[k]).into_iter().filter_map(|m| match m {
            ServerMsg::Players(news) => Some(news.here),
            _ => None,
        });
        let all = all.flatten().filter(|p| p.id == me);
        all.map(|p| p.state()).collect()
    };
    walk(&mut server, 0.0, 1);
    (1..4).for_each(|k| drop(told(k)));
    walk(&mut server, 0.0, 32);
    // (The first step is where they were.)
    assert_eq!([1, 2, 3].map(|k| told(k).len()), [31, 8, 2]);
    // They stop, which all hear of in time, once.
    for _ in 0..20 * PLAYERS_INTERVAL {
        server.tick();
    }
    for k in 2..4 {
        let told = told(k);
        assert!(told.len() <= 1);
        let known = &server.clients[k].players;
        let known = known.iter().find(|p| p.id == me).unwrap();
        assert_eq!(known.state().pos.y, 32.0);
    }
    ends[0].send(ClientMsg::Pose(Posture::Prone)).unwrap();
    for _ in 0..PLAYERS_INTERVAL {
        server.tick();
    }
    assert!(told(3).iter().any(|p| p.posture == Posture::Prone));
    // With a rifle in hand they're told of as if they were near.
    let rifle = Holding::Rifle {
        skin: protocol::RifleSkin::Superbrick,
        aiming: true,
        reloading: false,
    };
    ends[3]
        .send(ClientMsg::Hold(rifle, HandLight::None))
        .unwrap();
    walk(&mut server, 1.0, 16);
    assert_eq!(told(3).len(), 16);
    ends[3]
        .send(ClientMsg::Hold(Holding::Nothing, HandLight::None))
        .unwrap();
    // (By the one who was furthest.)
    walk(&mut server, 29_000.0, 1);
    assert_eq!(told(3).last().unwrap().pos.x, 29_000.0);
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
fn players_come_back_where_they_left() {
    let dir = std::env::temp_dir().join(format!("brickstead-seen-{}", std::process::id()));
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
    let dir = std::env::temp_dir().join(format!("brickstead-kept-{}", std::process::id()));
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
        server.forced = Some((Weather::Rain.into(), server.ticks + 100));
        for _ in 0..30 {
            server.tick();
        }
        (server.day(), server.weather_secs())
    };
    let mut server = Server::new(1, saves());
    assert!((server.day() - day).abs() < 1e-9, "the time of day goes on");
    assert_eq!(server.weather_secs(), weather_secs, "and the weather");
    assert_eq!(
        server.forced.map(|f| (f.0.kind, f.1 - server.ticks)),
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
                ServerMsg::Weather { forced, .. } => Some(forced.map(|f| f.kind)),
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
