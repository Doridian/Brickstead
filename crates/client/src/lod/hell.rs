//! The depths from afar: slabs of rock and lava, one over the other.

use super::built::Seeded;
use super::*;
use brickstead_worldgen::city;

/// Cells per node side, with a one-cell border.
const B: i64 = CELLS as i64 + 2;

/// A slab in a cell, in parts.
#[derive(Clone, Copy, PartialEq)]
struct Bed {
    lo: i32,
    hi: i32,
    top: Colour,
    under: Colour,
    side: Colour,
}

/// The slabs of cell (i, j), those of the node from (0, 0).
fn at(beds: &[Vec<Bed>], i: i64, j: i64) -> &[Bed] {
    &beds[((j + 1) * B + i + 1) as usize]
}

/// Build a node of the depths: the caves under them, the land, the roof
/// and what's in it, and what stands on the land.
pub(super) fn mesh(wg: &WorldGen, key: LodKey) -> (LodMesh, Seeded) {
    let cell = key.cell();
    let (ox, oz) = key.origin();
    let n = CELLS as i64;
    let size = n * cell;
    // Drawn in parts of a cell, so that levels (lava's) are right, and what
    // stands on the land keeps its shape.
    let part = (cell / 10).min(16);
    let unit = cell / part;
    let base = realms::ABYSS;
    // Rock's only as fine as that needs, for fewer pieces.
    let coarse = (cell / 2).max(unit);
    let level = |y: i64, exact: bool| {
        let q = if exact { unit } else { coarse };
        ((y - base + q / 2).div_euclid(q) * q / unit) as i32
    };
    let from = (ox - cell + cell / 2, oz - cell + cell / 2);
    let beds: Vec<Vec<Bed>> = realms::hell_far(wg.seed(), from, B, cell)
        .into_iter()
        .map(|slabs| {
            let beds = slabs.into_iter().map(|s| {
                let lo = level(s.lo, false);
                Bed {
                    lo,
                    hi: level(s.hi, s.top == brickstead_common::colour::LAVA).max(lo + 1),
                    top: s.top,
                    under: s.under,
                    side: s.side,
                }
            });
            beds.collect()
        })
        .collect();
    let part = part as i32;
    let mut quads = Vec::new();
    flats(&beds, part, &mut quads);
    walls(&beds, part, &mut quads);
    let o = DVec3::new(ox as f64, base as f64, oz as f64);
    let mut cuboid = |a: DVec3, b: DVec3, c: Colour| {
        // Each belongs to the node its middle is in.
        let mid = (a + b) / 2.0;
        if !(ox..ox + size).contains(&(mid.x as i64)) || !(oz..oz + size).contains(&(mid.z as i64))
        {
            return;
        }
        cuboid(&mut quads, o, unit, [a, b], c);
    };
    let (xs, zs) = ((ox, ox + size), (oz, oz + size));
    realms::falls_far(wg.seed(), xs, zs, |a, b| {
        cuboid(a, b, brickstead_common::colour::LAVA);
    });
    if key.level <= TREE_LEVEL {
        realms::hell_features(wg.seed(), xs, zs, |f| {
            for (a, b, c) in f.boxes(key.level <= 2) {
                cuboid(a, b, c);
            }
        });
    }
    // The ways down out of here, lit so that one finds them.
    for w in realms::rooms::entries(wg.seed(), xs, zs) {
        for (a, b, c) in w.boxes() {
            cuboid(a, b, c);
        }
    }
    // What stands of the ruined cities, and the biggest of what grows there.
    city::ruin_masses(wg.seed(), xs, zs, cell.max(80), |m| {
        let (a, b) = (m.min.as_dvec3(), m.max.as_dvec3());
        cuboid(a, b, m.wall);
    });
    if key.level <= TREE_LEVEL {
        realms::iron_far(wg.seed(), xs, zs, (cell as f64 * 0.3).max(11.0), cuboid);
    }
    let faces = Some(crate::mesh::by_face(&mut quads));
    let lod = LodMesh {
        origin: DVec3::new(ox as f64, base as f64, oz as f64),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights: Vec::new(),
    };
    let there = move |p: I64Vec3| {
        let near = |v: i64, o: i64| (v - o).div_euclid(cell).clamp(-1, n);
        let y = (p.y - base).div_euclid(unit) as i32;
        let mut beds = at(&beds, near(p.x, ox), near(p.z, oz)).iter();
        let b = beds.find(|b| (b.lo..b.hi).contains(&y))?;
        let high = y >= b.hi - part.min(4);
        Some([b.top, if high { b.top } else { b.side }])
    };
    let seeded = Seeded {
        at: Some(Box::new(there)),
        ..Default::default()
    };
    (lod, seeded)
}

