//! What stands on uneven ground is built down to it.
//!
//! Things are planned level, on the highest ground under them, so on a
//! slope part of their foot would hang over lower ground.

use super::features::{Build, FILL, Piece};
use super::structures::column_top;
use super::{COURSE, PLATE, STUD, WorldGen, biome};
use brickstead_common::shape::Colour;

/// Nothing stands with some of its foot further than this over the ground:
/// not on the brink of a cliff.
pub(super) const DROP: i64 = 2 * COURSE;

/// Fill in under `w` × `d` studs at (x, z) from `y` down to the ground.
pub(super) fn fill(
    wg: &WorldGen,
    b: &mut Build,
    (x, z): (i64, i64),
    (w, d): (i64, i64),
    y: i64,
    c: Colour,
) {
    let tops: Vec<i64> = (0..w * d)
        .map(|k| column_top(wg, x + k % w * STUD, z + k / w * STUD))
        .collect();
    fill_on(b, &tops, (x, z), (w, d), y, c);
}

/// That, over ground as high as `tops` has it, row by row.
pub(super) fn fill_on(
    b: &mut Build,
    tops: &[i64],
    (x, z): (i64, i64),
    (w, d): (i64, i64),
    y: i64,
    c: Colour,
) {
    let mut y = y;
    while tops.iter().any(|&t| t < y) {
        // In bricks where they fit everywhere, else a plate at a time.
        let whole = tops.iter().all(|&t| t >= y || t <= y - COURSE);
        let (kind, high) = if whole {
            ("brick", COURSE)
        } else {
            ("plate", PLATE)
        };
        y -= high;
        let mut open: Vec<bool> = tops.iter().map(|&t| t <= y).collect();
        b.cover((x, y, z), (w, d), &mut open, (kind, FILL), c);
    }
}

