//! What makes single ticks long: measurements, run by hand, in a release
//! build:
//!
//! cargo test --release -p superbrick-server --lib -- --ignored
//! --nocapture --test-threads 1 long_ticks

use std::time::{Duration, Instant};

use superbrick_common::colour as c;
use superbrick_common::rules::{Crashes, Mode, Rules, Storms};
use superbrick_common::shape::Colour;
use superbrick_common::times::Steps;
use superbrick_common::weather::Forced;

use super::*;

/// As they come on the anarchy server.
fn rules() -> Rules {
    Rules {
        breaking: true,
        crashes: Crashes::Everything,
        storms: Storms::Damage,
        ..Rules::new(Mode::Creative)
    }
}

/// A world with threads of its own as a server has, and `n` players round
/// `at` who have all there is to be sent.
fn world(seed: u64, saves: Option<Box<dyn Saves>>, n: usize) -> (Server, Vec<ClientEnd>) {
    let mut server = Server::new(seed, saves);
    server.set_rules(rules());
    server.work_ahead();
    let ends: Vec<ClientEnd> = (0..n).map(|k| comes(&mut server, k)).collect();
    settle_down(&mut server, &ends);
    (server, ends)
}

/// Player `k` joins, in their place in a square round the start.
fn comes(server: &mut Server, k: usize) -> ClientEnd {
    let (x, z) = ((k % 8) as i64 * 100 - 400, (k / 8) as i64 * 100 - 400);
    let y = server.wg.surface_height(x, z) + 300;
    let mut id = [7; 16];
    id[..8].copy_from_slice(&(k as u64).to_le_bytes());
    join_as(server, I64Vec3::new(x, y, z).as_dvec3(), id)
}

/// Tick, no faster than a server does, until nobody's sent any more land.
fn settle_down(server: &mut Server, ends: &[ClientEnd]) {
    for _ in 0..3000 {
        server.tick();
        ends.iter().for_each(|e| drop(drain(e)));
        std::thread::sleep(Duration::from_millis(5));
        if server.clients.iter().all(|c| c.pending.is_empty()) && server.ticks > 300 {
            break;
        }
    }
    server.times = Steps::new(true, Duration::MAX);
}

/// Run for `n` ticks and say how long they took.
fn run(what: &str, server: &mut Server, ends: &[ClientEnd], n: u32) {
    let mut sent = 0;
    for _ in 0..n {
        let since = Instant::now();
        server.tick();
        let took = since.elapsed();
        sent += ends.iter().map(|e| drain(e).len()).sum::<usize>();
        std::thread::sleep(Duration::from_millis(33).saturating_sub(took));
    }
    println!("{what}: {sent} messages; {}", server.times.sum_up());
}

/// Put `name` at `at` as built (or natural, to hold up what's on it).
fn lay(server: &mut Server, name: &str, colour: Colour, at: I64Vec3, natural: bool) -> Brick {
    let mut b = piece(
        &ShapeRegistry::builtin(),
        name,
        colour,
        Orientation::IDENTITY,
        at,
    );
    if natural {
        b.flags = BrickFlags::NATURAL;
    }
    let reach = server.reach(&b);
    server.load_around(reach);
    server.flatten(&b);
    // (Not where something's in the way, a tree perhaps.)
    if let Ok(r) = server.world.place(&server.reg, b) {
        server.touched(r.section);
    }
    b
}

/// A building of about `n` bricks at `at`, `wide` by `wide` rooms to a
/// storey, all on one post, which it returns.
fn on_a_post(server: &mut Server, at: I64Vec3, n: usize, wide: i64) -> Brick {
    lay(server, "plate_8x8", c::DARK_GREY, at, true);
    let post = lay(
        server,
        "brick_2x2",
        c::RED,
        at + I64Vec3::new(30, 4, 30),
        false,
    );
    let storeys = n as i64 / (9 * wide * wide) + 1;
    for storey in 0..=storeys {
        let up = 16 + 16 * storey;
        // Each floor half a plate on from the last, so all hangs together.
        let on = 40 * (storey % 2);
        for k in 0..wide * wide {
            let at = at + I64Vec3::new(80 * (k % wide), up, 80 * (k / wide));
            lay(
                server,
                "plate_8x8",
                c::WHITE,
                at + I64Vec3::new(on, 0, 0),
                false,
            );
            for j in 0..8 {
                let at = at + I64Vec3::new(on + 20 * (j % 4), 4, 40 * (j / 4));
                lay(server, "brick_2x4", c::RED, at, false);
            }
        }
    }
    post
}

