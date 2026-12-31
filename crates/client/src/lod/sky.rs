//! The isles of the sky from afar, with the aether under them.

use brickstead_worldgen::realms::{Isles, Sheet};

use super::built::Seeded;
use super::*;

/// Cells per node side, with a one-cell border.
const B: i64 = CELLS as i64 + 2;

/// Aether in a cell: from and to (in parts), and whether it rises free.
type Wet = (i32, i32, bool);

/// Build a node of the sky: its islands' tops, undersides and sides, and
/// what stands on them.
pub(super) fn mesh(wg: &WorldGen, key: LodKey) -> (LodMesh, Seeded) {
    let cell = key.cell();
    let (ox, oz) = key.origin();
    let n = CELLS as i64;
    let size = n * cell;
    let near = |v: i64| (v - 2 * cell, v + size + 2 * cell);
    let isles = Isles::near(wg.seed(), near(ox), near(oz));
    let empty = |scale| LodMesh {
        origin: DVec3::new(ox as f64, 0.0, oz as f64),
        scale,
        mesh: SectionMesh::default(),
        lights: Vec::new(),
    };
    // The slabs of each cell, with a one-cell border, from and to in
    // cells, which island's they are, and whether they're bare on top: a
    // cave's over them, or it's the face of a cliff.
    let ground: Vec<Vec<Sheet>> = (0..B * B)
        .map(|k| {
            let at = |o: i64, i: i64| o + (i - 1) * cell + cell / 2;
            isles.at(at(ox, k % B), at(oz, k / B))
        })
        .collect();
    let cities = isles.cities(near(ox), near(oz));
    let slabs: Vec<Vec<(i32, i32, usize, bool)>> = (0..B * B)
        .map(|k| {
            let at = |o: i64, i: i64| o + (i - 1) * cell + cell / 2;
            let under = cities.under(at(ox, k % B), at(oz, k / B), cell);
            let sheets = ground[k as usize].iter();
            sheets
                .map(|s| {
                    let lo = (s.bottom + cell / 2).div_euclid(cell);
                    let top = under.filter(|u| (s.bottom..s.top).contains(u));
                    let hi = match top {
                        Some(under) => under.div_euclid(cell),
                        None => (s.top + cell / 2).div_euclid(cell),
                    };
                    let hi = hi.max(lo + 1);
                    let steep = [k - 1, k + 1, k - B, k + B].iter().any(|&k| {
                        let beside = ground.get(k as usize).into_iter().flatten();
                        s.steep(beside, cell)
                    });
                    (lo as i32, hi as i32, s.of, s.cave || steep)
                })
                .collect()
        })
        .collect();
    // Bridges, each box in the node its middle's in.
    let mut spans = Vec::new();
    if key.level <= TREE_LEVEL {
        for bridge in realms::bridges(wg.seed(), (ox, ox + size), (oz, oz + size)) {
            spans.extend(bridge.boxes().filter(|(a, b, _)| {
                let mid = (*a + *b) / 2.0;
                (ox..ox + size).contains(&(mid.x as i64))
                    && (oz..oz + size).contains(&(mid.z as i64))
            }));
        }
    }
    let lowest = spans
        .iter()
        .map(|(a, ..)| (a.y as i64).div_euclid(cell) as i32);
    // Drawn in parts of a cell, so what stands on them keeps its shape.
    let part = if key.level == 1 { 2 } else { 4 };
    let unit = cell / part;
    let built = (!cities.is_empty())
        .then(|| city::Columns::new(&cities, (ox, oz), unit, (n * part) as i32));
    let low = built.as_ref().and_then(|b| b.lowest());
    let low = low.map(|y| y.div_euclid(part as i32));
    let lows = slabs.iter().flatten().map(|s| s.0).chain(lowest).chain(low);
    let Some(base) = lows.min() else {
        return (empty(cell as f32), Seeded::default());
    };
    let at = |i: i64, j: i64| &slabs[((j + 1) * B + i + 1) as usize];
    let part = part as i32;
    let mut quads = Vec::new();
    // Aether under them, and where it pours up: as far as it's level with
    // the parts drawn in. Over the colour: how high it's gone (in parts),
    // and a bit to say it rises free, as in `water_faces`.
    let wet: Vec<Option<Wet>> = (0..B * B)
        .map(|k| {
            let at = |o: i64, i: i64| o + (i - 1) * cell + cell / 2;
            let (lo, hi, free) = isles.aether(at(ox, k % B), at(oz, k / B)).next()?;
            let y = |v: i64| (v + unit / 2).div_euclid(unit) as i32 - base * part;
            let lo = y(lo).max(0);
            Some((lo, y(hi).max(lo + 1), free))
        })
        .collect();
    aether_faces(&wet, part, &mut quads);
    // Tops and undersides, merged along x.
    for j in 0..n {
        for i in 0..n {
            for &(lo, hi, of, bare) in at(i, j) {
                let (turf, rock) = isles.colours(of);
                let turf = if bare { rock } else { turf };
                for (level, face, colour, top) in [(hi, 2, turf, true), (lo, 3, rock, false)] {
                    let same = |i: i64| {
                        at(i, j).iter().any(|s| {
                            (s.2, s.3) == (of, bare) && level == if top { s.1 } else { s.0 }
                        })
                    };
                    if i > 0 && same(i - 1) {
                        continue;
                    }
                    let mut w = 1;
                    while i + w < n && same(i + w) {
                        w += 1;
                    }
                    put(
                        &mut quads,
                        [i as i32, level - base, j as i32].map(|v| v * part),
                        part,
                        w as i32 * part,
                        face,
                        colour.0,
                    );
                }
                // Sides: what of it the cell beside doesn't cover.
                for (dx, dz, face) in [(1, 0, 0u32), (-1, 0, 1), (0, 1, 4), (0, -1, 5)] {
                    let mut open = vec![(lo, hi)];
                    for &(a, b, ..) in at(i + dx, j + dz) {
                        open = open
                            .into_iter()
                            .flat_map(|(lo, hi)| [(lo, hi.min(a)), (lo.max(b), hi)])
                            .filter(|(lo, hi)| lo < hi)
                            .collect();
                    }
                    let x = (i + dx.max(0)) as i32;
                    let z = (j + dz.max(0)) as i32;
                    for (a, b) in open {
                        let split = if b == hi { (hi - 1).max(a) } else { b };
                        for (a, b, colour) in [(a, split, rock), (split, b, turf)] {
                            if a >= b {
                                continue;
                            }
                            let at = [x, a - base, z].map(|v| v * part);
                            if dx != 0 {
                                put(&mut quads, at, (b - a) * part, part, face, colour.0);
                            } else {
                                put(&mut quads, at, part, (b - a) * part, face, colour.0);
                            }
                        }
                    }
                }
            }
        }
    }
    if key.level <= TREE_LEVEL {
        let o = DVec3::new(ox as f64, base as f64 * cell as f64, oz as f64);
        let mut cuboid = |a: DVec3, b: DVec3, c: Colour| cuboid(&mut quads, o, unit, [a, b], c);
        for (a, b, c) in spans {
            cuboid(a, b, c);
        }
        realms::sky_features(wg.seed(), (ox, ox + size), (oz, oz + size), |f| {
            if !(ox..ox + size).contains(&(f.at.x as i64))
                || !(oz..oz + size).contains(&(f.at.z as i64))
            {
                return;
            }
            for (a, b, c) in f.boxes(key.level <= 2) {
                cuboid(a, b, c);
            }
        });
    }
    if let Some(built) = built {
        built.faces(base * part, &mut quads);
    }
    let faces = Some(crate::mesh::by_face(&mut quads));
    let lod = LodMesh {
        origin: DVec3::new(ox as f64, (base as i64 * cell) as f64, oz as f64),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights: Vec::new(),
    };
    let skins: Vec<Vec<_>> = (slabs.iter())
        .map(|s| s.iter().map(|s| isles.colours(s.2)).collect())
        .collect();
    let there = move |p: I64Vec3| {
        let near = |v: i64, o: i64| ((v - o).div_euclid(cell) + 1).clamp(0, B - 1);
        let k = (near(p.z, oz) * B + near(p.x, ox)) as usize;
        let y = p.y.div_euclid(cell) as i32;
        let n = slabs[k].iter().position(|s| (s.0..s.1).contains(&y))?;
        let ((_, hi, _, bare), (turf, rock)) = (slabs[k][n], skins[k][n]);
        let top = if bare { rock } else { turf };
        Some([top, if y + 1 == hi { top } else { rock }])
    };
    let seeded = Seeded {
        at: Some(Box::new(there)),
        ..Default::default()
    };
    (lod, seeded)
}

