use super::*;
use crate::realms::tests::{held_in, wg};

/// Places strewn over the middle of the world.
fn strewn(n: i64) -> impl Iterator<Item = (i64, i64)> {
    (0..n).map(|k| {
        let h = hash2(9, k, 0);
        let at = |h: u64| (h % 40_000) as i64 - 20_000;
        (at(h), at(h >> 24))
    })
}

#[test]
fn the_depths_burn() {
    let mut kinds = std::collections::HashSet::new();
    let (mut sea, mut land) = (0, 0);
    for (x, z) in strewn(4000) {
        let r = hell_ground(55, x, z);
        kinds.insert(format!("{:?}", r.kind));
        if r.sea() { sea += 1 } else { land += 1 }
    }
    assert_eq!(kinds.len(), 4, "{kinds:?}");
    assert!(sea * 5 > land && land * 3 > sea, "{sea} of lava to {land}");
}

/// There's rock over all of the open land, but for the few ways in; its
/// underside is no ceiling but land of its own.
#[test]
fn a_roof_closes_over_the_depths() {
    for seed in [55, 7] {
        let (mut open, mut caves, mut low, mut high) = (0, 0, i64::MAX, 0);
        const COUNT: i64 = 8000;
        for (x, z) in strewn(COUNT) {
            let r = hell_ground(seed, x, z);
            let up = [r.deep, r.lid, r.land, r.roof, r.loft, r.vault, r.crust];
            assert!(up.is_sorted() && r.deep >= ABYSS, "{r:?}");
            assert_eq!(r.crust, HELL_TOP, "{r:?}");
            open += (r.vault == r.crust) as i64;
            caves += (r.loft < r.vault) as i64;
            if r.land < r.roof {
                low = low.min(r.roof - r.land);
                high = high.max(r.roof - r.land);
            }
        }
        assert!(open * 50 < COUNT, "seed {seed}: {open} of {COUNT} open");
        assert!(
            caves * 6 > COUNT,
            "seed {seed}: {caves} in the roof's caves"
        );
        assert!(low < 700 && high > 2500, "seed {seed}: {low} to {high}");
    }
}

/// Wherever somebody comes down there's a way in, not far off, that's
/// open all the way to dry land.
#[test]
fn there_are_ways_in() {
    for (x, z) in strewn(200) {
        let p = DVec2::new(x as f64, z as f64);
        let shafts = grid(p, p, Round::WAYS, Round::WAYS);
        let near = shafts
            .map(|(x, z)| Round::shaft(55, x, z))
            .min_by(|a, b| a.at.distance(p).total_cmp(&b.at.distance(p)))
            .unwrap();
        assert!(near.at.distance(p) < 1.2 * Round::WAYS);
        let r = hell_ground(55, near.at.x as i64, near.at.y as i64);
        assert!(r.roof == r.crust && !r.sea(), "{near:?}: {r:?}");
    }
}

#[test]
fn the_lower_caves_are_mostly_flooded() {
    for seed in [55, 7] {
        let (mut open, mut wet) = (0, 0);
        const COUNT: i64 = 8000;
        for (x, z) in strewn(COUNT) {
            let r = hell_ground(seed, x, z);
            open += (r.deep < r.lid) as i64;
            wet += r.flooded() as i64;
            // The sea over them has a bed that holds it.
            assert!(!r.sea() || r.land - r.lid > 60 || r.lid == r.deep, "{r:?}");
        }
        assert!(open * 2 > COUNT, "seed {seed}: {open} of {COUNT}");
        assert!(
            wet * 4 > open * 3 && wet < open,
            "seed {seed}: {wet} of {open}"
        );
    }
}

