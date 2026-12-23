use glam::IVec3;

use super::columns::Heights;
use super::*;
use superbrick_common::encode::{SectionMeta, encode};
use superbrick_common::section::{BrickFlags, Section};
use superbrick_common::world::World;

const SEED: u64 = 0x5eed;

fn blob(reg: &ShapeRegistry, wg: &WorldGen, pos: SectionPos) -> Vec<u8> {
    encode(&wg.generate(reg, pos), reg, SectionMeta::default())
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn deterministic() {
    let reg = ShapeRegistry::builtin();
    let pos = surface_section(&WorldGen::new(SEED, &reg));
    let a = blob(&reg, &WorldGen::new(SEED, &reg), pos);
    let b = blob(&reg, &WorldGen::new(SEED, &reg), pos);
    assert!(!a.is_empty());
    assert_eq!(a, b);
    assert_ne!(a, blob(&reg, &WorldGen::new(SEED + 1, &reg), pos));
}

/// Hash of generated sections. Must match on every platform: run this in
/// wasm too (`cargo test --target wasm32-unknown-unknown`). If worldgen
/// output changes on purpose, bump `GEN_VERSION` and update the hash.
#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn golden() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let surface = surface_section(&wg);
    let mut hash = 0;
    for offset in [
        IVec3::ZERO,
        IVec3::new(-3, 0, 7),
        IVec3::new(1000, -1, -20000),
    ] {
        let pos = SectionPos(surface.0 + offset);
        let pos = surface_section_at(&wg, pos);
        hash ^= fnv1a(&blob(&reg, &wg, pos)).rotate_left(offset.x as u32);
    }
    // A volcano's crater, a lava lake far down, an overhanging cliff,
    // an arch, a flooded cave under the sea, a rope bridge, crystals on an
    // island, the depths, fungus down there, where a great island's river
    // pours off its edge, two bridges between islands: hung, and an
    // arch, a city, the village by spawn, and a tunnel's front.
    for (k, p) in [
        I64Vec3::new(-5948, 600, -26863),
        I64Vec3::new(-13211, -2600, -19559),
        I64Vec3::new(-8350, 1700, -8350),
        I64Vec3::new(-9100, 0, 10950),
        I64Vec3::new(-5735, -708, -703),
        I64Vec3::new(-6010, 55, -4071),
        I64Vec3::new(-5435, 54_580, -3055),
        I64Vec3::new(-5400, -51_260, -7900),
        I64Vec3::new(-6095, -51_224, -5405),
        I64Vec3::new(11_200, 55_184, -13_640),
        I64Vec3::new(641, 55_052, -3215),
        I64Vec3::new(-4848, 53_309, 7),
        I64Vec3::new(5400, -60, 32_400),
        I64Vec3::new(2700, 110, 1500),
        I64Vec3::new(-20_500, 200, 2700),
    ]
    .into_iter()
    .enumerate()
    {
        let pos = SectionPos::containing(p);
        hash ^= fnv1a(&blob(&reg, &wg, pos)).rotate_left(11 + k as u32);
    }
    assert_eq!(GEN_VERSION, 1);
    assert_eq!(
        hash, 0x290d_e41c_f74f_9415,
        "worldgen output changed: {hash:#x}"
    );
}

/// The section in `pos`'s column that contains the surface at its corner.
fn surface_section_at(wg: &WorldGen, pos: SectionPos) -> SectionPos {
    let o = pos.origin();
    SectionPos::containing(I64Vec3::new(o.x, wg.surface_height(o.x, o.z), o.z))
}

/// Generated sections tile without overlaps, including bricks that cross
/// section borders, and every brick is in its origin's section.
#[test]
fn sections_tile_without_overlap() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let surface = surface_section(&wg);
    let mut world = World::new();
    let mut total = 0;
    for z in 0..2 {
        for y in -1..1 {
            for x in 0..2 {
                let pos = SectionPos(surface.0 + IVec3::new(x, y, z));
                let section = wg.generate(&reg, pos);
                total += section.len();
                for (_, b) in section.iter() {
                    let brick = superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: pos.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    let r = world.place(&reg, brick).expect("generated bricks overlap");
                    assert_eq!(r.section, pos);
                }
            }
        }
    }
    assert!(total > 10_000, "only {total} bricks");
}

#[test]
fn empty_above_solid_below() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let surface = surface_section(&wg);
    assert!(
        wg.generate(&reg, SectionPos(surface.0 + IVec3::Y * 10))
            .is_empty()
    );

    let deep_pos = SectionPos(surface.0 - IVec3::Y * 3);
    let deep = wg.generate(&reg, deep_pos);
    let big = reg.by_name("brick_4x8").unwrap();
    assert!(deep.iter().all(|(_, b)| b.kind.shape == big));
    // Every unit of a buried section is covered: brick volumes with origin
    // inside add up to the section volume (bricks crossing out of it are
    // balanced by those crossing in, since the pattern is periodic).
    let volume: i64 = deep.iter().map(|(_, b)| b.bounds(&reg).volume()).sum();
    let s = SIZE;
    let y0 = deep_pos.origin().y;
    let courses = (y0 + s - 1).div_euclid(COURSE) - (y0 - 1).div_euclid(COURSE);
    assert_eq!(volume, s * s * courses * COURSE);
    // Deep down the stone is basalt.
    assert!(deep.iter().any(|(_, b)| b.kind.colour == colour::BASALT));

    // The world ends at its floor, on black bedrock.
    let floor = SectionPos::containing(I64Vec3::new(0, FLOOR, 0));
    let bottom = wg.generate(&reg, floor);
    assert!(!bottom.is_empty());
    for (_, b) in bottom.iter() {
        let y = floor.origin().y + b.pos.get().y as i64;
        assert!(y >= FLOOR, "{y}");
        if y < FLOOR + BEDROCK {
            assert_eq!(b.kind.colour, colour::BLACK);
        }
    }
    assert!(wg.generate(&reg, SectionPos(floor.0 - IVec3::Y)).is_empty());
}

