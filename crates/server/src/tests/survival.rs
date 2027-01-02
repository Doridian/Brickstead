//! Survival: mining, the bag, harm and dying.

use brickstead_common::colour::{IRON_ORE, METAL, ROCK};
use brickstead_common::rules::{Death, Mode, Rules};
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::{Harm, MOST};

use super::*;
use crate::survival::SAFE_AT_MOST;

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
    settle_in(&mut server, &a);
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
    let takes = brickstead_common::survival::material::seconds(shape, &b).unwrap();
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
    settle_in(&mut server, &b);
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
        settle_in(&mut server, &a);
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
    settle_in(server, a);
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

/// Killed high up, over nothing: nobody would get at the bag there.
#[test]
fn a_bag_dropped_in_the_air_comes_down_to_what_is_under_it() {
    let mut rules = survival();
    rules.death = Death::Drop;
    let (mut server, a, brick) = world(rules);
    let b = brick.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    server.life(0).unwrap().bag.stuff.insert(ROCK.0, 100);
    let top = b.pos.y + 12;
    let up = DVec3::new(5.0, top as f64 + 3000.0, 5.0);
    server.moved(0, up);
    a.send(ClientMsg::Hurt(Harm::Crash, MOST)).unwrap();
    server.tick();
    let msgs = drain(&a);
    let at = msgs.iter().find_map(|m| match m {
        ServerMsg::Dropped(d) => d.first().copied(),
        _ => None,
    });
    assert_eq!(at, Some(DVec3::new(5.0, top as f64, 5.0)));
}

/// What stands there now is somebody else's.
#[test]
fn what_another_took_down_and_built_again_is_not_just_built() {
    let (mut server, a, brick) = world(survival());
    let at = server.clients[0].pos.unwrap();
    let b = join_as(&mut server, at, [7; 16]);
    server.tick();
    for i in 0..2 {
        let red = brickstead_common::colour::RED;
        server.life(i).unwrap().bag.stuff.insert(red.0, 100);
    }
    a.send(ClientMsg::Edit(1, EditOp::Place(brick))).unwrap();
    server.tick();
    mine(&mut server, &b, brick);
    b.send(ClientMsg::Edit(2, EditOp::Place(brick))).unwrap();
    server.tick();
    drain(&a);
    a.send(ClientMsg::Edit(3, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 3 }));
}

/// They can't do anything yet.
#[test]
fn who_just_joined_is_not_pushed_about_by_blows() {
    let mut rules = survival();
    rules.fighting = true;
    let (mut server, a, _) = world(rules);
    let at = server.clients[0].pos.unwrap();
    let b = join_as(&mut server, at + DVec3::X * 80.0, [7; 16]);
    server.tick();
    let id = server.clients[1].id;
    a.send(ClientMsg::Hit(id)).unwrap();
    server.tick();
    assert!(!drain(&b).iter().any(|m| matches!(m, ServerMsg::Shove(_))));
}

/// With the network slow the land's still on its way when 3 seconds are up.
#[test]
fn who_joins_is_safe_until_they_have_the_land_round_them() {
    let mut rules = survival();
    rules.fighting = true;
    let (mut server, a, _) = world(rules);
    let at = server.clients[0].pos.unwrap();
    let b = join_as(&mut server, at + DVec3::X * 80.0, [7; 16]);
    let id = server.clients[1].id;
    // How many seconds it takes till they can be hurt, who take what's sent
    // from second `from` on.
    let mut hurt_after = |b: &ClientEnd, from: u32| {
        for n in 0..20 * TICK_HZ {
            if n >= from * TICK_HZ {
                let msgs = drain(b);
                if health(&msgs).is_some_and(|h| h < MOST) {
                    return n / TICK_HZ;
                }
            }
            a.send(ClientMsg::Hit(id)).unwrap();
            server.tick();
        }
        panic!("safe for good")
    };
    let slow = hurt_after(&b, 6);
    assert!((9..12).contains(&slow), "{slow} s");
}

