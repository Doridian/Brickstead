//! What floats, and the waves it makes.

use super::showroom::vehicles;
use super::*;

#[test]
fn bricks_dropped_in_water_float() {
    use brickstead_worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    assert!(
        server.wg.surface_height(x, z) < SEA_LEVEL - 30,
        "deep enough"
    );
    let raft = Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: server.reg.by_name("brick_4x4").unwrap(),
            colour: brickstead_common::colour::RED,
        },
        pos: I64Vec3::new(x, SEA_LEVEL + 60, z),
        orient: brickstead_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    };
    let k = server.lift_out(vec![raft], None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let mut lowest = f64::MAX;
    for _ in 0..TICK_HZ * 10 {
        server.tick();
        lowest = lowest.min(server.physics.pose(body).0.y);
        if server.constructs.iter().any(|c| c.id == id && c.asleep) {
            break;
        }
    }
    let (at, rot) = server.physics.pose(body);
    // Its centre is 6 above its bottom: half under, the centre near the
    // surface; and level.
    assert!(
        (at.y - SEA_LEVEL as f64).abs() < 4.0,
        "floats at the surface: {at} (dipped to {lowest})"
    );
    assert!(lowest > SEA_LEVEL as f64 - 30.0, "didn't sink: {lowest}");
    assert!((rot * DVec3::Y).y > 0.99, "level");
}

/// A raft dropped on the sea floats upright without rocking over (its
/// lift is spread over its hull, so it's righted wherever it dips), and
/// rises and falls with the swell, kept awake by it.
#[test]
fn a_raft_drifts_down_a_river() {
    use brickstead_worldgen::{SEA_LEVEL, WorldGen};
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    // A wide, straight-ish stretch of river above the sea.
    let (x, z, river) = (0..40000)
        .map(|i| (-10000 + (i % 200) * 101, -10000 + (i / 200) * 103))
        .find_map(|(x, z)| {
            let r = wg.river(x, z)?;
            (r.wet()
                && r.off < 5.0
                && r.width > 30.0
                && (40.0..70.0).contains(&r.speed)
                && r.level > SEA_LEVEL
                && wg.water_level(x, z) == r.level)
                .then_some((x, z, r))
        })
        .expect("a running river");
    let mut server = Server::new(1, None);
    // Watching from the bank, out of the way.
    let side = DVec2::new(-river.dir.y, river.dir.x) * 150.0;
    let a = join(
        &mut server,
        DVec3::new(x as f64 + side.x, 0.0, z as f64 + side.y),
    );
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let deck = I64Vec3::new(x - 20, river.level + 10, z - 20);
    let k = server.lift_out(
        vec![piece(
            &reg,
            "plate_4x4",
            c::MEDIUM_BLUE,
            Orientation::IDENTITY,
            deck,
        )],
        None,
    );
    let body = server.constructs[k].body;
    let (start, _) = server.physics.pose(body);
    for _ in 0..TICK_HZ * 3 {
        server.tick();
    }
    let (end, _) = server.physics.pose(body);
    let moved = DVec2::new(end.x - start.x, end.z - start.z);
    let along = moved.dot(river.dir);
    eprintln!(
        "drifted {moved:?}, {along:.0} downstream at {:.0}/s",
        river.speed
    );
    assert!(along > river.speed * 0.5, "carried downstream: {along}");
    assert!((end.y - river.level as f64).abs() < 30.0, "afloat: {end}");
    drain(&a);
}