/// In places the open land breaks through into the caves under it and
/// over it, some at once.
#[test]
fn the_land_breaks_through_both_ways() {
    let (mut down, mut both, mut up) = (0, 0, 0);
    for (gx, gz) in (-6..6).flat_map(|z| (-6..6).map(move |x| (x, z))) {
        if let Some(d) = Round::dome(55, gx, gz) {
            let r = hell_ground(55, d.at.x as i64, d.at.y as i64);
            assert!(r.roof == r.loft && r.roof as f64 > LAVA_LEVEL as f64 + LOFTS - 300.0);
            up += 1;
        }
        let Some(rift) = Rift::planned(55, gx, gz) else {
            continue;
        };
        let p = rift.points[Rift::POINTS / 2];
        let r = hell_ground(55, p.x as i64, p.y as i64);
        assert!(r.lid == r.land && r.deep < LAVA_LEVEL - 700, "{r:?}");
        down += 1;
        both += (r.roof == r.loft && r.vault - r.deep > 3500) as i32;
    }
    assert!(down > 30 && both > 10 && up > 30, "{down} {both} {up}");
}

/// Lava falls out of rock into lava, and nothing's in its way.
#[test]
fn lava_falls_from_the_roof_into_lava() {
    let (reg, wg) = wg();
    let near = Near::new(wg.seed, (-15_000, 15_000), (-15_000, 15_000));
    let mut into = [0; 3];
    for f in &near.falls {
        into[f.high as usize + (f.high && f.low) as usize] += 1;
        for k in 0..60 {
            let p = (f.at + way(k, 3) * pick(k, 4, 0.0, 2.0 * f.wide)).trunc();
            let r = rock_at(wg.seed, p.x as i64, p.y as i64, 0, &near);
            let Some((lo, hi)) = r.fall else {
                assert!(k > 0 || f.off(p) >= 1.0, "nothing falls: {f:?} {r:?}");
                continue;
            };
            assert_eq!(hi, if f.high { r.roof } else { r.lid });
            if f.low {
                assert!(r.flooded() && lo == UNDER_LEVEL, "{f:?} {r:?}");
                assert!(!f.high || r.lid == r.land, "{f:?} {r:?}");
            } else {
                assert!(r.sea() && lo == LAVA_LEVEL, "{f:?} {r:?}");
            }
        }
    }
    assert!(into[0] > 5 && into[1] > 30 && into[2] > 3, "{into:?}");
    // As built: lava all the way.
    let f = near.falls.iter().find(|f| f.high && !f.low).unwrap();
    let stud = |v: f64| (v as i64).div_euclid(STUD) * STUD + STUD / 2;
    let (x, z) = (stud(f.at.x), stud(f.at.y));
    let r = rock_at(wg.seed, x, z, 0, &near);
    let (lo, hi) = r.fall.unwrap();
    for y in (lo + 6..hi - 6).step_by(60) {
        let p = I64Vec3::new(x, y, z);
        let pos = SectionPos::containing(p);
        let mut w = brickstead_common::world::World::new();
        w.insert_section(pos, wg.generate(&reg, pos));
        assert_eq!(w.fluid_at(p.as_dvec3()), Some(Fluid::Lava), "{p}");
    }
}

/// The lava in a rift, and that of the sea, has nowhere to run.
#[test]
fn the_depths_hold_their_lava() {
    let (reg, wg) = wg();
    let rifts: Vec<Rift> = (0..36)
        .filter_map(|k| Rift::planned(wg.seed, k % 6, k / 6))
        .collect();
    // (What's falling runs down, not out.)
    let still = |p: &I64Vec3| {
        let o = SectionPos::containing(*p).origin();
        let near = |v: i64| (v, v + SIZE);
        Near::new(wg.seed, near(o.x), near(o.z)).falls.is_empty()
    };
    let check = |from: &mut dyn Iterator<Item = I64Vec3>| {
        let n: usize = (from.filter(still).take(5))
            .map(|p| held_in(&reg, &wg, SectionPos::containing(p), Fluid::Lava))
            .sum();
        assert!(n > 1000, "{n}");
    };
    check(&mut rifts.iter().map(|r| {
        let p = r.points[2];
        I64Vec3::new(p.x as i64, UNDER_LEVEL - 10, p.y as i64)
    }));
    let sea = |x, z| hell_ground(wg.seed, x, z).sea();
    check(
        &mut strewn(3000)
            .filter(|&(x, z)| sea(x, z) && !sea(x + 300, z))
            .map(|(x, z)| I64Vec3::new(x, LAVA_LEVEL - 10, z)),
    );
}

