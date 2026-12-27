//! Biomes, mountains, woods, volcanoes and what's under the ground.

use super::*;

/// Each biome's features turn up somewhere, fit the terrain and the
/// water without overlapping, and hang together on natural ground.
#[test]
fn every_biome_has_its_features() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let wanted = [
        ("cone_2x2", brickstead_common::colour::SNOW, "a pine"),
        (
            "round_brick_2x2",
            brickstead_common::colour::SNOW,
            "a snowman",
        ),
        ("cactus_2x2", brickstead_common::colour::CACTUS, "a cactus"),
        ("palm_leaf", brickstead_common::colour::LEAF, "a palm"),
        ("dome_4x4", brickstead_common::colour::RED, "a mushroom"),
        ("coral_fan", brickstead_common::colour::CORAL, "a reef"),
        ("seaweed", brickstead_common::colour::GREEN, "seaweed"),
        (
            "solar_panel_2x2",
            brickstead_common::colour::DARK_BLUE,
            "a lighthouse",
        ),
        (
            "round_brick_2x2",
            brickstead_common::colour::BIRCH,
            "a birch",
        ),
        ("cone_2x2", brickstead_common::colour::LEAF_DARK, "a spruce"),
        ("vine", brickstead_common::colour::GREEN, "a vine"),
        (
            "fern",
            brickstead_common::colour::DARK_GREEN,
            "a rainforest fern",
        ),
        (
            "brick_8x8",
            brickstead_common::colour::LEAF_DARK,
            "a rainforest giant",
        ),
        (
            "slope_2x2",
            brickstead_common::colour::BARK_DARK,
            "a buttress root",
        ),
    ];
    let mut found = vec![None; wanted.len()];
    let mut biomes = std::collections::HashSet::new();
    'search: for r in 0..400i64 {
        for k in 0..(8 * r).max(1) {
            // Walk rings of cells outwards from the origin.
            let side = 2 * r;
            let (cx, cz) = match (k / side.max(1), k % side.max(1)) {
                _ if r == 0 => (0, 0),
                (0, t) => (-r + t, -r),
                (1, t) => (r, -r + t),
                (2, t) => (r - t, r),
                (_, t) => (-r, r - t),
            };
            // (Far apart: biomes are big.)
            let (cx, cz) = (cx * 5, cz * 5);
            let (x, z) = (cx * structures::CELL, cz * structures::CELL);
            biomes.insert(wg.biome(x, z));
            // (Nothing's built where a cave comes out.)
            if structures::kept_clear(&wg, cx, cz) {
                continue;
            }
            let grove = groves::grove(&wg, cx, cz);
            let pieces = match structures::standing(&wg, cx, cz) {
                pieces if pieces.is_empty() => grove.pieces.clone(),
                pieces => pieces,
            };
            for (i, (name, colour, _)) in wanted.iter().enumerate() {
                let shape = reg.by_name(name).unwrap();
                if found[i].is_none() && pieces.iter().any(|p| p.1 == shape && p.3 == *colour) {
                    found[i] = Some((x + structures::CELL / 2, z + structures::CELL / 2));
                }
            }
            if found.iter().all(Option::is_some) && biomes.len() == Biome::ALL.len() {
                break 'search;
            }
        }
    }
    assert_eq!(
        biomes.len(),
        Biome::ALL.len(),
        "only these biomes: {biomes:?}"
    );
    for (i, at) in found.iter().enumerate() {
        let (x, z) = at.unwrap_or_else(|| panic!("no {}", wanted[i].2));
        let (world, bottom) = build_around(&reg, &wg, x, z);
        let mut built = Vec::new();
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let p = pos.origin() + b.pos.get().as_i64vec3();
                // Inside, and above the lowest section (whose bricks may
                // rest on ones not generated).
                let near = (p.x - x).abs() < 400 && (p.z - z).abs() < 400 && p.y >= bottom + SIZE;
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
        assert!(!built.is_empty(), "{} is not there", wanted[i].2);
        let falling = brickstead_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{}: {} loose groups: {:?}",
            wanted[i].2,
            falling.len(),
            falling.first().map(|g| g
                .iter()
                .map(|b| (reg.get(b.kind.shape).unwrap().name.clone(), b.pos))
                .collect::<Vec<_>>())
        );
    }
}

/// Columns over a cavern reach down past its floor, so the server streams
/// every section that can be seen from inside it.
#[test]
fn column_bounds_reach_below_caverns() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (mx, mz) = underground::HOME_MINE;
    let mine = underground::mine(&wg, mx, mz);
    let c = mine.as_ref().as_ref().unwrap().cavern().expect("a cavern");
    let col = SectionPos::containing(I64Vec3::new(c.x as i64, 0, c.z as i64)).0;
    let (lo, _) = wg.column_bounds(col.x, col.z);
    let floor = c.y as i64 - 130;
    assert!(
        (lo as i64) * SIZE < floor,
        "streamed down to {} but the cavern floor is at {floor}",
        lo as i64 * SIZE
    );
}

