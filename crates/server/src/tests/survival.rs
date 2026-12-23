//! Survival: mining, the bag, harm and dying.

use superbrick_common::colour::ROCK;
use superbrick_common::rules::{Death, Mode, Rules};
use superbrick_common::survival::bag::Bag;
use superbrick_common::survival::health::{Harm, MOST};

use super::*;

fn survival() -> Rules {
    Rules::new(Mode::Survival)
}

/// A world in survival and somebody by the tower's foot, whom things hurt.
fn world(rules: Rules) -> (Server, ClientEnd, WireBrick) {
    let mut server = Server::new(1, None);
    server.set_rules(rules);
    let brick = tower_brick(&mut server, 0);
    let at = brick.position().as_dvec3() + DVec3::new(60.0, 50.0, 0.0);
    let a = join(&mut server, at);
    for _ in 0..100 {
        server.tick();
    }
    drain(&a);
    (server, a, brick)
}

fn bag(msgs: &[ServerMsg]) -> Option<Bag> {
    let one = |m: &ServerMsg| match m {
        ServerMsg::Bag(b) => Some(b.clone()),
        _ => None,
    };
    msgs.iter().rev().find_map(one)
}

fn health(msgs: &[ServerMsg]) -> Option<u8> {
    let one = |m: &ServerMsg| match m {
        ServerMsg::Health(h, _) => Some(*h),
        _ => None,
    };
    msgs.iter().rev().find_map(one)
}

/// Ticks until the brick's gone, having asked at once.
fn mine(server: &mut Server, a: &ClientEnd, brick: WireBrick) -> (u32, Vec<ServerMsg>) {
    a.send(ClientMsg::Mine(Some(brick))).unwrap();
    a.send(ClientMsg::Edit(9, EditOp::Remove(brick))).unwrap();
    for k in 1..200 {
        server.tick();
        let msgs = drain(a);
        if !edits(&msgs).is_empty() {
            return (k, msgs);
        }
    }
    panic!("never mined");
}

#[test]
fn nothing_is_built_out_of_nothing() {
    let (mut server, a, brick) = world(survival());
    a.send(ClientMsg::Edit(1, EditOp::Place(brick))).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert!(edits(&msgs).is_empty());
    assert!(matches!(
        msgs[..],
        [ServerMsg::Rejected { seq: 1 }, ServerMsg::Bag(_)]
    ));
}

#[test]
fn mining_takes_its_time_however_soon_one_asks() {
    let (mut server, a, w) = world(survival());
    let brick = WireBrick {
        colour: ROCK.0,
        ..w
    };
    // Somebody else's: just built, it'd come down at once.
    let b = brick.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    // Without having started on it, not at all.
    a.send(ClientMsg::Edit(1, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert!(matches!(
        drain(&a)[..],
        [ServerMsg::Rejected { seq: 1 }, ServerMsg::Bag(_)]
    ));
    let shape = server.reg.get(b.kind.shape).unwrap();
    let takes = superbrick_common::survival::material::seconds(shape, &b).unwrap();
    let (ticks, msgs) = mine(&mut server, &a, brick);
    let secs = ticks as f32 / TICK_HZ as f32;
    assert!(
        (takes - 0.3..=takes + 0.1).contains(&secs),
        "{secs} of {takes}"
    );
    let got = bag(&msgs).unwrap();
    assert!(got.has(ROCK) > 0);

    // With that it's built again, and at once taken back down.
    a.send(ClientMsg::Edit(2, EditOp::Place(brick))).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!((edits(&msgs).len(), bag(&msgs)), (1, Some(Bag::default())));
    a.send(ClientMsg::Edit(3, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert_eq!(bag(&drain(&a)), Some(got));
}

#[test]
fn far_things_are_out_of_reach() {
    let (mut server, a, w) = world(survival());
    let b = w.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    let at = server.clients[0].pos.unwrap() + DVec3::X * 1500.0;
    a.send(ClientMsg::Position(at)).unwrap();
    a.send(ClientMsg::Mine(Some(w))).unwrap();
    a.send(ClientMsg::Edit(1, EditOp::Remove(w))).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 1 }));
}

#[test]
fn one_who_dies_drops_their_bag_and_gets_up_at_the_spawn() {
    let mut rules = survival();
    rules.death = Death::Drop;
    let (mut server, a, brick) = world(rules);
    let player = server.clients[0].player.unwrap();
    server.life(0).unwrap().bag.stuff.insert(ROCK.0, 100);
    // Only what one's own game can know is taken from it.
    a.send(ClientMsg::Hurt(Harm::Player, 5)).unwrap();
    a.send(ClientMsg::Hurt(Harm::Fall, 5)).unwrap();
    server.tick();
    assert_eq!(health(&drain(&a)), Some(MOST - 5));
    a.send(ClientMsg::Hurt(Harm::Fall, 200)).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!((health(&msgs), bag(&msgs)), (Some(0), Some(Bag::default())));
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Chat(c) if c.contains("fell"));
    assert!(msgs.iter().any(told));
    assert!(
        msgs.iter()
            .any(|m| matches!(m, ServerMsg::Dropped(d) if d.len() == 1))
    );
    let there = server.clients[0].pos.unwrap();

    // Dead, they do nothing.
    a.send(ClientMsg::Edit(1, EditOp::Place(brick))).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 1 }));
    a.send(ClientMsg::Rise).unwrap();
    server.tick();
    let msgs = drain(&a);
    assert_eq!(health(&msgs), Some(MOST));
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::Place(_))));

    // Back where they fell, the bag's theirs again.
    server.clients[0].at_work = Default::default();
    a.send(ClientMsg::Position(there)).unwrap();
    for _ in 0..12 {
        server.tick();
    }
    let msgs = drain(&a);
    assert_eq!(bag(&msgs).unwrap().has(ROCK), 100);
    assert!(msgs.contains(&ServerMsg::Dropped(Vec::new())));
    assert_eq!(server.lives.all[&player].bag.has(ROCK), 100);
}

