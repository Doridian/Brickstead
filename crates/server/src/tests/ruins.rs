//! Foes in the ruined cities as the generator makes them.

use std::time::{Duration, Instant};

use brickstead_common::fauna::Species;
use brickstead_common::rules::{Crashes, Mode, Rules};
use brickstead_common::survival::health::Harm;
use brickstead_worldgen::realms;

use super::*;
use crate::fauna::Fauna;

/// A server with foes and nothing else about, and a player at `at` with the
/// map of the land round them made, whom foes may go for.
fn city(seed: u64, at: DVec3, ravages: Crashes) -> (Server, ClientEnd) {
    let mut server = Server::new(seed, None);
    server.work_ahead();
    server.fauna.on = true;
    server.fauna.wild = false;
    server.set_rules(Rules {
        ravages,
        ..Rules::new(Mode::Survival)
    });
    let a = join(&mut server, at);
    let start = Instant::now();
    // (Who's just joined is safe for some seconds. With many cores the map's
    // made sooner than that, and foes set on them would leave them at once.)
    let ready = |f: &Fauna| f.map.tiles.len() >= 49 && f.watchers.iter().any(|w| w.prey);
    while !ready(&server.fauna) && start.elapsed().as_secs() < 240 {
        server.tick();
        drain(&a);
        std::thread::sleep(Duration::from_millis(5));
    }
    (server, a)
}

/// What foe-sized things there'd be in the way at `at`: how far the nearest
/// solid brick's top is under its feet, and how many are in its body.
fn stands(server: &mut Server, at: DVec3, species: Species) -> (f64, usize) {
    let t = species.traits();
    let foot = at.floor().as_i64vec3();
    let region = WorldBox {
        min: foot - I64Vec3::Y * 60,
        max: foot + I64Vec3::new(1, t.tall as i64, 1),
    };
    server.load_around(region);
    let (mut under, mut inside) = (f64::MAX, 0);
    let boxes: Vec<WorldBox> = {
        let mut all = Vec::new();
        server.world.query(&server.reg, region, |_, b| all.push(b));
        all.retain(|b| !server.reg.get(b.kind.shape).unwrap().is_soft());
        all.iter().flat_map(|b| server.boxes_of(b)).collect()
    };
    for b in boxes {
        let over = b.min.x < region.max.x
            && b.max.x > region.min.x
            && b.min.z < region.max.z
            && b.max.z > region.min.z;
        if !over {
            continue;
        }
        if b.max.y as f64 <= at.y + 14.0 {
            under = under.min(at.y - b.max.y as f64);
        } else if (b.min.y as f64) < at.y + t.tall - 2.0 {
            inside += 1;
        }
    }
    (under, inside)
}

/// Places in the streets of a ruined city near (x, z): level, open to the
/// roof far over it.
fn streets(server: &Server, near: DVec3) -> Vec<DVec3> {
    let mut out = Vec::new();
    for i in -12..=12 {
        for k in -12..=12 {
            let p = near + DVec3::new(i as f64 * 90.0, 0.0, k as f64 * 90.0);
            let Some(c) = server.fauna.map.at(p) else {
                continue;
            };
            let open = (-4..=4).all(|a| {
                (-4..=4).all(|b| {
                    let q = p + DVec3::new(a as f64 * 10.0, 0.0, b as f64 * 10.0);
                    let s = server.fauna.map.at(q);
                    s.is_some_and(|s| {
                        (s.ground - c.ground).abs() < 9.0 && s.roof - s.ground > 300.0
                    })
                })
            });
            if open {
                out.push(p.with_y(c.ground));
            }
        }
    }
    out.sort_by_key(|p| p.distance_squared(near) as i64);
    out
}

fn middle_of_a_city(seed: u64) -> DVec3 {
    let (x, z) = realms::nearest_ruin(seed, 0.0, 0.0).expect("there's one");
    let y = realms::hell_ground(seed, x as i64, z as i64).land;
    DVec3::new(x, y as f64 + 60.0, z)
}

/// Studs in rooms on the ground floor near `near`, some way from their walls.
fn rooms(server: &Server, near: DVec3) -> Vec<DVec3> {
    let all = (-14..=14).flat_map(|i| (-14..=14).map(move |k| (i as f64, k as f64)));
    let room = |q: DVec3| {
        let s = server.fauna.map.at(q)?;
        (60.0..90.0)
            .contains(&(s.roof - s.ground))
            .then_some(s.ground)
    };
    all.filter_map(|(i, k)| {
        let p = near + DVec3::new(i, 0.0, k) * 70.0;
        let ground = room(p)?;
        let wide = (-3..=3).all(|a| {
            let d = 10.0 * a as f64;
            [DVec3::X * d, DVec3::Z * d]
                .iter()
                .all(|&d| room(p + d) == Some(ground))
        });
        (wide && (ground - near.y).abs() < 80.0).then(|| p.with_y(ground))
    })
    .collect()
}

/// How it went for a foe that was after somebody for a while.
#[derive(Debug, Default)]
struct Went {
    /// How often they were hit.
    hits: usize,
    /// How often something heavy came down.
    blows: usize,
    /// It had enough and left them.
    gave_up: bool,
}