/// The faces of the aether in each cell.
fn aether_faces(wet: &[Option<Wet>], part: i32, quads: &mut Vec<Quad>) {
    let n = CELLS as i64;
    for j in 0..n {
        for i in 0..n {
            let at = |i: i64, j: i64| wet[((j + 1) * B + i + 1) as usize];
            let Some((lo, hi, free)) = at(i, j) else {
                continue;
            };
            let over = if free {
                1 << 15 | hi.min(1023) as u32
            } else {
                0
            };
            let (x, z) = (i as i32 * part, j as i32 * part);
            let mut face = |p: [i32; 3], u: i32, v: i32, face: u32| {
                quads.push(Quad {
                    pos: pack_pos(p.map(|v| v.min(1023))),
                    size: u as u32 | (v as u32) << 10 | face << 20,
                    colour: brickstead_common::colour::AETHER.0 as u32 | over << 16,
                });
            };
            face([x, lo, z], part, part, 3);
            let h = (hi - lo).min(1023);
            // (A river's sides are in its bed.)
            let open = |i, j| free && at(i, j).is_none_or(|b| !b.2);
            for (dx, f) in [(1, 0), (-1, 1)] {
                if open(i + dx, j) {
                    face([x + part * dx.max(0) as i32, lo, z], h, part, f);
                }
            }
            for (dz, f) in [(1, 4), (-1, 5)] {
                if open(i, j + dz) {
                    face([x, lo, z + part * dz.max(0) as i32], part, h, f);
                }
            }
        }
    }
}
