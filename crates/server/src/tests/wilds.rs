//! Harder further out: what players are told apart by, and what they find.

use brickstead_common::colour;
use brickstead_common::fauna::Species;
use brickstead_common::goals::{self, GOALS};
use brickstead_common::rules::{Mode, Rules};
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::bag::Bag;
use brickstead_worldgen::danger;

use super::*;
use crate::fauna::foes::Deed;

/// Somebody in a world of these rules, `far` along x, by a coin, a gold bar
/// and a brick of the land's own, or built by somebody.
fn by_treasure(rules: Rules, far: i64, natural: bool) -> (Server, ClientEnd, Vec<Brick>) {
    let mut server = Server::new(1, None);
    server.set_rules(rules);
    let up = server.wg.surface_height(far, 0) / 4 * 4 + 900;
    let feet = DVec3::new(far as f64, up as f64, 0.0);
    let a = join(&mut server, feet + DVec3::Y * 50.0);
    let reg = ShapeRegistry::builtin();
    let mut all = Vec::new();
    for (k, name) in ["coin", "gold_bar", "brick_2x4"].into_iter().enumerate() {
        let at = I64Vec3::new(far / 10 * 10 + 40 * k as i64, up, 40);
        let mut b = piece(&reg, name, colour::GOLD, Orientation::IDENTITY, at);
        if natural {
            b.flags = BrickFlags::NATURAL;
        }
        server.load_around(server.reach(&b));
        server.world.place(&server.reg, b).unwrap();
        all.push(b);
    }
    settle_in(&mut server, &a);
    for _ in 0..40 {
        server.tick();
    }
    (server, a, all)
}

/// What they have after taking all of it.
fn taken(rules: Rules, far: i64, natural: bool) -> Bag {
    let (mut server, _a, all) = by_treasure(rules, far, natural);
    // (Goals have given them something for coming so far.)
    server.life(0).unwrap().bag = Bag::default();
    for b in &all {
        server.finds_more(0, b);
    }
    server.life(0).unwrap().bag.clone()
}

#[test]
fn treasure_is_worth_more_further_out() {
    let on = Rules::new(Mode::Survival);
    let far = 1_200_000;
    let (coins, bars) = {
        let bag = taken(on, far, true);
        let of = |name: &str| bag.parts.get(name).copied().unwrap_or(0);
        assert!(bag.stuff.is_empty(), "only treasure has more to it");
        (of("coin"), of("gold_bar"))
    };
    assert_eq!((coins, bars), (5, 3));
    // Not by the middle, nor what somebody put there.
    assert!(taken(on, 3000, true).is_empty());
    assert!(taken(on, far, false).is_empty());
    // Nor where it's no harder, or there's nothing to fear.
    let mut calm = on;
    calm.danger = false;
    assert!(taken(calm, far, true).is_empty());
    let mut safe = on;
    safe.hostiles = false;
    assert!(taken(safe, far, true).is_empty());
}

#[test]
fn the_server_knows_how_dangerous_it_is_where_everybody_is() {
    let on = Rules::new(Mode::Survival);
    let (mut server, _a, _) = by_treasure(on, 1_200_000, true);
    assert_eq!(server.danger_of(0), danger::MOST);
    // Without foes there's nothing to it.
    server.set_rules(Rules {
        hostiles: false,
        ..on
    });
    for _ in 0..40 {
        server.tick();
    }
    assert_eq!(server.danger_of(0), 0);
    let (server, _a, _) = by_treasure(on, 3000, true);
    assert_eq!(server.danger_of(0), 0);
}

fn has_reached(server: &Server, name: &str) -> bool {
    let player = server.clients[0].player.unwrap();
    let goal = &GOALS[goals::by_name(name).unwrap()];
    server.lives.all[&player].goals.is_done(goal)
}

#[test]
fn getting_where_it_is_dangerous_is_a_goal() {
    let on = Rules::new(Mode::Survival);
    let (server, _a, _) = by_treasure(on, 3000, true);
    assert!(!has_reached(&server, "danger"));
    // The nearest place along x that's just so dangerous.
    let three = (10..2000).map(|k| k * 1000).find(|&x| {
        let at = DVec3::new(x as f64, 900.0, 0.0);
        let there = |d: f64| danger::danger(1, at + DVec3::X * d) == 3;
        there(-100.0) && there(0.0) && there(100.0)
    });
    let (server, _a, _) = by_treasure(on, three.unwrap(), true);
    assert_eq!(server.danger_of(0), 3);
    assert!(has_reached(&server, "danger") && !has_reached(&server, "danger_most"));
}

#[test]
fn getting_where_it_is_most_dangerous_is_another() {
    let on = Rules::new(Mode::Survival);
    let (server, _a, _) = by_treasure(on, 1_200_000, true);
    assert!(has_reached(&server, "danger") && has_reached(&server, "danger_most"));
}

#[test]
fn beating_a_strong_one_is_a_goal_and_a_plain_one_is_not() {
    let (mut server, _a, _) = by_treasure(Rules::new(Mode::Survival), 3000, true);
    let client = server.clients[0].id;
    let mut beat = |grade| {
        let species = Species::Bramble;
        let deed = Deed::Beaten {
            client,
            species,
            variant: 0,
            grade,
            took: None,
        };
        server.fauna.foes.deeds.push(deed);
        server.see_to_foes();
        has_reached(&server, "strong")
    };
    assert!(!beat(0));
    assert!(beat(1));
}

#[test]
fn everybody_is_looked_at_though_many_come_far_out_at_once() {
    let mut server = Server::new(2, None);
    server.work_ahead();
    server.set_rules(Rules::new(Mode::Survival));
    let far = |k: usize| DVec3::new(1_200_000.0 + 40_000.0 * k as f64, 3000.0, 0.0);
    let ends: Vec<_> = (0..12).map(|k| join(&mut server, far(k))).collect();
    for _ in 0..90 {
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
    }
    let all = 0..server.clients.len();
    let found: Vec<u8> = all.clone().map(|i| server.danger_of(i)).collect();
    let is: Vec<u8> = (all.map(|i| danger::danger(2, server.clients[i].pos.unwrap()))).collect();
    assert_eq!(found, is);
    assert!(found.contains(&5), "{found:?}");
}
