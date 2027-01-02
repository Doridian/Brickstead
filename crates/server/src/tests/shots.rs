//! What the server accepts and what stops a shot.

use super::*;
use brickstead_common::colour::{BLACK, METAL, RED};
use brickstead_common::rules::Mode;
use brickstead_common::survival::health::MOST;

const EYE: DVec3 = DVec3::new(5., 3005., -200.);
const RIFLE: Holding = Holding::Rifle {
    skin: RifleSkin::Superbrick,
    aiming: false,
    reloading: false,
};

fn player(s: &mut Server, eye: DVec3) -> ClientEnd {
    let i = s.clients.len();
    let a = s.connect();
    let c = &mut s.clients[i];
    c.pos = Some(eye);
    c.player = Some([i as u8; 16]);
    c.holding = RIFLE;
    a
}

fn fire(s: &mut Server, a: &ClientEnd, dir: DVec3) -> Option<Impact> {
    s.ticks += 3;
    s.handle(0, ClientMsg::Shoot(dir));
    s.resolve_shots();
    for c in &mut s.clients {
        c.flush();
    }
    drain(a).into_iter().find_map(|msg| match msg {
        ServerMsg::Shot { who: None, hit, .. } => Some(hit),
        _ => None,
    })
}

#[test]
fn two_can_arrive_together_but_no_more_than_750_a_minute_follow() {
    let mut rate = crate::shots::Rate::default();
    assert!(rate.take(0, 12.5) && rate.take(0, 12.5) && !rate.take(0, 12.5));
    let many = (1..=60 * TICK_HZ)
        .filter(|&t| rate.take(t as u64, 12.5))
        .count();
    assert!((749..=750).contains(&many));
}

#[test]
fn a_shot_needs_a_direction_a_live_player_and_the_rifle_in_hand_and_in_the_bag() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    for dir in [DVec3::ZERO, DVec3::NAN, DVec3::INFINITY] {
        assert_eq!(fire(&mut s, &a, dir), None);
    }
    let shoot = |s: &mut Server| fire(s, &a, DVec3::NEG_Z);
    s.clients[0].holding = Holding::Nothing;
    assert_eq!(shoot(&mut s), None);
    s.clients[0].holding = RIFLE;
    s.rules.mode = Mode::Survival;
    s.life(0)
        .unwrap()
        .bag
        .parts
        .insert("rifle_bricked_up".into(), 1);
    assert_eq!(shoot(&mut s), None);
    s.life(0).unwrap().bag.parts.insert("rifle".into(), 1);
    assert_eq!(shoot(&mut s), Some(Impact::Air));
    s.life(0).unwrap().health.halves = 0;
    assert_eq!(shoot(&mut s), None);
}

#[test]
fn spectators_cannot_break_bricks_and_shots_give_nothing_back() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let b = put(&mut s, "brick_1x1", RED, [0, 0, 0]);
    s.rules.mode = Mode::Spectator;
    assert_eq!(fire(&mut s, &a, DVec3::NEG_Z), None);
    assert!(s.world.find(&s.reg, b.key()).is_some());
    s.rules.mode = Mode::Survival;
    s.life(0).unwrap().bag.parts.insert("rifle".into(), 1);
    assert!(matches!(
        fire(&mut s, &a, DVec3::NEG_Z),
        Some(Impact::Brick { .. })
    ));
    assert!(s.world.find(&s.reg, b.key()).is_none());
    assert!(s.life(0).unwrap().bag.stuff.is_empty());
}

#[test]
fn metal_takes_repeated_hits_and_bedrock_never_gives() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let b = put(&mut s, "brick_2x4", METAL, [0, 0, 0]);
    let rock = put_with(&mut s, "brick_1x1", BLACK, [0, 0, -20], BrickFlags::NATURAL);
    for n in 1..=5 {
        fire(&mut s, &a, DVec3::NEG_Z);
        assert_eq!(s.world.find(&s.reg, b.key()).is_some(), n < 3);
        assert!(s.world.find(&s.reg, rock.key()).is_some());
    }
}

#[test]
fn only_fighting_survivors_can_shoot_one_another_and_walls_stop_shots() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let b = player(&mut s, EYE - DVec3::Z * 160.);
    s.rules.mode = Mode::Survival;
    s.life(0).unwrap().bag.parts.insert("rifle".into(), 1);
    s.load_around(WorldBox {
        min: EYE.as_i64vec3() - 400,
        max: EYE.as_i64vec3() + 400,
    });
    fire(&mut s, &a, DVec3::NEG_Z);
    assert_eq!(s.life(1).unwrap().health.halves, MOST);
    s.rules.fighting = true;
    put(&mut s, "brick_1x1", RED, [0, 0, 0]);
    fire(&mut s, &a, DVec3::NEG_Z);
    assert_eq!(s.life(1).unwrap().health.halves, MOST);
    assert_eq!(fire(&mut s, &a, DVec3::NEG_Z), Some(Impact::Player));
    assert_eq!(s.life(1).unwrap().health.halves, MOST - 5);
    assert!(drain(&b).iter().any(|m| matches!(m, ServerMsg::Shot { who: Some(id), hit: Impact::Player, .. } if *id == s.clients[0].id)));
}