/// `species` goes from `start` after whoever's there, for `secs`. Wherever
/// it gets it's on the street, not over it nor in anything's bricks.
fn goes_for(
    server: &mut Server,
    end: &ClientEnd,
    species: Species,
    start: DVec3,
    secs: usize,
) -> Went {
    server.brief_foes();
    let now = server.fauna_now();
    let g = server.fauna.settle(now, species, 0, start);
    let client = server.clients[0].id;
    server.fauna.set_on(g.expect("there's room"), client, now);
    let mut went = Went::default();
    let mut lagged = 0;
    for t in 0..30 * secs {
        // (They stay, however hurt.)
        server.life(0).unwrap().health = Default::default();
        server.tick();
        for m in drain(end) {
            match m {
                ServerMsg::Health(_, Some(Harm::Foe(_))) => went.hits += 1,
                ServerMsg::Blows(b) => went.blows += b.fell.len(),
                _ => {}
            }
        }
        went.gave_up |= server.fauna.groups.values().any(|g| !g.is_after());
        // (Where it breaks the floor it stands on, the map of that is made
        // again beside the ticks, which go by much faster here than in a
        // game: until then, and while it steps down, it's over the hole.)
        if (server.fauna.animals.iter()).any(|a| server.fauna.lags_at(a.at)) {
            lagged = t + 30;
        }
        if t % 30 == 0 {
            let all: Vec<_> = server.fauna.animals.iter().map(|a| a.at).collect();
            for at in all {
                let (under, inside) = stands(server, at, species);
                assert_eq!(inside, 0, "{species:?} in bricks at {at}");
                let floats = species == Species::Cinder;
                assert!(
                    floats || t < lagged || under < 9.0,
                    "{species:?} {under} over {at}"
                );
            }
        }
        // (In a game it's made within a few ticks of 33 ms. Without it
        // they'd find no way, and give up.)
        let made = if server.fauna.is_mapping() { 10 } else { 1 };
        std::thread::sleep(Duration::from_millis(made));
    }
    server.fauna.have_foes(false, false);
    went
}

#[test]
fn foes_get_through_real_streets_on_their_feet() {
    let at = middle_of_a_city(55);
    let (server, _a) = city(55, at, Crashes::Nothing);
    let feet = streets(&server, at)[0];
    drop(server);
    let (mut server, a) = city(55, feet + DVec3::Y * 54.0, Crashes::Nothing);
    let mut from = streets(&server, feet);
    from.retain(|p| (700.0..1100.0).contains(&p.distance(feet)));
    for species in [Species::RustHound, Species::Cinder, Species::Wrecker] {
        for start in [from[0], from[from.len() / 2]] {
            let went = goes_for(&mut server, &a, species, start, 25);
            assert!(went.hits > 0, "{species:?} from {start}: {went:?}");
        }
    }
}

/// Somebody in a room of a tower, and a wrecker out in the street.
#[test]
fn a_wrecker_gets_into_a_real_tower_or_leaves_it_as_the_rules_say() {
    let at = middle_of_a_city(55);
    let (server, _a) = city(55, at, Crashes::Nothing);
    let feet = rooms(&server, at.with_y(streets(&server, at)[0].y))[0];
    drop(server);
    for ravages in [Crashes::Everything, Crashes::Nothing] {
        let (mut server, a) = city(55, feet + DVec3::Y * 50.0, ravages);
        let mut from = streets(&server, feet);
        from.retain(|p| p.distance(feet) > 150.0);
        let went = goes_for(&mut server, &a, Species::Wrecker, from[0], 30);
        let gets_in = ravages == Crashes::Everything;
        assert_eq!(went.hits > 0, gets_in, "{ravages:?}: {went:?}");
        assert_eq!(went.blows > 0, gets_in, "{ravages:?}: {went:?}");
        assert!(gets_in || went.gave_up, "it's still at the wall");
    }
}

/// Which come near somebody who stands in a street, where, and how near they
/// get. `cargo test --release -p brickstead-server -- --ignored --nocapture
/// where_foes_come`
#[test]
#[ignore = "a measurement"]
fn where_foes_come_in_a_city() {
    for seed in [55, 2, 7] {
        let at = middle_of_a_city(seed);
        let (server, _a) = city(seed, at, Crashes::Nothing);
        let feet = streets(&server, at)[0];
        drop(server);
        let (mut server, a) = city(seed, feet + DVec3::Y * 54.0, Crashes::Nothing);
        server.fauna.wild = true;
        let mut known = std::collections::HashMap::new();
        let mut hits = 0;
        for t in 0..30 * 420 {
            server.life(0).unwrap().health = Default::default();
            server.tick();
            for m in drain(&a) {
                hits += matches!(m, ServerMsg::Health(_, Some(Harm::Foe(_)))) as usize;
            }
            for a in &server.fauna.animals {
                known.entry(a.id).or_insert_with(|| {
                    let s = server.fauna.map.at(a.at).unwrap();
                    (t / 30, a.species, a.at, s.roof - s.ground, a.at, f64::MAX)
                });
                let k = known.get_mut(&a.id).unwrap();
                (k.4, k.5) = (a.at, k.5.min(a.at.distance(feet)));
            }
            if t % (30 * 60) == 30 * 59 {
                println!("  {} there, {hits} hits", server.fauna.animals.len());
            }
            std::thread::sleep(Duration::from_micros(300));
        }
        println!("seed {seed} {feet:.0?}");
        let mut all: Vec<_> = known.into_values().collect();
        all.sort_by_key(|k| k.0);
        for (t, s, from, room, to, near) in all {
            println!(
                "   {t} s {s:?} {:.0} off, {:.0} up, room {:.0}: moved {:.0}, nearest {near:.0}",
                from.distance(feet),
                from.y - feet.y,
                room.min(9999.0),
                from.distance(to)
            );
        }
    }
}
