//! Rain that fills hollows, and sun that dries them up (`rain.rs`).

use brickstead_common::layer::Layer;
use brickstead_common::rules::Storms;

use super::flowing::{still_water, walled_pool, wet};
use super::long_ticks::worked;
use super::*;
use crate::ground::Tile;
use glam::IVec2;

const AT: I64Vec3 = I64Vec3::new(0, 1000, -400);
/// Studs along a side of the pool, and where the wall across it is.
const SIDE: i64 = 9;
const ACROSS: i64 = 4;

/// A walled pool in the air, in two halves, somebody over it, storms doing
/// `storms`, and `weather`. Its floor's height, too.
fn pool(storms: Storms, weather: Weather, roofed: bool) -> (Server, ClientEnd, i64) {
    let mut server = Server::new(1, None);
    server.rules.storms = storms;
    // (No snow.)
    server.rules.seasons = false;
    let a = join(&mut server, AT.as_dvec3() + DVec3::new(45.0, 100.0, 45.0));
    let floor = walled_pool(&mut server, AT, SIDE, &[]);
    for z in 0..SIDE {
        let at = AT + I64Vec3::new(ACROSS * 10, 4, z * 10);
        put_piece(
            &mut server,
            "brick_1x1",
            brickstead_common::colour::RED,
            Orientation::IDENTITY,
            at,
            false,
        );
    }
    let high = move |x: i64, z: i64| {
        let (x, z) = ((x - AT.x) / 10, (z - AT.z) / 10);
        match (x, z) {
            (ACROSS, 0..SIDE) => floor + 12,
            (0..SIDE, 0..SIDE) => floor,
            (-1..=SIDE, -1..=SIDE) => floor + 12,
            _ => 0,
        }
    };
    for x in -1..=0 {
        for z in -2..=-1 {
            let corner = IVec2::new(x, z);
            let mut tile = Tile::made(corner, |x, z| (high(x, z), None));
            if roofed {
                tile.roofed(corner, |x, z| {
                    let over = (high(x, z) == floor) as i64;
                    (over == 1).then_some((floor as i16 + 60, floor as i16 + 64, false))
                });
            }
            server.fauna.map.tiles.insert((Layer::Ground, corner), tile);
        }
    }
    server.forced = Some((weather.into(), u64::MAX));
    look_again(&mut server);
    drain(&a);
    (server, a, floor)
}

/// It looks where it rains, and how hard, every 60th tick.
fn look_again(server: &mut Server) {
    for _ in 0..61 - server.ticks % 60 {
        server.tick();
    }
}

/// How deep the water is at each stud of the pool (steps).
fn depths(server: &Server, floor: i64) -> Vec<i64> {
    let studs = (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (x, z)));
    studs
        .filter(|s| s.0 != ACROSS)
        .map(|(x, z)| wet(server, AT.x / 10 + x, AT.z / 10 + z, floor))
        .collect()
}

/// All loose water there is.
fn all(server: &Server) -> i64 {
    let sections = server.world.sections();
    let spans = sections.flat_map(|(_, s)| s.water().columns().flat_map(|c| c.2.to_vec()));
    spans
        .filter(|s| !s.natural)
        .map(|s| (s.hi - s.lo) as i64)
        .sum()
}

#[test]
fn damaging_storms_fill_hollows_and_the_sun_dries_them() {
    let (mut server, a, floor) = pool(Storms::Damage, Weather::Storm, false);
    for _ in 0..200_000 {
        server.rain();
    }
    let still = still_water(&mut server, 600);
    drain(&a);
    let there = depths(&server, floor);
    eprintln!(
        "{} and {} steps deep, still after {still}",
        there[0], there[7]
    );
    // (Either half has its own level.)
    for row in there.chunks(8) {
        assert_eq!(row[..4], [there[0]; 4]);
        assert_eq!(row[4..], [there[7]; 4]);
    }
    for half in [there[0], there[7]] {
        assert!(
            (1..=12 * 16).contains(&half),
            "three plates at most: {half}"
        );
    }
    assert_eq!(all(&server), there.iter().sum::<i64>(), "none beside it");

    server.forced = Some((Weather::Clear.into(), u64::MAX));
    look_again(&mut server);
    for _ in 0..500_000 {
        server.rain();
    }
    drain(&a);
    assert_eq!(all(&server), 0, "dried up");
}

