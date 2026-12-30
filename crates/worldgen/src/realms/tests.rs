use super::*;

pub(super) fn wg() -> (ShapeRegistry, WorldGen) {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(55, &reg);
    (reg, wg)
}

/// Every fluid cell a section holds is held in: nothing it'd run to
/// is open.
pub(super) fn held_in(reg: &ShapeRegistry, wg: &WorldGen, pos: SectionPos, fluid: Fluid) -> usize {
    let mut world = brickstead_common::world::World::new();
    for d in (0..27).map(|k| IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1)) {
        let p = SectionPos(pos.0 + d);
        world.insert_section(p, wg.generate(reg, p));
    }
    let o = pos.origin();
    let open = |x: i64, y: i64, z: i64| {
        let min = I64Vec3::new(x, y, z);
        let cell = brickstead_common::lattice::WorldBox {
            min,
            max: min + I64Vec3::new(STUD, PLATE, STUD),
        };
        let mut hit = world
            .fluid_at((min + I64Vec3::new(5, 2, 5)).as_dvec3())
            .is_some();
        world.query(reg, cell, |_, _| hit = true);
        !hit
    };
    let mut n = 0;
    for z in 0..N {
        for x in 0..N {
            let (wx, wz) = (o.x + x * STUD, o.z + z * STUD);
            let spans = world.fluid_spans(wx / STUD, wz / STUD, o.y * Q, (o.y + SIZE) * Q);
            for (lo, hi, _, f) in spans {
                if f != fluid {
                    continue;
                }
                for y in (lo / Q..hi / Q).step_by(PLATE as usize) {
                    n += 1;
                    for (dx, dz) in [(STUD, 0), (-STUD, 0), (0, STUD), (0, -STUD)] {
                        assert!(
                            !open(wx + dx, y, wz + dz),
                            "{fluid:?} runs out at {wx}, {y}, {wz}"
                        );
                    }
                }
            }
        }
    }
    n
}

#[test]
fn layers_stack_up() {
    let all: Vec<Layer> = (0..14)
        .scan(Layer::Rooms(-3), |l, _| {
            Some(std::mem::replace(l, l.above()))
        })
        .collect();
    for w in all.windows(2) {
        assert_eq!(w[0].span().1 + 1, w[1].span().0, "{w:?}");
        assert_eq!(w[1].below(), w[0]);
        assert_eq!(Layer::of(w[0].span().1), w[0]);
        assert_eq!(Layer::of(w[1].span().0), w[1]);
    }
    assert_eq!(Layer::Ground.distance(0.0), 0.0);
    assert_eq!(
        Layer::Sky.distance((SKY_FROM as i64 * SIZE - 50) as f64),
        50.0
    );
    assert_eq!(
        Layer::Hell.distance((HELL_TO as i64 * SIZE + 700) as f64),
        60.0
    );
    assert_eq!(depth(0.0), (0.0, 0.0));
    assert_eq!(depth(52_000.0), (1.0, 0.0));
    assert_eq!(depth(-50_000.0), (0.0, 1.0));
}

#[test]
fn islands_float_in_the_sky() {
    let (reg, wg) = wg();
    let isles = Isles::near(wg.seed, (-20_000, 20_000), (-20_000, 20_000));
    assert!(isles.0.len() > 60, "{}", isles.0.len());
    for i in &isles.0 {
        let top = i.body(i.c).expect("ground in its middle");
        assert!(i.span().0 < top.0 && top.1 < i.span().1, "{i:?}");
        assert!(top.0 < top.1 && Layer::of((top.1 / SIZE) as i32) == Layer::Sky);
        assert!(top.1 + 500 < (SKY_TO as i64 + 1) * SIZE, "room for trees");
    }
    // A great one's rivers get to its edge, and pour up from it.
    let i = isles.0.iter().find(|i| i.great.is_some()).unwrap();
    for river in i.great.unwrap().rivers {
        let mut met = [false; 2];
        for k in 0..700 {
            let a = 10.0 * k as f64;
            for off in -90..=90 {
                let p = i.c + river.dir * a + river.dir.perp() * (10 * off) as f64;
                if let Some((_, _, free)) = i.aether(p)
                    && p.distance(i.c) > i.r * 0.3
                {
                    met[free as usize] = true;
                }
            }
        }
        assert_eq!(met, [true; 2], "{river:?}");
    }
    // Nowhere under its lake is dry.
    let (r, level) = i.lake().unwrap();
    let all = Isles::near(
        wg.seed,
        (i.c.x as i64 - 1200, i.c.x as i64 + 1200),
        (i.c.y as i64 - 1200, i.c.y as i64 + 1200),
    );
    for k in 0..4000 {
        let p = i.c + way(9, k) * pick(k, 1, SHAFT + 1.0, r - 12.0);
        let (x, z) = (p.x as i64, p.y as i64);
        let over = (all.at(x, z).iter().map(|s| s.bottom))
            .filter(|&b| b > level as i64 - 200)
            .min();
        let (lo, hi, _) = all.aether(x, z).next().expect("aether");
        assert!(
            over.is_some_and(|b| b >= lo && b <= hi),
            "{lo}..{hi} under {over:?}"
        );
    }
    // One with a lake under it: it holds.
    let i = (isles.0.iter())
        .find(|i| i.great.is_none() && i.lake().is_some())
        .unwrap();
    let (_, level) = i.lake().unwrap();
    let p = I64Vec3::new(i.c.x as i64, level as i64 + 8, i.c.y as i64);
    let n = held_in(&reg, &wg, SectionPos::containing(p), Fluid::Aether);
    assert!(n > 500, "{n} cells of aether");
}

