//! Ducks, birds, fish and the small ones.

use super::*;

#[test]
fn ducklings_follow_their_mother_in_a_line() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Duck, 0, DVec3::ZERO, family);
    s.run(300);
    let (mut way, mut going, mut in_line) = (0.0, 0, 0);
    let mut was = s.of(g)[0].at;
    for _ in 0..30 * 180 {
        s.step();
        let all = s.of(g);
        way += all[0].at.distance(was);
        was = all[0].at;
        assert!(spread(&all) < 160.0, "{}", spread(&all));
        // (Afloat, all of them, unless they're ashore for a rest.)
        assert!(all.iter().all(|a| a.at.y >= -5.0), "none sinks");
        if all[0].speed > 18.0 {
            // Each a little way behind the one before.
            let young = &all[1..];
            let near = |w: &[&Animal]| w[0].at.distance(w[1].at) < 45.0;
            going += 1;
            in_line += (young.windows(2).filter(|w| w[1].young && w[0].young)).all(near) as u32;
        }
    }
    assert!(way > 500.0, "they went {way}");
    assert!(going > 200, "{going}");
    assert!(in_line * 10 > going * 8, "{in_line} of {going}");
}

#[test]
fn a_duck_family_flees_together_over_the_water() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Duck, 0, DVec3::new(350.0, 0.0, 0.0), family);
    s.run(300);
    // Straight at them, but not as fast as they can go.
    let start = middle(&s.of(g));
    s.feet = start + DVec3::new(330.0, 0.0, 0.0);
    for _ in 0..30 * 6 {
        s.feet += (start - s.feet).normalize_or_zero() * 50.0 / 30.0;
        s.step();
        let all = s.of(g);
        assert!(spread(&all) < 220.0, "{}", spread(&all));
    }
    let all = s.of(g);
    let (went, off) = (middle(&all).distance(start), middle(&all).distance(s.feet));
    assert!(went > 100.0 && off > 150.0, "went {went}, {off} off");
    assert!(all.iter().all(|a| a.at.y > -5.0));
}

#[test]
fn lone_ducks_pair_up_and_have_ducklings() {
    let mut s = Scene::new(lake(), DVec3::new(1800.0, 0.0, 0.0));
    let one = |v: u8| move |a: &[&Animal]| a.len() == 1 && a[0].variant == v;
    s.put(Species::Duck, 0, DVec3::new(-300.0, 0.0, 0.0), one(0));
    s.put(Species::Duck, 0, DVec3::new(300.0, 0.0, 0.0), one(1));
    s.run(30 * 60);
    assert_eq!(s.f.groups.len(), 1, "a pair");
    let g = *s.f.groups.keys().next().unwrap();
    assert_eq!(
        s.of(g).iter().map(|a| a.variant).collect::<Vec<_>>(),
        [0, 1]
    );
    s.run(30 * 120);
    assert!(family(&s.of(g)), "and their ducklings");
}

