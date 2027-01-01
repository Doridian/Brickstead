use std::sync::atomic::{AtomicUsize, Ordering};

use glam::IVec3;

use super::columns::Heights;
use super::*;
use brickstead_common::encode::{SectionMeta, encode};
use brickstead_common::section::{BrickFlags, Section};
use brickstead_common::world::World;

mod built;
mod land;
mod water;

pub(crate) use water::*;

const SEED: u64 = 0x5eed;

fn blob(reg: &ShapeRegistry, wg: &WorldGen, pos: SectionPos) -> Vec<u8> {
    encode(&wg.generate(reg, pos), reg, SectionMeta::default())
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// `f` of each of `all`, in order: shared out among a few threads, for
/// sweeps that would take one of them a minute.
pub(crate) fn on_each<T: Sync, R: Send>(all: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        std::iter::from_fn(|| {
            let i = next.fetch_add(1, Ordering::Relaxed);
            Some((i, f(all.get(i)?)))
        })
        .collect::<Vec<_>>()
    };
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8).map(|_| s.spawn(work)).collect();
        let done = threads.into_iter().map(|t| t.join());
        done.flat_map(|r| r.unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    out.sort_by_key(|r| r.0);
    out.into_iter().map(|r| r.1).collect()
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
    // arch, a city, the village by spawn, and a tunnel's front. And the deep:
    // chimneys low and high, its rock, where the ground ends, and a way in.
    // And a castle, its keep and its moat. One of each kind of storey of the
    // backrooms and one from far down, the way in from hell, and rocks in
    // space, in their middle and at their edge. And a railway's station and
    // its bend on a bridge.
    let well = realms::rooms::entry_near(SEED, 0.0, 0.0).expect("a way in");
    let (lo, hi) = (I64Vec3::ZERO, I64Vec3::new(20_000, 95_000, 20_000));
    let rocks = realms::space::Rock::near(SEED, lo, hi);
    assert!(rocks.len() > 3);
    let rocks = rocks[..4].iter().flat_map(|r| {
        let (from, to) = r.bounds();
        [0.5, 0.2].map(|k| from.lerp(to, k).floor().as_i64vec3())
    });
    let rooms = (1..=6)
        .chain([100_000])
        .map(|d| I64Vec3::new(d * 1234, realms::rooms::TOP - d * 640 + 20, -d * 2345))
        .chain([I64Vec3::new(well.x * 10, well.top, well.z * 10)]);
    for (k, p) in [
        I64Vec3::new(-5948, 600, -26863),
        I64Vec3::new(-13211, -2600, -19559),
        I64Vec3::new(-9850, 1800, -9350),
        I64Vec3::new(-9100, 0, 10950),
        I64Vec3::new(-5735, -708, -703),
        I64Vec3::new(-6010, 55, -4071),
        I64Vec3::new(-5435, 54_580, -3055),
        I64Vec3::new(-5400, -23_100, -7900),
        I64Vec3::new(-6095, -23_064, -5405),
        I64Vec3::new(11_200, 55_184, -13_640),
        I64Vec3::new(641, 55_052, -3215),
        I64Vec3::new(-4848, 53_309, 7),
        I64Vec3::new(5400, -60, 32_400),
        I64Vec3::new(2700, 110, 1500),
        I64Vec3::new(-40_690, 260, -4890),
        I64Vec3::new(1780, -18_750, 1994),
        I64Vec3::new(2791, -900, 2141),
        I64Vec3::new(5000, -10_000, 5000),
        I64Vec3::new(700, FLOOR - 40, 700),
        I64Vec3::new(2187, -20_440, 2106),
        I64Vec3::new(9250, 100, 5920),
        I64Vec3::new(9200, 0, 5400),
        I64Vec3::new(-9300, 260, 28_800),
        I64Vec3::new(-7800, 250, 29_000),
    ]
    .into_iter()
    .chain(rooms)
    .chain(rocks)
    .enumerate()
    {
        let pos = SectionPos::containing(p);
        hash ^= fnv1a(&blob(&reg, &wg, pos)).rotate_left(11 + k as u32);
    }
    assert_eq!(GEN_VERSION, 7);
    assert_eq!(
        hash, 0x6637_61b9_d7ce_e9bd,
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
                    let brick = brickstead_common::world::Brick {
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

    // It goes on into the deep's rock, with no bedrock between.
    let floor = SectionPos::containing(I64Vec3::new(0, FLOOR, 0));
    let bottom = wg.generate(&reg, floor);
    let of = |c| bottom.iter().any(|(_, b)| b.kind.colour == c);
    assert!(of(colour::BASALT) && of(colour::DEEP_ROCK) && !of(colour::BLACK));
}

/// The top of every stud column is the surface height rounded to the
/// nearest plate, but for where a cave comes out.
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
    let (xs, zs) = ((origin.x, origin.x + SIZE), (origin.z, origin.z + SIZE));
    let carver = underground::Carver::new(&wg, xs, zs);
    let mut checked = 0;
    for cz in 0..SIZE / STUD {
        for cx in (0..SIZE / STUD).step_by(3) {
            let (x, z) = (origin.x + cx * STUD, origin.z + cz * STUD);
            let h = wg.surface_height(x + STUD / 2, z + STUD / 2);
            let top = (h + PLATE / 2).div_euclid(PLATE) * PLATE;
            // (Nor where a cave comes out.)
            if h < lo + COURSE || h >= hi - COURSE || carver.open(x, top - PLATE, z) {
                continue;
            }
            let column = brickstead_common::lattice::WorldBox {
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
                    let brick = brickstead_common::world::Brick {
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
                tree_bricks.push(brickstead_common::world::Brick {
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
    let inner = |b: &brickstead_common::world::Brick| {
        let o = surface.origin();
        (b.pos.x - o.x).abs() < 600 && (b.pos.z - o.z).abs() < 600
    };
    let tree_bricks_all = tree_bricks.clone();
    let inner: Vec<_> = tree_bricks.into_iter().filter(inner).collect();
    assert!(inner.len() >= 6, "only {} tree bricks", inner.len());
    let grey = tree_bricks_all
        .iter()
        .filter(|b| b.kind.colour == brickstead_common::colour::ROCK_LIGHT)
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
    let falling = brickstead_common::connect::unsupported(&reg, &world, &inner);
    assert!(falling.is_empty(), "{} unsupported groups", falling.len());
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
    // A spread, then a jungle, a rainforest, a mountain range and where a
    // railway leaves its city on a bridge.
    let at = std::env::var("AREA").unwrap_or_default();
    let centre = match at.as_str() {
        "jungle" => Some((3, -36)),
        "rainforest" => Some((6, -33)),
        "mountains" => Some((19, -16)),
        "tunnel" => Some(TUNNEL),
        "railway" => Some((-13, 45)),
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
    // (The first time round, all that's planned there is as well.)
    let all = || {
        let start = std::time::Instant::now();
        let (mut n, mut bricks) = (0, 0);
        for &(x, z) in &cols {
            let (lo, hi) = wg.column_bounds(x, z);
            for y in (hi - 4).max(lo)..=hi {
                bricks += wg.generate(&reg, SectionPos(IVec3::new(x, y, z))).len();
                n += 1;
            }
        }
        (n, bricks, start.elapsed().as_secs_f64() * 1000.0 / n as f64)
    };
    let (n, bricks, first) = all();
    let (_, _, again) = all();
    let start = std::time::Instant::now();
    let mut acc = 0;
    for k in 0..1_000_000i64 {
        acc += wg.surface_height(k % 1000 * 10 + 20_000, k / 1000 * 10 - 30_000);
    }
    let h = start.elapsed().as_secs_f64();
    println!(
        "{n} sections, {bricks} bricks: {first:.2} ms each, then {again:.2}; surface_height {:.0} ns ({acc})",
        h * 1000.0
    );
}