#[test]
fn nobody_is_safe_for_long_by_taking_nothing_nor_while_they_fight() {
    let mut rules = survival();
    rules.fighting = true;
    let (mut server, a, _) = world(rules);
    let at = server.clients[0].pos.unwrap();
    let b = join_as(&mut server, at + DVec3::X * 80.0, [7; 16]);
    let ids = [0, 1].map(|k| server.clients[k].id);
    for _ in 0..SAFE_AT_MOST - 10 {
        server.tick();
    }
    a.send(ClientMsg::Hit(ids[1])).unwrap();
    server.tick();
    assert_eq!(server.life(1).unwrap().health.halves, MOST);
    for _ in 0..20 {
        server.tick();
    }
    a.send(ClientMsg::Hit(ids[1])).unwrap();
    server.tick();
    assert!(server.life(1).unwrap().health.halves < MOST);

    // The third has only just come, and hits at once.
    let c = join_as(&mut server, at + DVec3::X * 80.0, [8; 16]);
    server.tick();
    let id = server.clients[2].id;
    c.send(ClientMsg::Hit(ids[1])).unwrap();
    server.tick();
    b.send(ClientMsg::Hit(id)).unwrap();
    server.tick();
    assert!(server.life(2).unwrap().health.halves < MOST);
}

#[test]
fn what_was_started_on_once_is_mined_once() {
    let (mut server, a, brick) = world(survival());
    let b = brick.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    mine(&mut server, &a, brick);
    for _ in 0..100 {
        server.tick();
    }
    server.world.place(&server.reg, b).unwrap();
    a.send(ClientMsg::Edit(1, EditOp::Remove(brick))).unwrap();
    server.tick();
    assert!(drain(&a).contains(&ServerMsg::Rejected { seq: 1 }));
}

/// All natural bricks in reach of `at` that can be mined, the nearest first.
fn minable(server: &mut Server, at: DVec3, reach: i64) -> Vec<Brick> {
    let round = WorldBox {
        min: at.as_i64vec3() - reach,
        max: at.as_i64vec3() + reach,
    };
    server.load_around(round);
    let mut all = Vec::new();
    server.world.query(&server.reg, round, |_, b| {
        let shape = server.reg.get(b.kind.shape).unwrap();
        let takes = brickstead_common::survival::material::seconds(shape, &b);
        if takes.is_some() && !shape.is_soft() {
            all.push(b);
        }
    });
    let off = |b: &Brick| (b.pos.as_dvec3() - at).length_squared();
    all.sort_by(|a, b| off(a).total_cmp(&off(b)));
    all
}

/// Mine `b` from `up` above it.
fn go_and_mine(server: &mut Server, a: &ClientEnd, b: &Brick) {
    server.moved(0, b.pos.as_dvec3() + DVec3::Y * 60.0);
    mine(server, a, WireBrick::new(b));
}

/// Wherever a world has one start: dig, build with it, find iron, and make
/// what one climbs with.
#[test]
fn the_first_steps_can_be_taken_where_one_starts() {
    for seed in [2, 5, 7, 42, 99] {
        let mut server = Server::new(seed, None);
        server.set_rules(survival());
        let at = server.free_spawn(0);
        let a = join(&mut server, at);
        for _ in 0..5 {
            server.tick();
        }
        // Dig by one's feet, and build a wall with that.
        let by = minable(&mut server, at, 250);
        assert!(by.len() > 10, "seed {seed}: {} to mine by hand", by.len());
        for b in by.iter().take(6) {
            if server.world.find(&server.reg, b.key()).is_some() {
                go_and_mine(&mut server, &a, b);
            }
        }
        let bag = server.life(0).unwrap().bag.clone();
        let (&c, &n) = bag.stuff.iter().max_by_key(|(_, n)| **n).unwrap();
        assert!(n >= 1, "seed {seed}: {bag:?}");
        // Where one of them came from, on what's left.
        server.moved(0, at);
        let shape = server.reg.by_name("plate_1x1").unwrap().0;
        let built = by[..6].iter().any(|b| {
            let w = WireBrick {
                shape,
                colour: c,
                pos: b.pos.to_array(),
                orient: 0,
                state: 0,
            };
            a.send(ClientMsg::Edit(1, EditOp::Place(w))).unwrap();
            server.tick();
            !edits(&drain(&a)).is_empty()
        });
        assert!(built, "seed {seed}: nothing built of {bag:?}");
        // Straight down there's iron, not far off the way.
        for k in 1..20 {
            let here = at - DVec3::Y * (k * 100) as f64;
            for b in minable(&mut server, here, 100) {
                let has = server.life(0).unwrap().bag.has(METAL);
                if b.kind.colour == IRON_ORE && has < 8 {
                    go_and_mine(&mut server, &a, &b);
                }
            }
        }
        let picks = server.reg.by_name("ice_picks").unwrap();
        a.send(ClientMsg::Make(picks.0)).unwrap();
        server.tick();
        let bag = &server.life(0).unwrap().bag;
        assert!(bag.parts.contains_key("ice_picks"), "seed {seed}: {bag:?}");
    }
}