#[test]
fn fish_keep_in_a_shoal_and_in_the_water() {
    let mut s = Scene::new(lake(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Fish, 2, DVec3::ZERO, |a| a.len() >= 6);
    s.run(200);
    let mut together = 0;
    for _ in 0..3000 {
        s.step();
        let all = s.of(g);
        for a in &all {
            let spot = s.f.map.at(a.at).unwrap();
            assert!(
                spot.water
                    .is_some_and(|w| a.at.y < w && a.at.y > spot.ground)
            );
        }
        together += (spread(&all) < 160.0) as usize;
    }
    assert!(together > 2700, "{together}");
}

/// A tree at the origin (a trunk 20 wide, 60 high), and flowers about.
fn orchard() -> Map {
    let mut map = land(|x, z| {
        let trunk = (-10..10).contains(&x) && (-10..10).contains(&z);
        (if trunk { 60 } else { 0 }, None)
    });
    let slab = tile_of(DVec3::ZERO);
    let tile = map.tiles.get_mut(&slab).unwrap();
    tile.trunks.push((I64Vec3::ZERO, 60));
    tile.flowers = (0..12)
        .map(|i| I64Vec3::new(100 + 40 * (i % 4), 4, 100 + 60 * (i / 4)))
        .collect();
    map
}

#[test]
fn bees_go_from_flower_to_flower_and_home_at_night() {
    let mut s = Scene::new(orchard(), DVec3::new(900.0, 0.0, 0.0));
    let g = s.put(Species::Bee, 0, DVec3::new(60.0, 0.0, 60.0), |a| {
        a.len() >= 4
    });
    let home = s.f.groups[&g].home;
    let (mut at_flowers, mut at_home) = (0, 0);
    for _ in 0..30 * 90 {
        s.step();
        for a in s.of(g).iter().filter(|a| a.species == Species::Bee) {
            at_flowers += (a.act == Act::Forage) as u32;
            at_home += (a.act == Act::Hide) as u32;
        }
    }
    assert!(at_flowers > 100 && at_home > 100, "{at_flowers} {at_home}");
    s.now.day = 0.0;
    s.run(30 * 40);
    for a in s.of(g) {
        assert!(a.at.distance(home) < 8.0, "{:?} at {}", a.species, a.at);
    }
}

#[test]
fn a_frightened_squirrel_goes_up_its_tree_on_the_far_side() {
    let mut s = Scene::new(orchard(), DVec3::new(1500.0, 0.0, 0.0));
    let g = s.put(Species::Squirrel, 0, DVec3::new(80.0, 0.0, 30.0), |a| {
        a.len() == 1
    });
    s.run(100);
    s.feet = s.of(g)[0].at.with_y(0.0) + DVec3::new(130.0, 0.0, 0.0);
    s.run(200);
    let a = s.of(g)[0];
    assert_eq!(a.mode, Mode::Trunk, "at {}", a.at);
    assert!(a.at.y > 15.0);
    let between = a.at.with_y(0.0).normalize().dot(s.feet.normalize());
    assert!(between < 0.0, "the trunk's between them: {}", a.at);
}

/// Crows feed on the ground and look out from trees, posts and roofs; they
/// caw, and are up and away when somebody comes.
#[test]
fn crows_go_between_the_ground_and_the_heights() {
    let mut map = park();
    for (slab, t) in map.tiles.iter_mut() {
        // A lamp post.
        let p = I64Vec3::new(slab.1.x as i64 * 640 + 100, 90, slab.1.y as i64 * 640 + 100);
        t.roofed(slab.1, |x, z| {
            ((x, z) == (p.x, p.z)).then_some((0, 90, true))
        });
        t.lookouts.push(p + I64Vec3::new(5, 0, 5));
    }
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Crow, 0, DVec3::ZERO, |a| a.len() >= 3);
    let (mut low, mut high, mut caws, mut flights) = (0, 0, 0, 0);
    let mut flew = false;
    for _ in 0..30 * 300 {
        s.keep_up(g);
        s.step();
        let a = s.of(g)[0];
        low += (a.mode == Mode::Foot && a.at.y < 5.0) as usize;
        high += (a.mode == Mode::Foot && a.at.y > 60.0) as usize;
        caws += (a.act == Act::Bark) as usize;
        flights += (a.act == Act::Fly && !flew) as usize;
        flew = a.act == Act::Fly;
    }
    assert!(low > 1500 && high > 1500, "{low} {high}");
    assert!(caws > 45, "{caws}");
    assert!((5..60).contains(&flights), "{flights}");
    while s.of(g).iter().any(|a| a.at.y > 5.0 || a.mode != Mode::Foot) {
        s.keep_up(g);
        s.step();
    }
    let at = s.of(g)[0].at;
    s.feet = at + DVec3::X * 200.0;
    s.run(60);
    assert!(s.of(g).iter().all(|a| a.act == Act::Fly || a.at.y > 50.0));
}

/// The sea for x below 0, a beach that rises from it, and a jetty with posts
/// along it, out from (0, 200).
fn coast() -> Map {
    let mut map = land(|x, _| match x {
        ..-60 => (-90, Some(0)),
        -60..0 => (-20, Some(0)),
        _ => ((x / 60 * 4).min(60), None),
    });
    for (slab, t) in map.tiles.iter_mut() {
        t.roofed(slab.1, |x, z| {
            let jetty = (-600..0).contains(&x) && (200..240).contains(&z);
            jetty.then_some((30, 40, false))
        });
        let o = slab.1 * 640;
        for x in (-600..0).step_by(60) {
            let p = I64Vec3::new(x + 5, 40, 205);
            let inside = |v: i64, o: i32| (o as i64..o as i64 + 640).contains(&v);
            if inside(p.x, o.x) && inside(p.z, o.y) {
                t.lookouts.push(p);
            }
        }
    }
    map
}