/// Islands lie at all heights, some right over others, but none run into
/// each other.
#[test]
fn islands_spread_up_and_down() {
    for seed in [55, 7] {
        let isles = Isles::near(seed, (-20_000, 20_000), (-20_000, 20_000)).0;
        let from = (SKY_FROM as i64 * SIZE) as f64;
        let mut at = [0; 5];
        for i in &isles {
            at[(((i.y - from) / SKY_TALL * 5.0) as usize).min(4)] += 1;
        }
        let few = isles.len() / 20;
        assert!(at.iter().all(|&n| n > few), "seed {seed}: {at:?}");
        let mut over = 0;
        for (k, i) in isles.iter().enumerate() {
            for j in &isles[..k] {
                assert!(!i.ousts(j) && !j.ousts(i), "{i:?} runs into {j:?}");
                over += (i.c.distance(j.c) < 0.7 * (i.r + j.r)) as usize;
            }
        }
        assert!(over > 60, "seed {seed}: only {over} over others");
    }
}

/// Bigger islands aren't flat: their tops differ in height, and how.
#[test]
fn islands_have_relief() {
    let isles = Isles::near(55, (-20_000, 20_000), (-20_000, 20_000)).0;
    let mut forms = std::collections::HashSet::new();
    let (mut tall, mut n) = (0, 0);
    for i in isles.iter().filter(|i| i.r > 700.0) {
        forms.insert(format!("{:?}", i.relief()));
        let tops = (0..400).filter_map(|k| {
            let p = i.c + way(3, k) * pick(3, k + 5000, 0.0, 0.8 * i.r);
            i.body(p).map(|b| b.1)
        });
        let tops: Vec<i64> = tops.collect();
        let up = tops.iter().max().unwrap() - tops.iter().min().unwrap();
        n += 1;
        tall += (up as f64 > 0.2 * i.r.min(ISLE_MAX)) as usize;
    }
    assert_eq!(forms.len(), 4, "{forms:?}");
    assert!(tall * 4 > n * 3, "{tall} of {n}");
}

/// The sections round `at`, as a world.
pub(super) fn around(
    reg: &ShapeRegistry,
    wg: &WorldGen,
    at: DVec3,
) -> brickstead_common::world::World {
    let mut world = brickstead_common::world::World::new();
    let mid = SectionPos::containing(at.as_i64vec3());
    for d in (0..27).map(|k| IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1)) {
        let p = SectionPos(mid.0 + d);
        world.insert_section(p, wg.generate(reg, p));
    }
    world
}