/// Some caves open to the sky near spawn, on dry land outside towns, and
/// nothing is built over their mouths.
#[test]
fn caves_have_mouths() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let r = 8000;
    let mouths: Vec<_> = underground::hollows(&wg, (-r, r), (-r, r))
        .into_iter()
        .filter(|h| h.roofless && !h.is_room())
        .collect();
    assert!(mouths.len() >= 5, "only {} cave mouths", mouths.len());
    for m in &mouths {
        let (x, y, z) = m.top();
        assert!(
            y >= wg.surface_height(x, z),
            "a mouth at {x},{z} stays underground"
        );
        assert!(
            towns::at(SEED, x, z, true).is_none(),
            "a mouth in a town at {x},{z}"
        );
        let (cx, cz) = (
            x.div_euclid(structures::CELL),
            z.div_euclid(structures::CELL),
        );
        assert!(
            structures::kept_clear(&wg, cx, cz),
            "something stands over the mouth at {x},{z}"
        );
    }
}

/// Far down, great caverns hold lakes of lava: lava bricks under open
/// cells, with obsidian round the shore and basalt walls.
#[test]
fn deep_caverns_hold_lava_lakes() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let lake = underground::hollows(&wg, (-20000, 20000), (-20000, 20000))
        .into_iter()
        .find_map(|h| h.lava().map(|l| (h.top(), l)))
        .expect("a lava cavern");
    let ((x, _, z), level) = lake;
    eprintln!("lava lake at ({x}, {level}, {z})");
    let mut world = World::new();
    let mid = SectionPos::containing(I64Vec3::new(x, level, z));
    for (dx, dy, dz) in
        (-1..=1).flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| (a, b, c))))
    {
        let pos = SectionPos(mid.0 + IVec3::new(dx, dy, dz));
        world.insert_section(pos, wg.generate(&reg, pos));
    }
    let at = |y: i64| {
        let mid = I64Vec3::new(x, y, z).as_dvec3() + 0.5;
        let mut c = world.fluid_at(mid).map(|f| f.colour());
        world.query(
            &reg,
            brickstead_common::lattice::WorldBox {
                min: I64Vec3::new(x, y, z),
                max: I64Vec3::new(x + 1, y + 1, z + 1),
            },
            |_, b| c = Some(b.kind.colour),
        );
        c
    };
    assert_eq!(at(level - 1), Some(colour::LAVA), "under the surface");
    assert_eq!(at(level + 1), None, "over it");
    let mut colours = std::collections::HashSet::new();
    for (_, s) in world.sections() {
        colours.extend(s.iter().map(|(_, b)| b.kind.colour));
    }
    assert!(colours.contains(&colour::OBSIDIAN) && colours.contains(&colour::BASALT));
}

/// Volcanoes stand on land and under the sea, with lava in their
/// craters, and towns, roads and trees keep off them.
#[test]
fn volcanoes_have_lava_and_stand_alone() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let all: Vec<_> = volcano::near(SEED, (-60000, 60000), (-60000, 60000), 0).collect();
    assert!(all.iter().any(|v| !v.underwater) && all.iter().any(|v| v.underwater));
    for v in &all {
        let r = v.radius();
        for (i, j) in (-4..=4).flat_map(|i| (-4..=4).map(move |j| (i, j))) {
            if i * i + j * j > 16 {
                continue;
            }
            let (x, z) = (v.x + i * r / 4, v.z + j * r / 4);
            assert!(towns::at(SEED, x, z, true).is_none(), "{v:?}");
        }
        let pool = v.pool() / 2;
        assert!(!roads::covers(
            SEED,
            (v.x - pool, v.x + pool),
            (v.z - pool, v.z + pool)
        ));
        assert_eq!(wg.surface_height(v.x, v.z), v.lava, "{v:?}");
    }
    // The nearest land volcano's crater is lava at the top.
    let v = all
        .iter()
        .filter(|v| !v.underwater)
        .min_by_key(|v| v.x.abs() + v.z.abs())
        .unwrap();
    eprintln!("volcano at ({}, {}, {})", v.x, v.lava, v.z);
    let pos = SectionPos::containing(I64Vec3::new(v.x, v.lava - 1, v.z));
    let section = wg.generate(&reg, pos);
    let top = section
        .iter()
        .filter(|(_, b)| {
            let p = pos.origin() + b.pos.get().as_i64vec3();
            let size = reg
                .get(b.kind.shape)
                .unwrap()
                .placed_bounds(b.orient)
                .max
                .as_i64vec3();
            (p.x..p.x + size.x).contains(&v.x) && (p.z..p.z + size.z).contains(&v.z)
        })
        .max_by_key(|(_, b)| b.pos.get().y)
        .map(|(_, b)| b.kind.colour);
    assert_eq!(top, Some(colour::MAGMA));
}