/// The top of every stud column is the surface height rounded to the
/// nearest plate.
#[test]
fn surface_follows_height_field() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let centre = surface_section(&wg);
    let mut world = World::new();
    for z in -1..=1 {
        for y in -2..=2 {
            for x in -1..=1 {
                let pos = SectionPos(centre.0 + IVec3::new(x, y, z));
                world.insert_section(pos, wg.generate(&reg, pos));
            }
        }
    }
    let origin = centre.origin();
    let (lo, hi) = (origin.y - 2 * SIZE, origin.y + 3 * SIZE);
    let mut checked = 0;
    for cz in 0..SIZE / STUD {
        for cx in (0..SIZE / STUD).step_by(3) {
            let (x, z) = (origin.x + cx * STUD, origin.z + cz * STUD);
            let h = wg.surface_height(x + STUD / 2, z + STUD / 2);
            if h < lo + COURSE || h >= hi - COURSE {
                continue;
            }
            let column = superbrick_common::lattice::WorldBox {
                min: I64Vec3::new(x + 1, lo, z + 1),
                max: I64Vec3::new(x + 2, hi, z + 2),
            };
            let mut top = i64::MIN;
            world.query(&reg, column, |_, b| {
                // Terrain only: trees stand on top of it.
                if !b.flags.contains(BrickFlags::NATURAL) {
                    return;
                }
                let bounds = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
                top = top.max(b.pos.y + bounds.max.y as i64);
            });
            assert_eq!(
                top,
                (h + PLATE / 2).div_euclid(PLATE) * PLATE,
                "column ({x}, {z}), surface {h}"
            );
            checked += 1;
        }
    }
    assert!(checked > 1000, "only {checked} columns checked");
}

/// Trees grow, never overlap anything, and every tree brick is held up
/// through the connection graph by natural terrain.
#[test]
fn structures_stand_on_the_terrain() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let surface = surface_section(&wg);
    let mut world = World::new();
    for z in -1..=1 {
        for x in -1..=1 {
            let col = IVec3::new(x, 0, z) + surface.0;
            let (lo, hi) = wg.column_bounds(col.x, col.z);
            for y in lo - 1..=hi {
                let pos = SectionPos(IVec3::new(col.x, y, col.z));
                for (_, b) in wg.generate(&reg, pos).iter() {
                    let brick = superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: pos.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    world.place(&reg, brick).expect("no overlaps");
                }
            }
        }
    }
    let mut tree_bricks = Vec::new();
    for (pos, section) in world.sections() {
        for (_, b) in section.iter() {
            if !b.flags.contains(BrickFlags::NATURAL) {
                tree_bricks.push(superbrick_common::world::Brick {
                    kind: b.kind,
                    pos: pos.origin() + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                });
            }
        }
    }
    // Only judge trees well inside the generated area.
    let inner = |b: &superbrick_common::world::Brick| {
        let o = surface.origin();
        (b.pos.x - o.x).abs() < 600 && (b.pos.z - o.z).abs() < 600
    };
    let tree_bricks_all = tree_bricks.clone();
    let inner: Vec<_> = tree_bricks.into_iter().filter(inner).collect();
    assert!(inner.len() >= 6, "only {} tree bricks", inner.len());
    let grey = tree_bricks_all
        .iter()
        .filter(|b| b.kind.colour == superbrick_common::colour::ROCK_LIGHT)
        .count();
    assert!(grey > 0, "no rocks");
    let kinds = |names: &[&str]| {
        let ids: Vec<_> = names.iter().map(|n| reg.by_name(n).unwrap()).collect();
        tree_bricks_all
            .iter()
            .filter(|b| ids.contains(&b.kind.shape))
            .count()
    };
    let flowers = kinds(&["flower", "flower_tall", "tulip"]);
    assert!(flowers > 0, "no flowers");
    // Grass all over, but not a carpet of it.
    let grass = kinds(&["grass_short", "grass_tall"]);
    let columns = 9 * (SIZE / STUD * (SIZE / STUD)) as usize;
    assert!(
        (columns / 200..columns / 6).contains(&grass),
        "{grass} tufts of grass on {columns} columns"
    );
    let falling = superbrick_common::connect::unsupported(&reg, &world, &inner);
    assert!(falling.is_empty(), "{} unsupported groups", falling.len());
}