/// There are bridges of both kinds. Each ends on the ground of an island
/// at both ends, with nothing in its way, and can be walked all along.
#[test]
fn bridges_join_islands() {
    let (reg, wg) = wg();
    let (x, z) = ((-15_000, 15_000), (-15_000, 15_000));
    let all = bridges(wg.seed, x, z);
    for kind in [Way::Rope, Way::Arch] {
        let n = all.iter().filter(|b| b.kind == kind).count();
        assert!(n > 10, "{n} of {kind:?}");
    }
    for b in &all {
        for end in [b.a, b.b] {
            let isles = Isles::near(
                wg.seed,
                (end.x as i64, end.x as i64 + 1),
                (end.z as i64, end.z as i64 + 1),
            );
            let ground = isles.at(end.x as i64, end.z as i64);
            assert!(
                ground.iter().any(|s| (s.top - end.y as i64).abs() <= PLATE),
                "{b:?} ends in the air"
            );
        }
        let len = b.a.xz().distance(b.b.xz());
        let n = (len / 10.0) as i64;
        for k in 0..n {
            let y = |k: i64| b.deck(k as f64 / n as f64);
            assert!((y(k + 1) - y(k)).abs() < COURSE as f64, "too steep: {b:?}");
        }
    }
    // As built: a deck to stand on all the way, and air over it.
    for kind in [Way::Rope, Way::Arch] {
        let b = (all.iter())
            .filter(|b| b.kind == kind)
            .min_by_key(|b| b.a.distance(b.b) as i64)
            .unwrap();
        for k in 0..=8 {
            let u = 0.02 + 0.96 * k as f64 / 8.0;
            let at = b.a.lerp(b.b, u).with_y(b.deck(u));
            let world = around(&reg, &wg, at);
            let filled = |lo: i64, hi: i64| {
                let y = plates(at.y);
                let min = I64Vec3::new(at.x as i64, y + lo, at.z as i64);
                let mut hit = false;
                let max = min + I64Vec3::new(1, hi - lo, 1);
                world.query(
                    &reg,
                    brickstead_common::lattice::WorldBox { min, max },
                    |_, _| hit = true,
                );
                hit
            };
            assert!(filled(-PLATE - 2, 0), "a gap at {at} in {b:?}");
            assert!(!filled(PLATE + 2, 4 * COURSE), "in the way at {at}: {b:?}");
        }
    }
}

/// A rope bridge's ropes are tied to the studs of its posts.
#[test]
fn island_bridges_are_tied() {
    use brickstead_common::cable;
    let (reg, wg) = wg();
    let all = bridges(wg.seed, (-15_000, 15_000), (-15_000, 15_000));
    let b = all.iter().find(|b| b.kind == Way::Rope).unwrap();
    let mid = b.a.lerp(b.b, 0.5).with_y(b.deck(0.5));
    let world = around(&reg, &wg, mid);
    let ropes = world.cables_near(SectionPos::containing(mid.as_i64vec3()), 0);
    assert!(ropes.len() > 4, "{} ropes", ropes.len());
    for c in ropes {
        for (p, d) in [(c.a(), c.dir_a()), (c.b(), c.dir_b())] {
            let min = p - d.vec().as_i64vec3();
            let mut tied = false;
            let cell = brickstead_common::lattice::WorldBox { min, max: min + 1 };
            world.query(&reg, cell, |_, b| {
                tied |=
                    cable::exits_of(&reg, &b, CableKind::Rope).is_some_and(|e| e.contains(&(p, d)));
            });
            assert!(tied, "{c:?} isn't tied at {p}");
        }
    }
}

/// Crystals come in every colour, but mostly one to an island.
#[test]
fn crystals_vary_from_island_to_island() {
    let isles = Isles::near(55, (-30_000, 30_000), (-30_000, 30_000)).0;
    let mut seen: std::collections::HashMap<Colour, usize> = Default::default();
    let mut plain = 0;
    let crystal: Vec<_> = isles.iter().filter(|i| i.kind == Isle::Crystal).collect();
    for i in &crystal {
        *seen.entry(i.gem).or_default() += 1;
        let own = (0..200).filter(|&h| i.crystal(mix(h)) == i.gem).count();
        plain += (own > 150) as usize;
        for h in 0..50 {
            assert!(colour::is_crystal(i.crystal(mix(h))));
        }
    }
    assert_eq!(seen.len(), colour::CRYSTALS.len(), "{seen:?}");
    assert!(
        seen.values().all(|&n| 2 * n < crystal.len()),
        "mostly one: {seen:?}"
    );
    assert!(plain * 4 > crystal.len() * 3 && plain < crystal.len());
}