/// The tops and undersides of the slabs.
fn flats(beds: &[Vec<Bed>], part: i32, quads: &mut Vec<Quad>) {
    let n = CELLS as i64;
    let at = |i, j| at(beds, i, j);
    // Tops and undersides, merged into rectangles.
    for (face, up) in [(2, true), (3, false)] {
        let mut faces: Vec<Vec<(i32, Colour)>> = (0..n * n)
            .map(|k| {
                let beds = at(k % n, k / n).iter();
                // (Nobody sees the abyss from under it.)
                beds.filter(|b| up || b.lo > 0)
                    .map(|b| if up { (b.hi, b.top) } else { (b.lo, b.under) })
                    .collect()
            })
            .collect();
        for k in 0..n * n {
            let (i, j) = (k % n, k / n);
            while let Some(f) = faces[k as usize].pop() {
                let has = |faces: &[Vec<(i32, Colour)>], i: i64, j: i64| {
                    faces[(j * n + i) as usize].contains(&f)
                };
                let mut w = 1;
                while i + w < n && has(&faces, i + w, j) {
                    w += 1;
                }
                let mut d = 1;
                while j + d < n && (i..i + w).all(|i| has(&faces, i, j + d)) {
                    d += 1;
                }
                for (i, j) in (j..j + d).flat_map(|j| (i..i + w).map(move |i| (i, j))) {
                    faces[(j * n + i) as usize].retain(|g| *g != f);
                }
                let p = [i as i32 * part, f.0, j as i32 * part];
                put(quads, p, d as i32 * part, w as i32 * part, face, f.1.0);
            }
        }
    }
}

/// The sides of the slabs, merged along rows of cells.
fn walls(beds: &[Vec<Bed>], part: i32, quads: &mut Vec<Quad>) {
    let n = CELLS as i64;
    let at = |i, j| at(beds, i, j);
    // Sides: what of each bed the cell beside leaves open. Along the node's
    // edge all of it, and all of what's just outside, facing in: neighbours
    // drawn at another level, or in full detail, never quite match, and
    // these hide the cracks.
    for (dx, dz, face) in [(1, 0, 0u32), (-1, 0, 1), (0, 1, 4), (0, -1, 5)] {
        for row in 0..n {
            // Each going on from the cell before: from and to where, what
            // face and colour, and since which cell.
            let mut going: Vec<((i32, i32, u32, Colour), i64)> = Vec::new();
            for k in 0..=n {
                let (i, j) = if dx != 0 { (row, k) } else { (k, row) };
                let mut now: Vec<(i32, i32, u32, Colour)> = Vec::new();
                if k < n {
                    let (ni, nj) = (i + dx, j + dz);
                    let edge = !(0..n).contains(&ni) || !(0..n).contains(&nj);
                    let (ours, theirs) = (at(i, j), at(ni, nj));
                    let mut show = |beds: &[Bed], beside: &[Bed], face: u32| {
                        for b in beds {
                            // (Between one stretch of lava and the next
                            // there's nothing to hide, but it would show
                            // over the swell's troughs.)
                            let both = |beds: &[Bed]| {
                                let lava = brickstead_common::colour::LAVA;
                                beds.iter().any(|o| o.top == lava && o.hi == b.hi)
                            };
                            if edge && both(ours) && both(theirs) {
                                continue;
                            }
                            // The top of every side is as what's on it, or
                            // it'd be all stripes from far off.
                            let split = (b.hi - part.min(4)).max(b.lo);
                            for (lo, hi, c) in [(b.lo, split, b.side), (split, b.hi, b.top)] {
                                let mut lo = lo;
                                for o in beside {
                                    if o.hi <= lo || o.lo >= hi {
                                        continue;
                                    }
                                    if o.lo > lo {
                                        now.push((lo, o.lo, face, c));
                                    }
                                    lo = o.hi;
                                }
                                if lo < hi {
                                    now.push((lo, hi, face, c));
                                }
                            }
                        }
                    };
                    if edge {
                        show(ours, &[], face);
                        show(theirs, ours, face ^ 1);
                    } else {
                        show(ours, theirs, face);
                    }
                }
                going.retain(|&(s, since)| {
                    if let Some(at) = now.iter().position(|o| *o == s) {
                        now.swap_remove(at);
                        return true;
                    }
                    let (lo, hi, face, colour) = s;
                    let long = (k - since) as i32 * part;
                    let plane = (row + (dx + dz).max(0)) as i32 * part;
                    let since = since as i32 * part;
                    if dx != 0 {
                        put(quads, [plane, lo, since], hi - lo, long, face, colour.0);
                    } else {
                        put(quads, [since, lo, plane], long, hi - lo, face, colour.0);
                    }
                    false
                });
                going.extend(now.into_iter().map(|s| (s, k)));
            }
        }
    }
}