/// All its rock holds together: no piece of it hangs in the air by
/// itself, whatever holes there are round it.
#[test]
fn no_rock_floats_in_the_depths() {
    const STEP: i64 = 20;
    const SIDE: i64 = 330;
    for (seed, x, z) in [(55, 0, 0), (55, -9000, 4000), (7, 3000, -8000)] {
        let near = Near::new(seed, (x, x + SIDE * STEP), (z, z + SIDE * STEP));
        assert!(!near.rifts.is_empty() || !near.domes.is_empty());
        let rocks: Vec<Vec<(i64, i64)>> = (0..SIDE * SIDE)
            .map(|k| {
                let r = rock_at(seed, x + k % SIDE * STEP, z + k / SIDE * STEP, 0, &near);
                let all = [
                    (ABYSS, r.deep),
                    (r.lid, r.land),
                    (r.roof, r.loft),
                    (r.vault, r.crust),
                ];
                let mut out: Vec<(i64, i64)> = Vec::new();
                for (lo, hi) in all.into_iter().filter(|s| s.0 < s.1) {
                    match out.last_mut() {
                        Some(l) if l.1 >= lo => l.1 = hi,
                        _ => out.push((lo, hi)),
                    }
                }
                out
            })
            .collect();
        // What can be got to from the bottom of a corner, through rock.
        let mut held: Vec<Vec<bool>> = rocks.iter().map(|r| vec![false; r.len()]).collect();
        held[0][0] = true;
        let mut next = vec![(0i64, 0usize)];
        while let Some((k, i)) = next.pop() {
            let (lo, hi) = rocks[k as usize][i];
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (a, b) = (k % SIDE + dx, k / SIDE + dz);
                if !(0..SIDE).contains(&a) || !(0..SIDE).contains(&b) {
                    continue;
                }
                let o = b * SIDE + a;
                for (j, r) in rocks[o as usize].iter().enumerate() {
                    if r.0 < hi && r.1 > lo && !held[o as usize][j] {
                        held[o as usize][j] = true;
                        next.push((o, j));
                    }
                }
            }
        }
        for (k, h) in held.iter().enumerate() {
            let (i, j) = (k as i64 % SIDE, k as i64 / SIDE);
            // (What's by the edge may be held from past it.)
            if i.min(j) < 12 || i.max(j) >= SIDE - 12 {
                continue;
            }
            assert!(
                h.iter().all(|&h| h),
                "seed {seed}: {:?} floats at {}, {}",
                rocks[k],
                x + i * STEP,
                z + j * STEP
            );
        }
    }
}

/// The ground of the depths is in patches, not specks: hardly a stud
/// differs in colour from all those round it. And lava has its bank.
#[test]
fn the_depths_arent_speckled() {
    for seed in [55, 7] {
        let at = |x: i64, z: i64| {
            let r = hell_ground(seed, 10 * x + 5, 10 * z + 5);
            (r.sea(), r.top)
        };
        let (mut specks, mut bare) = (0, 0);
        const COUNT: i64 = 20_000;
        for k in 0..COUNT {
            let h = hash2(9, k, 0);
            let (x, z) = ((h % 6000) as i64 - 3000, (h >> 20) as i64 % 6000 - 3000);
            let (lava, top) = at(x, z);
            let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(i, j)| at(x + i, z + j));
            specks += beside.iter().all(|b| *b != (lava, top)) as i64;
            // Right by the lava there's nothing but what it's burnt.
            let shore = !lava && beside.iter().any(|b| b.0);
            bare += (shore && matches!(top, colour::ASH | colour::DARK_RED)) as i64;
        }
        assert!(specks * 250 < COUNT, "seed {seed}: {specks} specks");
        assert!(bare * 2000 < COUNT, "seed {seed}: {bare} bare");
    }
}

