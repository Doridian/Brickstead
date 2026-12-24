use std::collections::HashSet;

use superbrick_common::colour::{BARK, LEAF, LEAF_DARK, LEAF_LIGHT, ROCK, SOIL};
use superbrick_common::shape::ShapeRegistry;

use super::ground::raise_towns;
use super::*;
use superbrick_worldgen::towns;

/// Area of the node's footprint, in columns², covered by `keys`.
fn coverage(keys: &[LodKey]) -> HashSet<IVec2> {
    let mut cols = HashSet::new();
    for k in keys {
        for z in 0..k.span() {
            for x in 0..k.span() {
                assert!(
                    cols.insert(IVec2::new(k.x * k.span() + x, k.z * k.span() + z)),
                    "{k:?} overlaps another node"
                );
            }
        }
    }
    cols
}

#[test]
fn selection_tiles_without_overlap() {
    let cam = DVec3::new(1234.0, 0.0, -5678.0);
    let c = (DVec2::new(cam.x, cam.z) / 640.0).floor().as_ivec2();
    let keys = select(Layer::Ground, cam);
    let cols = coverage(&keys);
    // Everything near is covered.
    for z in -40..=40 {
        for x in -40..=40 {
            let col = c + IVec2::new(x, z);
            assert!(cols.contains(&col), "{col}");
        }
    }
    for (i, a) in keys.iter().enumerate() {
        assert!(!keys[..i].iter().any(|b| a.overlaps(*b)), "{a:?}");
    }
    // By single columns as far as there's full detail, coarser further
    // out.
    let reach = superbrick_server::STREAM_RADIUS as f64;
    let p = DVec2::new(cam.x, cam.z) / 640.0;
    assert!(
        keys.iter()
            .all(|k| k.level == 1 || k.distance_to(p) > reach)
    );
    let near = keys.iter().filter(|k| k.level == 1).count();
    assert!(near > 0 && keys.iter().any(|k| k.level == MAX_LEVEL));
}

/// Wherever the camera is in its column, all that the fade takes in is
/// meshed: its whole neighbourhood is sent.
#[test]
fn detail_reaches_past_its_fade() {
    let (least, most) = crate::graphics::DISTANCE;
    for r in least as i32..=most as i32 {
        let sent = |c: IVec2| c.length_squared() <= r * r;
        let round = |r: i32| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| IVec2::new(x, z)));
        for col in round(r + 1).filter(|&c| !round(1).all(|d| sent(c + d))) {
            let off = (col.abs().as_dvec2() - 1.0).max(DVec2::ZERO).length();
            assert!(off * SECTION_SIZE as f64 >= fade_for(r).1, "{col} of {r}");
        }
    }
}

#[test]
fn a_node_has_tops_everywhere() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    for level in [1, 3, MAX_LEVEL] {
        let m = mesh(
            &wg,
            LodKey {
                layer: Layer::Ground,
                level,
                x: -1,
                z: 2,
            },
        );
        let top_area: i64 = m
            .mesh
            .quads
            .iter()
            .filter(|q| q.face() == 2)
            // Trees and rocks are drawn too up to `TREE_LEVEL`.
            .filter(|q| {
                level > TREE_LEVEL
                    || ![LEAF_DARK, LEAF_LIGHT, LEAF, BARK, ROCK]
                        .iter()
                        .any(|c| q.colour == c.0 as u32)
            })
            .map(|q| q.area())
            .sum();
        assert_eq!(top_area, (CELLS * CELLS) as i64, "level {level}");
        assert!(
            m.mesh.quads.len() < CELLS * CELLS * 2,
            "level {level}: poorly merged"
        );
    }
}

#[test]
fn towns_stand_in_the_distance() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    // (A station: its whole square's paved.)
    let near = (-20..=20).flat_map(|z| (-20..=20).map(move |x| (x, z)));
    let t = near
        .map(|(x, z)| towns::town(1, x, z))
        .find(|t| (t.as_ref().as_ref()).is_some_and(|t| t.kind == towns::Kind::Station))
        .expect("a station");
    let t = t.as_ref().as_ref().expect("a station");
    let span = SECTION_SIZE as i64;
    let key = LodKey {
        layer: Layer::Ground,
        level: 1,
        x: (t.x0 + t.size / 2).div_euclid(span) as i32,
        z: (t.z0 + t.size / 2).div_euclid(span) as i32,
    };
    const B: usize = CELLS + 2;
    let (mut heights, mut tops, mut sides) = ([i64::MIN; B * B], [0; B * B], [SOIL.0; B * B]);
    raise_towns(&wg, key, &mut heights, &mut tops, &mut sides);
    let ground = t.ground.div_euclid(key.cell());
    let tall = heights.iter().filter(|&&h| h > ground + 8).count();
    let paved = heights
        .iter()
        .filter(|&&h| h >= ground - 1 && h <= ground + 1)
        .count();
    assert!(tall > 20, "only {tall} cells of buildings");
    assert!(paved > 20, "only {paved} cells of streets");
    assert!(
        sides.iter().filter(|&&c| c != SOIL.0).count() > tall,
        "walls keep earth's colour"
    );
}

/// A heavenly city is there from afar, with its towers over it, and at no
/// distance too much to draw.
#[test]
fn a_heavenly_city_is_seen_from_afar() {
    use superbrick_worldgen::realms::{Isle, isles_round};
    let wg = WorldGen::new(55, &ShapeRegistry::builtin());
    let isles = isles_round(55, (0.0, 0.0), 60_000.0);
    let of = |city: bool| {
        let mut all = isles.iter();
        all.find(|i| (i.0 == Isle::City) == city && i.2 > 1500.0)
            .expect("a large island")
            .1
    };
    let (city, isle) = (of(true), of(false));
    for level in 1..=MAX_LEVEL {
        let mut out = Vec::new();
        for at in [city, isle] {
            // All the nodes that are over it.
            let span = CELLS as i64 * (20 << (level - 1));
            let (x, z) = (at.x as i64, at.z as i64);
            let r = 2500;
            let (mut n, mut quads, mut most, mut top) = (0, 0, 0, f64::MIN);
            let t = std::time::Instant::now();
            for x in (x - r).div_euclid(span)..=(x + r).div_euclid(span) {
                for z in (z - r).div_euclid(span)..=(z + r).div_euclid(span) {
                    let key = LodKey {
                        layer: Layer::Sky,
                        level,
                        x: x as i32,
                        z: z as i32,
                    };
                    let m = mesh(&wg, key);
                    n += 1;
                    quads += m.mesh.quads.len();
                    most = most.max(m.mesh.quads.len());
                    for q in &m.mesh.quads {
                        let y = (q.pos >> 10 & 1023) as f64 * m.scale as f64 + m.origin.y;
                        // (Those over it, where others float higher, don't count.)
                        if y < at.y + 1700.0 {
                            top = top.max(y);
                        }
                    }
                }
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
            out.push((n, quads, most, top - at.y, ms));
        }
        println!("level {level}, city: {:?}, isle: {:?}", out[0], out[1]);
        assert!(out[0].3 > 700.0, "level {level}: no towers");
        assert!(
            out[0].2 < 40_000,
            "level {level}: {} quads in a node",
            out[0].2
        );
    }
}