/// Low ground is filled with water up to sea level, without overlapping
/// the terrain under it.
#[test]
fn seas_fill_low_ground() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (x, z) = (-100..100)
        .flat_map(|j| (-100..100).map(move |i| (i * 640, j * 640)))
        .find(|&(x, z)| wg.surface_height(x + 5, z + 5) < SEA_LEVEL - 40)
        .expect("some low ground");
    let pos = SectionPos::containing(I64Vec3::new(x, SEA_LEVEL - PLATE, z));
    let mut world = World::new();
    for dz in -1..=1 {
        for dy in -1..=0 {
            for dx in -1..=1 {
                let p = SectionPos(pos.0 + IVec3::new(dx, dy, dz));
                for (_, b) in wg.generate(&reg, p).iter() {
                    let brick = superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: p.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    world.place(&reg, brick).expect("no overlaps");
                }
            }
        }
    }
    for dz in -1..=1 {
        for dy in -1..=0 {
            for dx in -1..=1 {
                // And its water.
                let p = SectionPos(pos.0 + IVec3::new(dx, dy, dz));
                let mut section = world.section(p).cloned().unwrap_or_default();
                section.put_water(wg.generate(&reg, p).water().clone());
                world.insert_section(p, section);
            }
        }
    }
    let column = superbrick_common::lattice::WorldBox {
        min: I64Vec3::new(x + 1, SEA_LEVEL - 400, z + 1),
        max: I64Vec3::new(x + 2, SEA_LEVEL + 400, z + 2),
    };
    // The bed: the top of the terrain under the column.
    let mut bed = i64::MIN;
    world.query(&reg, column, |_, b| {
        let h = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient).max.y as i64;
        bed = bed.max(b.pos.y + h);
    });
    // Water fills the column from the lake bed up to the sea, with no gap.
    let q = superbrick_common::water::Q;
    let spans = world.water_spans(
        x / STUD,
        z / STUD,
        (SEA_LEVEL - 400) * q,
        (SEA_LEVEL + 400) * q,
    );
    assert_eq!(spans, vec![(bed * q, SEA_LEVEL * q, true)], "bed {bed}");
    assert!(SEA_LEVEL - bed > PLATE);
}

/// A river above the sea: generated, its water stands at its level from
/// its bed up, and the land each side of it is up to the level.
#[test]
fn rivers_hold_their_water() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (x, z, r) = (0..40000i64)
        .map(|i| (-10000 + (i % 200) * 101, -10000 + (i / 200) * 103))
        .find_map(|(x, z)| {
            let r = wg.river(x, z)?;
            (r.off < 5.0
                && r.width > 30.0
                && r.level > SEA_LEVEL + COURSE
                && wg.water_level(x, z) == r.level)
                .then_some((x, z, r))
        })
        .expect("a river");
    let q = superbrick_common::water::Q;
    let pos = SectionPos::containing(I64Vec3::new(x, r.level - 1, z));
    let mut world = World::new();
    for dy in -1..=0 {
        let p = SectionPos(pos.0 + IVec3::new(0, dy, 0));
        let section = wg.generate(&reg, p);
        world.insert_section(p, section);
    }
    let (sx, sz) = (x.div_euclid(STUD), z.div_euclid(STUD));
    let spans = world.water_spans(sx, sz, (r.level - 200) * q, (r.level + 200) * q);
    let bed = wg.surface_height(sx * STUD + STUD / 2, sz * STUD + STUD / 2);
    let bed = (bed + PLATE / 2).div_euclid(PLATE) * PLATE;
    assert_eq!(
        spans,
        vec![(bed * q, r.level * q, true)],
        "at {x},{z}: {r:?}"
    );
    // Out across the banks, each way: dry land at or over the level.
    let across = glam::DVec2::new(-r.dir.y, r.dir.x);
    for side in [-1.0, 1.0] {
        let p = glam::DVec2::new(x as f64, z as f64) + across * side * (r.width + 8.0);
        let h = wg.surface_height(p.x as i64, p.y as i64);
        assert!(h >= r.level, "bank at {p:?}: {h} under {}", r.level);
    }
}

/// Generate the sections around world point (x, z) from the sea floor up
/// to past the structures, place them all (failing on any overlap) and
/// return the world and the bottom of what was generated.
pub(super) fn build_around(reg: &ShapeRegistry, wg: &WorldGen, x: i64, z: i64) -> (World, i64) {
    let mut world = World::new();
    let mut bottom = i64::MAX;
    let centre = SectionPos::containing(I64Vec3::new(x, 0, z));
    for dz in -1..=1 {
        for dx in -1..=1 {
            let col = centre.0 + IVec3::new(dx, 0, dz);
            let (lo, hi) = wg.column_bounds(col.x, col.z);
            let hi = hi.max(SectionPos::containing(I64Vec3::new(0, SEA_LEVEL, 0)).0.y);
            bottom = bottom.min((lo - 3) as i64 * SIZE);
            for y in lo - 3..=hi + 1 {
                let pos = SectionPos(IVec3::new(col.x, y, col.z));
                for (_, b) in wg.generate(reg, pos).iter() {
                    let brick = superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: pos.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    if let Err(e) = world.place(reg, brick) {
                        let name = &reg.get(brick.kind.shape).unwrap().name;
                        let bounds = |b: &superbrick_common::world::Brick| {
                            let pb = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
                            (b.pos + pb.min.as_i64vec3(), b.pos + pb.max.as_i64vec3())
                        };
                        eprintln!("new {name} {:?}", bounds(&brick));
                        let other = match e {
                            superbrick_common::world::PlaceError::Overlap(r) => {
                                world.get(r).map(|o| {
                                    (
                                        reg.get(o.kind.shape).unwrap().name.clone(),
                                        bounds(&o),
                                        o.kind.colour,
                                    )
                                })
                            }
                            _ => None,
                        };
                        panic!("{name} {brick:?} overlaps {other:?}");
                    }
                }
            }
        }
    }
    (world, bottom)
}

