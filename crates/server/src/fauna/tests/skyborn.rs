//! Those of the islands in the sky.

use super::*;

/// Round land, `r` across from its middle, and nothing round it: with a pool
/// in the middle and flowers all over.
fn island(r: i64) -> Map {
    let mut map = land(|x, z| match x * x + z * z {
        d if d > r * r => (crate::ground::NONE as i64, None),
        d if d < 60 * 60 => (0, Some(12)),
        _ => (0, None),
    });
    for (s, t) in map.tiles.iter_mut() {
        for k in 0..16 {
            let at = I64Vec3::new(
                s.1.x as i64 * 640 + 80 + 160 * (k % 4),
                14,
                s.1.y as i64 * 640 + 80 + 160 * (k / 4),
            );
            if (100 * 100..r * r).contains(&(at.x * at.x + at.z * at.z)) {
                t.flowers.push(at);
            }
        }
    }
    map
}

fn herd(a: &[&Animal]) -> bool {
    a.len() >= 3 && a.iter().any(|a| a.young)
}

/// Whatever they do for five minutes, and with somebody running after them,
/// there's land under them.
#[test]
fn unicorns_dont_leave_their_island() {
    let mut s = Scene::new(island(700), DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Unicorn, 0, DVec3::X * 200.0, herd);
    for t in 0..30 * 300 {
        s.step();
        // From the second minute on they're run after.
        if t > 1800 {
            let to = s.of(g)[0].at;
            s.feet += (to - s.feet).with_y(0.0).clamp_length_max(9.0);
        }
        for a in s.of(g) {
            let spot = s.f.map.at(a.at);
            assert!(spot.is_some(), "{} is off it, at {}", a.id, a.at);
            assert!(a.at.y.abs() < 14.0, "{}", a.at);
        }
    }
}

/// They're gone long before anyone in a hurry gets to them, but come over to
/// one who stands still.
#[test]
fn unicorns_come_to_the_patient() {
    let mut s = Scene::new(island(2000), DVec3::new(1100.0, 0.0, 0.0));
    let g = s.put(Species::Unicorn, 0, DVec3::ZERO.with_x(200.0), herd);
    // (Standing there.)
    let nearest = |s: &Scene| {
        let far = s.of(g).into_iter().map(|a| a.at.distance(s.feet));
        far.fold(f64::MAX, f64::min)
    };
    let came = (0..30 * 120).any(|_| {
        s.step();
        nearest(&s) < 120.0
    });
    assert!(came, "{} off", nearest(&s));
    for a in s.of(g) {
        assert!(a.at.distance(s.feet) > 40.0, "they stand on them");
    }
    // One who runs at them sees them go.
    let start = s.feet;
    for _ in 0..30 * 6 {
        let to = s.of(g)[0].at;
        s.feet += (to - s.feet).with_y(0.0).clamp_length_max(8.0);
        s.step();
    }
    assert!(s.feet.distance(start) > 100.0);
    s.run(30 * 4);
    let far: Vec<f64> = (s.of(g).iter()).map(|a| a.at.distance(s.feet)).collect();
    let mean = far.iter().sum::<f64>() / far.len() as f64;
    assert!(mean > 250.0, "{far:?} off");
}

#[test]
fn fairies_look_at_who_stands_still_and_leave_who_runs() {
    let mut s = Scene::new(island(2000), DVec3::new(600.0, 0.0, 0.0));
    let g = s.put(Species::Fairy, 0, DVec3::X * 300.0, |a| a.len() >= 3);
    let face = |s: &Scene| s.feet + DVec3::Y * EYE;
    let near = |s: &Scene, r: f64| {
        let all = s.of(g);
        all.iter().filter(|a| a.at.distance(face(s)) < r).count()
    };
    let came = (0..30 * 60).any(|_| {
        s.step();
        near(&s, 110.0) >= 2
    });
    assert!(came);
    // They keep out of their face.
    let mut close = 0;
    for _ in 0..30 * 10 {
        s.step();
        close += (near(&s, 25.0) > 0) as usize;
    }
    assert!(close < 60, "{close} of 300");
    for _ in 0..45 {
        s.feet += DVec3::X * 9.0;
        s.step();
    }
    assert_ne!(s.f.groups[&g].mood, Mood::Visit);
}

