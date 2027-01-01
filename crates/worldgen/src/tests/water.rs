//! The sea, rivers, falls.

use super::*;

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
                    let brick = brickstead_common::world::Brick {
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
    let column = brickstead_common::lattice::WorldBox {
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
    let q = brickstead_common::water::Q;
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
    let q = brickstead_common::water::Q;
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
pub(crate) fn build_around(reg: &ShapeRegistry, wg: &WorldGen, x: i64, z: i64) -> (World, i64) {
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
                    let brick = brickstead_common::world::Brick {
                        kind: b.kind,
                        pos: pos.origin() + b.pos.get().as_i64vec3(),
                        orient: b.orient,
                        flags: b.flags,
                        state: b.state,
                    };
                    if let Err(e) = world.place(reg, brick) {
                        let name = &reg.get(brick.kind.shape).unwrap().name;
                        let bounds = |b: &brickstead_common::world::Brick| {
                            let pb = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
                            (b.pos + pb.min.as_i64vec3(), b.pos + pb.max.as_i64vec3())
                        };
                        eprintln!("new {name} {:?}", bounds(&brick));
                        let other = match e {
                            brickstead_common::world::PlaceError::Overlap(r) => {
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

/// Where the land's cut away to fit under a bridge, the river still runs.
#[test]
fn a_river_runs_on_under_a_bridge() {
    let seed = 154415763;
    let wg = WorldGen::new(seed, &ShapeRegistry::builtin());
    let (mut wet, mut under) = (0, 0);
    for j in -40..40 {
        for i in -40..40 {
            let (x, z) = (102715 + i * STUD, 32477 + j * STUD);
            if crate::roads::bridged(seed, x, z) && wg.by_river_any(x, z, 1) {
                under += 1;
                wet += wg.far(x, z).water.is_some() as i32;
            }
        }
    }
    // (Some of it is banks: with the cuts left dry it'd be two thirds.)
    assert!(under > 50 && wet * 5 > under * 4, "{wet} of {under}");
}