/// What lay in the empty space between the ground and hell, before that was
/// rock, isn't shut in it.
#[test]
fn a_bag_left_in_the_old_void_is_put_on_the_ground_over_it() {
    let (dir, saves) = temp_saves("old-bag");
    let at = DVec3::new(300.0, -10_000.0, 300.0);
    {
        let mut server = Server::new(1, Some(saves()));
        let mut rules = survival();
        rules.death = Death::Drop;
        server.made_with(rules);
        let a = join_as(&mut server, DVec3::ZERO, [7; 16]);
        settle_in(&mut server, &a);
        server.life(0).unwrap().bag.stuff.insert(ROCK.0, 100);
        a.send(ClientMsg::Hurt(Harm::Crash, MOST)).unwrap();
        server.tick();
        server.lay_bag(at);
        server.save();
    }
    let server = Server::new(1, Some(saves()));
    let lies = server.bags()[0];
    let ground = server.wg.surface_height(300, 300) as f64;
    assert_eq!((lies.x, lies.z), (at.x, at.z));
    assert!((lies.y - ground).abs() < 200.0, "{lies} by {ground}");
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn give(server: &mut Server, names: &[&str]) {
    let bag = &mut server.life(0).unwrap().bag;
    for n in names {
        bag.parts.insert((*n).into(), 1);
    }
}

#[test]
fn better_tools_mine_faster_and_no_faster_than_that() {
    let (mut server, a, w) = world(survival());
    give(&mut server, &["crystal_tools"]);
    let brick = WireBrick {
        colour: ROCK.0,
        ..w
    };
    let b = brick.brick(&server.reg).unwrap();
    server.world.place(&server.reg, b).unwrap();
    let shape = server.reg.get(b.kind.shape).unwrap();
    let basic = brickstead_common::survival::material::seconds(shape, &b).unwrap();
    let (ticks, _) = mine(&mut server, &a, brick);
    let secs = ticks as f32 / TICK_HZ as f32;
    assert!((basic / 2.0 - secs).abs() < 0.3, "{secs} of {basic}");
}

#[test]
fn armour_takes_its_share_but_not_of_falls() {
    let (mut server, a, _) = world(survival());
    give(&mut server, &["obsidian_armour"]);
    server.hurt(0, Harm::Storm, 6);
    server.tick();
    assert_eq!(health(&drain(&a)), Some(MOST - 3));
    // Small harm isn't lost on the way.
    for _ in 0..4 {
        server.hurt(0, Harm::Heat, 1);
    }
    server.tick();
    assert_eq!(health(&drain(&a)), Some(MOST - 5));
    server.hurt(0, Harm::Fall, 4);
    server.tick();
    assert_eq!(health(&drain(&a)), Some(MOST - 9));
}

#[test]
fn gear_is_kept_when_all_else_is_dropped() {
    let mut rules = survival();
    rules.death = Death::Drop;
    let (mut server, a, _) = world(rules);
    give(&mut server, &["iron_sword", "motor"]);
    server.hurt(0, Harm::Fall, MOST);
    server.tick();
    let left = bag(&drain(&a)).unwrap();
    assert!(left.holds("iron_sword") && !left.holds("motor"));
    let lost: Vec<_> = server.lives.dropped_bags().cloned().collect();
    assert!(lost.len() == 1 && lost[0].holds("motor") && !lost[0].holds("iron_sword"));
}

/// What others see of it comes from the bag, not from what's said.
#[test]
fn others_see_the_gear_one_has() {
    let (mut server, a, _) = world(survival());
    let at = server.clients[0].pos.unwrap();
    let b = join(&mut server, at + DVec3::X * 100.0);
    settle_in(&mut server, &b);
    drain(&b);
    give(&mut server, &["crystal_armour"]);
    a.send(ClientMsg::Position(at + DVec3::X)).unwrap();
    for _ in 0..10 {
        server.tick();
    }
    let seen = drain(&b).into_iter().rev().find_map(|m| match m {
        ServerMsg::Players(news) => news.here.first().map(|p| p.state().kit.armour),
        _ => None,
    });
    assert_eq!(seen, Some(2));
}

#[test]
fn ops_put_things_in_a_bag_and_only_what_there_is() {
    let (mut server, a, _) = world(survival());
    for what in ["metal 48", "iron_sword", "nonsense", "metal -3"] {
        a.send(ClientMsg::Chat(format!("/give {what}"))).unwrap();
        for _ in 0..TICK_HZ {
            server.tick();
        }
    }
    let got = bag(&drain(&a)).unwrap();
    assert_eq!((got.has(METAL), got.count("iron_sword")), (48, 1));
    assert_eq!((got.stuff.len(), got.parts.len()), (1, 1));
}