#[test]
fn a_moving_brick_stops_the_shot_and_is_pushed() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let wall = put(&mut s, "brick_1x1", RED, [0, 0, -100]);
    let loose = Brick {
        pos: wall.pos + I64Vec3::Z * 100,
        ..wall
    };
    let k = s.add_construct(vec![loose], vec![], Default::default(), None);
    let body = s.constructs[k].body;
    assert_eq!(
        fire(&mut s, &a, DVec3::NEG_Z),
        Some(Impact::Construct(RED.0))
    );
    assert!(s.physics.motion_of(body).speed.z < 0.);
    assert!(s.world.find(&s.reg, wall.key()).is_some());
}

#[test]
fn shots_pass_through_peaceful_animals_and_beating_a_foe_counts() {
    use crate::fauna::{Fauna, foes::Deed, way::tests::land};
    use brickstead_common::fauna::Species;
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    s.rules.mode = Mode::Survival;
    s.rules.hostiles = true;
    s.life(0).unwrap().bag.parts.insert("rifle".into(), 1);
    let id = s.clients[0].id;
    let now = s.fauna_now();
    s.fauna.map = land(|_, _| (3000, None));
    s.fauna.have_foes(true, false);
    s.fauna.see(
        Fauna::watcher(id, [0; 16], EYE - DVec3::Y * 50., 0.),
        0.03,
        s.ticks,
    );
    s.fauna
        .settle(now, Species::Cat, 0, DVec3::new(5., 3000., -300.))
        .unwrap();
    s.fauna
        .settle(now, Species::Wrecker, 0, DVec3::new(5., 3000., -500.))
        .unwrap();
    for a in &mut s.fauna.animals {
        a.at = DVec3::new(
            5.,
            3000.,
            if a.species == Species::Cat {
                -300.
            } else {
                -500.
            },
        );
    }
    s.load_around(WorldBox {
        min: EYE.as_i64vec3() - 500,
        max: EYE.as_i64vec3() + 500,
    });
    for _ in 0..20 {
        assert_eq!(fire(&mut s, &a, DVec3::NEG_Z), Some(Impact::Foe));
        if s.fauna.foes.deeds.iter().any(
            |d| matches!(d,Deed::Beaten { client,species: Species::Wrecker,.. } if *client == id),
        ) {
            return;
        }
    }
    panic!("the foe was never beaten");
}

#[test]
#[ignore = "release timing of a full tick's allowance of long shots"]
fn twenty_four_shots_cross_three_hundred_metres_in_one_tick() {
    let mut s = Server::new(1, None);
    let ends: Vec<_> = (0..24).map(|_| player(&mut s, EYE)).collect();
    s.loaded.extend(crate::sections::sections_round(WorldBox {
        min: EYE.as_i64vec3() - I64Vec3::new(100, 100, 30100),
        max: EYE.as_i64vec3() + 100,
    }));
    let mut times = Vec::new();
    for n in 0..100 {
        if n % 30 == 0 {
            for c in &mut s.clients {
                c.fire = Default::default();
            }
        }
        s.ticks += 3;
        let start = std::time::Instant::now();
        for i in 0..ends.len() {
            s.handle(i, ClientMsg::Shoot(DVec3::NEG_Z));
        }
        s.resolve_shots();
        times.push(start.elapsed());
        for c in &mut s.clients {
            assert_eq!(c.out.len(), ends.len());
            assert!(
                matches!(c.out[0], ServerMsg::Shot { from, to,.. } if from.distance(to) == 30_000.)
            );
            c.out.clear();
        }
    }
    times.sort();
    println!("24 long shots, median {:?}, p99 {:?}", times[50], times[98]);
}

#[test]
fn each_rifle_needs_its_own_reload_after_thirty_shots_however_slow_the_server() {
    use brickstead_common::protocol::HandLight;
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let hold = |s: &mut Server, skin, reloading| {
        s.handle(
            0,
            ClientMsg::Hold(
                Holding::Rifle {
                    skin,
                    aiming: false,
                    reloading,
                },
                HandLight::None,
            ),
        );
    };
    let shoot = |s: &mut Server| fire(s, &a, DVec3::NEG_Z);
    let white = RifleSkin::Superbrick;
    for _ in 0..30 {
        assert_eq!(shoot(&mut s), Some(Impact::Air));
    }
    assert_eq!(shoot(&mut s), None);
    hold(&mut s, white, true);
    s.ticks += 30;
    hold(&mut s, RifleSkin::BrickedUp, false);
    assert_eq!(shoot(&mut s), Some(Impact::Air));
    s.ticks += 90;
    hold(&mut s, white, false);
    assert_eq!(shoot(&mut s), None);
    // (Only a few ticks have gone by here while they reloaded.)
    hold(&mut s, white, true);
    s.ticks += 5;
    hold(&mut s, white, false);
    for _ in 0..30 {
        assert_eq!(shoot(&mut s), Some(Impact::Air));
    }
    assert_eq!(shoot(&mut s), None);
}

#[test]
fn a_shot_stops_at_missing_land_without_generating_it_on_the_tick() {
    let mut s = Server::new(1, None);
    let a = player(&mut s, EYE);
    let wall = put(&mut s, "brick_1x1", RED, [0, 0, 0]);
    let missing = brickstead_common::lattice::SectionPos::containing(EYE.as_i64vec3());
    assert!(s.loaded.remove(&missing));
    assert_eq!(fire(&mut s, &a, DVec3::NEG_Z), Some(Impact::Air));
    assert!(!s.loaded.contains(&missing));
    assert!(s.world.find(&s.reg, wall.key()).is_some());
}