/// One kind of ground gives way to another by way of what's between:
/// ash and crimson ground never meet.
#[test]
fn burnt_ground_blends() {
    let mut between = 0;
    for z in (-20_000..20_000).step_by(410) {
        let near = Near::new(55, (-20_000, 20_000), (z, z + 1));
        let tops = (-2000..2000).map(|x| rock_at(55, 10 * x, z, 40, &near).top);
        let tops: Vec<Colour> = tops.collect();
        for w in tops.windows(2) {
            let pair = |a, b| w == [a, b] || w == [b, a];
            assert!(!pair(colour::ASH, colour::DARK_RED));
            assert!(!pair(colour::ASH, colour::OBSIDIAN));
            between += pair(colour::ASH, colour::SCORCHED) as usize;
        }
    }
    assert!(between > 20, "{between}");
}

/// From far off the depths are the same: the land and the roof as high,
/// broken through in the same places, and mostly of the same colours.
#[test]
fn far_depths_match() {
    for cell in [20, 40, 80, 160] {
        let (mut same, mut n, mut off, mut holes) = (0, 0, 0, 0);
        for (x, z) in strewn(3000) {
            let near = Near::new(55, (x, x + 1), (z, z + 1));
            let a = rock_at(55, x, z, 0, &near);
            let b = rock_at(55, x, z, cell, &near);
            n += 1;
            same += (a.top == b.top) as i32;
            off += ((a.land - b.land).abs() > 130 || (a.roof - b.roof).abs() > 260) as i32;
            let open = |r: &Rock| (r.lid == r.land, r.roof == r.loft, r.vault == r.crust);
            holes += (open(&a) != open(&b)) as i32;
        }
        assert!(same * 10 > n * 7, "cell {cell}: {same} of {n}");
        assert!(off * 25 < n, "cell {cell}: {off} of {n} aren't as high");
        assert!(holes * 50 < n, "cell {cell}: {holes} of {n} aren't as open");
    }
}

/// Whoever falls into a way in comes down on shelf after shelf, and there's
/// room past each of them for somebody to get through.
#[test]
fn ways_in_have_shelves_to_land_on() {
    const STEP: i64 = 20;
    const SIDE: i64 = 32;
    // As wide and as tall as a person, in steps.
    const TALL: i64 = 4;
    const WIDE: i64 = 2;
    let (mut falls, mut shut, mut ways) = (Vec::new(), 0, 0);
    for (seed, gx, gz) in (0..24).map(|k| ([55, 7][k as usize % 2], k % 5 - 2, k / 5 - 2)) {
        let (at, _) = way_in(seed, gx, gz);
        let (top, bottom) = (HELL_TOP - 100, LAVA_LEVEL + ROOF as i64 + 200);
        let levels = (top - bottom) / STEP;
        let corner = at.as_i64vec2() - STEP * SIDE / 2;
        // Every section that's in it, for its shelves.
        let shelves: Vec<_> = (corner.y.div_euclid(SIZE)
            ..=(corner.y + STEP * SIDE).div_euclid(SIZE))
            .flat_map(|z| {
                (corner.x.div_euclid(SIZE)..=(corner.x + STEP * SIDE).div_euclid(SIZE))
                    .map(move |x| (x, z))
            })
            .flat_map(|(x, z)| {
                (bottom.div_euclid(SIZE)..=top.div_euclid(SIZE)).map(move |y| {
                    (
                        (x, z),
                        shaft::Shelves::near(seed, I64Vec3::new(x, y, z) * SIZE),
                    )
                })
            })
            .collect();
        let mut open = vec![false; (SIDE * SIDE * levels) as usize];
        let index = |i: i64, j: i64, k: i64| (k * SIDE * SIDE + j * SIDE + i) as usize;
        for (i, j) in (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)) {
            let p = corner + STEP * glam::I64Vec2::new(i, j);
            if hell_ground(seed, p.x, p.y).edge >= 0.0 {
                continue;
            }
            let own = (p.x.div_euclid(SIZE), p.y.div_euclid(SIZE));
            let rock: Vec<_> = (shelves.iter().filter(|s| s.0 == own))
                .flat_map(|s| s.1.over(p.as_dvec2()))
                .collect();
            let mut fell = 0;
            for k in (0..levels).rev() {
                let y = bottom + k * STEP;
                let free = !rock.iter().any(|r| r.0 < y + STEP && r.1 > y);
                open[index(i, j, k)] = free;
                if free {
                    fell += STEP;
                } else if fell > 0 {
                    falls.push(fell);
                    fell = 0;
                }
            }
            falls.push(fell);
        }
        // Down from the top, through wherever there's room.
        let room = |i: i64, j: i64, k: i64| {
            (0..WIDE).all(|a| {
                (0..WIDE)
                    .all(|b| (0..TALL).all(|c| k + c >= levels || open[index(i + a, j + b, k + c)]))
            })
        };
        let mut seen = vec![false; open.len()];
        let mut next: Vec<_> = (0..(SIDE - WIDE) * (SIDE - WIDE))
            .map(|n| (n % (SIDE - WIDE), n / (SIDE - WIDE), levels - TALL))
            .filter(|&(i, j, k)| room(i, j, k))
            .collect();
        let mut through = false;
        while let Some((i, j, k)) = next.pop() {
            if std::mem::replace(&mut seen[index(i, j, k)], true) {
                continue;
            }
            through |= k == 0;
            for (a, b, c) in [
                (1, 0, 0),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let (i, j, k) = (i + a, j + b, k + c);
                let within = (0..SIDE - WIDE).contains(&i)
                    && (0..SIDE - WIDE).contains(&j)
                    && (0..=levels - TALL).contains(&k);
                if within && room(i, j, k) {
                    next.push((i, j, k));
                }
            }
        }
        ways += 1;
        shut += !through as i32;
    }
    falls.sort();
    let of = |k: usize| falls[falls.len() * k / 100];
    let worst = falls[falls.len() - 1];
    println!(
        "falls: median {}, 90% {}, 99% {}, worst {worst}; {shut} of {ways} shut %",
        of(50),
        of(90),
        of(99)
    );
    assert_eq!(shut, 0);
    assert!(of(90) < 900 && worst < 2000);
}