#[test]
fn a_raft_floats_upright_and_rides_the_swell() {
    use brickstead_worldgen::SEA_LEVEL;
    let (x, z) = (-1900, -600);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    drain(&a);
    // A raft: a deck of plates, a seat, a windscreen.
    use brickstead_common::colour as c;
    use brickstead_common::orientation::{Dir, Orientation};
    let reg = ShapeRegistry::builtin();
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 30 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let bricks = vec![
        piece(&reg, "plate_8x8", c::MEDIUM_BLUE, id, v(0, 0, 0)),
        piece(
            &reg,
            "plate_4x8",
            c::MEDIUM_BLUE,
            facing(Dir::NegX),
            v(0, 0, 80),
        ),
        piece(&reg, "seat_2x2", c::BLACK, id, v(30, 4, 50)),
        piece(&reg, "slope_2x2", c::WHITE, id, v(30, 4, 30)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(0, 4, 70)),
        piece(&reg, "brick_2x4", c::RED, facing(Dir::NegX), v(40, 4, 70)),
    ];
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let mut least_up = 1.0f64;
    // Settling, then riding the swell: its height against the swell's
    // where it is.
    let mut ride = Vec::new();
    for t in 0..TICK_HZ * 20 {
        server.tick();
        let (at, rot) = server.physics.pose(body);
        least_up = least_up.min((rot * DVec3::Y).y);
        if t >= TICK_HZ * 8 {
            let look = brickstead_worldgen::weather::at(1, at.x, at.z, server.weather_secs(), None);
            let sea = brickstead_worldgen::swell::Sea::at(1, at.x, at.z, look, false);
            ride.push((at.y, sea.height(at.x, at.z, server.weather_secs())));
        }
    }
    let (at, rot) = server.physics.pose(body);
    assert!(least_up > 0.8, "rocked over: up dipped to {least_up}");
    assert!((rot * DVec3::Y).y > 0.97, "level: {:?}", rot * DVec3::Y);
    assert!(
        (at.y - SEA_LEVEL as f64).abs() < 30.0,
        "floats at the surface: {at}"
    );
    assert!(
        !server.constructs.iter().any(|c| c.id == id && c.asleep),
        "awake on the swell"
    );
    // It rises and falls with the swell.
    let n = ride.len() as f64;
    let (my, ms) = (
        ride.iter().map(|r| r.0).sum::<f64>() / n,
        ride.iter().map(|r| r.1).sum::<f64>() / n,
    );
    let cov: f64 = ride.iter().map(|r| (r.0 - my) * (r.1 - ms)).sum();
    let (vy, vs): (f64, f64) = (
        ride.iter().map(|r| (r.0 - my).powi(2)).sum(),
        ride.iter().map(|r| (r.1 - ms).powi(2)).sum(),
    );
    let corr = cov / (vy * vs).sqrt();
    let swing = vy.sqrt() / vs.sqrt();
    eprintln!("ride: correlation {corr:.2}, swing {swing:.2}of the swell's");
    assert!(
        corr > 0.7 && swing > 0.5 && swing < 1.5,
        "rides the swell: {corr} {swing}"
    );
    drain(&a);
}

/// How a ship fares out on a great ocean in `weather`: the least its mast
/// pointed up (1 upright, 0 on its side, -1 over) and how far it went up and
/// down (units), in a minute (or until it's over).
fn voyage(weather: brickstead_common::weather::Weather) -> (f64, f64) {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_worldgen::SEA_LEVEL;
    use brickstead_worldgen::biome::Ocean;
    let (x, z) = Ocean::Any.nearest(1, 0.0, 0.0).unwrap();
    let (x, z) = ((x as i64 / 10) * 10, (z as i64 / 10) * 10);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    server.forced = Some((weather.into(), u64::MAX));
    for _ in 0..5 {
        server.tick();
    }
    let reg = ShapeRegistry::builtin();
    // 2.4 m by 6.4 m: a hull two bricks deep, a cabin and a mast.
    let v = |dx: i64, dy: i64, dz: i64| I64Vec3::new(x + dx, SEA_LEVEL + 10 + dy, z + dz);
    let id = Orientation::IDENTITY;
    let mut bricks = Vec::new();
    for j in 0..8 {
        for i in 0..3 {
            for k in 0..2 {
                let at = v(i * 80, k * 12, j * 80);
                bricks.push(piece(&reg, "brick_8x8", c::BROWN, id, at));
            }
        }
    }
    bricks.push(piece(&reg, "brick_8x8", c::WHITE, id, v(80, 24, 160)));
    for k in 0..6 {
        bricks.push(piece(
            &reg,
            "brick_2x2",
            c::BROWN,
            id,
            v(110, 24 + 12 * k, 320),
        ));
    }
    let k = server.lift_out(bricks, None);
    let body = server.constructs[k].body;
    let (mut least, mut low, mut high) = (1.0f64, f64::MAX, f64::MIN);
    for t in 0..TICK_HZ * 60 {
        server.tick();
        drain(&a);
        let (at, rot) = server.physics.pose(body);
        if least < 0.0 {
            break;
        }
        if t > TICK_HZ * 5 {
            least = least.min((rot * DVec3::Y).y);
            (low, high) = (low.min(at.y), high.max(at.y));
        }
    }
    eprintln!("{weather:?}: up {least:.2}, from {low:.0} to {high:.0}");
    (least, high - low)
}