/// Each biome's features turn up somewhere, fit the terrain and the
/// water without overlapping, and hang together on natural ground.
#[test]
fn every_biome_has_its_features() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let wanted = [
        ("cone_2x2", superbrick_common::colour::SNOW, "a pine"),
        (
            "round_brick_2x2",
            superbrick_common::colour::SNOW,
            "a snowman",
        ),
        (
            "round_brick_2x2",
            superbrick_common::colour::GREEN,
            "a cactus",
        ),
        ("palm_leaf", superbrick_common::colour::LEAF, "a palm"),
        ("dome_4x4", superbrick_common::colour::RED, "a mushroom"),
        ("coral_fan", superbrick_common::colour::CORAL, "a reef"),
        ("seaweed", superbrick_common::colour::GREEN, "seaweed"),
        (
            "solar_panel_2x2",
            superbrick_common::colour::DARK_BLUE,
            "a lighthouse",
        ),
        (
            "round_brick_2x2",
            superbrick_common::colour::BIRCH,
            "a birch",
        ),
        ("cone_2x2", superbrick_common::colour::LEAF_DARK, "a spruce"),
        ("vine", superbrick_common::colour::GREEN, "a vine"),
        (
            "fern",
            superbrick_common::colour::DARK_GREEN,
            "a rainforest fern",
        ),
        (
            "brick_8x8",
            superbrick_common::colour::LEAF_DARK,
            "a rainforest giant",
        ),
        (
            "slope_2x2",
            superbrick_common::colour::BARK_DARK,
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
            let grove = groves::grove(&wg, cx, cz);
            let Some(pieces) = features::feature(&wg, cx, cz)
                .or_else(|| (!grove.pieces.is_empty()).then(|| grove.pieces.clone()))
            else {
                continue;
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
                    built.push(superbrick_common::world::Brick {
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
        let falling = superbrick_common::connect::unsupported(&reg, &world, &built);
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

/// Far from home there are oceans much deeper than the lakes.
#[test]
fn oceans_are_deep() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    assert!(wg.surface_height(0, 0) > SEA_LEVEL, "spawn is on land");
    let deepest = (-60..60)
        .flat_map(|j| (-60..60).map(move |i| (i * 2000, j * 2000)))
        .map(|(x, z)| wg.surface_height(x, z))
        .min()
        .unwrap();
    assert!(deepest < SEA_LEVEL - 600, "deepest floor {deepest}");
}

/// The mine by the origin is dug into the ground: a stairway open to the
/// sky leads down to corridors with timbers, lamps and rails, and a
/// crystal cavern; everything in it fits the rock and is held up.
#[test]
fn the_mine_by_spawn_is_furnished() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let (mx, mz) = underground::HOME_MINE;
    let mine = underground::mine(&wg, mx, mz);
    let mine = mine.as_ref().as_ref().expect("a mine by spawn");
    let (x0, z0, x1, z1) = mine.entrance();
    let (ex, ez) = ((x0 + x1) / 2, (z0 + z1) / 2);
    let mut kinds = std::collections::HashMap::new();
    let mut checked = 0;
    for (x, z) in mine.places() {
        let (world, bottom) = build_around(&reg, &wg, x, z);
        let mut built = Vec::new();
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let p = pos.origin() + b.pos.get().as_i64vec3();
                let near = (p.x - x).abs() < 600 && (p.z - z).abs() < 600 && p.y >= bottom + SIZE;
                if near
                    && !b.flags.contains(BrickFlags::NATURAL)
                    && p.y < wg.surface_height(p.x, p.z) - 40
                {
                    let name = reg.get(b.kind.shape).unwrap().name.clone();
                    *kinds.entry((name, b.kind.colour)).or_insert(0) += 1;
                    built.push(superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: p,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        checked += built.len();
        let falling = superbrick_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{} loose groups near {x},{z}: {:?}",
            falling.len(),
            falling.first()
        );
    }
    let has = |name: &str, colour| kinds.keys().any(|(n, c)| n == name && *c == colour);
    assert!(checked > 50, "only {checked} pieces underground: {kinds:?}");
    assert!(
        has("brick_1x1", superbrick_common::colour::PLANKS),
        "no timbers: {kinds:?}"
    );
    assert!(
        has("round_plate_1x1", superbrick_common::colour::FLAME),
        "no lamps: {kinds:?}"
    );
    assert!(
        has("tile_1x2", superbrick_common::colour::DARK_GREY),
        "no rails: {kinds:?}"
    );
    assert!(
        (superbrick_common::colour::CRYSTALS.iter()).any(|&c| has("crystal_1x1", c)),
        "no crystals: {kinds:?}"
    );
    // The way in is open to the sky: at the entrance there's no ground
    // over the first step.
    let (world, _) = build_around(&reg, &wg, ex, ez);
    let ground = wg.surface_height(ex, ez);
    let column = superbrick_common::lattice::WorldBox {
        min: I64Vec3::new(ex + 1, ground - 2 * COURSE, ez + 1),
        max: I64Vec3::new(ex + 2, ground + 400, ez + 2),
    };
    let mut over = 0;
    world.query(&reg, column, |_, b| {
        if b.flags.contains(BrickFlags::NATURAL) {
            over += 1;
        }
    });
    assert_eq!(over, 0, "the stairway is roofed over at {ex},{ez}");
}

/// Every kind of town turns up, fits its flattened ground without
/// overlapping anything, and hangs together on natural ground; by spawn
/// there's a village.
#[test]
fn every_kind_of_town_stands() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut found: Vec<(towns::Kind, i64, i64)> = Vec::new();
    'search: for r in 0..20i64 {
        for tz in -r..=r {
            for tx in -r..=r {
                if tx.abs().max(tz.abs()) != r {
                    continue;
                }
                if let Some(t) = towns::town(SEED, tx, tz).as_ref()
                    && !found.iter().any(|f| f.0 == t.kind)
                {
                    found.push((t.kind, tx, tz));
                }
                if found.len() == 6 {
                    break 'search;
                }
            }
        }
    }
    assert_eq!(found.len(), 6, "only {found:?}");
    let spawn_town = towns::town(SEED, 0, 0);
    let spawn_town = spawn_town.as_ref().as_ref().expect("a town by spawn");
    assert_eq!(spawn_town.kind, towns::Kind::Village);
    for (kind, tx, tz) in found {
        let t = towns::town(SEED, tx, tz);
        let t = t.as_ref().as_ref().unwrap();
        for (i, j) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
            let (x, z) = (t.x0 + i * t.size / 4, t.z0 + j * t.size / 4);
            let (world, bottom) = build_around(&reg, &wg, x, z);
            let mut built = Vec::new();
            for (pos, section) in world.sections() {
                for (_, b) in section.iter() {
                    let p = pos.origin() + b.pos.get().as_i64vec3();
                    let near =
                        (p.x - x).abs() < 500 && (p.z - z).abs() < 500 && p.y >= bottom + SIZE;
                    if near && !b.flags.contains(BrickFlags::NATURAL) {
                        built.push(superbrick_common::world::Brick {
                            kind: b.kind,
                            pos: p,
                            orient: b.orient,
                            flags: b.flags,
                            state: b.state,
                        });
                    }
                }
            }
            assert!(
                built.len() > 100,
                "{kind:?}: only {} pieces near {x},{z}",
                built.len()
            );
            let falling = superbrick_common::connect::unsupported(&reg, &world, &built);
            assert!(
                falling.is_empty(),
                "{kind:?}: {} loose groups: {:?}",
                falling.len(),
                falling.first().map(|g| g
                    .iter()
                    .take(4)
                    .map(|b| (reg.get(b.kind.shape).unwrap().name.clone(), b.pos))
                    .collect::<Vec<_>>())
            );
        }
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

/// Towns near spawn are joined by roads: the land follows a road's height
/// along it, and its tiles are laid on the ground and hold.
#[test]
fn roads_join_towns() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let found = roads::sample(SEED, 9);
    assert!(found.len() >= 6, "only {} roads", found.len());
    assert!(
        found.iter().any(|r| r.0 == roads::Class::Freeway),
        "no freeway: {found:?}"
    );
    // (But for a few where another crosses, or it's by a bridge's end.)
    let on_land: Vec<_> = found
        .iter()
        .filter(|(_, p)| wg.surface_height(p.x, p.z) == p.y)
        .collect();
    assert!(
        on_land.len() * 10 >= found.len() * 9,
        "{} of {found:?}",
        on_land.len()
    );
    for &&(class, p) in on_land.iter().take(6) {
        let (world, bottom) = build_around(&reg, &wg, p.x, p.z);
        let mut built = Vec::new();
        let mut tiles = 0;
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let q = pos.origin() + b.pos.get().as_i64vec3();
                let near =
                    (q.x - p.x).abs() < 400 && (q.z - p.z).abs() < 400 && q.y >= bottom + SIZE;
                if near && !b.flags.contains(BrickFlags::NATURAL) {
                    tiles += reg.get(b.kind.shape).unwrap().name.starts_with("tile") as usize;
                    built.push(superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: q,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        assert!(tiles > 10, "{class:?} at {p}: only {tiles} tiles");
        let falling = superbrick_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{class:?} at {p}: {} loose groups",
            falling.len()
        );
    }
}

/// Roads cross water and valleys on bridges (beams, stone arches and
/// suspension bridges) that stand on their piers and towers.
#[test]
fn bridges_stand() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let found = roads::bridge_sample(SEED, 12);
    // One of each style.
    let mut picked = Vec::new();
    for style in ["Beam", "Arch", "Suspension"] {
        let one = found.iter().find(|(what, _)| what.contains(style));
        picked.push(one.unwrap_or_else(|| panic!("no {style} bridge in {found:?}")));
    }
    for (class, p) in picked {
        let p = *p;
        let (world, bottom) = build_around(&reg, &wg, p.x, p.z);
        let mut built = Vec::new();
        let mut piers = 0;
        for (pos, section) in world.sections() {
            for (_, b) in section.iter() {
                let q = pos.origin() + b.pos.get().as_i64vec3();
                let near =
                    (q.x - p.x).abs() < 400 && (q.z - p.z).abs() < 400 && q.y >= bottom + SIZE;
                if near && !b.flags.contains(BrickFlags::NATURAL) {
                    piers += (reg.get(b.kind.shape).unwrap().name == "brick_2x2") as usize;
                    built.push(superbrick_common::world::Brick {
                        kind: b.kind,
                        pos: q,
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    });
                }
            }
        }
        assert!(
            built.len() > 40,
            "{class:?} bridge at {p}: only {} pieces",
            built.len()
        );
        assert!(piers > 0, "{class:?} bridge at {p}: no piers");
        let falling = superbrick_common::connect::unsupported(&reg, &world, &built);
        assert!(
            falling.is_empty(),
            "{class:?} bridge at {p}: {} loose groups",
            falling.len()
        );
    }
}

/// In a big city on seed 1 (as in the city's own tests).
const IN_CITY: (i64, i64) = (-30_000, -52_000);

/// Every lamp built in a city and on a lighthouse has the solar
/// panels and batteries to stay lit all day and night (§5.2).
#[test]
fn built_lamps_have_power() {
    use superbrick_common::power;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    // A sun up from 6:00 to 18:00, strongest at noon.
    let sun = |day: f64| {
        let t = (day - 0.25) * 2.0;
        if (0.0..=1.0).contains(&t) {
            (std::f64::consts::PI * t).sin() as f32 * 0.94
        } else {
            0.0
        }
    };
    for (what, seed, (x, z), at_least) in [
        ("the city", 1, IN_CITY, 30),
        ("the lighthouse", SEED, (480, 3360), 2),
    ] {
        let wg = WorldGen::new(seed, &reg);
        let (world, _) = build_around(&reg, &wg, x, z);
        let parts: Vec<power::Part> = world
            .sections()
            .flat_map(|(pos, section)| {
                power::parts(&reg, &roles, pos.origin(), section.iter().map(|(_, b)| b))
            })
            .collect();
        let (of, nets) = power::networks(&parts, |_| true);
        // (Not those by its edge, whose panels may be over that.)
        let edge = |p: i64, at: i64| {
            let from = (at.div_euclid(SIZE) - 1) * SIZE;
            (from + 2 * STUD..from + 3 * SIZE - 2 * STUD).contains(&p)
        };
        let lamps: Vec<usize> = (0..parts.len())
            .filter(|&i| parts[i].role == power::Role::Lamp)
            .filter(|&i| edge(parts[i].pos.x, x) && edge(parts[i].pos.z, z))
            .collect();
        assert!(
            lamps.len() >= at_least,
            "{what}: only {} lamps",
            lamps.len()
        );
        // Two days from flat: the second, every lamp is lit throughout.
        let circuit = power::circuit(&parts);
        let demand = power::demand(
            &parts,
            &of,
            nets.len(),
            &circuit,
            &vec![0.0; circuit.signals],
        );
        let mut flows: Vec<power::Flow> = nets.iter().map(|n| power::Flow::new(n, 0.0)).collect();
        let steps = 2000;
        let mut dark = vec![false; nets.len()];
        for k in 0..2 * steps {
            let (a, b) = (k as f64 / steps as f64, (k + 1) as f64 / steps as f64);
            for (n, f) in flows.iter_mut().enumerate() {
                f.advance(a, b, demand[n], sun);
                dark[n] |= k >= steps && !f.on;
            }
        }
        for i in lamps {
            let n = of[i];
            assert!(
                !dark[n],
                "{what}: lamp at {} dark some of the day: {:?}, drawing {}",
                parts[i].pos, nets[n], demand[n]
            );
        }
    }
}

/// Every solar panel the generator puts anywhere sees the whole sky: on
/// street lamps in a city and along the roads, on a science station and a
/// lighthouse.
#[test]
fn built_panels_see_the_sky() {
    use superbrick_common::power;
    use superbrick_common::sunlight;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    let (mut found, mut looks) = (0, 0);
    let mut spent = std::time::Duration::ZERO;
    for (what, seed, at, reach, at_least) in panelled() {
        let wg = WorldGen::new(seed, &reg);
        let c = SectionPos::containing(I64Vec3::new(at.0, 0, at.1)).0;
        let mut here = 0;
        for (dx, dz) in (-reach..=reach).flat_map(|z| (-reach..=reach).map(move |x| (x, z))) {
            let (lo, hi) = wg.column_bounds(c.x + dx, c.z + dz);
            for y in lo..=hi {
                let pos = SectionPos(IVec3::new(c.x + dx, y, c.z + dz));
                let built = wg.built(&reg, pos);
                let parts = power::parts(&reg, &roles, pos.origin(), built.iter().map(|b| b.1));
                let panels = parts
                    .iter()
                    .filter(|p| matches!(p.role, power::Role::Panel(_)));
                let mut points: Vec<_> = panels.flat_map(sunlight::points).collect();
                if points.is_empty() {
                    continue;
                }
                let t = std::time::Instant::now();
                wg.shade(&reg, &mut points, &Default::default());
                spent += t.elapsed();
                looks += 1;
                here += points.len();
                let dark = points.iter().find(|p| p.shaded);
                assert!(dark.is_none(), "{what}: in the shade at {dark:?}");
            }
        }
        assert!(here >= at_least, "{what}: only {here} studs of panels");
        found += here;
    }
    eprintln!(
        "{found} studs in {looks} sections, {:?} each",
        spent / looks
    );
}

type Panelled = (&'static str, u64, (i64, i64), i32, usize);

/// Places with solar panels: what, the seed, where, how many sections
/// round that to look at, and how many studs of panels are there at least.
fn panelled() -> Vec<Panelled> {
    let town = |kind: towns::Kind| {
        (0..40i64)
            .flat_map(|r| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (x, z))))
            .find_map(|(x, z)| {
                let t = towns::town(SEED, x, z);
                let t = t.as_ref().as_ref()?;
                (t.kind == kind).then_some((t.x0 + t.size / 2, t.z0 + t.size / 2))
            })
            .unwrap_or_else(|| panic!("no {kind:?}"))
    };
    let freeway = (roads::sample(SEED, 20).into_iter())
        .find(|r| r.0 == roads::Class::Freeway)
        .expect("a freeway")
        .1;
    vec![
        ("a city", 1, IN_CITY, 3, 200),
        ("a station", SEED, town(towns::Kind::Station), 1, 96),
        ("a harbour", SEED, town(towns::Kind::Harbour), 1, 18),
        ("a freeway", SEED, (freeway.x, freeway.z), 2, 36),
        ("a lighthouse", SEED, (480, 3360), 1, 8),
    ]
}

/// What `built` gives has the same electrical parts as the whole
/// section, in a city and around a lighthouse.
#[test]
fn built_has_the_parts_of_generate() {
    use superbrick_common::power;
    let reg = ShapeRegistry::builtin();
    let roles = power::Roles::new(&reg);
    let mut found = 0;
    for (seed, (x, z)) in [(1, IN_CITY), (SEED, (480, 3360))] {
        let wg = WorldGen::new(seed, &reg);
        let c = SectionPos::containing(I64Vec3::new(x, 0, z)).0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                let (lo, hi) = wg.column_bounds(c.x + dx, c.z + dz);
                for y in lo..=hi + 1 {
                    let pos = SectionPos(IVec3::new(c.x + dx, y, c.z + dz));
                    let parts = |s: &Section| {
                        power::parts(&reg, &roles, pos.origin(), s.iter().map(|(_, b)| b))
                    };
                    let (mut all, mut built) =
                        (parts(&wg.generate(&reg, pos)), parts(&wg.built(&reg, pos)));
                    let key = |p: &power::Part| (p.pos.to_array(), p.lo.to_array());
                    all.sort_by_key(key);
                    built.sort_by_key(key);
                    assert_eq!(all, built, "{pos:?}");
                    found += all.len();
                }
            }
        }
    }
    assert!(found > 100, "only {found} parts");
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
            superbrick_common::lattice::WorldBox {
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

/// Dev timing (`--ignored --nocapture`, release): generating the surface
/// sections of a spread of columns, and the height field alone.
#[test]
#[ignore]
fn generation_speed() {
    // A freeway's, with this seed.
    const TUNNEL: (i32, i32) = (2, 78);
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut cols = Vec::new();
    // A spread, then a jungle, a rainforest and a mountain range.
    let at = std::env::var("AREA").unwrap_or_default();
    let centre = match at.as_str() {
        "jungle" => Some((3, -36)),
        "rainforest" => Some((6, -33)),
        "mountains" => Some((19, -16)),
        "tunnel" => Some(TUNNEL),
        _ => None,
    };
    for j in 0..8 {
        for i in 0..8 {
            cols.push(match centre {
                Some((x, z)) => (x + i - 4, z + j - 4),
                None => (i * 37 - 140, j * 41 - 160),
            });
        }
    }
    let start = std::time::Instant::now();
    let mut n = 0;
    let mut bricks = 0;
    for &(x, z) in &cols {
        let (lo, hi) = wg.column_bounds(x, z);
        for y in (hi - 4).max(lo)..=hi {
            bricks += wg.generate(&reg, SectionPos(IVec3::new(x, y, z))).len();
            n += 1;
        }
    }
    let t = start.elapsed().as_secs_f64();
    let start = std::time::Instant::now();
    let mut acc = 0;
    for k in 0..1_000_000i64 {
        acc += wg.surface_height(k % 1000 * 10 + 20_000, k / 1000 * 10 - 30_000);
    }
    let h = start.elapsed().as_secs_f64();
    println!(
        "{n} sections, {bricks} bricks: {:.2} ms per section; surface_height {:.0} ns ({acc})",
        t * 1000.0 / n as f64,
        h * 1000.0
    );
}

/// Away from home, groves make the woods far denser than the open land.
#[test]
fn woods_are_dense() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let mut count = std::collections::HashMap::<Biome, (usize, usize)>::new();
    for j in -50..50i64 {
        for i in -50..50i64 {
            // (Far apart: biomes are big.)
            let (x, z) = (i * 13 * structures::CELL, j * 13 * structures::CELL);
            let b = wg.biome(x + structures::CELL / 2, z + structures::CELL / 2);
            let mut trees = 0;
            trees_in(&wg, (x, x + 1), (z, z + 1), |_| trees += 1);
            let e = count.entry(b).or_default();
            e.0 += 1;
            e.1 += trees;
        }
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
            let cell = superbrick_common::lattice::WorldBox {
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

/// No river water stands open to the air beside it: each wet stud
/// column's neighbours are land at least as high, or water too (lower
/// at a fall).
#[test]
fn rivers_have_no_walls_of_water() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    let wet = |x: i64, z: i64| {
        let (h, w) = (wg.surface_height(x, z), wg.water_level(x, z));
        (w > h).then_some(w)
    };
    let (mut rivers, mut walls) = (0, Vec::new());
    for (x0, z0, i, j) in
        (0..300).flat_map(|j| (0..300).flat_map(move |i| [(800, -1500, i, j), (-3500, 2000, i, j)]))
    {
        {
            let (x, z) = (x0 + i * STUD, z0 + j * STUD);
            let Some(level) = wet(x, z) else { continue };
            if level == SEA_LEVEL {
                continue;
            }
            rivers += 1;
            for (dx, dz) in [(STUD, 0), (-STUD, 0), (0, STUD), (0, -STUD)] {
                let (nx, nz) = (x + dx, z + dz);
                if wet(nx, nz).is_none() && wg.surface_height(nx, nz) < level {
                    walls.push((nx, nz));
                }
            }
        }
    }
    assert!(rivers > 100, "some river: {rivers}");
    assert!(
        walls.is_empty(),
        "{} walls of {rivers}, as at {:?}",
        walls.len(),
        &walls[..walls.len().min(5)]
    );
}

/// Falls are whole: where a river's bed ends over its next pool, water
/// comes down all the way, with no bare rock between, and no dry land
/// beside its water is lower than it.
#[test]
fn falls_are_whole() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(4, &reg);
    let (mut wet, mut falls) = (0, 0);
    // Down the mountains by the showroom, and by some tight bends.
    let around = |x: i64, z: i64, r: i64| {
        let (i, j) = (x.div_euclid(SIZE), z.div_euclid(SIZE));
        (j - r..=j + r).flat_map(move |j| (i - r..=i + r).map(move |i| (i, j)))
    };
    for (i, j) in around(8850, 43402, 8).chain(around(-3285, 8635, 2)) {
        let h = Heights::new(&wg, I64Vec3::new(i * SIZE, 0, j * SIZE));
        let top = |k: usize| (h.data[k] + PLATE / 2).div_euclid(PLATE) * PLATE;
        let edge = MAX_SLOT / STUD;
        for b in edge..h.width - edge {
            for a in edge..h.width - edge {
                let k = (b * h.width + a) as usize;
                if h.water[k] <= top(k) || h.water[k] == SEA_LEVEL {
                    continue;
                }
                wet += 1;
                for (da, db) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let n = ((b + db) * h.width + a + da) as usize;
                    let at = (h.x0 + (a + da) * STUD, h.z0 + (b + db) * STUD);
                    if h.water[n] > top(n) {
                        falls += (h.water[k] - h.water[n] >= 2 * COURSE) as usize;
                        assert!(h.water[n] >= top(k), "a gap in the fall at {at:?}");
                    } else {
                        assert!(top(n) >= h.water[k] - 2 * PLATE, "open water by {at:?}");
                    }
                }
            }
        }
    }
    assert!(wet > 5000 && falls > 50, "{wet} wet, {falls} falls");
}