#[test]
fn no_ponds_where_storms_only_push_or_under_a_roof() {
    for (storms, weather, roofed) in [
        (Storms::Push, Weather::Storm, false),
        (Storms::Damage, Weather::Rain, false),
        (Storms::Damage, Weather::Snowstorm, false),
        (Storms::Damage, Weather::Storm, true),
    ] {
        let (mut server, _a, _) = pool(storms, weather, roofed);
        for _ in 0..50_000 {
            server.rain();
        }
        assert_eq!(all(&server), 0, "{storms:?} {weather:?} {roofed}");
    }
}

/// The pool's floor is taken up and laid by a player.
fn pave(server: &mut Server) {
    let reg = server.reg.clone();
    for (x, z) in (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (x, z))) {
        let min = AT + I64Vec3::new(x * 10 + 5, 1, z * 10 + 5);
        let probe = WorldBox { min, max: min + 1 };
        let mut plate = None;
        server.world.query(&reg, probe, |r, _| plate = Some(r));
        let mut b = (server.world)
            .remove(&reg, plate.expect("a floor"))
            .expect("there");
        b.flags = BrickFlags::default();
        server.world.place(&reg, b).expect("room for it");
    }
}

#[test]
fn what_people_build_gets_no_puddles_and_their_shallow_pools_stay() {
    let (mut server, _a, floor) = pool(Storms::Damage, Weather::Storm, false);
    pave(&mut server);
    for _ in 0..50_000 {
        server.rain();
    }
    assert_eq!(all(&server), 0, "no rain stays on a floor");
    let q = brickstead_common::water::Q;
    let (from, to) = (floor * q, floor * q + 64);
    let water = [(from, to, false, brickstead_common::water::Fluid::Water)];
    for (x, z) in (0..SIDE).flat_map(|z| (0..SIDE).map(move |x| (x, z))) {
        if x != ACROSS {
            let (x, z) = (AT.x / 10 + x, AT.z / 10 + z);
            server.world.set_fluid(x, z, from, to, &water);
        }
    }
    let before = all(&server);
    assert!(before > 0);
    server.forced = Some((Weather::Clear.into(), u64::MAX));
    look_again(&mut server);
    for _ in 0..200_000 {
        server.rain();
    }
    assert_eq!(all(&server), before, "none dries up");
}

#[test]
fn a_pond_runs_into_a_hollow_dug_beside_it() {
    let (mut server, a, floor) = pool(Storms::Damage, Weather::Cloudy, false);
    let (x, z) = (AT.x / 10, AT.z / 10);
    for _ in 0..10 {
        server.rain_on((x + 1, z + 1), AT.y as f64, 1e9);
    }
    still_water(&mut server, 600);
    let before = all(&server);
    let other = |s: &Server| wet(s, x + 7, z + 4, floor);
    assert!(before > 0);
    assert_eq!(other(&server), 0);
    // A stud of the wall between them goes.
    let gap = AT + I64Vec3::new(ACROSS * 10 + 5, 5, 45);
    let probe = WorldBox {
        min: gap,
        max: gap + 1,
    };
    let mut wall = None;
    let reg = server.reg.clone();
    (server.world).query(&reg, probe, |r, _| wall = Some(r));
    let wall = wall.expect("a wall");
    let gone = server.world.remove(&reg, wall).expect("there");
    server.flow.bricks_changed(wall.section);
    server.flow_into(&gone);
    still_water(&mut server, 2000);
    drain(&a);
    assert!(other(&server) > 0, "runs over");
    // (But for a film here and there.)
    let lost = before - all(&server);
    assert!((0..before / 50).contains(&lost), "{lost} of {before} lost");
}

/// How much of a tick rain takes with one player there, or for each up to
/// three (`PICKS`): 0.1 ms on the whole.
#[test]
#[ignore = "a measurement"]
fn how_long_rain_takes() {
    let mut server = Server::new(1, None);
    server.rules.storms = Storms::Damage;
    server.work_ahead();
    let _a = join(&mut server, DVec3::new(0.0, 300.0, 0.0));
    server.forced = Some((Weather::Storm.into(), u64::MAX));
    for _ in 0..TICK_HZ * 10 {
        server.tick();
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
    let mut times: Vec<f64> = (0..20_000)
        .map(|_| {
            // (The machine may be busy with other things.)
            let t = worked();
            server.rain();
            (worked() - t).as_secs_f64() * 1e6
        })
        .collect();
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let at = |q: f64| times[(q * (times.len() - 1) as f64) as usize];
    println!(
        "P {} tiles; mean {mean:.1} us, 50% {:.1}, 99% {:.1}, most {:.1}; {} steps of water",
        server.fauna.map.tiles.len(),
        at(0.5),
        at(0.99),
        at(1.0),
        all(&server)
    );
}
