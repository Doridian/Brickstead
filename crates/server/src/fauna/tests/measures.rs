//! What they cost and where they live: measurements, run by hand.

use brickstead_common::protocol::ClientMsg;
use brickstead_worldgen::{Biome, GEN_VERSION, biome};

use super::*;

/// What a tick costs with animals about, on real land, and which come
/// where. `cargo test --release -p brickstead-server -- --ignored
/// --nocapture what_animals_cost`
#[test]
#[ignore = "a measurement"]
fn what_animals_cost() {
    use std::time::{Duration, Instant};

    let seed = 55;
    let mut spots: Vec<(String, DVec3)> = Biome::ALL
        .iter()
        .filter_map(|b| {
            let (x, z) = biome::nearest(seed, 0.0, 0.0, *b)?;
            Some((format!("{b:?}"), DVec3::new(x, f64::NAN, z)))
        })
        .collect();
    spots.truncate(16);
    // `AREA=sky`: large islands, and the cities among them, instead.
    if std::env::var("AREA").is_ok_and(|a| a == "sky") {
        let isles = brickstead_worldgen::realms::isles_round(seed, (0.0, 0.0), 60_000.0);
        let mut seen: Vec<(brickstead_worldgen::realms::Isle, usize)> = Vec::new();
        spots.clear();
        for (kind, at, _) in isles.into_iter().filter(|i| i.2 > 700.0) {
            let n = seen.iter().filter(|s| s.0 == kind).count();
            if n < 3 && spots.iter().all(|s| s.1.distance(at) > 6000.0) {
                seen.push((kind, n));
                spots.push((format!("{kind:?}"), at));
            }
        }
    }
    for on in [false, true] {
        let mut server = crate::Server::new(seed, None);
        server.work_ahead();
        server.fauna.on = on;
        server.set_day(0.45);
        let mut ends = Vec::new();
        for (k, (_, at)) in spots.iter_mut().enumerate() {
            if at.y.is_nan() {
                at.y = server.wg.surface_height(at.x as i64, at.z as i64) as f64 + 50.0;
            }
            let end = server.connect();
            let player = [k as u8 + 1; 16];
            end.send(ClientMsg::Hello {
                gen_version: GEN_VERSION,
                player,
            })
            .unwrap();
            end.send(ClientMsg::Position(*at)).unwrap();
            ends.push(end);
        }
        // (Of animals by themselves, and of bands.)
        let mut bytes = [0; 2];
        let mut drain = |ends: &[brickstead_common::protocol::ClientEnd]| {
            for e in ends {
                while let Ok(Some(m)) = e.try_recv() {
                    let which = match m {
                        ServerMsg::Animals(..) => 0,
                        ServerMsg::Bands(..) => 1,
                        _ => continue,
                    };
                    bytes[which] += brickstead_common::protocol::to_wire(&m).len();
                }
            }
            std::mem::take(&mut bytes)
        };
        // Land and animals come first.
        let t = Instant::now();
        while on && server.fauna.map.tiles.len() < 81 * spots.len() && t.elapsed().as_secs() < 90 {
            server.tick();
            drain(&ends);
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("the map took {:.1} s", t.elapsed().as_secs_f64());
        for _ in 0..30 * 60 {
            server.tick();
            drain(&ends);
            std::thread::sleep(Duration::from_millis(3));
        }
        // Those that came by themselves, then as many as there may be.
        if on {
            let t = Instant::now();
            for _ in 0..3000 {
                server.ticks += 1;
                server.animals();
            }
            println!(
                "{} by themselves: {:.4} ms a tick",
                server.fauna.animals.len(),
                t.elapsed().as_secs_f64() / 3.0
            );
            drain(&ends);
        }
        let now = server.fauna_now();
        for k in 0..if on { 20_000 } else { 0 } {
            let (_, at) = &spots[k % spots.len()];
            let mut rng = Rng::new(k as u64);
            let p = *at + rng.way() * rng.range(500.0, 3000.0);
            let species = Species::ALL[k / spots.len() % Species::ALL.len()];
            if let Some(s) = server.fauna.map.at(p)
                && !species.hostile()
                && medium(species).holds(&s)
            {
                (server.fauna).settle(now, species, 0, p.with_y(s.ground));
            }
        }
        let mut took: Vec<Duration> = (0..30 * 60)
            .map(|_| {
                let t = Instant::now();
                server.tick();
                t.elapsed()
            })
            .collect();
        let sent = drain(&ends);
        // Their own share of it.
        let t = Instant::now();
        for _ in 0..3000 {
            server.ticks += 1;
            server.animals();
        }
        let own = t.elapsed().as_secs_f64() / 3.0;
        println!("animals {on}: {own:.4} ms a tick by themselves");
        let all: Duration = took.iter().sum();
        took.sort();
        println!(
            "animals {on}: {} of them, {} groups, {} players; a tick {:.3} ms, middle {:.3}, 99% {:.3}, worst {:.3}; {:.2} kB/s a player, and {:.2} of bands",
            server.fauna.animals.len(),
            server.fauna.groups.len(),
            ends.len(),
            all.as_secs_f64() * 1000.0 / took.len() as f64,
            took[took.len() / 2].as_secs_f64() * 1000.0,
            took[took.len() * 99 / 100].as_secs_f64() * 1000.0,
            took[took.len() - 1].as_secs_f64() * 1000.0,
            sent[0] as f64 / 60.0 / 1000.0 / ends.len() as f64,
            sent[1] as f64 / 60.0 / 1000.0 / ends.len() as f64,
        );
        let b = &server.fauna.bands;
        let with: usize = b.with.values().map(|f| f.band.many()).sum();
        println!(
            "  {with} more with {} groups, {} flocks, {} bands of the sea",
            b.with.len(),
            b.flights.len(),
            b.all.len()
        );
        println!(
            "  the map: {} tiles, {} on their way, of {} watchers",
            server.fauna.map.tiles.len(),
            server.fauna.asking.len(),
            server.fauna.watchers.len()
        );
        for (name, at) in spots.iter().filter(|_| on) {
            let mut kinds: std::collections::BTreeMap<&str, usize> = Default::default();
            for a in &server.fauna.animals {
                if a.at.distance(at.with_y(a.at.y)) < GONE {
                    *kinds
                        .entry(a.species.called(a.variant, a.young))
                        .or_default() += 1;
                }
            }
            println!("  {name}: {kinds:?}");
        }
    }
}

/// How many gulls there are at a harbour and elsewhere, a day and a night
/// after somebody's come: `cargo test --release -p brickstead-server --lib
/// -- --ignored --nocapture where_gulls`
#[test]
#[ignore = "a measurement"]
fn where_gulls_live() {
    let seed = 55;
    let mut spots = vec![("harbour".to_string(), 83498.0, 227713.0)];
    for b in [
        Biome::Forest,
        Biome::Meadow,
        Biome::Snowy,
        Biome::Arctic,
        Biome::Desert,
    ] {
        let (x, z) = biome::nearest(seed, 0.0, 0.0, b).unwrap();
        spots.push((format!("{b:?}"), x, z));
    }
    for (name, x, z) in spots {
        let mut out = Vec::new();
        for (day, player) in [(0.45, 1), (0.45, 2), (0.45, 3), (0.95, 4)] {
            let mut server = crate::Server::new(seed, None);
            server.work_ahead();
            server.fauna.on = true;
            server.fauna.rng = Rng::new(player as u64);
            let y = server.wg.surface_height(x as i64, z as i64) as f64 + 50.0;
            let end = server.connect();
            let gen_version = GEN_VERSION;
            let player = [player; 16];
            end.send(ClientMsg::Hello {
                gen_version,
                player,
            })
            .unwrap();
            end.send(ClientMsg::Position(DVec3::new(x, y, z))).unwrap();
            let (mut n, mut near) = (0, 0);
            while n < 30 * 150 {
                server.set_day(day);
                server.tick();
                while let Ok(Some(_)) = end.try_recv() {}
                // (The land first.)
                n += (server.fauna.map.tiles.len() >= 81) as usize;
                let by = |a: &&Animal| a.at.distance(DVec3::new(x, y, z)) < 900.0;
                let gulls = server
                    .fauna
                    .animals
                    .iter()
                    .filter(|a| a.species == Species::Gull);
                near += gulls.filter(by).count() * (n > 30 * 30) as usize;
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
            let gulls: Vec<_> = (server.fauna.animals.iter())
                .filter(|a| a.species == Species::Gull)
                .collect();
            let up = gulls.iter().filter(|a| a.perched).count();
            let of = server.fauna.animals.len();
            let near = near as f64 / (30.0 * 120.0);
            out.push(format!(
                "{} of {of}, {up} perched, {near:.1} near",
                gulls.len()
            ));
        }
        println!("{name}: {}", out.join("; "));
    }
}

/// A giant petting zoo: how long a tick takes with so many animals round
/// four players, and how much each of them is sent. `cargo test --release
/// -p brickstead-server --lib -- --ignored --nocapture what_a_zoo_costs`
/// (`ZOO=4000` for only that many.)
#[test]
#[ignore = "a measurement"]
fn what_a_zoo_costs() {
    use std::time::{Duration, Instant};

    let (x, z) = biome::nearest(55, 0.0, 0.0, Biome::Meadow).unwrap();
    let only = std::env::var("ZOO").ok().and_then(|n| n.parse().ok());
    println!("animals | a tick, ms | animals' own | 99% | kB/s to each player");
    for n in only.map_or(vec![240, 1000, 2000, 4000, 8000], |n| vec![n]) {
        let mut server = crate::Server::new(55, None);
        server.work_ahead();
        server.fauna.on = true;
        server.fauna.wild = false;
        server.fauna.limits = Limits {
            total: 30_000,
            per_player: 30_000,
        };
        server.set_day(0.45);
        let y = server.wg.surface_height(x as i64, z as i64) as f64 + 50.0;
        let ends: Vec<_> = (0..4u8)
            .map(|k| {
                let end = server.connect();
                end.send(ClientMsg::Hello {
                    gen_version: GEN_VERSION,
                    player: [k + 1; 16],
                })
                .unwrap();
                let at = DVec3::new(x + k as f64 * 200.0, y, z);
                end.send(ClientMsg::Position(at)).unwrap();
                end
            })
            .collect();
        let drain = || {
            let mut bytes = 0;
            for e in &ends {
                while let Ok(Some(m)) = e.try_recv() {
                    if matches!(m, ServerMsg::Animals(..) | ServerMsg::Bands(..)) {
                        bytes += brickstead_common::protocol::to_wire(&m).len();
                    }
                }
            }
            bytes
        };
        for _ in 0..1500 {
            server.tick();
            std::thread::sleep(Duration::from_millis(3));
            drain();
        }
        let now = server.fauna_now();
        let mut rng = Rng::new(7);
        for k in 0..400_000 {
            if server.fauna.animals.len() >= n {
                break;
            }
            let p = DVec3::new(x, 0.0, z) + rng.way() * rng.range(100.0, 2400.0);
            let species = Species::ALL[k % Species::ALL.len()];
            if let Some(s) = server.fauna.map.at(p)
                && medium(species).holds(&s)
            {
                (server.fauna).settle(now, species, 0, p.with_y(s.ground));
            }
        }
        let had = server.fauna.animals.len();
        // (Till they've got over all coming at once.)
        for _ in 0..90 {
            server.tick();
            drain();
        }
        let mut bytes = 0;
        let mut took: Vec<f64> = (0..600)
            .map(|_| {
                let t = Instant::now();
                server.tick();
                let took = t.elapsed().as_secs_f64() * 1e3;
                bytes += drain();
                took
            })
            .collect();
        let t = Instant::now();
        for _ in 0..300 {
            server.ticks += 1;
            server.animals();
        }
        let own = t.elapsed().as_secs_f64() * 1e3 / 300.0;
        let mean = took.iter().sum::<f64>() / took.len() as f64;
        took.sort_by(f64::total_cmp);
        println!(
            "{had:7} | {mean:10.2} | {own:12.2} | {:.2} | {:.0}",
            took[took.len() * 99 / 100],
            bytes as f64 / 1000.0 / 20.0 / 4.0
        );
    }
}

/// What a tick costs with as many foes as there may be, all after somebody,
/// and 40 players in hell with everything to be broken, or far out on the
/// land with `AREA=land`: `cargo test --release -p brickstead-server --lib
/// -- --ignored --nocapture what_foes_cost`
#[test]
#[ignore = "a measurement"]
fn what_foes_cost() {
    use brickstead_common::rules::{Crashes, Mode, Rules};
    use brickstead_worldgen::realms;
    use std::time::{Duration, Instant};

    let seed = 55;
    let land = std::env::var("AREA").is_ok_and(|a| a == "land");
    let who = |k: usize| Species::ALL[if land { 32 } else { 25 } + k % 4];
    // On open land, five to a place.
    let mut spots = Vec::new();
    let mut rng = Rng::new(9);
    while spots.len() < 8 {
        let (x, z) = (rng.range(-3e4, 3e4), rng.range(-3e4, 3e4));
        if land {
            let p = DVec3::new(x + 1.3e6, 0.0, z);
            let up = brickstead_worldgen::biome::land_height(seed, p.x, p.z);
            if up > 100.0 && brickstead_worldgen::danger::danger(seed, p) == 5 {
                spots.push(p.with_y(up + 60.0));
            }
            continue;
        }
        let rock = realms::hell_ground(seed, x as i64, z as i64);
        if !rock.sea() && rock.roof - rock.land > 400 && realms::ruin_at(seed, x, z) {
            spots.push(DVec3::new(x, rock.land as f64 + 55.0, z));
        }
    }
    for on in [false, true] {
        let mut server = crate::Server::new(seed, None);
        server.work_ahead();
        server.fauna.on = true;
        server.set_rules(Rules {
            hostiles: on,
            ravages: Crashes::Everything,
            ..Rules::new(Mode::Survival)
        });
        let mut ends = Vec::new();
        for k in 0..40 {
            let apart = way::ahead(k as f64) * 12.0 * (k / 8) as f64;
            let end = crate::tests::join(&mut server, spots[k % 8] + apart);
            ends.push(end);
        }
        let mut run = |server: &mut crate::Server, secs: usize, foes: bool| {
            let mut took = Vec::new();
            for t in 0..30 * secs {
                if foes && t % 30 == 0 {
                    let now = server.fauna_now();
                    for k in 0..60 {
                        let p = spots[k % 8] + rng.way() * rng.range(300.0, 1500.0);
                        let species = who(k + t / 30);
                        if let Some(s) = server.fauna.map.at(p) {
                            (server.fauna).settle(now, species, 0, p.with_y(s.ground));
                        }
                    }
                    // (Nobody dies of it: there'd be nobody left to go for.)
                    for i in 0..server.clients.len() {
                        if let Some(l) = server.life(i) {
                            l.health = Default::default();
                        }
                    }
                }
                let from = Instant::now();
                server.tick();
                took.push(from.elapsed());
                for e in &ends {
                    while let Ok(Some(_)) = e.try_recv() {}
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            took.sort();
            took
        };
        run(&mut server, 90, false);
        let took = run(&mut server, 60, on);
        let ms = |k: usize| took[took.len() * k / 1000].as_secs_f64() * 1000.0;
        let all: Duration = took.iter().sum();
        let t = Instant::now();
        for _ in 0..3000 {
            server.ticks += 1;
            server.animals();
        }
        use brickstead_common::layer::Layer;
        let place = if land { Layer::Ground } else { Layer::Hell };
        let there = |w: &&Watcher| way::tile_of(w.feet).0 == place;
        let there = server.fauna.watchers.iter().filter(there).count();
        assert_eq!(there, ends.len(), "all in {place:?}");
        let foes = |a: &&Animal| a.fight.is_some();
        println!(
            "foes {on}: {} of them, {} tiles; a tick {:.3} ms, middle {:.3}, 99% {:.3}, worst {:.3}; {:.4} ms a tick by themselves",
            server.fauna.animals.iter().filter(foes).count(),
            server.fauna.map.tiles.len(),
            all.as_secs_f64() * 1000.0 / took.len() as f64,
            ms(500),
            ms(990),
            took[took.len() - 1].as_secs_f64() * 1000.0,
            t.elapsed().as_secs_f64() / 3.0,
        );
    }
}

/// Whom somebody meets who stands about for ten minutes, in six places of
/// each danger, by day and by night (docs/survival.md §8 has the table):
/// `cargo test --release -p brickstead-server --lib -- --ignored
/// --nocapture whom_one_meets`, with `FROM=4` only from that danger on
#[test]
#[ignore = "a measurement"]
fn whom_one_meets() {
    use brickstead_common::rules::{Mode, Rules};
    use brickstead_worldgen::danger;
    use std::collections::{BTreeMap, HashSet};

    const PLACES: usize = 6;
    let seed = 2;
    let from = std::env::var("FROM").map_or(0, |f| f.parse().expect("a danger"));
    for level in from..=danger::MOST {
        let mut rng = Rng::new(7 + level as u64);
        let mut spots: Vec<DVec3> = Vec::new();
        for _ in 0..200_000 {
            let far = match level {
                0 => rng.range(0.0, 3e4),
                k => danger::BORDERS[k as usize - 1] * rng.range(1.1, 1.8),
            };
            let p = rng.way() * far;
            let up = biome::land_height(seed, p.x, p.z);
            let apart = spots.iter().all(|s| s.distance(p) > 9000.0);
            if up > 80.0 && apart && danger::danger(seed, p) == level {
                spots.push(p.with_y(up + 60.0));
            }
            if spots.len() == PLACES {
                break;
            }
        }
        for night in [false, true] {
            let mut server = crate::Server::new(seed, None);
            server.work_ahead();
            server.fauna.on = true;
            server.set_rules(Rules::new(Mode::Survival));
            server.set_day(if night { 0.95 } else { 0.35 });
            let join = |s: &DVec3| crate::tests::join(&mut server, *s);
            let ends: Vec<_> = spots.iter().map(join).collect();
            let mut met = HashSet::new();
            let mut told: BTreeMap<String, usize> = BTreeMap::new();
            let (mut most, mut hurt) = (0, 0u32);
            for t in 0..30 * 600 {
                if t % 3600 == 0 {
                    server.set_day(if night { 0.95 } else { 0.35 });
                }
                server.tick();
                // (The map they walk by is made by other threads.)
                std::thread::sleep(std::time::Duration::from_millis(3));
                for e in &ends {
                    while let Ok(Some(_)) = e.try_recv() {}
                }
                if t % 30 > 0 {
                    continue;
                }
                let foes = server.fauna.animals.iter();
                let foes = foes.filter_map(|a| Some((a, a.fight.as_ref()?.grade)));
                let mut here = vec![0; ends.len()];
                for (a, grade) in foes {
                    let near = |k: &usize| a.at.distance(spots[*k]) < 5000.0;
                    if let Some(k) = (0..spots.len()).find(near) {
                        here[k] += 1;
                    }
                    if met.insert(a.id) {
                        *told.entry(a.species.graded(a.variant, grade)).or_default() += 1;
                    }
                }
                most = most.max(here.into_iter().max().unwrap_or(0));
                for i in 0..server.clients.len() {
                    if let Some(l) = server.life(i) {
                        hurt +=
                            (brickstead_common::survival::health::MOST - l.health.halves) as u32;
                        l.health = Default::default();
                    }
                }
            }
            println!(
                "danger {level}, night {night}, {} places: {:.1} each, {most} at once at most, {:.1} hearts lost each; {told:?}",
                spots.len(),
                met.len() as f64 / spots.len() as f64,
                hurt as f64 / 2.0 / spots.len() as f64,
            );
        }
    }
}