/// No tree, lone or in a grove, stands in a river.
#[test]
fn trees_dont_grow_in_rivers() {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    let (mut trees, mut wet) = (0, Vec::new());
    structures::trees_in(&wg, (-12000, 12000), (-12000, 12000), |t| {
        trees += 1;
        if wg.by_river_any(t.x, t.z, t.width / STUD) {
            wet.push((t.x, t.z));
        }
    });
    assert!(trees > 100, "{trees} trees");
    assert!(
        wet.is_empty(),
        "{} trees in rivers: {:?}",
        wet.len(),
        &wet[..wet.len().min(5)]
    );
}

/// A castle has a gate wherever a road comes up to its walls (each at the
/// middle of a side), and some do on more sides than the front.
#[test]
fn castles_have_gates_where_roads_come_in() {
    let seed = 1;
    let (mut castles, mut more) = (0, 0);
    for tz in -12..12 {
        for tx in -12..12 {
            let t = towns::town(seed, tx, tz);
            let Some(t) = t.as_ref() else { continue };
            if t.kind != towns::Kind::Castle {
                continue;
            }
            castles += 1;
            let sides = roads::sides_reached(seed, t);
            let (mx, mz) = (t.x0 + t.size / 2, t.z0 + t.size / 2);
            let out = 2 * STUD;
            let points = [
                (mx, t.z0 - out),
                (mx, t.z0 + t.size + out),
                (t.x0 - out, mz),
                (t.x0 + t.size + out, mz),
            ];
            for (k, &(x, z)) in points.iter().enumerate() {
                let paved = (-2..=2).any(|d| {
                    let (x, z) = if k < 2 {
                        (x + d * STUD, z)
                    } else {
                        (x, z + d * STUD)
                    };
                    roads::paving(seed, x, z).is_some()
                });
                assert!(
                    !paved || sides[k],
                    "castle at ({}, {}): a road at side {k} but no gate",
                    t.x0,
                    t.z0
                );
            }
            more += sides[1..].iter().any(|&s| s) as i32;
        }
    }
    assert!(
        castles > 0 && more > 0,
        "{castles} castles, {more} with gates beyond the front"
    );
}

