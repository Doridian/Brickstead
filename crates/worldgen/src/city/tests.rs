use std::collections::{HashMap, HashSet};

use super::lots::What;
use super::*;
use crate::tests::build_around;
use crate::{Biome, biome};
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::ShapeRegistry;

const SEED: u64 = 1;

/// The middle of a big city on seed 1 (units).
const BIG: (i64, i64) = (-30_000, -52_000);

/// The districts for some way round the big city.
fn around_big() -> Vec<Arc<District>> {
    let (x, z) = (BIG.0 / STUD, BIG.1 / STUD);
    districts_in(
        Site::above(SEED),
        (x - 1100, x + 1100),
        (z - 1100, z + 1100),
    )
}

#[test]
fn cities_are_of_all_sizes_and_none_by_home() {
    for seed in [1, 7, 55] {
        for k in 0..60 * 60 {
            let (x, z) = ((k % 60 - 30) * 400, (k / 60 - 30) * 400);
            if x * x + z * z < 12_000 * 12_000 {
                assert!(spot(seed, x, z).is_none());
                assert_eq!(tamed(urban(seed, x as f64, z as f64)), 0.0);
            }
        }
        // How big each is, by filling squares of 10 m.
        const N: i64 = 260;
        let mut left: HashSet<(i64, i64)> = (0..N * N)
            .map(|k| (k % N - N / 2, k / N - N / 2))
            .filter(|&(i, j)| biome::biome(seed, i as f64 * 1e3, j as f64 * 1e3) == Biome::City)
            .collect();
        let part = left.len() as f64 / (N * N) as f64;
        assert!((0.01..0.15).contains(&part), "{seed}: {part}");
        let mut sizes = Vec::new();
        while let Some(&at) = left.iter().next() {
            let mut open = vec![at];
            left.remove(&at);
            let mut n = 0;
            while let Some((i, j)) = open.pop() {
                n += 1;
                for to in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                    if left.remove(&to) {
                        open.push(to);
                    }
                }
            }
            sizes.push(n);
        }
        // (150 squares are some 120 m by 120 m.)
        assert!(sizes.iter().any(|&n| n >= 150), "{seed}: {sizes:?}");
        assert!(
            sizes.iter().any(|&n| (4..50).contains(&n)),
            "{seed}: {sizes:?}"
        );
    }
}

/// Build what's round (x, z): it must all fit, and nothing hang loose.
pub(crate) fn hangs_together(reg: &ShapeRegistry, wg: &WorldGen, what: &str, x: i64, z: i64) {
    let (world, bottom) = build_around(reg, wg, x, z);
    let mut built = Vec::new();
    for (pos, section) in world.sections() {
        for (_, b) in section.iter() {
            let p = pos.origin() + b.pos.get().as_i64vec3();
            let near = (p.x - x).abs() < 500 && (p.z - z).abs() < 500 && p.y >= bottom + SIZE;
            if near && !b.flags.contains(BrickFlags::NATURAL) {
                built.push(brickstead_common::world::Brick {
                    kind: b.kind,
                    pos: p,
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                });
            }
        }
    }
    assert!(built.len() > 50, "{what}: only {} pieces", built.len());
    let falling = brickstead_common::connect::unsupported(reg, &world, &built);
    assert!(
        falling.is_empty(),
        "{what} at {x},{z}: {} loose: {:?}",
        falling.len(),
        falling
            .iter()
            .take(4)
            .map(|g| (reg.get(g[0].kind.shape).unwrap().name.clone(), g[0].pos))
            .collect::<Vec<_>>()
    );
}

/// One place of each sort in a city: sections there fit each other, all
/// that's built hangs together, and the ground is as high as `spot` says.
#[test]
fn every_part_of_a_city_stands() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut places: HashMap<String, (i64, i64)> = HashMap::new();
    let mut add = |what: String, (x, z): (i64, i64)| {
        places.entry(what).or_insert((x * STUD, z * STUD));
    };
    for d in around_big() {
        for b in &d.blocks {
            match b.used {
                Use::Park(Some(_)) => add("pond".into(), b.at.middle()),
                Use::Park(None) => add("park".into(), b.at.middle()),
                Use::Square(_) => add("square".into(), b.at.middle()),
                Use::Harbour => {
                    if let Some(docks) = docks(SEED, b) {
                        add(format!("{:?}", docks.plain().trade()), b.at.middle());
                    }
                }
                _ => {}
            }
            for l in &b.lots {
                add(format!("{:?}", l.what), l.at.middle());
            }
        }
        for s in streets(&d) {
            if let Some(&(from, to, _)) = s.decks.first() {
                let t = (from + to) as i64 * STEP / 2;
                add("bridge".into(), s.place(t, s.width() / 2));
            }
            if s.width() == 20 && s.is_live(s.len() / 2) {
                add("avenue".into(), s.place(s.len() / 2, 10));
            }
        }
        if d.frame().crossing.is_some() {
            add("crossing".into(), d.crossing().middle());
        }
    }
    for what in [
        What::Tower,
        What::Shop,
        What::Terrace,
        What::House,
        What::Works,
        What::Yard,
    ] {
        assert!(
            places.contains_key(&format!("{what:?}")),
            "no {what:?}: {places:?}"
        );
    }
    for what in ["park", "pond", "square", "bridge", "crossing", "Fishing"] {
        assert!(places.contains_key(what), "no {what}: {places:?}");
    }
    for (what, (x, z)) in places {
        hangs_together(&reg, &wg, &what, x, z);
        for k in 0..25 {
            let (x, z) = (x + (k % 5 - 2) * 110, z + (k / 5 - 2) * 110);
            if let Some(Spot {
                height: Some(h), ..
            }) = spot(SEED, x, z)
            {
                assert_eq!(wg.surface_height(x, z), h, "{what} at {x},{z}");
            }
        }
    }
}