/// Fungi of every size keep within a feature's reach (sections further
/// off don't look for them), and branch.
#[test]
fn fungi_keep_within_reach() {
    let mut branched = 0;
    for seed in 0..2000u64 {
        let h = crate::noise::hash2(7, seed as i64, 3);
        let wide = pick(h, 9, 45.0, 130.0);
        let f = Feature {
            what: What::Fungus,
            at: DVec3::new(5.0, 0.0, 5.0),
            tall: wide * 1.1 + pick(h, 10, 50.0, 190.0),
            wide,
            colour: colour::RED,
            seed: h,
        };
        let fungus = Fungus::new(&f);
        for c in &fungus.caps {
            let v = c.at - f.at;
            let out = DVec2::new(v.x, v.z).length() + c.wide;
            assert!(out <= FEATURE_REACH as f64, "seed {seed}: {out} out");
            let top = v.y + c.kind.rise() * c.wide + 8.0;
            assert!(top <= FEATURE_TALL as f64, "seed {seed}: {top} up");
        }
        branched += fungus.stems.iter().any(|s| s.foot.y > 0.0) as usize;
    }
    assert!(branched > 1000, "{branched} of 2000 branch");
}

/// Crystals keep within a feature's reach, too.
#[test]
fn crystals_keep_within_reach() {
    for seed in 0..2000u64 {
        let h = crate::noise::hash2(7, seed as i64, 3);
        let size = pick(h, 9, 0.0, 1.0);
        let f = Feature {
            what: What::Crystal,
            at: DVec3::new(5.0, 0.0, 5.0),
            tall: 60.0 + 260.0 * size * size,
            wide: 22.0 + 34.0 * size,
            colour: colour::CRYSTAL_BLUE,
            seed: h,
        };
        for s in spikes(&f) {
            for u in [0.0, 0.5, 0.72, 0.9, 1.0] {
                let (mid, r) = s.across(u);
                let out = mid.length() + r * 1.2;
                assert!(out <= FEATURE_REACH as f64, "seed {seed}: {out} out");
            }
            assert!(s.tall <= FEATURE_TALL as f64, "seed {seed}: {}", s.tall);
        }
    }
}

/// What stands on the islands is the same whatever area is asked for,
/// so sections agree along their borders.
#[test]
fn features_dont_depend_on_the_area() {
    let list = |x, z| {
        let mut v = Vec::new();
        sky_features(55, x, z, |f| v.push(format!("{f:?}")));
        v
    };
    let all: std::collections::HashSet<String> =
        list((-4000, 4000), (-6000, 0)).into_iter().collect();
    let mut n = 0;
    for k in 0..60 {
        let (x, z) = (-3000 + (k % 10) * 640, -5400 + (k / 10) * 640);
        for f in list((x, x + 640), (z, z + 640)) {
            n += 1;
            assert!(all.contains(&f), "{f}");
        }
    }
    assert!(n > 200, "{n}");
}