/// Every rope of a suspension bridge is tied to a stud at both ends, and
/// has nothing in its way.
#[test]
fn bridge_ropes_are_tied_to_studs() {
    use superbrick_common::cable::{self, CableKind};
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(SEED, &reg);
    let bridges = roads::bridge_sample(SEED, 12);
    let (_, at) = bridges
        .iter()
        .find(|b| b.0.contains("Suspension"))
        .expect("a suspension bridge near spawn");
    let mid = SectionPos::containing(*at).0;
    let mut world = superbrick_common::world::World::new();
    for z in -2..=2 {
        for y in -1..=1 {
            for x in -2..=2 {
                let p = SectionPos(mid + IVec3::new(x, y, z));
                world.insert_section(p, wg.generate(&reg, p));
            }
        }
    }
    let ropes = world.cables_near(SectionPos(mid), 1);
    assert!(ropes.len() > 20, "{} ropes", ropes.len());
    for c in ropes {
        assert_eq!(c.kind(), CableKind::Rope);
        for (p, d) in [(c.a(), c.dir_a()), (c.b(), c.dir_b())] {
            let mut tied = false;
            let inside = p - d.vec().as_i64vec3();
            let cell = superbrick_common::lattice::WorldBox {
                min: inside,
                max: inside + 1,
            };
            world.query(&reg, cell, |_, b| {
                tied |=
                    cable::exits_of(&reg, &b, CableKind::Rope).is_some_and(|e| e.contains(&(p, d)));
            });
            assert!(tied, "{c:?} isn't tied at {p}");
        }
        let (_, clear) = c.path(c.a(), |x, z, lo, hi| {
            cable::column_top(&reg, &world, x, z, lo, hi)
        });
        assert!(clear, "{c:?} is in something's way");
    }
}