/// At dusk they go round in a ring, off the ground; after midnight each
/// sleeps in a flower.
#[test]
fn fairies_dance_at_dusk_and_sleep_in_flowers() {
    let mut s = Scene::new(island(2000), DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Fairy, 0, DVec3::X * 300.0, |a| a.len() >= 4);
    s.now.day = 0.8;
    let mut rings = 0;
    for _ in 0..30 * 120 {
        s.step();
        let (all, group) = (s.of(g), &s.f.groups[&g]);
        let round = all.iter().all(|a| {
            let off = a.at - group.goal;
            (12.0..90.0).contains(&off.with_y(0.0).length()) && (10.0..160.0).contains(&off.y)
        });
        rings += (group.mood == Mood::Play && round) as usize;
    }
    assert!(rings > 300, "{rings} of 3600");
    s.now.day = 0.1;
    s.run(30 * 60);
    for a in s.of(g) {
        assert_eq!(a.act, Act::Sleep);
        let tiles = s.f.map.tiles.values();
        let mut flowers = tiles.flat_map(|t| t.flowers.iter());
        assert!(
            flowers.any(|f| f.as_dvec3().distance(a.at) < 8.0),
            "{}",
            a.at
        );
    }
}

#[test]
fn moths_fly_by_night() {
    let mut s = Scene::new(island(2000), DVec3::new(0.0, 0.0, 1000.0));
    let g = s.put(Species::Moth, 0, DVec3::X * 300.0, |a| a.len() >= 3);
    let mut flying = |day: f64| {
        s.now.day = day;
        // (They take their time to settle.)
        s.run(30 * 40);
        let mut n = 0;
        for _ in 0..600 {
            s.step();
            n += s.of(g).iter().filter(|a| a.act == Act::Fly).count();
        }
        n as f64 / 600.0 / s.of(g).len() as f64
    };
    let (night, day) = (flying(0.9), flying(NOON));
    assert!(night > 0.3 && day < 0.05, "{night} {day}");
}

/// On the real islands each kind has its own, and none but those that fly
/// or have land under them.
#[test]
fn islands_have_animals_of_their_own() {
    let mut server = crate::Server::new(55, None);
    let isles = brickstead_worldgen::realms::isles_round(55, (0.0, 0.0), 20_000.0);
    let large = isles.into_iter().find(|i| i.2 > 900.0);
    let (_, feet, _) = large.expect("a large island");
    server.work_ahead();
    server.fauna.on = true;
    server.set_day(0.45);
    let end = server.connect();
    let hello = brickstead_common::protocol::ClientMsg::Hello {
        gen_version: brickstead_worldgen::GEN_VERSION,
        player: ME,
    };
    end.send(hello).unwrap();
    let at = brickstead_common::protocol::ClientMsg::Position(feet + DVec3::Y * 50.0);
    end.send(at).unwrap();
    let mut n = 0;
    let begun = std::time::Instant::now();
    while n < 30 * 60 && begun.elapsed().as_secs() < 100 {
        server.tick();
        n += (server.fauna.map.tiles.len() >= 40) as usize;
        std::thread::sleep(std::time::Duration::from_millis(1));
        while let Ok(Some(_)) = end.try_recv() {}
    }
    let all = &server.fauna.animals;
    assert!(!all.is_empty());
    for a in all {
        use Species::*;
        let kind = a.species;
        assert!(
            matches!(
                kind,
                Unicorn | Fairy | Moth | Butterfly | Songbird | Rabbit | Squirrel
            ),
            "{kind:?}"
        );
        let there = server.fauna.map.at(a.at).is_some();
        assert!(there || !matches!(kind, Unicorn | Rabbit), "{kind:?} off");
    }
}
