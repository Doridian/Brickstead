use std::collections::HashSet;

use brickstead_common::colour::{BARK, BARK_DARK, BIRCH, LEAF, LEAF_DARK, LEAF_LIGHT, ROCK, SOIL};
use brickstead_common::shape::ShapeRegistry;

use super::ground::raise_towns;
use super::*;
use brickstead_worldgen::towns;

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
    let reach = brickstead_server::STREAM_RADIUS as f64;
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
        let m = mesh(&wg, LodKey::new(Layer::Ground, level, -1, 2), &[]);
        let top_area: i64 = m
            .mesh
            .quads
            .iter()
            .filter(|q| q.face() == 2)
            // Trees and rocks are drawn too up to `TREE_LEVEL`.
            .filter(|q| {
                level > TREE_LEVEL
                    || ![LEAF_DARK, LEAF_LIGHT, LEAF, BARK, BARK_DARK, BIRCH, ROCK]
                        .iter()
                        .any(|c| q.colour == c.0 as u32)
            })
            .map(|q| q.area())
            .sum();
        let steps = (20 << (level - 1)) / m.scale as i64;
        let cells = (CELLS * CELLS) as i64;
        assert_eq!(top_area, cells * steps * steps, "level {level}");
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
    let key = LodKey::new(
        Layer::Ground,
        1,
        (t.x0 + t.size / 2).div_euclid(span) as i32,
        (t.z0 + t.size / 2).div_euclid(span) as i32,
    );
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
    use brickstead_worldgen::realms::{Isle, isles_round};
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
                    let key = LodKey::new(Layer::Sky, level, x as i32, z as i32);
                    let m = mesh(&wg, key, &[]);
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

/// Node `key`, with `changed` sections as `cubes` says for each cube (its
/// middle, in units).
fn with_built(
    wg: &WorldGen,
    key: LodKey,
    changed: &[SectionPos],
    cubes: impl Fn(I64Vec3) -> Option<Colour>,
) -> LodMesh {
    use brickstead_common::far::{Grid, Shown, side};
    let one = |&pos: &SectionPos| {
        let mut grid = Grid::new(key.level);
        let (n, cube) = (side(key.level), key.cell() / 2);
        for k in 0..n * n * n {
            let (x, y, z) = (k % n, k / n % n, k / n / n);
            let c = I64Vec3::new(x as i64, y as i64, z as i64);
            grid.set(x, y, z, cubes(pos.origin() + c * cube + cube / 2));
        }
        let lights = Vec::new();
        (pos, Shown { grid, lights }.pack().into())
    };
    mesh(wg, key, &changed.iter().map(one).collect::<Vec<_>>())
}

/// Whether anything one looks down on is over each half of a cell.
fn is_covered(m: &LodMesh, key: LodKey) -> bool {
    let unit = m.scale as i64;
    let half = key.cell() / 2;
    let n = 2 * CELLS as i64;
    let mut all = vec![false; (n * n) as usize];
    for q in m.mesh.quads.iter().filter(|q| q.face() == 2) {
        let [x, z] = [q.pos & 1023, q.pos >> 20 & 1023].map(|v| v as i64 * unit);
        let [d, w] = [q.size & 1023, q.size >> 10 & 1023].map(|v| v as i64 * unit);
        for j in (z / half..(z + d) / half).filter(|j| *j < n) {
            for i in (x / half..(x + w) / half).filter(|i| *i < n) {
                all[(j * n + i) as usize] = true;
            }
        }
    }
    all.iter().all(|c| *c)
}

/// The sections of column (x, z) from what's `under` its lowest ground to
/// what's over the highest.
fn surface(wg: &WorldGen, x: i32, z: i32, under: i32) -> Vec<SectionPos> {
    let (lo, hi) = wg.column_bounds(x, z);
    let at = |y| SectionPos(IVec3::new(x, y, z));
    (lo - under..=hi).map(at).collect()
}

#[test]
fn a_tower_stands_in_the_distance_and_the_land_round_it_stays() {
    use brickstead_common::colour::RED;
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let key = LodKey::new(Layer::Ground, 3, 0, 0);
    let top = wg.surface_height(700, 700);
    let pos = SectionPos::containing(I64Vec3::new(700, top + 1500, 700));
    let tower = |p: I64Vec3| (p.x < 760 && p.z < 760).then_some(RED);
    let m = with_built(&wg, key, &[pos], tower);
    let red = |m: &LodMesh, face: u8| {
        let all = m.mesh.quads.iter().filter(|q| q.face() == face);
        all.filter(|q| q.colour == RED.0 as u32).count()
    };
    let without = mesh(&wg, key, &[]);
    for face in 0..6 {
        assert_eq!(red(&m, face), red(&without, face) + 1, "face {face}");
    }
    assert_eq!(m.mesh.quads.len(), without.mesh.quads.len() + 6);
    assert!(is_covered(&m, key));
}