/// Nothing's generated over what `layer_bounds` says, so all of it is
/// streamed; and no brick has fluid in it.
#[test]
fn realms_keep_to_their_bounds() {
    let (reg, wg) = wg();
    let g = DVec2::new(500.0, 900.0);
    let i = Isles::near(wg.seed, (-20_000, 20_000), (-20_000, 20_000));
    let i = i.0.iter().find(|i| i.lake().is_some()).unwrap().c;
    let (mut bricks, mut wet) = (0, 0);
    for (layer, at) in [(Layer::Hell, g), (Layer::Sky, i)] {
        let (first, last) = match layer {
            Layer::Hell => (HELL_FROM, HELL_TO),
            _ => (SKY_FROM, SKY_TO),
        };
        let (cx, cz) = (at.x as i64 / SIZE, at.y as i64 / SIZE);
        for (dx, dz) in (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z))) {
            let (x, z) = (cx as i32 + dx, cz as i32 + dz);
            let (_, hi) = wg.layer_bounds(layer, x, z);
            for y in first..=last {
                let s = wg.generate(&reg, SectionPos(IVec3::new(x, y, z)));
                assert!(y <= hi || s.is_empty(), "{layer:?} {x}, {y}, {z} over {hi}");
                bricks += s.len();
                for (_, b) in s.iter() {
                    let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
                    let (lo, hi) = (b.pos.get() + size.min, b.pos.get() + size.max);
                    for cz in lo.z / STUD as i32..hi.z / STUD as i32 {
                        for cx in lo.x / STUD as i32..hi.x / STUD as i32 {
                            for sp in s.water().column(cx as usize, cz as usize) {
                                wet += 1;
                                let q = Q as i32;
                                assert!(
                                    sp.hi as i32 <= lo.y * q || sp.lo as i32 >= hi.y * q,
                                    "{layer:?} {x}, {y}, {z}: fluid in {b:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(bricks > 10_000 && wet > 1000, "{bricks} {wet}");
}

/// A section is laid whole: every cell drawn is under a brick, once.
#[test]
fn canvases_are_laid_whole() {
    let (reg, wg) = wg();
    let mut c = Canvas::new(I64Vec3::ZERO);
    c.draw(DVec3::ZERO, DVec3::splat(SIZE as f64), |p| {
        let v = p - DVec3::splat(320.0);
        (v.length() < 250.0).then_some(if p.x > 320.0 {
            colour::RED
        } else {
            colour::BLUE
        })
    });
    let cells = c.cells.iter().filter(|&&c| c != 0).count() as i64;
    let s = c.build(&wg, &reg);
    let volume: i64 = s
        .iter()
        .map(|(_, b)| {
            let size = reg
                .get(b.kind.shape)
                .unwrap()
                .placed_bounds(b.orient)
                .max
                .as_i64vec3();
            size.x * size.y.div_euclid(PLATE) * PLATE * size.z
        })
        .sum();
    assert_eq!(volume, cells * STUD * STUD * PLATE);
    assert!(s.iter().count() < 9000, "{} bricks", s.iter().count());
}

/// What stands on an island or in the depths goes down to the ground
/// all round its foot, on a slope too.
#[test]
fn features_reach_their_ground() {
    let (reg, wg) = wg();
    let (mut feet, mut hang) = (0, 0);
    let mut check = |f: &Feature, ground: &dyn Fn(i64, i64) -> Option<i64>| {
        if !matches!(
            f.what,
            What::Tree | What::Crystal | What::Pillar | What::Snag
        ) {
            return;
        }
        let at = f.at.as_i64vec3();
        let world = around(&reg, &wg, f.at);
        let filled = |x: i64, y: i64, z: i64| {
            let cell = brickstead_common::lattice::WorldBox {
                min: I64Vec3::new(x, y + 1, z),
                max: I64Vec3::new(x + 1, y + 2, z + 1),
            };
            let mut hit = false;
            world.query(&reg, cell, |_, _| hit = true);
            hit
        };
        for i in -3..=3 {
            for j in -3..=3 {
                let (x, z) = (at.x + i * STUD, at.z + j * STUD);
                let Some(g) = ground(x, z).filter(|&g| g < at.y) else {
                    continue;
                };
                if !filled(x, at.y, z) {
                    continue;
                }
                feet += 1;
                hang += (g..at.y).step_by(PLATE as usize).any(|y| !filled(x, y, z)) as usize;
            }
        }
    };
    let r = (-4000, 4000);
    let isles = Isles::near(wg.seed, r, r);
    let mut n = 0;
    sky_features(wg.seed, r, r, |f| {
        n += 1;
        if n % 7 == 0 {
            check(&f, &|x, z| {
                footing(isles.at(x, z).iter().map(|s| s.top), f.at.y as i64)
            });
        }
    });
    n = 0;
    hell_features(wg.seed, r, r, |f| {
        n += 1;
        if n % 7 == 0 {
            let tops = |x, z| {
                let r = hell_ground(wg.seed, x, z);
                [r.deep, r.land, r.loft]
            };
            check(&f, &|x, z| footing(tops(x, z), f.at.y as i64));
        }
    });
    println!("{hang} of {feet} columns under feet are open");
    assert!(feet > 100, "{feet} columns");
    assert_eq!(hang, 0, "of {feet}");
}

/// All one's weight as high as there's any island or city, none of it in
/// space, and between them ever less, a little at a time.
#[test]
fn things_weigh_less_and_less_over_the_islands() {
    use space::{FLOATS_FROM, WEIGHS_TO, weight};
    let islands = (SKY_TO as i64 + 1) * SIZE;
    assert!(WEIGHS_TO >= (islands + 3000) as f64);
    for y in [-1e10, -60_000.0, 0.0, 52_000.0, islands as f64, WEIGHS_TO] {
        assert_eq!(weight(y), 1.0, "{y}");
    }
    for y in [FLOATS_FROM, space::FROM as f64, 1e6, 6e10] {
        assert_eq!(weight(y), 0.0, "{y}");
    }
    let mut was = 1.0;
    for y in (WEIGHS_TO as i64 - 100..=FLOATS_FROM as i64 + 100).step_by(10) {
        let w = weight(y as f64);
        assert!(w <= was && was - w < 0.002, "{y}: {was}, then {w}");
        was = w;
    }
}