#[test]
#[ignore = "a measurement"]
fn a_big_building_falls() {
    for (n, wide) in [(200, 2), (1000, 1), (1000, 4), (3500, 6)] {
        let (mut server, ends) = world(1, None, 40);
        let up = server.wg.surface_height(0, 0).div_euclid(4) * 4 + 200;
        let post = on_a_post(&mut server, I64Vec3::new(0, up, 0), n, wide);
        run("before", &mut server, &ends, 60);
        let op = EditOp::Remove(WireBrick::new(&post));
        ends[0].send(ClientMsg::Edit(1, op)).unwrap();
        run(
            &format!("{n} bricks, {wide} wide, come loose"),
            &mut server,
            &ends,
            1,
        );
        let most = server.constructs.iter().map(|c| c.bricks.len()).max();
        run(&format!("{most:?} fall"), &mut server, &ends, 300);
    }
}

/// 144 huts whose roofs aren't held by much.
fn town(server: &mut Server) {
    for k in 0..144 {
        let (x, z) = ((k % 12) * 130 - 780, (k / 12) * 130 - 780);
        let up = server.wg.surface_height(x, z).div_euclid(4) * 4 + 60;
        let at = |dx, dy, dz| I64Vec3::new(x + dx, up + dy, z + dz);
        lay(server, "plate_8x8", c::DARK_GREY, at(0, 0, 0), true);
        for storey in 0..4 {
            for (dx, dz) in [(0, 0), (60, 0), (0, 40), (60, 40)] {
                let at = at(dx, 4 + 12 * storey, dz);
                lay(server, "brick_2x4", c::RED, at, false);
            }
        }
        lay(server, "plate_8x8", c::WHITE, at(0, 52, 0), false);
        lay(server, "brick_1x1", c::WHITE, at(0, 56, 0), false);
        lay(server, "plate_4x4", c::BLUE, at(0, 68, 0), false);
    }
}

#[test]
#[ignore = "a measurement"]
fn storms_tear_at_a_town() {
    for kind in [Weather::Tornado, Weather::Hurricane] {
        let (mut server, ends) = world(1, None, 40);
        town(&mut server);
        run("a quiet town", &mut server, &ends, 90);
        let mut forced = Forced::from(kind);
        forced.since = server.weather_secs() - 100.0;
        if kind == Weather::Tornado {
            use superbrick_worldgen::weather::whirl::twisters;
            let there = twisters(1, 0.0, 0.0, server.weather_secs() + 15.0, Some(forced));
            (forced.x, forced.z) = (-there[0].x, -there[0].z);
        }
        server.forced = Some((forced, u64::MAX));
        for _ in 0..4 {
            run(&format!("{kind:?}"), &mut server, &ends, 300);
            println!("{} constructs", server.constructs.len());
        }
    }
}

#[test]
#[ignore = "a measurement"]
fn many_join_at_once() {
    let (mut server, mut ends) = world(1, None, 1);
    town(&mut server);
    // With things lying about.
    let up = server.wg.surface_height(0, 0) + 1500;
    for k in 0..300 {
        let at = I64Vec3::new((k % 20) * 100 - 1000, up, (k / 20) * 100 - 800);
        let b = piece(
            &server.physics.reg.clone(),
            "brick_2x4",
            c::RED,
            Orientation::IDENTITY,
            at,
        );
        server.add_construct(vec![b; 1], Vec::new(), HashMap::new(), None);
    }
    run("one player", &mut server, &ends, 300);
    ends.extend((1..60).map(|k| comes(&mut server, k)));
    run("59 more join", &mut server, &ends, 1);
    run("and are sent the land", &mut server, &ends, 150);
}

#[test]
#[ignore = "a measurement"]
fn much_has_been_built() {
    let (dir, _) = temp_saves("much-built");
    std::fs::create_dir_all(&dir).unwrap();
    let saves = Box::new(crate::behind::Behind::open(&dir).unwrap());
    let (mut server, ends) = world(1, Some(saves), 40);
    run("nothing built", &mut server, &ends, 300);
    // Sections up in the air, far and wide, a brick in each.
    for far in 1..=4 {
        for k in 0..5000i64 {
            let at = I64Vec3::new(k % 100, 20 + far, k / 100 + 100) * SECTION_SIZE as i64;
            let pos = SectionPos::containing(at);
            server.loaded.insert(pos);
            put_at(&mut server, at);
        }
        run("5000 sections more changed", &mut server, &ends, 160);
        run("later", &mut server, &ends, 300);
    }
    // All go somewhere they haven't been.
    for (k, e) in ends.iter().enumerate() {
        let at = DVec3::new(20_000.0 + 3000.0 * k as f64, 3000.0, -20_000.0);
        e.send(ClientMsg::Position(at)).unwrap();
    }
    run("everyone goes elsewhere", &mut server, &ends, 300);
    drop(server);
    let _ = std::fs::remove_dir_all(dir);
}
