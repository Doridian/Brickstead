//! Tornadoes in the towns the generator makes: what they do to them, and
//! how long that takes.

use brickstead_common::rules::{Crashes, Mode, Rules, Storms};
use brickstead_common::weather::Forced;
use brickstead_worldgen::weather::whirl;

use super::*;
use brickstead_common::colour;

/// The seed and the city a player reported from, and the tornado they saw.
const SEED: u64 = 154415763;
const CITY: DVec3 = DVec3::new(-26_155.0, 0.0, 81_378.0);

fn rules(storms: Storms, crashes: Crashes) -> Rules {
    Rules {
        storms,
        crashes,
        ..Rules::new(Mode::Creative)
    }
}

/// Force a tornado that's down already and comes over `at` in `secs`.
fn send_over(server: &mut Server, at: DVec3, secs: f64) {
    let mut forced = Forced::from(Weather::Tornado);
    forced.since = server.weather_secs() - 65.0;
    let then = server.weather_secs() + secs;
    let there = whirl::twisters(server.seed, 0.0, 0.0, then, Some(forced))[0];
    (forced.x, forced.z) = (at.x - there.x, at.z - there.z);
    server.forced = Some((forced, u64::MAX));
}

/// How many bricks of the generator's stand within `r` of `at`, but for
/// grass: the land's, and what's built on it.
fn stand(server: &mut Server, at: DVec3, r: i64) -> (usize, usize) {
    let (x, z) = (at.x as i64, at.z as i64);
    let y = server.wg.surface_height(x, z);
    let part = WorldBox {
        min: I64Vec3::new(x - r, y - 200, z - r),
        max: I64Vec3::new(x + r, y + 1500, z + r),
    };
    server.load_around(part);
    let (mut land, mut built) = (0, 0);
    server.world.query(&server.reg, part, |_, b| {
        let natural = b.flags.contains(BrickFlags::NATURAL);
        land += natural as usize;
        built += (!natural && !server.is_soft(&b)) as usize;
    });
    (land, built)
}

/// A tornado comes over the middle of `CITY` by these rules, with somebody
/// watching from the air: what of the land and of what's built stood there
/// before, and half a minute on.
fn over_the_city(rules: Rules, saves: Option<Box<dyn Saves>>) -> [(usize, usize); 2] {
    let mut server = Server::new(SEED, saves);
    server.set_rules(rules);
    let a = join(&mut server, CITY + DVec3::new(2500.0, 1500.0, 0.0));
    let before = stand(&mut server, CITY, 600);
    send_over(&mut server, CITY, 10.0);
    for _ in 0..TICK_HZ * 30 {
        server.tick();
        drain(&a);
    }
    let after = stand(&mut server, CITY, 600);
    println!(
        "{rules:?}: {before:?}, then {after:?}; {} loose",
        server.constructs.len()
    );
    [before, after]
}

#[test]
fn a_tornado_tears_a_city_nobody_has_touched_apart_where_storms_damage() {
    let [(land, built), after] = over_the_city(rules(Storms::Damage, Crashes::Nothing), None);
    assert!(built > 2000);
    // (It tears for so long, however much stands there, and large roofs give
    // it less to begin at: at 8 places in this city 180 to 940 bricks went.)
    assert!(after.1 + 400 < built, "{} of {built} left", after.1);
    assert_eq!(after.0, land, "the land is spared");
}

#[test]
fn a_tornado_harms_nothing_built_where_damage_is_off() {
    let [before, after] = over_the_city(rules(Storms::Push, Crashes::Everything), None);
    assert_eq!(before, after);
}

/// Not a test: leaves that city as a world to look at, in
/// `$BRICKSTEAD_SAVES/seed-<its seed>`, which mustn't be there already.
#[test]
#[ignore = "makes a world"]
fn torn_city_world() {
    let dir = std::env::var_os("BRICKSTEAD_SAVES").expect("where to");
    let dir = std::path::PathBuf::from(dir).join(format!("seed-{SEED}"));
    assert!(!dir.exists(), "{} is already there", dir.display());
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    over_the_city(rules(Storms::Damage, Crashes::Builds), Some(saves));
    let meta = format!("name=Torn city (seed {SEED})\nseed={SEED}\n");
    std::fs::write(dir.join("world.txt"), meta).unwrap();
    let DVec3 { x, z, .. } = CITY;
    println!("BRICKSTEAD_CAMERA=\"@{x},900,{},0,-45\"", z + 900.0);
}

/// Where boats lie at jetties (seed 55), as in `harbour`.
const JETTIES: DVec3 = DVec3::new(-117526.0, -58.0, 279672.0);

