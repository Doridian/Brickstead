//! Their bodies and what they go round, along and through.

use super::*;

/// Rough ground: hills in steps of a brick, boulders, walls with gaps in
/// them, and a pen.
fn rough() -> Map {
    land(|x, z| {
        let (cx, cz) = (x.div_euclid(10), z.div_euclid(10));
        // Low hills, a brick a step.
        let wave = |v: i64, long: f64| (v as f64 / long).sin();
        let hill = 30.0 * wave(x, 170.0) * wave(z, 130.0) + 22.0 * wave(x + z, 90.0);
        let mut y = (hill.max(0.0) / 12.0).floor() as i64 * 12;
        // Boulders and trunks, two or three studs wide.
        let (bx, bz) = (cx.div_euclid(17), cz.div_euclid(17));
        let lot = (bx * 7349 + bz * 9151).rem_euclid(97);
        let (ox, oz) = (lot % 13, lot * 5 % 13);
        let own = (cx.rem_euclid(17) - ox, cz.rem_euclid(17) - oz);
        if (0..2 + lot % 2).contains(&own.0) && (0..2 + lot % 2).contains(&own.1) {
            y += 36 + lot;
        }
        // Long walls, a stud thick, with a gap four studs wide every so
        // often.
        if cz.rem_euclid(48) == 0 && cx.rem_euclid(30) > 3 {
            y += 60;
        }
        (y, None)
    })
}

/// How deep in the land the worst of `a` is, as it's drawn: what of the
/// ground under it is higher than its belly there.
fn sunk(map: &Map, a: &Animal) -> f64 {
    let b = a.species.body(a.act, a.young).unwrap();
    let (dir, side) = (
        way::ahead(a.yaw),
        way::ahead(a.yaw - std::f64::consts::FRAC_PI_2),
    );
    let mut worst = 0.0f64;
    let mut s = 3.0 - b.rump;
    while s <= b.nose - 3.0 {
        let wide = if s > 1.3 * b.legs { b.brow } else { b.half };
        for w in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            // (It's rounder than that: a corner of it doesn't count.)
            let p = a.at + dir * s + side * w * (wide - 3.0);
            let own = a.at.y + s * a.lean.tan() + b.belly;
            worst = worst.max(map.at(p).map_or(0.0, |g| g.ground - own));
        }
        s += 3.0;
    }
    worst
}

/// Big animals going about among walls, boulders and hills stay out of
/// them, nose, flanks and rump, but for a stud or so underfoot. And they
/// do get about.
#[test]
fn big_animals_stay_out_of_walls_as_they_are_drawn() {
    // (Without room for their bodies it was 200 to 370 in 1000.)
    let kinds = [Species::Bear, Species::Lion, Species::Deer, Species::Wolf];
    let runs = kinds
        .iter()
        .flat_map(|k| (1..=3).map(move |seed| (*k, seed)));
    for (species, seed) in runs {
        let mut s = Scene::new(rough(), DVec3::new(0.0, 0.0, 2300.0));
        s.f.rng = Rng::new(seed);
        s.now.day = if species.nocturnal() { 0.0 } else { 0.5 };
        let g = s.put(species, 0, DVec3::new(200.0, 0.0, 200.0), |a| !a.is_empty());
        let (mut all, mut deep, mut worst) = (0, 0, 0.0f64);
        let mut been = std::collections::HashSet::new();
        for _ in 0..30 * 300 {
            s.keep_up(g);
            s.step();
            for a in s.of(g) {
                let d = sunk(&s.f.map, a);
                all += 1;
                deep += (d > 13.0) as usize;
                worst = worst.max(d);
                been.insert((a.at / 200.0).floor().as_ivec3().with_y(0));
            }
        }
        let part = 1000.0 * deep as f64 / all as f64;
        println!(
            "{species:?}: {part:.1}, at worst {worst:.0}, {} places",
            been.len()
        );
        assert!(part < 20.0, "{species:?}: {part:.1}, at worst {worst:.0}");
        assert!(been.len() > 7, "{species:?} got to {} places", been.len());
    }
}