/// Fill in under the feet of what `pieces` make: those with nothing of
/// their own under them that stand on the ground, or next to it.
pub(super) fn settle(wg: &WorldGen, pieces: &mut Vec<Piece>) {
    let s = &wg.structures;
    // These hang from what they're on.
    let hung = ["vine", "palm_leaf"].map(|n| s.get(n));
    // A plant or crystal gets a bit of ground under it, not of itself.
    let grown = ["fern", "coral_fan", "crystal_2x2"].map(|n| s.get(n));
    let round = s.get("trunk_4x4");
    let boxed = |p: &Piece| (p.0, p.0 + s.size(p.1, p.2).as_i64vec3());
    let boxes: Vec<_> = pieces.iter().map(boxed).collect();
    let mut b = Build::new(s);
    for (k, &(p, shape, _, colour)) in pieces.iter().enumerate() {
        let (lo, hi) = boxes[k];
        let held = boxes.iter().enumerate().any(|(j, &(a, c))| {
            let over = a.x < hi.x && c.x > lo.x && a.z < hi.z && c.z > lo.z;
            j != k && over && a.y < lo.y && c.y >= lo.y
        });
        if held || hung.contains(&shape) {
            continue;
        }
        let studs = |v: i64| (v + STUD - 1) / STUD;
        let (w, d) = (studs(hi.x - lo.x), studs(hi.z - lo.z));
        if w * d == 1 {
            // (Put on its own column's ground.)
            continue;
        }
        let tops = || (0..w * d).map(|k| column_top(wg, p.x + k % w * STUD, p.z + k / w * STUD));
        let stands = tops().any(|t| t == p.y);
        if !stands && tops().any(|t| t < p.y - COURSE) {
            continue;
        }
        let c = if grown.contains(&shape) {
            let (x, z) = (p.x + STUD / 2, p.z + STUD / 2);
            biome::ground(wg.biome(x, z), wg.surface_height(x, z), 0)
        } else {
            colour
        };
        if shape == round {
            // Its corners are cut off.
            fill(wg, &mut b, (p.x + STUD, p.z), (2, 1), p.y, c);
            fill(wg, &mut b, (p.x, p.z + STUD), (4, 2), p.y, c);
            fill(wg, &mut b, (p.x + STUD, p.z + 3 * STUD), (2, 1), p.y, c);
        } else {
            fill(wg, &mut b, (p.x, p.z), (w, d), p.y, c);
        }
    }
    pieces.extend(b.out);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use glam::{I64Vec3, IVec3};

    use super::super::realms;
    use super::super::*;
    use brickstead_common::layer::Layer;
    use brickstead_common::section::BrickFlags;

    /// What's in each plate cell of a block of columns: 0 nothing, 1
    /// something built, 2 natural ground.
    struct Cells {
        from: (i64, i64, i64),
        high: i64,
        what: Vec<u8>,
    }

    impl Cells {
        const WIDE: i64 = 2 * SIZE / STUD;

        fn at(&self, (x, y, z): (i64, i64, i64)) -> Option<usize> {
            let (i, k, j) = (x - self.from.0, y - self.from.1, z - self.from.2);
            let wide = 0..Self::WIDE;
            (wide.contains(&i) && wide.contains(&j) && (0..self.high).contains(&k))
                .then_some(((j * Self::WIDE + i) * self.high + k) as usize)
        }

        fn get(&self, c: (i64, i64, i64)) -> Option<bool> {
            let what = self.at(c).map_or(0, |k| self.what[k]);
            (what > 0).then_some(what == 2)
        }
    }

    /// Every piece in the sections `ys` of 2 × 2 columns from (cx, cz) on
    /// whose foot is partly on natural ground and partly over air, or
    /// hangs just over the ground with nothing under it: which shape, and
    /// where.
    fn hanging(
        reg: &ShapeRegistry,
        wg: &WorldGen,
        (cx, cz): (i32, i32),
        ys: std::ops::RangeInclusive<i32>,
    ) -> Vec<(String, I64Vec3)> {
        let lo = SectionPos(IVec3::new(cx, *ys.start(), cz)).origin();
        let high = ys.clone().count() as i64 * SIZE / PLATE;
        let mut cells = Cells {
            from: (lo.x / STUD, lo.y / PLATE, lo.z / STUD),
            high,
            what: vec![0; (Cells::WIDE * Cells::WIDE * high) as usize],
        };
        let mut pieces = Vec::new();
        let cell = |p: I64Vec3| {
            (
                p.x.div_euclid(STUD),
                p.y.div_euclid(PLATE),
                p.z.div_euclid(STUD),
            )
        };
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            for y in ys.clone() {
                let pos = SectionPos(IVec3::new(cx + dx, y, cz + dz));
                for (_, b) in wg.generate(reg, pos).iter() {
                    let s = reg.get(b.kind.shape).unwrap();
                    let p = pos.origin() + b.pos.get().as_i64vec3();
                    let loose = Layer::of(y) != Layer::Ground && !s.name.contains('x');
                    let natural = b.flags.contains(BrickFlags::NATURAL)
                        && !(loose || s.name.starts_with("crystal"));
                    let boxes: Vec<_> = s.placed_boxes(b.orient).map(|x| x.to_world(p)).collect();
                    for bx in &boxes {
                        let (lo, hi) = (cell(bx.min), cell(bx.max - 1));
                        for y in lo.1..=hi.1 {
                            for z in lo.2..=hi.2 {
                                for x in lo.0..=hi.0 {
                                    if let Some(k) = cells.at((x, y, z)) {
                                        cells.what[k] = cells.what[k].max(1 + natural as u8);
                                    }
                                }
                            }
                        }
                    }
                    if !natural {
                        pieces.push((s.name.clone(), p, boxes));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (name, p, boxes) in pieces {
            // Those hang from others, or rest across a gap.
            let from = p - lo;
            let edge = |v: i64| (80..2 * SIZE - 80).contains(&v);
            if name == "vine" || name == "palm_leaf" || !edge(from.x) || !edge(from.z) {
                continue;
            }
            // (A bridge's deck and the arches under it do that; its piers
            // stand.)
            if !name.ends_with("2x2") && roads::deck(wg, p.x, p.z).is_some()
                || roads::deck(wg, p.x, p.z).is_some_and(|h| p.y >= h - 2 * PLATE)
            {
                continue;
            }
            // (A bank's floor lies over its vault.)
            let vault = |v: i64| (v - 10 * STUD, v + 10 * STUD);
            if !city::hollows(wg.seed, vault(p.x), vault(p.z)).is_empty() {
                continue;
            }
            let foot = boxes.iter().map(|b| b.min.y).min().unwrap();
            if from.y < 3 * COURSE || foot != p.y {
                continue;
            }
            let mut under = BTreeMap::new();
            for b in boxes.iter().filter(|b| b.min.y == foot) {
                let (a, c) = (cell(b.min), cell(b.max - 1));
                for z in a.2..=c.2 {
                    for x in a.0..=c.0 {
                        // How far down the next thing is, and what.
                        let next = (1..=6).find_map(|k| Some((k, cells.get((x, a.1 - k, z))?)));
                        under.insert((x, z), next);
                    }
                }
            }
            let on = |what: bool| under.values().any(|&u| u == Some((1, what)));
            let air = under.values().any(|&u| u.is_none_or(|(k, _)| k > 1));
            let near = under
                .values()
                .all(|&u| u.is_some_and(|(_, natural)| natural));
            if air && !on(false) && (on(true) || near) {
                out.push((name, p));
            }
        }
        out
    }

    /// Nothing built or grown has air under its foot, whatever ground it
    /// was put on: swept over many columns of several seeds.
    #[test]
    fn nothing_hangs_over_its_ground() {
        let reg = ShapeRegistry::builtin();
        let mut found: BTreeMap<String, Vec<(u64, I64Vec3)>> = BTreeMap::new();
        let columns = std::env::var("COLUMNS").map_or(40, |n| n.parse().unwrap());
        for seed in [54, 1, 55, 4] {
            let wg = WorldGen::new(seed, &reg);
            for k in 0..columns {
                let h = noise::hash2(seed ^ 0xf007, k, 0);
                let at = |v: u64| ((v % 160) as i32 - 80, ((v >> 16) % 160) as i32 - 80);
                let (cx, cz) = at(h);
                let (lo, hi) = wg.column_bounds(cx, cz);
                for (name, p) in hanging(&reg, &wg, (cx, cz), lo..=hi) {
                    found.entry(name).or_default().push((seed, p));
                }
            }
            for layer in [Layer::Sky] {
                let isles = realms::sample(seed, columns as usize);
                for c in isles {
                    let pos = SectionPos::containing(c).0;
                    for (name, p) in hanging(&reg, &wg, (pos.x, pos.z), pos.y - 1..=pos.y + 1) {
                        found
                            .entry(format!("{layer:?} {name}"))
                            .or_default()
                            .push((seed, p));
                    }
                }
            }
        }
        for (name, at) in &found {
            println!("{name}: {} e.g. {:?}", at.len(), &at[..at.len().min(3)]);
        }
        let n: usize = found.values().map(Vec::len).sum();
        assert_eq!(n, 0, "things hanging over their ground");
    }
}
