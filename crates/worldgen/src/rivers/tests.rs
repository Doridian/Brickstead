//! Tests of `rivers.rs`.

use super::course::DS;
use super::*;

#[test]
fn rivers_run_in_channels_with_banks() {
    // Find stretches of river in a patch of land and check its shape.
    let seed = 1;
    let mut wet = 0;
    let mut checked = 0;
    for j in 0..200 {
        for i in 0..200 {
            let (x, z) = (i as f64 * 37.0, j as f64 * 41.0 - 3000.0);
            let Some(r) = at(seed, x, z) else { continue };
            assert_eq!(r.level.rem_euclid(PLATE), 0);
            assert!(r.level >= SEA_LEVEL && r.bank >= r.level);
            assert!((r.dir.length() - 1.0).abs() < 1e-6);
            assert!((0.0..=120.0).contains(&r.speed) && (0.0..=1.0).contains(&r.spring));
            let shaped = |land| shape(seed, x, z, land).expect("a river");
            if r.wet() {
                wet += 1;
                let (bed, level) = shaped(r.level + 100);
                assert!(bed < r.level, "bed under the water");
                assert_eq!(level, Some(r.level));
            } else if r.level > SEA_LEVEL && r.off < r.width + 15.0 {
                assert!(shaped(r.level - 50).0 > r.level, "banks hold it");
            }
            checked += 1;
        }
    }
    assert!(wet > 20, "some river in {checked} points by one: {wet}");
}

/// The rivers of a wide patch of land.
fn rivers(seed: u64) -> Vec<Arc<Plan>> {
    (-12..12)
        .flat_map(|cj| (-12..12).map(move |ci| (ci, cj)))
        .filter_map(|(ci, cj)| planned(seed, ci, cj))
        .filter(|p| p.is_river(seed))
        .collect()
}

#[test]
fn rivers_run_one_way_from_a_spring_to_the_sea_or_a_lake() {
    let seed = 4;
    let (mut heads, mut ponds, mut seas, mut lakes, mut joined) = (0, 0, 0, 0, 0);
    for plan in rivers(seed) {
        let c = plan.course(seed);
        assert!(c.levels().windows(2).all(|w| w[1] <= w[0]), "never rising");
        assert!(c.s.windows(2).all(|w| w[1] >= w[0]));
        let end = *c.pts.last().unwrap();
        let last = *c.levels().last().unwrap();
        if let Some((_, o)) = plan.joins(seed) {
            joined += 1;
            // Into the other's water, at its level.
            let into = o.course(seed);
            let (off, k) = from_line(&into.pts, end);
            assert!(off < 1.0);
            assert_eq!(
                last,
                into.by((k - 0.01).max(0.0) as usize, end).unwrap().level
            );
        } else if plan.sea {
            seas += 1;
            assert_eq!(last, SEA_LEVEL);
        } else {
            lakes += 1;
            match c.sink {
                Some(s) => assert!(s.lip == last && s.pool < last && s.holds(end)),
                None => assert_eq!(c.lakes.last().unwrap().level, last),
            }
        }
        if c.pond {
            ponds += 1;
        } else {
            heads += 1;
            // The head is cut into rising land, well above the water,
            // and there's nothing of it beyond the head.
            let h = c.pts[0];
            let wall = biome::land_height(seed, h.x, h.y) - c.levels()[0] as f64;
            assert!(wall >= (2 * COURSE) as f64, "a wall over the head");
            let past = h + (c.pts[0] - c.pts[1]).normalize() * 3.0;
            assert!(c.by(0, past).is_none());
        }
        // Downstream along its course, where it runs.
        let mid = c.pts.len() / 2;
        let r = c.by(mid, c.pts[mid]).unwrap();
        assert!(r.dir.dot(c.pts[mid + 1] - c.pts[mid]) > 0.0);
    }
    assert!(
        heads > 0 && ponds > 0 && seas > 0 && lakes > 0 && joined > 0,
        "{heads} {ponds} {seas} {lakes} {joined}"
    );
}

/// The water keeps a little under the land it runs over, rather than
/// in a deep cut or up on banks.
/// Nothing of a course is out of where it's looked for.
#[test]
fn courses_keep_to_their_plans() {
    let seed = 1;
    for plan in rivers(seed) {
        let c = plan.course(seed);
        let lakes = c.lakes.iter().map(|l| (l.centre, LAKE_REACH));
        for (p, reach) in c.pts.iter().map(|&p| (p, REACH)).chain(lakes) {
            for d in [DVec2::X, DVec2::Y, DVec2::NEG_X, DVec2::NEG_Y] {
                let q = p + d * reach;
                assert!(plan.may_reach(seed, q, q), "{p} of {:?}", plan.cell);
                let (lo, hi) = plan.bounds();
                assert!(q.cmpge(lo).all() && q.cmple(hi).all(), "{p}");
            }
        }
    }
}

#[test]
fn rivers_follow_the_land() {
    let (mut near, mut all) = (0, 0);
    for plan in rivers(4) {
        let c = plan.course(4);
        for (k, &level) in c.levels().iter().enumerate() {
            let p = c.place(k as f64 * DS);
            let lake = c.lakes.iter().any(|l| l.at(p).wet());
            if level == SEA_LEVEL || lake {
                continue;
            }
            let over = biome::land_height(4, p.x, p.y) - level as f64;
            all += 1;
            near += (0.0..=(4 * COURSE) as f64).contains(&over) as usize;
        }
    }
    assert!(near * 10 > all * 8, "{near} of {all} near the land");
}

#[test]
fn no_river_near_home() {
    for j in -20..20 {
        for i in -20..20 {
            assert!(at(1, i as f64 * 20.0, j as f64 * 20.0).is_none_or(|r| !r.wet()));
        }
    }
}

/// A lake's sides are looked at only as far out as matters: it's what it would
/// be if they were looked at all the way.
#[test]
fn a_lake_is_what_all_the_land_round_it_makes_it() {
    let (mut held, mut open) = (0, 0);
    for k in 0..300 {
        let h = hash2(3, k, 0);
        let of = |h: u64| ((h & 0xffff_ffff) as f64 / 4294967296.0 - 0.5) * 300_000.0;
        let centre = DVec2::new(of(h), of(h >> 32));
        // (From well under the land there to some way over it.)
        let land = biome::land_height(1, centre.x, centre.y);
        let high = course::plate(land) + PLATE * ((h >> 7) as i64 % 40 - 30);
        let low = high - 100;
        let lake = course::Lake::fill(1, centre, low, high);
        let out = (course::LAKE_RADIUS / STUD as f64) as usize;
        let sides = (0..course::RAYS).map(|k| {
            let d = course::Lake::towards(k);
            let at = |r: usize| centre + d * (r as f64 * STUD as f64);
            let land = (0..out).map(|r| biome::land_height(1, at(r).x, at(r).y));
            land.fold(f64::MIN, f64::max)
        });
        let sides = sides.fold(f64::MAX, f64::min);
        let level = high.min(course::plate(sides - PLATE as f64)).max(low);
        assert_eq!(lake.level, level, "{centre}");
        *(if level == high { &mut held } else { &mut open }) += 1;
    }
    assert!(held > 20 && open > 20, "{held} {open}");
}