/// A bank's stairs go down to a vault with gold in it, which all fits and
/// hangs together.
#[test]
fn banks_have_gold_in_their_vaults() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let around = around_big();
    let mut lots = around.iter().flat_map(|d| &d.blocks).flat_map(|b| &b.lots);
    let at = lots.find_map(|l| l.vault()).expect("a bank");
    let (x, z) = (at.x + 10 * STUD, at.z + 10 * STUD);
    hangs_together(&reg, &wg, "a bank", x, z);
    let (world, _) = build_around(&reg, &wg, x, z);
    let vault = brickstead_common::lattice::WorldBox {
        min: I64Vec3::new(at.x, at.y - 10 * COURSE, at.z),
        max: I64Vec3::new(at.x + 20 * STUD, at.y, at.z + 20 * STUD),
    };
    let mut gold = 0;
    world.query(&reg, vault, |_, b| {
        gold += (b.kind.colour == brickstead_common::colour::GOLD) as usize;
    });
    assert!(gold > 10, "only {gold} gold under the bank");
}

/// What far terrain is raised to is what's built near by: no building pops
/// up or down when it comes into full detail.
#[test]
fn buildings_are_as_tall_from_afar() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut seen = HashSet::new();
    for d in around_big() {
        for l in d.blocks.iter().flat_map(|b| &b.lots) {
            if !seen.insert(format!("{:?}", l.what)) {
                continue;
            }
            let pieces = lots::build(&wg, l);
            let mut any = false;
            l.masses(|m| {
                any = true;
                // Something with its top there, over most of the box.
                let near = pieces.iter().any(|&(p, shape, o, _)| {
                    let max = p + reg.get(shape).unwrap().placed_bounds(o).max.as_i64vec3();
                    (max.y - m.max.y).abs() <= 3 * COURSE
                        && p.x < m.max.x
                        && p.z < m.max.z
                        && max.x > m.min.x
                        && max.z > m.min.z
                });
                assert!(near, "{l:?}: nothing up to {m:?}");
            });
            assert!(any || matches!(l.what, What::Yard | What::Parking), "{l:?}");
            let top = pieces.iter().map(|p| p.0.y).max().unwrap_or(l.y);
            assert!(top <= l.top(), "{l:?}: {top} over {}", l.top());
        }
    }
    assert!(seen.len() >= 8, "only {seen:?}");
}

/// Nearly all of a city's streets can be reached from any other, and every
/// building's front is by one.
#[test]
fn streets_join_up() {
    let districts = around_big();
    let mut left = HashSet::new();
    for d in &districts {
        for z in (d.at.z..d.at.z + d.at.d).step_by(STEP as usize) {
            for x in (d.at.x..d.at.x + d.at.w).step_by(STEP as usize) {
                // (There's another city not far off.)
                let (i, j) = (x - BIG.0 / STUD, z - BIG.1 / STUD);
                if i * i + j * j < 1000 * 1000 && on_street(SEED, x * STUD, z * STUD) {
                    left.insert((x, z));
                }
            }
        }
    }
    let all = left.len();
    let mut parts = Vec::new();
    while let Some(&at) = left.iter().next() {
        left.remove(&at);
        let mut open = vec![at];
        let mut n = 0;
        while let Some((x, z)) = open.pop() {
            n += 1;
            for to in [(x + STEP, z), (x - STEP, z), (x, z + STEP), (x, z - STEP)] {
                if left.remove(&to) {
                    open.push(to);
                }
            }
        }
        parts.push((n, at));
    }
    parts.sort_by_key(|n| std::cmp::Reverse(*n));
    assert!(all > 10_000, "only {all}");
    assert!(parts[0].0 * 100 >= all * 90, "of {all}: {parts:?}");
}