/// Up steps as steep as a roof, along the top and down again, their backs go
/// with the ground, smoothly; and one plate hardly shows.
#[test]
fn they_lean_with_the_slope_they_are_on() {
    // A brick up every two studs, from z = 0 to -400; down from -700.
    let stairs = |z: i64| ((-z).clamp(0, 400) - (-z - 700).clamp(0, 400)).div_euclid(20) * 12;
    for species in [Species::Bear, Species::Deer, Species::Fox, Species::Rabbit] {
        let mut a = one(land(|_, z| (stairs(z), None)), species, DVec3::Z * 60.0);
        let (mut up, mut top, mut down) = (Vec::new(), Vec::new(), Vec::new());
        for tick in 0..30 * 60 {
            let s = &mut a.0;
            let b = &mut s.f.animals[a.1];
            (b.aim, b.pace) = (Some(DVec3::Z * -1300.0), species.traits().walk);
            let was = b.lean;
            b.advance(&s.f.map, 1.0 / 30.0, tick);
            assert!((b.lean - was).abs() < 0.22, "{species:?} jerks");
            match -b.at.z as i64 {
                60..340 => up.push(b.lean),
                450..650 => top.push(b.lean),
                760..1040 => down.push(b.lean),
                1200.. => break,
                _ => {}
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let (up, top, down) = (mean(&up), mean(&top), mean(&down));
        println!("{species:?} leans {up:.2}, {top:.2}, {down:.2}");
        // (12 in 20 is 0.54.)
        assert!((0.4..0.7).contains(&up), "{species:?} {up}");
        assert!(top.abs() < 0.02, "{species:?} {top}");
        assert!((-0.7..-0.4).contains(&down), "{species:?} {down}");
        let mut a = one(
            land(|_, z| ((z < 0) as i64 * 4, None)),
            species,
            DVec3::Z * 60.0,
        );
        for tick in 0..30 * 6 {
            let s = &mut a.0;
            let b = &mut s.f.animals[a.1];
            (b.aim, b.pace) = (Some(DVec3::Z * -900.0), species.traits().walk);
            b.advance(&s.f.map, 1.0 / 30.0, tick);
            assert!(b.lean.abs() < 0.45, "{species:?} {}", b.lean);
        }
    }
}

/// Only one of `species`, at `from`, facing -Z; and which animal it is.
fn one(map: Map, species: Species, from: DVec3) -> (Scene, usize) {
    let mut s = Scene::new(map, DVec3::new(0.0, 0.0, 2300.0));
    let g = s.put(species, 0, from, |a| !a.is_empty());
    let id = s.of(g)[0].id;
    s.f.remove(|a| a.id != id);
    let i = s.f.slots[&id];
    let a = &mut s.f.animals[i];
    (a.at, a.yaw, a.course) = (from, 0.0, 0.0);
    (s, i)
}

/// One bear or lion, sent through `map` from `from` to `to`: how long it
/// took (seconds), and how deep it was in anything.
fn sent(map: Map, species: Species, from: DVec3, to: DVec3) -> Option<(f64, f64)> {
    let (mut s, i) = one(map, species, from);
    let id = s.f.animals[i].id;
    let mut worst = 0.0f64;
    for tick in 0..30 * 60 {
        let a = &mut s.f.animals[i];
        if a.at.distance(to) < 45.0 {
            return Some((tick as f64 / 30.0, worst));
        }
        if a.way.is_empty() && a.stuck > 36 {
            let (m, wide) = (medium(species), body::width(&a.body().unwrap()));
            a.stuck = 0;
            s.f.finder.ask(id, m, wide, a.at, to);
        }
        (a.aim, a.pace) = (Some(to), species.traits().walk);
        if let Some((_, way)) = s.f.finder.step(&s.f.map) {
            s.f.animals[i].way = way;
        }
        let a = &mut s.f.animals[i];
        a.advance(&s.f.map, 1.0 / 30.0, tick);
        worst = worst.max(sunk(&s.f.map, a));
    }
    None
}

/// Narrow is all right, if it's as wide as they are.
#[test]
fn big_animals_go_through_gaps_and_lanes_they_fit() {
    for species in [Species::Bear, Species::Lion] {
        for (name, wall) in [
            // A gap four studs wide in a wall, off to the side; a lane of
            // that width, 200 long; and a dead end to back out of.
            (
                "gap",
                (|x, z| (-10..0).contains(&z) && !(60..100).contains(&x)) as fn(i64, i64) -> bool,
            ),
            ("lane", |x, z| {
                (-200..0).contains(&z) && !(-20..20).contains(&x)
            }),
            ("dead end", |x, z| {
                (20..30).contains(&x.abs()) && (-30..150).contains(&z)
                    || (-40..-30).contains(&z) && x.abs() < 30
            }),
        ] {
            let map = land(|x, z| (if wall(x, z) { 72 } else { 0 }, None));
            let (from, to) = (DVec3::new(0.0, 0.0, 60.0), DVec3::new(0.0, 0.0, -300.0));
            let took = sent(map, species, from, to);
            println!("{species:?}, {name}: {took:?}");
            let (_, worst) = took.unwrap_or_else(|| panic!("{species:?} is stuck: {name}"));
            assert!(
                name == "dead end" || worst < 13.0,
                "{species:?}, {name}: {worst}"
            );
        }
    }
}
