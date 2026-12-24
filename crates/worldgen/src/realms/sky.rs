//! A section of the sky, painted from its islands and what's on them.

use super::*;

pub(super) fn sky(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let (x, z) = ((origin.x, origin.x + SIZE), (origin.z, origin.z + SIZE));
    let bridges = bridges(wg.seed, x, z);
    let isles = {
        // Those things may lean over from, too.
        let r = FEATURE_REACH;
        let mut near = Isles::near(wg.seed, (x.0 - r, x.1 + r), (z.0 - r, z.1 + r));
        let here = |(lo, hi): (i64, i64)| lo < origin.y + SIZE && hi > origin.y;
        near.0.retain(|i| here(i.span()));
        if near.0.is_empty() && !bridges.iter().any(|b| here(b.heights())) {
            return Section::new();
        }
        near
    };
    let mut c = Canvas::new(origin);
    // Every column's ground, with those just outside.
    let (x0, z0) = (x.0 / STUD - 1, z.0 / STUD - 1);
    const W: i64 = N + 2;
    let ground: Vec<Vec<Sheet>> = (0..W * W)
        .map(|k| {
            let (sx, sz) = (x0 + k % W, z0 + k / W);
            isles.at(sx * STUD + STUD / 2, sz * STUD + STUD / 2)
        })
        .collect();
    for sz in z.0 / STUD..z.1 / STUD {
        for sx in x.0 / STUD..x.1 / STUD {
            let k = (sz - z0) * W + sx - x0;
            for s in &ground[k as usize] {
                let i = &isles.0[s.of];
                let (turf, soil, rock) = i.kind.ground();
                // Nothing grows on the face of a cliff.
                let steep = [k - 1, k + 1, k - W, k + W]
                    .iter()
                    .any(|&k| s.steep(&ground[k as usize], STUD));
                let layer = 3 * COURSE + (hash2(i.seed, sx / 3, sz / 3) % 3) as i64 * COURSE;
                c.column(sx, sz, s.bottom, s.top, |y| {
                    let under = s.top - y;
                    if s.cave {
                        rock
                    } else if !steep && under <= PLATE + PLATE / 2 {
                        turf
                    } else if !steep && under <= layer {
                        soil
                    } else if (y.div_euclid(COURSE * 7) + (sx + sz).div_euclid(23)) % 5 == 0 {
                        // Seams of something else, now and then.
                        soil
                    } else {
                        rock
                    }
                });
            }
        }
    }
    // The lakes and rivers under them, against their ceilings.
    for sz in z.0 / STUD..z.1 / STUD {
        for sx in x.0 / STUD..x.1 / STUD {
            for (lo, hi, _) in isles.aether(sx * STUD + STUD / 2, sz * STUD + STUD / 2) {
                c.pour(sx, sz, lo, hi, Fluid::Aether);
            }
        }
    }
    let cities = isles.cities(x, z);
    if !cities.is_empty() {
        let mut stack = Stack::default();
        for sz in z.0 / STUD..z.1 / STUD {
            for sx in x.0 / STUD..x.1 / STUD {
                cities.at(sx * STUD + STUD / 2, sz * STUD + STUD / 2, &mut stack);
                for &(lo, hi, what) in &stack.runs {
                    match what {
                        Stuff::Brick(of) => {
                            c.column(sx, sz, lo, hi, |_| of);
                            c.built(sx, sz, lo, hi);
                        }
                        Stuff::Ground(of) => c.column(sx, sz, lo, hi, |_| of),
                        Stuff::Air => c.clear(sx, sz, lo, hi),
                        Stuff::Water => {}
                    }
                }
                for &(lo, hi, what) in &stack.runs {
                    if what == Stuff::Water {
                        c.pour(sx, sz, lo, hi, Fluid::Water);
                    }
                }
            }
        }
    }
    if !isles.0.is_empty() {
        sky_features(wg.seed, x, z, |f| {
            // (Nothing's taller, or goes further down.)
            let y = f.at.y as i64;
            if y - 100 < origin.y + SIZE && y + FEATURE_TALL + 60 > origin.y {
                c.stand(&f, |x, z| isles.at(x, z).into_iter().map(|s| s.top));
            }
        });
    }
    for b in &bridges {
        b.draw(&mut c);
    }
    let mut out = c.build(wg, reg);
    let pos = SectionPos::containing(origin);
    for b in &bridges {
        b.ropes(|c| {
            if c.section() == pos {
                out.add_cable(LocalCable::local(&c));
            }
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Bridges between islands.