/// Streets climb no more than cars do: a course at most from one step to
/// the next.
#[test]
fn streets_climb_gently() {
    for d in around_big() {
        for s in streets(&d) {
            for t in 1..s.len() {
                if s.is_live(t) && s.is_live(t - 1) {
                    let by = (s.height(t) - s.height(t - 1)).abs();
                    assert!(by <= COURSE, "{by} at {:?}", s.place(t, 0));
                }
            }
        }
    }
}

/// Roads from out in the country run into a city's boulevards, level with
/// them where they meet.
#[test]
fn roads_run_into_cities() {
    let mut n = 0;
    for seed in [1, 7, 55] {
        let ends = roads::city_ends(seed, 16);
        for &(x, y, z) in &ends {
            // (Paved just inside, and within a few plates of level.)
            let inside = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .map(|(i, j)| (x + i * 2 * STUD, z + j * 2 * STUD))
                .find(|&(x, z)| on_street(seed, x, z));
            let (ix, iz) = inside.unwrap_or_else(|| panic!("{seed}: no street by {x},{z}"));
            let s = spot(seed, ix, iz).expect("a street");
            let h = s.deck.or(s.height).expect("a height");
            assert!(
                (h - y).abs() <= 3 * COURSE,
                "{seed}: {h} and {y} at {x},{z}"
            );
        }
        n += ends.len();
    }
    assert!(n >= 3, "only {n} roads");
}

/// Nothing dams a river: streets go over them, on bridges.
#[test]
fn rivers_run_through() {
    let (mut wet, mut dry) = (0, Vec::new());
    for (seed, x0, z0) in [
        (1, -30_000, -52_000),
        (7, 15_300, 15_500),
        (55, -76_000, -24_000),
    ] {
        for k in 0..400 * 400 {
            let (x, z) = (x0 + (k % 400 - 200) * 40, z0 + (k / 400 - 200) * 40);
            let river = crate::rivers::at(seed, x as f64, z as f64);
            if !river.is_some_and(|r| r.off < r.width) {
                continue;
            }
            wet += 1;
            if spot(seed, x, z).is_some_and(|s| s.height.is_some()) {
                dry.push((seed, x, z));
            }
        }
    }
    assert!(wet > 1000, "only {wet}");
    assert!(dry.is_empty(), "{} of {wet}: {dry:?}", dry.len());
}

/// Ports, with ships, cranes and lighthouses, stand on their piles.
#[test]
fn ports_stand() {
    let reg = ShapeRegistry::builtin();
    for (seed, i, j) in [(1, 15, -28), (7, 8, -21), (54, 6, -28)] {
        let wg = WorldGen::new(seed, &reg);
        let mut n = 0;
        for k in 0..36 {
            let d = plan::district(Site::above(seed), i + k % 6 - 2, j + k / 6 - 2);
            for b in d.blocks.iter().filter(|b| b.used == Use::Harbour) {
                let port = docks(seed, b).is_some_and(|d| d.plain().trade() == Trade::Freight);
                if !port || n >= 3 {
                    continue;
                }
                n += 1;
                let (x, z) = b.at.middle();
                hangs_together(&reg, &wg, "a port", x * STUD, z * STUD);
            }
        }
        assert!(n > 0, "{seed}: no ports");
    }
}

#[test]
fn a_clock_towers_door_can_be_walked_through() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut towers = 0;
    for h in 0..200 {
        let side = 32 + 4 * (h as i64 % 5);
        let at = plan::Rect {
            x: 0,
            z: 0,
            w: side,
            d: side,
        };
        let hash = rnd(SEED, h);
        let out = lots::square(&wg, at, 0, hash);
        let boxes: Vec<_> = (out.iter())
            .filter_map(|p| {
                let b = reg.get(p.1)?.placed_bounds(p.2);
                Some(b.to_world(p.0))
            })
            .collect();
        // (A tower is far higher than all else.)
        if boxes.iter().all(|b| b.max.y < 150) {
            continue;
        }
        towers += 1;
        // Its door is two studs wide, in the middle of the low z side.
        let (x, z) = ((side / 2 - 1) * STUD, (side / 2 - 4) * STUD);
        let door = (x + 1, x + 2 * STUD - 1);
        assert!(
            !boxes.iter().any(|b| {
                b.min.x < door.1
                    && b.max.x > door.0
                    && b.min.z < z
                    && b.max.z > STUD
                    && b.max.y > 12
            }),
            "{h}: something's before the door"
        );
        for dz in 0..4 {
            let (x, z) = (x + 5, z + dz * STUD + 5);
            let floor = |b: &brickstead_common::lattice::WorldBox| {
                b.min.y == 0
                    && b.max.y <= 6
                    && (b.min.x..b.max.x).contains(&x)
                    && (b.min.z..b.max.z).contains(&z)
            };
            assert!(boxes.iter().any(floor), "{h}: no floor {dz} studs in");
        }
    }
    assert!(towers > 20, "{towers}");
}