/// Gulls keep to the shore, and do all that gulls do there; those standing
/// about have their beaks to the wind.
#[test]
fn gulls_live_by_the_sea() {
    use brickstead_worldgen::weather::WIND;
    let mut s = Scene::new(coast(), DVec3::new(600.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    let mut did: HashMap<&str, usize> = HashMap::new();
    let (mut stood, mut upwind) = (0, 0);
    let wind = DVec3::new(WIND.0, 0.0, WIND.1).normalize();
    for _ in 0..30 * 900 {
        s.step();
        let mood = s.f.groups[&g].mood;
        for a in s.of(g) {
            assert!(a.at.x < 1100.0 && a.at.length() < 4200.0, "{}", a.at);
            let what = match a.mode {
                Mode::Air if a.act == Act::Pounce => "dives",
                Mode::Air => "flies",
                _ if a.perched => "sits up on something",
                _ if a.afloat => "swims",
                _ if a.act == Act::Stamp => "treads for worms",
                _ if a.act == Act::Warn => "squabbles",
                _ => "is on the beach",
            };
            *did.entry(what).or_default() += 1;
            if a.perched {
                assert!(a.at.y > 30.0, "{} on a jetty over water", a.at);
            }
            if mood == Mood::Rest && a.mode == Mode::Foot && a.speed < 1.0 && now_settled(a, s.now)
            {
                stood += 1;
                upwind += (way::ahead(a.yaw).dot(wind) < -0.85) as usize;
            }
        }
    }
    println!("{did:?}, {upwind} of {stood} upwind");
    assert_eq!(did.len(), 7, "{did:?}");
    assert!(did["flies"] > 3000 && did["swims"] > 3000 && did["is on the beach"] > 3000);
    assert!(
        stood > 1000 && upwind * 10 > stood * 8,
        "{upwind} of {stood}"
    );
}

/// It's had time to turn since it landed.
fn now_settled(a: &Animal, now: Now) -> bool {
    a.act != Act::Idle || a.until > now.tick + 60
}

/// Someone running at them has them all in the air at once, screaming; at
/// night they sleep, up on something or by the water.
#[test]
fn gulls_go_up_together_and_sleep_at_night() {
    let mut s = Scene::new(coast(), DVec3::new(700.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    while !s
        .of(g)
        .iter()
        .all(|a| a.mode == Mode::Foot && a.speed < 1.0)
    {
        s.step();
    }
    let mid = middle(&s.of(g));
    let (mut screams, mut up) = (0, false);
    for k in 0..90 {
        s.feet = mid + DVec3::X * (600.0 - 10.0 * k as f64).max(60.0);
        s.step();
        screams += s.of(g).iter().any(|a| a.act == Act::Flee) as usize;
        up |= s.of(g).iter().all(|a| a.mode == Mode::Air);
    }
    assert!(up && screams > 20, "{screams}");
    s.feet = DVec3::new(1500.0, 40.0, 0.0);
    s.now.day = 0.95;
    s.run(30 * 150);
    let all = s.of(g);
    let asleep = all.iter().filter(|a| a.act == Act::Sleep).count();
    assert!(asleep * 2 > all.len(), "{asleep} of {}", all.len());
    assert!(all.iter().all(|a| a.mode == Mode::Foot));
}

/// Fed, they come after whoever did it, wherever they go; and nobody's
/// theirs for it.
#[test]
fn gulls_follow_whoever_feeds_them() {
    let mut s = Scene::new(coast(), DVec3::new(700.0, 40.0, 0.0));
    let g = s.put(Species::Gull, 0, DVec3::X * 40.0, |a| a.len() >= 4);
    let one = s.of(g)[0];
    let (id, at) = (one.id, one.at);
    s.feet = at + DVec3::X * 150.0;
    s.step();
    let said = s.f.greet(1, id, s.now).unwrap();
    assert!(said.contains("eats out of your hand"), "{said}");
    let mut near = 0;
    for k in 0..30 * 30 {
        s.feet += DVec3::Z * 1.5;
        s.step();
        near += (k > 150 && middle(&s.of(g)).distance(s.feet) < 350.0) as usize;
    }
    assert!(near > 600, "{near}");
    s.run(30 * 40);
    assert!(s.f.groups[&g].treat.is_none());
}

/// Up in a tree they stay up in it, tick by tick.
#[test]
fn birds_dont_fall_out_of_trees() {
    let mut map = meadow();
    for (slab, t) in map.tiles.iter_mut() {
        let p = I64Vec3::new(slab.1.x as i64 * 640 + 100, 90, slab.1.y as i64 * 640 + 100);
        t.roofed(slab.1, |x, z| {
            ((x - p.x).abs() < 40 && (z - p.z).abs() < 40).then_some((50, 90, false))
        });
        t.perches.push(p);
    }
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 1900.0));
    let g = s.put(Species::Songbird, 0, DVec3::ZERO, |_| true);
    let mut sat = 0;
    for _ in 0..30 * 120 {
        s.keep_up(g);
        let was: Vec<_> = s.of(g).iter().map(|a| (a.mode, a.at)).collect();
        s.step();
        for (a, was) in s.of(g).iter().zip(was) {
            if was.0 == Mode::Foot && a.mode == Mode::Foot {
                assert!((a.at.y - was.1.y).abs() < 15.0, "{} from {}", a.at, was.1);
                sat += (a.at.y > 80.0) as usize;
            }
        }
    }
    assert!(sat > 1000, "{sat}");
}
