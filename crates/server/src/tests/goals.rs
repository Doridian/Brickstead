//! Goals: noticed, given for, told of and kept.

use brickstead_common::colour::ROCK;
use brickstead_common::goals::{self, Feat, GOALS, Place};
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::survival::bag::HEARTSTONE;
use brickstead_worldgen::realms;

use super::*;

fn survival() -> Rules {
    Rules::new(Mode::Survival)
}

fn world(at: DVec3) -> (Server, ClientEnd) {
    let mut server = Server::new(1, None);
    server.set_rules(survival());
    let a = join(&mut server, at);
    settle_in(&mut server, &a);
    (server, a)
}

fn is_done(server: &Server, i: usize, name: &str) -> bool {
    let player = server.clients[i].player.unwrap();
    let goal = &GOALS[goals::by_name(name).unwrap()];
    server.lives.all[&player].goals.is_done(goal)
}

#[test]
fn a_goal_done_is_told_and_given_for_and_others_hear_of_the_big_ones() {
    let (mut server, a) = world(DVec3::ZERO);
    let b = join(&mut server, DVec3::X * 100.0);
    settle_in(&mut server, &b);
    drain(&a);
    drain(&b);
    server.did(0, Feat::At(Place::Hell));
    server.tick();
    let k = goals::by_name("hell").unwrap() as u16;
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Goal(g, _, true) if *g == k);
    assert!(drain(&a).iter().any(told));
    assert_eq!(server.life(0).unwrap().bag.count(HEARTSTONE), 1);
    let said = |m: &ServerMsg| matches!(m, ServerMsg::Chat(l) if l.contains("reached a goal"));
    assert!(drain(&b).iter().any(said));
    // Only once, and not where that isn't wanted.
    server.did(0, Feat::At(Place::Hell));
    assert_eq!(server.life(0).unwrap().bag.count(HEARTSTONE), 1);
    server.set_rules(Rules {
        cheers: false,
        ..survival()
    });
    server.did(0, Feat::At(Place::Sky));
    server.tick();
    assert!(is_done(&server, 0, "sky") && !drain(&b).iter().any(said));
}

#[test]
fn nobody_has_goals_in_a_creative_world() {
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::ZERO);
    settle_in(&mut server, &a);
    server.did(0, Feat::At(Place::Hell));
    server.tick();
    let told = |m: &ServerMsg| matches!(m, ServerMsg::Goal(..) | ServerMsg::Goals(_));
    assert!(!drain(&a).iter().any(told) && server.lives.all.is_empty());
}

#[test]
fn where_somebody_is_counts_by_itself() {
    let (mut server, _a) = world(DVec3::ZERO);
    let (_, sky, _) = realms::isles_round(1, (0.0, 0.0), 60_000.0)[0];
    let land = server.wg.surface_height(0, 0) as f64;
    for (at, name) in [
        (DVec3::new(0.0, land - 2500.0, 0.0), "cave"),
        (DVec3::Y * -20_000.0, "deep"),
        (DVec3::Y * (realms::LAVA_LEVEL as f64 + 500.0), "hell"),
        (sky, "sky"),
    ] {
        assert!(!is_done(&server, 0, name), "{name}");
        server.clients[0].pos = Some(at);
        for _ in 0..2 * TICK_HZ {
            server.look_at_goals();
            server.ticks += 1;
        }
        assert!(is_done(&server, 0, name), "{name}");
    }
    assert!(!is_done(&server, 0, "ruins") && !is_done(&server, 0, "glide"));
}

#[test]
fn building_counts_by_the_piece_and_by_how_high_it_is() {
    let (mut server, _a) = world(DVec3::ZERO);
    let w = tower_brick(&mut server, 0);
    let mut b = w.brick(&server.reg).unwrap();
    b.pos.y = server.wg.surface_height(b.pos.x, b.pos.z) + 2100;
    server.did_build(0, &b);
    assert!(is_done(&server, 0, "tower_1") && !is_done(&server, 0, "tower_2"));
    for _ in 0..19 {
        server.did_build(0, &b);
    }
    assert!(is_done(&server, 0, "build"));
}

/// Worlds saved before there were goals keep everybody's bag, and theirs
/// are saved from then on.
#[test]
fn goals_are_kept_and_lives_from_before_them_are_read() {
    let (dir, saves) = temp_saves("goals");
    let id = [7; 16];
    {
        let mut server = Server::new(1, Some(saves()));
        server.made_with(survival());
        let a = join_as(&mut server, DVec3::ZERO, id);
        settle_in(&mut server, &a);
        server.life(0).unwrap().bag.stuff.insert(ROCK.0, 100);
        server.did(0, Feat::At(Place::Hell));
        let old = server.lives.to_save_1();
        server.lives.unsaved = false;
        saves().save_lives(&old).unwrap();
    }
    {
        let mut server = Server::new(1, Some(saves()));
        let a = join_as(&mut server, DVec3::ZERO, id);
        settle_in(&mut server, &a);
        assert_eq!(server.life(0).unwrap().bag.has(ROCK), 100);
        assert!(!is_done(&server, 0, "hell"), "the old form had none");
        server.did(0, Feat::At(Place::Hell));
        server.did(0, Feat::Mined(ROCK));
    }
    let mut server = Server::new(1, Some(saves()));
    let a = join_as(&mut server, DVec3::ZERO, id);
    settle_in(&mut server, &a);
    assert!(is_done(&server, 0, "hell"));
    let stone = &GOALS[goals::by_name("stone").unwrap()];
    assert_eq!(server.life(0).unwrap().goals.got(stone), 1);
    drop(server);
    std::fs::remove_dir_all(&dir).unwrap();
}