#[test]
fn who_jumps_across_the_map_is_put_back() {
    let (mut server, a, _) = world(survival());
    let was = server.clients[0].pos.unwrap();
    a.send(ClientMsg::Position(was + DVec3::X * 300.0)).unwrap();
    server.tick();
    assert!(drain(&a).is_empty());
    a.send(ClientMsg::Position(was + DVec3::X * 90_000.0))
        .unwrap();
    server.tick();
    let back = ServerMsg::Place(was + DVec3::X * 300.0);
    assert!(drain(&a).contains(&back));
}

#[test]
fn players_only_hurt_each_other_where_they_may() {
    let (mut server, a, _) = world(survival());
    let at = server.clients[0].pos.unwrap();
    let b = join_as(&mut server, at + DVec3::X * 80.0, [7; 16]);
    for _ in 0..100 {
        server.tick();
    }
    drain(&b);
    let id = server.clients[1].id;
    a.send(ClientMsg::Hit(id)).unwrap();
    server.tick();
    assert_eq!(health(&drain(&b)), None);
    let mut rules = survival();
    rules.fighting = true;
    server.set_rules(rules);
    // One blow at a time.
    a.send(ClientMsg::Hit(id)).unwrap();
    a.send(ClientMsg::Hit(id)).unwrap();
    server.tick();
    let msgs = drain(&b);
    assert_eq!(health(&msgs), Some(MOST - 3));
    assert!(msgs.iter().any(|m| matches!(m, ServerMsg::Shove(_))));
}