/// How high boats at their berths get in a tornado by these rules, how far
/// each at most, and how many are still tied up then.
fn over_the_boats(storms: Storms) -> (f64, f64, usize, usize) {
    let mut server = Server::new(55, None);
    server.berths.on = true;
    server.set_rules(rules(storms, Crashes::Nothing));
    let a = join(&mut server, JETTIES);
    for _ in 0..60 {
        server.tick();
        drain(&a);
    }
    let from: HashMap<u32, DVec3> = (server.constructs.iter())
        .map(|c| (c.id, server.physics.pose(c.body).0))
        .collect();
    assert!(from.len() >= 6, "{} boats", from.len());
    for c in &server.constructs {
        let b = server.physics.bounds(c.body);
        println!("{} kg, {}", server.physics.mass(c.body), b.max - b.min);
    }
    let mid = from.values().sum::<DVec3>() / from.len() as f64;
    send_over(&mut server, mid, 8.0);
    let (mut high, mut far) = (0.0f64, 0.0f64);
    for _ in 0..TICK_HZ * 25 {
        server.tick();
        drain(&a);
        for c in &server.constructs {
            let Some(from) = from.get(&c.id) else {
                continue;
            };
            let off = server.physics.pose(c.body).0 - *from;
            (high, far) = (high.max(off.y), far.max(off.with_y(0.0).length()));
        }
    }
    let tied = (server.constructs.iter()).filter(|c| !c.ropes.is_empty());
    let out = (high, far, tied.count(), from.len());
    println!("{storms:?}: {out:?}");
    out
}

#[test]
fn a_tornado_takes_boats_off_their_ropes_and_throws_them_where_storms_damage() {
    let (high, far, tied, all) = over_the_boats(Storms::Damage);
    assert!(high > 300.0 && far > 600.0, "{high} up, {far} off");
    assert!(tied < all);
}

#[test]
fn boats_only_tug_at_their_ropes_in_a_tornado_where_storms_push() {
    let (high, far, tied, all) = over_the_boats(Storms::Push);
    assert!(high < 150.0 && far < 300.0, "{high} up, {far} off");
    assert_eq!(tied, all);
}

/// A piece, and a block of 16 by 16 studs as high as it's wide, lie asleep on
/// the land in a tornado's way.
#[test]
fn what_weighs_more_for_its_size_is_thrown_less_high_by_a_tornado() {
    let reg = ShapeRegistry::builtin();
    let mut highest = Vec::new();
    for (layers, a_layer) in [(1, 1), (13, 8)] {
        let mut server = Server::new(1, None);
        server.set_rules(Rules {
            breaking: false,
            ..rules(Storms::Damage, Crashes::Nothing)
        });
        let _a = join(&mut server, DVec3::ZERO);
        let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 60;
        let bricks = (0..layers * a_layer)
            .map(|k| {
                let on = k % a_layer;
                let at = I64Vec3::new(on % 4 * 40, up + 12 * (k / a_layer), on / 4 * 80);
                piece(&reg, "brick_4x8", colour::RED, Orientation::IDENTITY, at)
            })
            .collect();
        let k = server.add_construct(bricks, Vec::new(), HashMap::new(), None);
        let body = server.constructs[k].body;
        for _ in 0..TICK_HZ * 10 {
            server.tick();
        }
        assert!(server.physics.asleep(body));
        let from = server.physics.pose(body).0;
        send_over(&mut server, from, 5.0);
        let mut high = 0.0f64;
        for _ in 0..TICK_HZ * 15 {
            server.tick();
            high = high.max(server.physics.pose(body).0.y - from.y);
        }
        highest.push(high);
    }
    println!("{highest:?}");
    assert!(
        highest[0] > 500.0 && highest[1] < highest[0] / 2.0,
        "{highest:?}"
    );
}

/// 40 players over a city, with a tornado where nobody's been, and then with
/// it in their midst.
#[test]
#[ignore = "a measurement"]
fn what_tornadoes_cost() {
    use super::long_ticks::run;
    for (what, there) in [("nobody's been", false), ("a city", true)] {
        let mut server = Server::new(SEED, None);
        server.set_rules(rules(Storms::Damage, Crashes::Everything));
        server.work_ahead();
        server.berths.on = true;
        let y = server.wg.surface_height(CITY.x as i64, CITY.z as i64) as f64 + 1500.0;
        let ends: Vec<ClientEnd> = (0..40u8)
            .map(|k| {
                let off = DVec3::new((k % 8) as f64 * 300.0 - 1050.0, y, (k / 8) as f64 * 300.0);
                join_as(&mut server, CITY + off, [k; 16])
            })
            .collect();
        super::long_ticks::settle_down(&mut server, &ends);
        run("no storm", &mut server, &ends, 90);
        let at = if there {
            CITY
        } else {
            CITY + DVec3::new(200_000.0, 0.0, 50_000.0)
        };
        send_over(&mut server, at, 20.0);
        for _ in 0..4 {
            run(what, &mut server, &ends, 300);
            let much = server.constructs.iter();
            let awake = much.filter(|c| !server.physics.asleep(c.body)).count();
            println!("  {} constructs, {awake} awake", server.constructs.len());
        }
    }
}