#[test]
fn a_hole_has_a_floor_and_walls() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    for level in 1..=MAX_LEVEL {
        // All of the ground there is in one column of sections, taken out.
        let key = LodKey::new(Layer::Ground, level, 0, 0);
        let hole = surface(&wg, 0, 0, 0);
        let m = with_built(&wg, key, &hole, |_| None);
        assert!(is_covered(&m, key), "level {level}");
        let floor = hole[0].origin().y;
        let y = |q: &Quad| (q.pos >> 10 & 1023) as i64 * m.scale as i64 + m.origin.y as i64;
        let tops = m.mesh.quads.iter().filter(|q| q.face() == 2);
        assert!(tops.map(y).any(|y| y == floor), "level {level}");
        if level == 1 {
            continue; // (All of it's gone, and its neighbours have walls.)
        }
        // It's at the node's corner: open to the two sides within.
        let [mut x, mut z] = [0, 0];
        for q in m.mesh.quads.iter() {
            let [i, k] = [q.pos & 1023, q.pos >> 20 & 1023].map(|v| v as i64 * m.scale as i64);
            x += i64::from(q.face() == 1 && i == 640 && k < 640 && y(q) < floor + 640);
            z += i64::from(q.face() == 5 && k == 640 && i < 640 && y(q) < floor + 640);
        }
        assert!(x > 0 && z > 0, "level {level}: {x} and {z} walls");
    }
}

/// What the server makes of land as it was generated looks as the client has
/// it, near enough.
#[test]
fn land_as_it_was_takes_its_own_place() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let top = |x, z| wg.surface_height(x, z);
    for (level, x, z) in (1..=MAX_LEVEL).flat_map(|l| [(l, 0, 0), (l, 3, -2), (l, -5, 7)]) {
        let key = LodKey::new(Layer::Ground, level, x, z);
        let span = key.span();
        let some = surface(&wg, x * span + span / 2, z * span + span / 2, 1);
        let ground = |p: I64Vec3| {
            let h = top(p.x, p.z);
            (p.y < h.max(SEA_LEVEL)).then_some(if p.y < h { SOIL } else { ROCK })
        };
        let m = with_built(&wg, key, &some, ground);
        assert!(is_covered(&m, key), "level {level} at {x}, {z}");
    }
}

#[test]
fn open_sea_stays_as_it_was_beside_whats_built_in_it() {
    use brickstead_common::colour::{RED, WATER};
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let sea = |m: &LodMesh| -> i64 {
        let tops = m
            .mesh
            .quads
            .iter()
            .filter(|q| q.colour >> 16 & SEA_TOP != 0);
        tops.map(|q| q.area() * (m.scale as i64).pow(2)).sum()
    };
    let mut near = (-60..60).flat_map(|z| (-60..60).map(move |x| (x, z)));
    let node = |(x, z)| LodKey::new(Layer::Ground, 1, x, z);
    let all_sea = |at: &(i32, i32)| {
        let mid = |v: i32| v as i64 * 640 + 320;
        wg.surface_height(mid(at.0), mid(at.1)) < SEA_LEVEL - 100
            && sea(&mesh(&wg, node(*at), &[])) == 640 * 640
    };
    let (x, z) = near.find(all_sea).expect("sea");
    let key = node((x, z));
    let pos = SectionPos(IVec3::new(x, -1, z));
    let o = pos.origin();
    // A pier, with the sea round it.
    let pier = |p: I64Vec3| match p.x < o.x + 40 {
        true => Some(RED),
        false => (p.y < SEA_LEVEL).then_some(WATER),
    };
    let m = with_built(&wg, key, &[pos], pier);
    assert_eq!(sea(&m), 600 * 640);
    assert!(m.water_quads() > 0);
}

/// How many faces of land in node `key` a lamp at `at` lights that weren't
/// lit without it, `over` it a roof or not.
fn newly_lit(wg: &WorldGen, key: LodKey, at: I64Vec3, over: bool) -> usize {
    use brickstead_common::far::{Grid, Light, Shown, side};
    let pos = SectionPos::containing(at);
    let (n, cube) = (side(key.level), key.cell() / 2);
    let sent = |lights: Vec<Light>| {
        let mut grid = Grid::new(key.level);
        for k in 0..n * n * n {
            let (x, y, z) = (k % n, k / n % n, k / n / n);
            let c = I64Vec3::new(x as i64, y as i64, z as i64);
            let roof = over && (c * cube).y > (at - pos.origin()).y + 3 * cube;
            grid.set(x, y, z, roof.then_some(ROCK));
        }
        vec![(pos, Shown { grid, lights }.pack().into())]
    };
    let lit = |m: &LodMesh| {
        let quads = m.mesh.quads.iter().filter(|q| !is_water(q));
        quads.filter(|q| q.colour >> 16 != 0).count()
    };
    let lamp = Light {
        at: (at - pos.origin()).to_array().map(|v| v as i16),
        lamps: 1,
        fire: false,
    };
    let with = lit(&mesh(wg, key, &sent(vec![lamp])));
    with.saturating_sub(lit(&mesh(wg, key, &sent(vec![]))))
}