#[test]
fn bags_and_wounds_are_kept() {
    let (dir, saves) = temp_saves("lives");
    {
        let mut server = Server::new(1, Some(saves()));
        server.made_with(survival());
        let a = join_as(&mut server, DVec3::ZERO, [7; 16]);
        for _ in 0..100 {
            server.tick();
        }
        server.life(0).unwrap().bag.stuff.insert(ROCK.0, 100);
        a.send(ClientMsg::Hurt(Harm::Heat, 5)).unwrap();
        server.tick();
    }
    let mut server = Server::new(1, Some(saves()));
    // What it was made with doesn't undo what it's been set to.
    server.made_with(Rules::new(Mode::Creative));
    let a = join_as(&mut server, DVec3::ZERO, [7; 16]);
    server.tick();
    let msgs = drain(&a);
    assert_eq!(bag(&msgs).unwrap().has(ROCK), 100);
    assert_eq!(health(&msgs), Some(MOST - 5));
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Client `a`, the only one, killed and up again: where to, and what
/// they're told.
fn up_again(server: &mut Server, a: &ClientEnd) -> (DVec3, Vec<String>) {
    for _ in 0..100 {
        server.tick();
    }
    drain(a);
    a.send(ClientMsg::Hurt(Harm::Fall, MOST)).unwrap();
    a.send(ClientMsg::Rise).unwrap();
    server.tick();
    let (mut to, mut said) = (None, Vec::new());
    for m in drain(a) {
        match m {
            ServerMsg::Place(p) => to = Some(p),
            ServerMsg::Chat(line) => said.push(line),
            _ => {}
        }
    }
    (to.expect("put somewhere"), said)
}

#[test]
fn who_has_a_bed_gets_up_by_it_while_it_stands() {
    let (dir, saves) = temp_saves("bed");
    let mut server = Server::new(1, Some(saves()));
    // On a post, clear of the land.
    let post: Vec<WireBrick> = (0..8).map(|n| tower_brick(&mut server, n)).collect();
    let at = post[7].position() + I64Vec3::Y * 12;
    let by = at.as_dvec3() + DVec3::new(40.0, 50.0, 30.0);
    let a = join_as(&mut server, by, [9; 16]);
    let bed = WireBrick {
        shape: server.reg.by_name("bed_2x6").unwrap().0,
        pos: at.to_array(),
        ..post[0]
    };
    for (n, w) in post.into_iter().chain([bed]).enumerate() {
        a.send(ClientMsg::Edit(n as u32, EditOp::Place(w))).unwrap();
        server.tick();
    }
    assert!(server.brick_there(&bed).is_some());
    server.set_rules(survival());
    let on_it = at.as_dvec3() + DVec3::new(10.0, 10.0 + Posture::Standing.eye(), 30.0);
    assert_ne!(up_again(&mut server, &a).0, on_it, "not theirs yet");

    server.clients[0].at_work.was = None;
    a.send(ClientMsg::Position(by)).unwrap();
    a.send(ClientMsg::Rest(bed)).unwrap();
    let (to, said) = up_again(&mut server, &a);
    assert_eq!(to, on_it, "{said:?}");
    // It's kept.
    server.save();
    drop((server, a));
    let mut server = Server::new(1, Some(saves()));
    let a = join_as(&mut server, by, [9; 16]);
    assert_eq!(up_again(&mut server, &a).0, on_it);

    // With a brick over it they get up beside it, and without it at the
    // spawn.
    let brick = bed.brick(&server.reg).unwrap();
    let over = Brick {
        pos: at + I64Vec3::new(0, 30, 20),
        ..tower_brick(&mut server, 0).brick(&server.reg).unwrap()
    };
    server.world.place(&server.reg, over).unwrap();
    let (to, _) = up_again(&mut server, &a);
    assert!(to != on_it && to.distance(on_it) < 60.0, "{to} by {on_it}");
    server.break_bricks(&[brick]);
    let (to, said) = up_again(&mut server, &a);
    assert!(to.distance(on_it) > 20.0);
    assert!(said.iter().any(|l| l.contains("gone")), "{said:?}");
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A brick somebody else built there, and `a` asking for it at once.
fn asks_too_soon(server: &mut Server, a: &ClientEnd, w: WireBrick) {
    let w = WireBrick {
        shape: server.reg.by_name("brick_2x4").unwrap().0,
        colour: ROCK.0,
        pos: [w.pos[0] + 40, w.pos[1] + 120, w.pos[2]],
        ..w
    };
    let b = w.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    a.send(ClientMsg::Mine(Some(w))).unwrap();
    a.send(ClientMsg::Edit(7, EditOp::Remove(w))).unwrap();
    server.tick();
    assert!(!drain(a).contains(&ServerMsg::Rejected { seq: 7 }));
}

/// They've counted on it: a hole would be left where it still is.
#[test]
fn an_edit_still_waiting_when_one_dies_is_refused() {
    let (mut server, a, w) = world(survival());
    asks_too_soon(&mut server, &a, w);
    a.send(ClientMsg::Hurt(Harm::Fall, MOST)).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 7 }));
}

#[test]
fn an_edit_still_waiting_when_survival_ends_is_answered() {
    let (mut server, a, w) = world(survival());
    asks_too_soon(&mut server, &a, w);
    server.set_rules(Rules::new(Mode::Creative));
    for _ in 0..60 {
        server.tick();
    }
    let answered = |m: &ServerMsg| {
        matches!(
            m,
            ServerMsg::Rejected { seq: 7 } | ServerMsg::Edit { seq: Some(7), .. }
        )
    };
    assert!(drain(&a).iter().any(answered));
}

#[test]
fn who_was_dead_when_survival_ended_lives_when_it_comes_back() {
    let (mut server, a, _) = world(survival());
    a.send(ClientMsg::Hurt(Harm::Fall, MOST)).unwrap();
    server.tick();
    server.set_rules(Rules::new(Mode::Creative));
    server.tick();
    drain(&a);
    server.set_rules(survival());
    server.tick();
    assert_eq!(health(&drain(&a)), Some(MOST));
}