/// Away from home, groves make the woods far denser than the open land.
#[test]
fn woods_are_dense() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let rows: Vec<i64> = (-50..50).collect();
    let rows = on_each(&rows, |j| {
        let row = (-50..50i64).map(|i| {
            // (Far apart: biomes are big.)
            let (x, z) = (i * 13 * structures::CELL, j * 13 * structures::CELL);
            let b = wg.biome(x + structures::CELL / 2, z + structures::CELL / 2);
            let mut trees = 0;
            trees_in(&wg, (x, x + 1), (z, z + 1), |_| trees += 1);
            (b, trees)
        });
        row.collect::<Vec<_>>()
    });
    let mut count = std::collections::HashMap::<Biome, (usize, usize)>::new();
    for (b, trees) in rows.into_iter().flatten() {
        let e = count.entry(b).or_default();
        e.0 += 1;
        e.1 += trees;
    }
    let density = |b: Biome| {
        let (cells, trees) = count[&b];
        trees as f64 / cells as f64
    };
    let open = density(Biome::Temperate);
    for b in [
        Biome::Forest,
        Biome::Jungle,
        Biome::Rainforest,
        Biome::Taiga,
        Biome::Autumn,
    ] {
        assert!(density(b) > 5.0 * open, "{b:?}: {} vs {open}", density(b));
    }
}

/// Mountain ranges rise far above the old hills, with snow on top.
#[test]
fn mountains_tower() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let peak = (-100..100i64)
        .flat_map(|j| (-100..100i64).map(move |i| (i * 300, j * 300)))
        .map(|(x, z)| (wg.surface_height(x, z), x, z))
        .max()
        .unwrap();
    assert!(peak.0 > 3000, "highest {peak:?}");
    // Home stays gentle.
    for (x, z) in [(0, 0), (2000, -1500), (-3000, 2500)] {
        assert!(wg.surface_height(x, z) < 900, "{x}, {z}");
    }
    let (x, z) = (peak.1, peak.2);
    let top = SectionPos::containing(I64Vec3::new(x, peak.0 - 1, z));
    let section = wg.generate(&reg, top);
    assert!(
        section
            .iter()
            .any(|(_, b)| b.kind.colour == colour::SNOW || b.kind.colour == colour::ROCK),
        "no snow or rock on the peak"
    );
}

/// The first column found (scanning outwards) whose open band is under a
/// thin lip (an overhang) or under a thick fin (an arch).
fn carved(wg: &WorldGen, lip: bool) -> (i64, i64, i64, i64) {
    for r in 0..800i64 {
        for k in 0..(8 * r).max(1) {
            let side = 2 * r;
            let (i, j) = match (k / side.max(1), k % side.max(1)) {
                _ if r == 0 => (0, 0),
                (0, t) => (-r + t, -r),
                (1, t) => (r, -r + t),
                (2, t) => (r - t, r),
                (_, t) => (-r, r - t),
            };
            let (x, z) = (i * 50, j * 50);
            let c = wg.column(x + STUD / 2, z + STUD / 2);
            if let Some((lo, hi)) = c.carve
                && (c.height - hi < 60) == lip
            {
                return (x, z, lo, hi);
            }
        }
    }
    panic!("nothing carved");
}

/// Some cliffs overhang and some fins of rock are arches: the ground is
/// open under solid rock, everything fits without overlapping, and the
/// rock hangs together with the land.
#[test]
fn cliffs_overhang_and_arches_stand() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    for lip in [true, false] {
        let (x, z, lo, hi) = carved(&wg, lip);
        let (world, _) = build_around(&reg, &wg, x, z);
        let at = |y: i64| {
            let cell = brickstead_common::lattice::WorldBox {
                min: I64Vec3::new(x + 1, y + 1, z + 1),
                max: I64Vec3::new(x + 2, y + 2, z + 2),
            };
            let mut hit = false;
            world.query(&reg, cell, |_, _| hit = true);
            hit
        };
        let what = if lip { "overhang" } else { "arch" };
        assert!(at(lo - PLATE), "{what} at ({x}, {z}): no floor under {lo}");
        for y in (lo..hi).step_by(PLATE as usize) {
            assert!(
                !at(y),
                "{what} at ({x}, {z}): filled at {y}, open {lo}..{hi}"
            );
        }
        assert!(at(hi), "{what} at ({x}, {z}): no rock over {hi}");
    }
}