fn is_water(q: &Quad) -> bool {
    use brickstead_common::colour::{AETHER, ICE, LAVA, WATER};
    [WATER, ICE, LAVA, AETHER].contains(&Colour(q.colour as u16))
}

#[test]
fn a_lamp_somebody_built_lights_the_land_round_it_from_afar() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    // On dry land, low in its section, by the border of two nodes.
    let dry = (0..4000)
        .map(|k| (k * 10_240 + 10_200, 300))
        .find(|&(x, z)| {
            let h = wg.surface_height(x, z);
            h > SEA_LEVEL + 60 && h.rem_euclid(640) < 200
        });
    let (x, z) = dry.expect("dry land");
    let at = I64Vec3::new(x, wg.surface_height(x, z) + 40, z);
    for level in 1..=MAX_LEVEL {
        let key = LodKey::of(SectionPos::containing(at), level);
        let beside = LodKey::new(Layer::Ground, level, key.x + 1, key.z);
        for key in [key, beside] {
            let n = newly_lit(&wg, key, at, false);
            assert_eq!(n > 0, level <= GLOW_LEVEL, "{key:?}: {n} faces");
        }
    }
    let key = LodKey::of(SectionPos::containing(at), 1);
    assert_eq!(newly_lit(&wg, key, at, true), 0, "through its roof");
}

/// What a tree is from afar stands where the real one does.
#[test]
fn trees_have_their_tiers_from_afar() {
    use brickstead_worldgen::{Tree, tree_boxes_in, trees_in};
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let (mut trees, mut boxes): (Vec<Tree>, Vec<_>) = Default::default();
    let area = (-12_800, 12_800);
    trees_in(&wg, area, area, |t| trees.push(t));
    tree_boxes_in(&wg, area, area, |lo, hi, c| boxes.push((lo, hi, c)));
    assert!(trees.len() > 50, "{} trees", trees.len());
    for t in &trees {
        let mid = (t.x + t.width / 2, t.z + t.width / 2);
        let here = boxes
            .iter()
            .filter(|(lo, hi, _)| (lo.x..hi.x).contains(&mid.0) && (lo.z..hi.z).contains(&mid.1));
        let here: Vec<_> = here.collect();
        assert!(here.iter().any(|b| b.2 == t.bark), "no trunk: {t:?}");
        assert!(here.iter().any(|b| b.2 == t.leaves), "no leaves: {t:?}");
        let top = here.iter().map(|b| b.1.y).max().expect("some");
        let off = top - (t.ground + t.trunk + t.crown);
        assert!(off.abs() <= 24, "{off} too high: {t:?}");
    }
}

#[test]
fn a_skybridge_is_seen_from_afar_until_somebody_breaks_it() {
    let wg = WorldGen::new(1, &ShapeRegistry::builtin());
    let (x, z) = ((-41_000, -19_000), (-63_000, -41_000));
    let mut all = Vec::new();
    brickstead_worldgen::city::bridges(1, x, z, |b| all.push(b));
    // (One that's in a single section, all three boxes of it.)
    let one = all.chunks(3).find(|b| {
        let (lo, hi) = (b[0].0, b[2].1 - 1);
        SectionPos::containing(lo) == SectionPos::containing(hi)
    });
    let &[floor, _, roof] = one.expect("there are some") else {
        panic!("they're of three boxes");
    };
    let pos = SectionPos::containing(floor.0);
    let key = LodKey::new(Layer::Ground, 1, pos.0.x, pos.0.z);
    // How many tops there are right over the bridge's middle, at its roof.
    let roofs = |m: &LodMesh| {
        let unit = m.scale as i64;
        let o = m.origin.as_i64vec3();
        let p = ((floor.0 + roof.1) / 2 - o) / unit;
        let over = |q: &&Quad| {
            let [x, y, z] = [q.pos, q.pos >> 10, q.pos >> 20].map(|v| (v & 1023) as i64);
            let [d, w] = [q.size & 1023, q.size >> 10 & 1023].map(|v| v as i64);
            let y = o.y + y * unit;
            let inside = (x..x + w).contains(&p.x) && (z..z + d).contains(&p.z);
            q.face() == 2 && inside && (y - roof.1.y).abs() <= 2 * unit
        };
        m.mesh.quads.iter().filter(over).count()
    };
    assert!(roofs(&mesh(&wg, key, &[])) > 0);
    assert_eq!(roofs(&with_built(&wg, key, &[pos], |_| None)), 0);
}