/// Out on a great ocean a good ship rides it out in fair weather, but a
/// storm's waves throw it on its side.
#[test]
fn ocean_storms_roll_ships_over() {
    use brickstead_common::weather::Weather;
    let (up, swing) = voyage(Weather::Clear);
    assert!(up > 0.9 && swing < 100.0, "{up} {swing}");
    let (up, swing) = voyage(Weather::Storm);
    assert!(up < 0.3 && swing > 200.0, "{up} {swing}");
}

/// A raft sent along past another leaves a wake that rocks it, more than
/// the swell alone does; and the server tells the client how it stirred
/// the water.
#[test]
fn a_moving_raft_leaves_a_wake_that_rocks_another() {
    let (x, z) = (-1900, -600);
    // How much the still raft rocks (its tilting speed, root mean
    // square, rad/s) while the other passes, or sits still, beside it.
    let rocking = |moves: bool| {
        let mut server = Server::new(1, None);
        let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
        for _ in 0..5 {
            server.tick();
        }
        drain(&a);
        let (_, still) = raft(&mut server, x, z);
        let (_, mover) = raft(&mut server, x - 700, z + 160);
        // Settle.
        for _ in 0..TICK_HZ * 6 {
            server.tick();
        }
        let mut stirred = 0;
        let mut sum = 0.0;
        let mut n = 0;
        for t in 0..TICK_HZ * 8 {
            if moves && t < TICK_HZ * 5 {
                server
                    .physics
                    .set_course(mover, DVec3::new(280.0, 0.0, 0.0));
            }
            server.tick();
            let w = server.physics.spin(still);
            // While its wake goes by.
            if (TICK_HZ * 2..TICK_HZ * 6).contains(&t) {
                sum += w.x * w.x + w.z * w.z;
                n += 1;
            }
            stirred += drain(&a)
                .iter()
                .filter(|m| matches!(m, ServerMsg::Waves(p) if !p.is_empty()))
                .count();
        }
        let (at, _) = server.physics.pose(mover);
        ((sum / n as f64).sqrt(), stirred, at)
    };
    let (calm, calm_stirs, _) = rocking(false);
    let (wake, stirs, end) = rocking(true);
    eprintln!(
        "rocking: {calm:.4} still, {wake:.4} in the wake; {calm_stirs} / {stirs} ticks stirred; mover ended at {end}"
    );
    assert!(end.x > (x + 400) as f64, "it went past: {end}");
    assert!(
        stirs > TICK_HZ as usize * 3,
        "the client heard of the stirring: {stirs}"
    );
    assert!(
        wake > calm * 1.5,
        "rocked by the wake: {wake} against {calm}"
    );
    // Gently.
    assert!(wake < 0.5, "{wake}");
}

/// A hovercraft driven over the sea presses a wake into it, the client is
/// told, and it rides over it as it did; parked, it stirs nothing.
#[test]
fn a_hovercraft_leaves_a_wake() {
    use brickstead_common::power::Key;
    use brickstead_worldgen::SEA_LEVEL;
    // Open sea for a good way ahead (-z).
    let (x, z) = (3000, -3000);
    let mut server = Server::new(1, None);
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    for _ in 0..5 {
        server.tick();
    }
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) =
        vehicles(&reg, I64Vec3::new(x, SEA_LEVEL + 20, z)).swap_remove(0);
    let at = I64Vec3::new(x, SEA_LEVEL, z);
    server.load_around(WorldBox {
        min: at - 400,
        max: at + 400,
    });
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    for _ in 0..TICK_HZ * 3 {
        server.tick();
    }
    let (start, _) = server.physics.pose(body);
    a.send(ClientMsg::Position(start)).unwrap();
    a.send(ClientMsg::BoardConstruct {
        id,
        seat: WireBrick::new(&seat),
    })
    .unwrap();
    // Sitting still on its cushion.
    for _ in 0..TICK_HZ * 8 {
        server.tick();
    }
    drain(&a);
    for _ in 0..TICK_HZ {
        server.tick();
    }
    let parked: usize = drain(&a)
        .iter()
        .map(|m| match m {
            ServerMsg::Waves(p) => p.len(),
            _ => 0,
        })
        .sum();
    let (hovering, _) = server.physics.pose(body);
    // Off it goes.
    a.send(ClientMsg::Drive(brickstead_common::power::Input::keys(
        Key::W.bit(),
    )))
    .unwrap();
    let mut pushes = 0;
    let mut deepest: f64 = 0.0;
    let mut low: f64 = 0.0;
    for _ in 0..TICK_HZ * 4 {
        server.tick();
        for m in drain(&a) {
            if let ServerMsg::Waves(p) = m {
                pushes += p.len();
                deepest = p.iter().map(|p| p.height()).fold(deepest, f64::min);
            }
        }
        let (at, _) = server.physics.pose(body);
        low = low.min(at.y - hovering.y);
    }
    let (end, _) = server.physics.pose(body);
    eprintln!(
        "parked {parked} pushes; driving {pushes}, deepest {deepest:.2}; moved {:.0}; lowest {low:.1}",
        (end - start).length()
    );
    assert!((end - start).length() > 300.0, "it drove: {start} to {end}");
    assert!(parked < 20, "parked, it hardly stirs: {parked}");
    assert!(
        pushes > 200 && deepest < -0.1,
        "a wake: {pushes} pushes, deepest {deepest}"
    );
    assert!(deepest > -waves_most(), "gently: {deepest}");
    // (The swell alone takes it some way up and down.)
    let floats = start.y - hovering.y;
    assert!(floats < -20.0 && low > floats, "rides over it: {low}");
}

