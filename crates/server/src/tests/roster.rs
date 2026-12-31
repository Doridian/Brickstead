//! The list of who's here (`roster.rs`).

use std::sync::Arc;
use std::time::Duration;

use brickstead_common::auth::Player;
use brickstead_common::protocol::Present;
use brickstead_common::rules::{Mode, Rules};

use super::*;
use crate::roster::Line;

/// Somebody who comes over a network so slow.
fn guest(server: &mut Server, n: u8, ms: u64) -> (ClientEnd, Arc<Line>) {
    let who = Player {
        id: [n; 16],
        name: format!("Guest{n}"),
    };
    let end = server.join(who, [10, 0, 0, n].into()).unwrap();
    end.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [0; 16],
    })
    .unwrap();
    let line = Arc::new(Line::default());
    line.set(Duration::from_millis(ms));
    server.clients.last_mut().unwrap().line = Some(line.clone());
    (end, line)
}

/// The lists `end` is sent in two seconds and a bit.
fn told(server: &mut Server, end: &ClientEnd) -> Vec<(u32, Vec<Present>)> {
    for _ in 0..2 * TICK_HZ + 6 {
        server.tick();
    }
    if let Some(post) = &server.post {
        let (mine, last) = in_process();
        post.send(vec![(last.sender(), vec![ServerMsg::Chat(String::new())])]);
        mine.recv().unwrap();
    }
    let all = drain(end).into_iter().filter_map(|m| match m {
        ServerMsg::Here { you, all } => Some((you, all)),
        _ => None,
    });
    all.collect()
}

#[test]
fn the_list_says_who_is_here_and_how_far_off() {
    let mut server = Server::new(1, None);
    let host = join_as(&mut server, DVec3::ZERO, [9; 16]);
    let (_a, line) = guest(&mut server, 1, 40);
    server.console("ops add Guest1");
    let (you, all) = told(&mut server, &host).pop().unwrap();
    assert_eq!((you, all.len()), (server.clients[0].id, 2));
    // There's no network between the host and their own world.
    assert!(all[0].host && all[0].ping.is_none());
    assert!(all[1].op && !all[1].host && all[1].ping == Some(40));
    // A little more or less is no news; a lot is.
    line.set(Duration::from_millis(43));
    assert_eq!(told(&mut server, &host), []);
    line.set(Duration::from_secs(1000));
    let lists = told(&mut server, &host);
    assert_eq!((lists.len(), lists[0].1[1].ping), (1, Some(9999)));
    let (b, _) = guest(&mut server, 2, 90);
    assert_eq!(told(&mut server, &host).last().unwrap().1.len(), 3);
    drop(b);
    assert_eq!(told(&mut server, &host).last().unwrap().1.len(), 2);
}

#[test]
fn only_ops_and_other_spectators_hear_who_looks_on() {
    let mut server = Server::new(1, None);
    server.set_rules(Rules {
        spectating: true,
        ..Rules::new(Mode::Creative)
    });
    let ends: Vec<_> = (1..=4).map(|n| guest(&mut server, n, 40).0).collect();
    server.console("ops add Guest1");
    for _ in 0..12 {
        server.tick();
    }
    server.choose_mode(1, Some("spectator"));
    server.choose_mode(2, Some("spectator"));
    let looks_on = |server: &mut Server, k: usize| -> Vec<bool> {
        let (_, all) = told(server, &ends[k]).pop().unwrap();
        all.iter().map(|p| p.spectates).collect()
    };
    let known = [false, true, true, false];
    assert_eq!(looks_on(&mut server, 0), known);
    // (The others were told at the same time.)
    let last = |end: &ClientEnd| -> Vec<bool> {
        let mut all = drain(end).into_iter().filter_map(|m| match m {
            ServerMsg::Here { all, .. } => Some(all),
            _ => None,
        });
        let all = all.next_back().unwrap();
        all.iter().map(|p| p.spectates).collect()
    };
    assert_eq!(last(&ends[1]), known);
    assert_eq!(last(&ends[3]), [false; 4]);
}
