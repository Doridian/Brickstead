//! Those who only look on (`gamemode.rs`).

use brickstead_common::auth::Player;
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::survival::health::Harm;

use super::*;

fn world(spectating: bool) -> Server {
    let mut server = Server::new(1, None);
    server.set_rules(Rules {
        spectating,
        ..Rules::new(Mode::Survival)
    });
    server
}

/// Somebody from elsewhere, who's no op, there at `at`: their place among
/// the clients too.
fn guest(server: &mut Server, n: u8, at: DVec3) -> (ClientEnd, usize) {
    let id = [n; 16];
    let seen = Seen {
        pos: at.to_array(),
        yaw: 0.0,
    };
    server.seen.insert(id, seen);
    let name = format!("Guest{n}");
    let end = server
        .join(Player { id, name }, [127, 0, 0, 1].into())
        .unwrap();
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: id,
    })
    .unwrap();
    server.tick();
    (end, server.clients.len() - 1)
}

fn some_ticks(server: &mut Server) {
    for _ in 0..PLAYERS_INTERVAL + 1 {
        server.tick();
    }
}

/// Whom client `i` was last told is there.
fn sees(server: &Server, i: usize) -> Vec<u32> {
    server.clients[i].players.iter().map(|p| p.id).collect()
}

#[test]
fn spectators_are_seen_by_spectators_alone() {
    let mut server = world(true);
    server.fauna.on = true;
    let at = server.spawn();
    let (_a, a) = guest(&mut server, 1, at);
    let (_b, b) = guest(&mut server, 2, at);
    let (_c, c) = guest(&mut server, 3, at);
    server.choose_mode(b, Some("spectator"));
    server.choose_mode(c, Some("spectator"));
    some_ticks(&mut server);
    let id = |i: usize| server.clients[i].id;
    assert!(sees(&server, a).is_empty());
    assert_eq!(sees(&server, b), [id(a), id(c)]);
    assert_eq!(sees(&server, c), [id(a), id(b)]);
    // Nor do animals and foes know of them.
    let noticed: Vec<u32> = server.fauna.watchers.iter().map(|w| w.client).collect();
    assert_eq!(noticed, [id(a)]);
    server.choose_mode(b, Some("world"));
    some_ticks(&mut server);
    assert_eq!(sees(&server, a), [server.clients[b].id]);
}

#[test]
fn spectators_change_nothing_and_nothing_hurts_them() {
    let mut server = world(true);
    let at = server.spawn();
    let host = join(&mut server, at);
    server.tick();
    let brick = tower_brick(&mut server, 0);
    server.gamemode(
        &crate::admin::By::Client(server.clients[0].id, String::new()),
        &["spectator"],
    );
    assert!(server.spectates(0));
    drain(&host);
    host.send(ClientMsg::Edit(7, EditOp::Place(brick))).unwrap();
    host.send(ClientMsg::Hurt(Harm::Fall, 4)).unwrap();
    server.hurt(0, Harm::Storm, 4);
    server.tick();
    let said = drain(&host);
    let refused = |m: &ServerMsg| matches!(m, ServerMsg::Rejected { seq: 7 });
    assert!(said.iter().any(refused), "or they'd count on it");
    let hurt = |m: &ServerMsg| matches!(m, ServerMsg::Health(..));
    assert!(!said.iter().any(hurt));
    assert!(server.brick_there(&brick).is_none());
}

#[test]
fn whoever_plays_on_is_where_they_began_to_look_on() {
    let mut server = world(true);
    let at = server.spawn();
    let (_a, a) = guest(&mut server, 1, at);
    server.choose_mode(a, Some("spectator"));
    let far = at + DVec3::new(90_000.0, 500.0, 0.0);
    server.handle(a, ClientMsg::Position(far));
    assert_eq!(
        server.clients[a].pos,
        Some(far),
        "they fly as fast as they like"
    );
    server.choose_mode(a, Some("world"));
    assert!(server.survives(a));
    assert_eq!(server.clients[a].pos, Some(at));
    // (What they said before they heard of it.)
    server.handle(a, ClientMsg::Position(far));
    assert_eq!(server.clients[a].pos, Some(at));
}

#[test]
fn only_ops_look_on_unless_the_rules_let_everyone() {
    let mut server = world(false);
    let at = server.spawn();
    let (_a, a) = guest(&mut server, 1, at);
    assert!(
        server
            .choose_mode(a, Some("spectator"))
            .contains("only ops")
    );
    assert!(!server.spectates(a));
    let who = server.clients[a].proven.clone().unwrap();
    server.access.set_op(&who, true);
    let by = crate::admin::By::Client(server.clients[a].id, who.name.clone());
    server.gamemode(&by, &["spectator"]);
    assert!(server.spectates(a));
    // It goes with being an op,
    server.admin(&crate::admin::By::Console, "ops", &["remove", &who.name]);
    assert!(!server.spectates(a) && server.survives(a));
    // but not when it was done to them, and then they can't undo it.
    let console = crate::admin::By::Console;
    server.gamemode(&console, &["spectator", &who.name]);
    assert!(server.spectates(a));
    let everyone = Rules {
        spectating: true,
        ..*server.rules()
    };
    server.set_rules(everyone);
    server.choose_mode(a, Some("world"));
    assert!(server.spectates(a));
    server.gamemode(&console, &["world", &who.name]);
    // With the rule it's their own to choose, but no other mode is; and
    // without it they play again.
    server.choose_mode(a, Some("creative"));
    assert!(server.survives(a));
    server.choose_mode(a, Some("spectator"));
    assert!(server.spectates(a));
    server.set_rules(Rules {
        spectating: false,
        ..everyone
    });
    assert!(server.survives(a));
}

#[test]
fn the_dead_get_up_before_they_look_on() {
    let mut server = world(true);
    let at = server.spawn();
    let (_a, a) = guest(&mut server, 1, at);
    server.life(a).unwrap().health.halves = 0;
    assert_eq!(server.choose_mode(a, Some("spectator")), "get up first");
    assert!(!server.alive(a));
}