/// Not a test: a world for trying out wakes, in `BRICKSTEAD_DEMO`/seed-1:
/// the showroom's hovercraft parked on open sea. Prints where to put the
/// camera (relative to spawn) to look down on its seat.
#[test]
#[ignore]
fn wake_demo() {
    use brickstead_worldgen::SEA_LEVEL;
    let root = std::path::PathBuf::from(std::env::var("BRICKSTEAD_DEMO").unwrap());
    let dir = root.join("seed-1");
    let saves = Box::new(RegionStore::new(FsBackend::new(&dir).unwrap()));
    let mut server = Server::new(1, Some(saves));
    let (x, z) = (3200, -1900);
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) =
        vehicles(&reg, I64Vec3::new(x, SEA_LEVEL + 20, z)).swap_remove(0);
    let at = I64Vec3::new(x, SEA_LEVEL, z);
    server.load_around(WorldBox {
        min: at - 400,
        max: at + 400,
    });
    for b in &bricks {
        server.world.place(&reg, *b).expect("room");
    }
    for c in &cables {
        server.world.add_cable(c).expect("strung");
    }
    let k = server.lift_out(bricks, None);
    for _ in 0..TICK_HZ * 10 {
        server.tick();
    }
    let c = &server.constructs[k];
    let (pos, rot) = server.physics.pose(c.body);
    let b = reg
        .get(seat.kind.shape)
        .unwrap()
        .placed_bounds(seat.orient)
        .to_world(seat.pos);
    let mid = (b.min + b.max).as_dvec3() / 2.0;
    let seat_at = pos + rot * (mid - c.centre.as_dvec3());
    let rel = seat_at - server.spawn();
    let f = rot * DVec3::NEG_Z;
    let yaw = (-f.x).atan2(-f.z).to_degrees();
    eprintln!(
        "seat at {seat_at:.1}, facing {yaw:.0}°; camera \"{:.0},{:.0},{:.0},{yaw:.0},-89\"",
        rel.x,
        rel.y + 120.0,
        rel.z
    );
    server.save();
    std::fs::write(dir.join("world.txt"), "name=Wakes (seed 1)\nseed=1\n").unwrap();
}

/// Where the open sea is wide and deep, but no great ocean, in world 1.
fn open_sea() -> (i64, i64) {
    use brickstead_worldgen::{biome, swell};
    let spots = (0..14400).map(|i| ((i % 120 - 60) * 800, (i / 120 - 60) * 800));
    spots
        .filter(|&(x, z)| biome::vastness(1, x as f64, z as f64) == 0.0)
        .find(|&(x, z)| swell::openness(1, x as f64, z as f64) >= 1.0)
        .expect("a sea")
}