/// No chimney comes down on a ruined city's houses, streets or iron, all of
/// which stands clear of the roof; and over that is the deep, as anywhere.
#[test]
fn ways_in_keep_clear_of_ruined_cities() {
    let (reg, wg) = wg();
    let seed = wg.seed;
    let (mut shafts, mut pieces) = (0, 0);
    let half = Round::WAYS / 2.0;
    for k in 0..12 {
        let from = (k as f64 * 9000.0 - 50_000.0, k as f64 * 5000.0);
        let Some((x, z)) = crate::realms::nearest_ruin(seed, from.0, from.1) else {
            continue;
        };
        let p = DVec2::new(x, z);
        for (gx, gz) in ways(p - half, p + half, 0.0) {
            let (at, r) = way_in(seed, gx, gz);
            if city::ruins(seed, at.x, at.y) < -0.02 {
                continue;
            }
            shafts += 1;
            let side = |v: f64| ((v - 2.0 * r) as i64, (v + 2.0 * r) as i64);
            let mut clear = |x: i64, z: i64, top: i64| {
                let rock = hell_ground(seed, x, z);
                assert_eq!(rock.crust, HELL_TOP);
                assert!(rock.roof < rock.crust, "in a way in: {x} {top} {z}");
                assert!(rock.roof >= top, "{top} in the roof at {x} {z}: {rock:?}");
                pieces += 1;
            };
            let all = [side(at.x), (ABYSS, HELL_TOP), side(at.y)];
            city::each_ruin(&wg, &reg, all, |(p, shape, orient, _)| {
                let end = p + wg.structures.size(shape, orient).as_i64vec3();
                for (x, z) in [(p.x, p.z), (end.x - 1, end.z - 1)] {
                    clear(x, z, end.y);
                }
            });
        }
    }
    println!("{shafts} shafts in cities, {pieces} looked at");
    assert!(shafts >= 5 && pieces > 1000, "{shafts} {pieces}");
}