/// How a raft fares on the open sea in a hurricane, with storms doing
/// `storms`: how far the sea and the raft went up and down (units), the
/// furthest the raft was from the surface, and how far on the whole.
fn hurricane_at_sea(storms: brickstead_common::rules::Storms) -> (f64, f64, f64, f64) {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::weather::{Forced, Weather};
    use brickstead_worldgen::SEA_LEVEL;
    use brickstead_worldgen::swell::Sea;
    let (x, z) = open_sea();
    let mut server = Server::new(1, None);
    server.rules.storms = storms;
    let a = join(&mut server, DVec3::new(x as f64, 0.0, z as f64));
    // Where in it the waves are highest in the minute it takes.
    let secs = server.weather_secs();
    let forced = (0..40).map(|i| Forced {
        kind: Weather::Hurricane,
        x: x as f64 + (i - 20) as f64 * 1000.0,
        z: z as f64,
        since: secs - 240.0,
    });
    let least = |f: &Forced| {
        let most = |t: i32| {
            let (x, z, secs) = (x as f64, z as f64, secs + 20.0 * t as f64);
            let look = brickstead_worldgen::weather::at(1, x, z, secs, Some(*f));
            Sea::at(1, x, z, look, true).most()
        };
        (0..4).map(most).fold(f64::MAX, f64::min)
    };
    let forced = forced.max_by(|a, b| least(a).total_cmp(&least(b)));
    server.forced = forced.map(|f| (f, u64::MAX));
    for _ in 0..5 {
        server.tick();
    }
    let reg = ShapeRegistry::builtin();
    let deck = (0..9).map(|i| {
        let at = I64Vec3::new(x + i % 3 * 80, SEA_LEVEL + 10, z + i / 3 * 80);
        piece(&reg, "brick_8x8", c::BROWN, Orientation::IDENTITY, at)
    });
    let k = server.lift_out(deck.collect(), None);
    let (id, body) = (server.constructs[k].id, server.constructs[k].body);
    let (mut sea, mut raft) = ((f64::MAX, f64::MIN), (f64::MAX, f64::MIN));
    let mut off = Vec::new();
    for t in 0..TICK_HZ * 60 {
        server.tick();
        drain(&a);
        assert!(server.constructs.iter().any(|c| c.id == id), "still whole");
        let (at, _) = server.physics.pose(body);
        assert!(at.is_finite());
        if t < TICK_HZ * 5 {
            continue;
        }
        let forced = server.forced.map(|f| f.0);
        let secs = server.weather_secs();
        let look = brickstead_worldgen::weather::at(1, at.x, at.z, secs, forced);
        let wild = storms == brickstead_common::rules::Storms::Damage;
        let top = SEA_LEVEL as f64 + Sea::at(1, at.x, at.z, look, wild).height(at.x, at.z, secs);
        sea = (sea.0.min(top), sea.1.max(top));
        raft = (raft.0.min(at.y), raft.1.max(at.y));
        off.push((at.y - top).abs());
    }
    let most = off.iter().copied().fold(0.0, f64::max);
    let mean = off.iter().sum::<f64>() / off.len() as f64;
    eprintln!("{storms:?}: sea {sea:?}, raft {raft:?}, off {most:.0}, {mean:.0} on the whole");
    (sea.1 - sea.0, raft.1 - raft.0, most, mean)
}

/// Where storms do damage, a raft on the open sea goes up and down with
/// waves many times as high. Their breaking crests roll it over and throw it
/// about, as those of the great oceans do by any rule (there it's up to 300
/// units off the surface), but it stays whole and comes back down on them.
#[test]
fn a_raft_is_thrown_about_but_not_away_by_a_damaging_hurricanes_waves() {
    use brickstead_common::rules::Storms;
    let (tame, _, off, _) = hurricane_at_sea(Storms::Push);
    assert!(tame < 80.0 && off < 10.0, "{tame} {off}");
    let (sea, raft, off, mean) = hurricane_at_sea(Storms::Damage);
    assert!(sea > 250.0 && raft > 0.6 * sea, "{sea} {raft}");
    assert!(off < 350.0 && mean < 80.0, "{off} {mean}");
}

/// Water let into a channel carries off what lies in its way, as a river does.
#[test]
fn a_plate_is_swept_along_by_water_let_out() {
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    let mut server = Server::new(1, None);
    let at = I64Vec3::new(0, 4000, -400);
    let _a = join(&mut server, at.as_dvec3() + DVec3::new(300.0, 200.0, 200.0));
    super::flowing::channel(&mut server, at, 4, 60);
    for _ in 0..TICK_HZ {
        server.tick();
    }
    let p = at + I64Vec3::new(60, 8, 10);
    let blue = piece(
        &server.reg,
        "plate_2x2",
        c::MEDIUM_BLUE,
        Orientation::IDENTITY,
        p,
    );
    let k = server.lift_out(vec![blue], None);
    let body = server.constructs[k].body;
    let (start, _) = server.physics.pose(body);
    for _ in 0..TICK_HZ * 4 {
        server.tick();
    }
    let (end, _) = server.physics.pose(body);
    eprintln!("from {start} to {end}");
    assert!(end.x - start.x > 60.0, "from {start} to {end}");
}
