//! The land from afar: a height field, with towns, trees and rocks on it.

use brickstead_common::colour::{ROCK, SOIL, WATER, WHITE};
use brickstead_common::far::Shown;
use brickstead_common::quick::Map;
use brickstead_worldgen::{Tree, biome, city, railways, rocks_in, towns, tree_boxes_in, trees_in};

use super::built::Seeded;
use super::*;

/// Cells per node side, with a one-cell border.
const B: usize = CELLS + 2;

/// How much lower (fifths of a cell) a river's water is beside one where it falls.
const FALLS: i64 = 3;

/// A node's cells, those in it from (0, 0) and a border of one round it.
struct Land {
    /// In cells, and the lowest of them.
    heights: [i64; B * B],
    base: i64,
    tops: [u16; B * B],
    sides: [u16; B * B],
    shares: [Option<f64>; B * B],
    land: [f64; B * B],
}

impl Land {
    fn new(wg: &WorldGen, key: LodKey) -> Self {
        let cell = key.cell();
        let (ox, oz) = key.origin();
        // Heights in cells, with a one-cell border for the sides.
        let mut heights = [0i64; B * B];
        // Each cell's top: water (or ice) at sea level under the sea, else
        // the biome's ground.
        let mut tops = [0u16; B * B];
        // Side colour below each cell's top: earth, or a building's walls.
        let mut sides = [SOIL.0; B * B];
        // Its share of the sea's swell, if it's sea.
        let mut shares = [None::<f64>; B * B];
        // As much of it as the land leaves the sea beside it, elsewhere.
        let mut land = [0.0f64; B * B];
        // How high a river's water stands in it.
        let mut rivers = [None::<i64>; B * B];
        for j in 0..B {
            for i in 0..B {
                let x = ox + (i as i64 - 1) * cell + cell / 2;
                let z = oz + (j as i64 - 1) * cell + cell / 2;
                let far = wg.far(x, z);
                tops[j * B + i] = far.colour.0;
                // Under the sea, or a river's water, that's the top.
                let top = far.water.unwrap_or(far.height);
                if far.water == Some(SEA_LEVEL) && far.colour == WATER {
                    shares[j * B + i] = Some(swell::calm((SEA_LEVEL - far.height) as f64));
                }
                if far.colour == WATER && top != SEA_LEVEL {
                    rivers[j * B + i] = Some(top);
                }
                land[j * B + i] = swell::against((top - SEA_LEVEL).min(swell::BANK) as f64);
                heights[j * B + i] = (top + cell / 2).div_euclid(cell);
            }
        }
        // Where it comes down steeply it's white, as it is from near.
        for j in 1..B - 1 {
            for i in 1..B - 1 {
                let k = j * B + i;
                let Some(top) = rivers[k] else { continue };
                let beside = [k - 1, k + 1, k - B, k + B];
                let drop = (beside.iter().filter_map(|&k| rivers[k])).map(|low| top - low);
                if drop.max().is_some_and(|d| d * 5 >= cell * FALLS) {
                    (tops[k], sides[k]) = (WHITE.0, WHITE.0);
                }
            }
        }
        raise_towns(wg, key, &mut heights, &mut tops, &mut sides);
        let base = *heights.iter().min().expect("non-empty");
        Self {
            heights,
            base,
            tops,
            sides,
            shares,
            land,
        }
    }

    /// Itself, for what's built in it.
    fn seeded(self, key: LodKey) -> Seeded {
        let (cell, n) = (key.cell(), CELLS as i64);
        let (ox, oz) = key.origin();
        let sea = (0..n * n).map(|k| self.sea(k % n, k / n)).collect();
        let at = move |p: I64Vec3| {
            let (i, j) = ((p.x - ox).div_euclid(cell), (p.z - oz).div_euclid(cell));
            let k = Self::index(i.clamp(-1, n), j.clamp(-1, n));
            // (Its top cell is all as its top.)
            let under = self.heights[k] - p.y.div_euclid(cell);
            let side = if under == 1 { self.tops } else { self.sides };
            (under > 0).then(|| [Colour(self.tops[k]), Colour(side[k])])
        };
        Seeded {
            at: Some(Box::new(at)),
            sea,
        }
    }

    fn index(i: i64, j: i64) -> usize {
        (j + 1) as usize * B + (i + 1) as usize
    }

    /// The height of cell (i, j) over the base.
    fn h(&self, i: i64, j: i64) -> i32 {
        (self.heights[Self::index(i, j)] - self.base).min(1023) as i32
    }

    fn top_colour(&self, i: i64, j: i64) -> u16 {
        self.tops[Self::index(i, j)]
    }

    fn side_colour(&self, i: i64, j: i64) -> u16 {
        self.sides[Self::index(i, j)]
    }

    fn share(&self, i: i64, j: i64) -> Option<f64> {
        self.shares[Self::index(i, j)]
    }

    fn sea(&self, i: i64, j: i64) -> bool {
        self.share(i, j).is_some()
    }

    /// A corner's share of the swell, in sevenths: the least of the cells
    /// round it.
    fn corner(&self, i: i64, j: i64) -> u32 {
        let least = [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)]
            .into_iter()
            .map(|(i, j)| self.share(i, j).unwrap_or(self.land[Self::index(i, j)]))
            .fold(1.0, f64::min);
        (least * 7.0) as u32
    }
}

/// Build a node from the generator's height field, but for the lights of
/// sections that have `changed`.
pub(super) fn mesh(
    wg: &WorldGen,
    key: LodKey,
    changed: &Map<SectionPos, Shown>,
) -> (LodMesh, Seeded) {
    let cell = key.cell();
    let (ox, oz) = key.origin();
    let land = Land::new(wg, key);
    let base = land.base;
    // How many cells across the sea's pieces are at most: far off, only the
    // great oceans have waves long enough to see.
    let mid = (ox + 16 * cell, oz + 16 * cell);
    let patch = match cell {
        ..=80 => 80 / cell,
        160 => 1,
        _ if biome::vastness(wg.seed(), mid.0 as f64, mid.1 as f64) > 0.0 => 2,
        _ => CELLS as i64,
    };
    let mut quads = Vec::new();
    let mut sea_tops = tops(&land, patch, &mut quads);
    sides(&land, &mut quads);
    let mut unit = cell;
    let size = key.span() as i64 * SECTION_SIZE as i64;
    let boxes = if key.level <= TREE_LEVEL {
        woods(wg, key)
    } else {
        // (Railway bridges are long enough to be seen from further off.)
        let mut out = Vec::new();
        railways::seen(wg, (ox, ox + size), (oz, oz + size), false, |b| out.push(b));
        out
    };
    if !boxes.is_empty() {
        let top = boxes.iter().map(|b| b.1.y).max().unwrap_or(0);
        let top = top.max((land.heights.iter().max().unwrap_or(&0) + 1) * cell);
        // Steps that bricks fit in, if they go all the way up; and what's
        // built may be far under or over all this.
        let fits = (top - base * cell) / BRICKS < 1000;
        let fine = key.level <= TIER_LEVEL && fits && changed.is_empty();
        // (A node's sides are at most 1023 steps.)
        unit = if fine { BRICKS } else { STUDS.max(cell / 16) };
        for q in quads.iter_mut().chain(&mut sea_tops) {
            super::built::moved(q, (cell / unit) as i32, 0);
        }
        let o = I64Vec3::new(ox, base * cell, oz);
        boxes.iter().for_each(|b| stand(&mut quads, o, unit, b));
    }

    let mut lights = Vec::new();
    wg.beacons((ox, ox + size), (oz, oz + size), |b| {
        // (A lighthouse may have been changed since: `terrain/beams.rs`.)
        if b.strength == brickstead_worldgen::LIGHTHOUSE
            || changed.contains_key(&SectionPos::containing(b.at))
        {
            return;
        }
        // Over the land as it's drawn, which is coarser than it is.
        let (i, j) = ((b.at.x - ox) / cell, (b.at.z - oz) / cell);
        let ground = (land.h(i, j) as i64 + base) * cell;
        lights.push([
            (b.at.x - ox) as f32,
            (b.at.y.max(ground + 20) - base * cell) as f32,
            (b.at.z - oz) as f32,
            if b.fire { -b.strength } else { b.strength },
        ]);
    });

    quads.extend(sea_tops);
    // Water last, for the renderer to draw it again (`water_quads`).
    quads.sort_by_key(is_water_top);
    let faces = Some(crate::mesh::by_face(&mut quads));
    let lod = LodMesh {
        origin: DVec3::new(ox as f64, (base * cell) as f64, oz as f64),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights,
    };
    (lod, land.seeded(key))
}

/// The tops of the cells; the sea's apart, in pieces of `patch` cells.
fn tops(land: &Land, patch: i64, quads: &mut Vec<Quad>) -> Vec<Quad> {
    let mut sea_tops = Vec::new();
    // Tops (+Y: u is z, v is x), merged into rectangles of equal height.
    let n = CELLS as i64;
    let mut done = [false; CELLS * CELLS];
    for j in 0..n {
        for i in 0..n {
            if done[(j * n + i) as usize] {
                continue;
            }
            let top = land.h(i, j);
            let colour = land.top_colour(i, j);
            let same = |i: i64, j: i64| {
                !done[(j * n + i) as usize]
                    && land.h(i, j) == top
                    && land.top_colour(i, j) == colour
            };
            let mut w = 1;
            while i + w < n && same(i + w, j) {
                w += 1;
            }
            let mut d = 1;
            while j + d < n && (i..i + w).all(|k| same(k, j + d)) {
                d += 1;
            }
            for jj in j..j + d {
                for ii in i..i + w {
                    done[(jj * n + ii) as usize] = true;
                }
            }
            if !land.sea(i, j) {
                put(
                    quads,
                    [i as i32, top, j as i32],
                    d as i32,
                    w as i32,
                    2,
                    colour,
                );
                continue;
            }
            // The sea in pieces small enough to follow its waves, and what
            // share of them each corner has.
            let mut jj = j;
            while jj < j + d {
                let dj = (patch - jj.rem_euclid(patch)).min(j + d - jj);
                let mut ii = i;
                while ii < i + w {
                    let di = (patch - ii.rem_euclid(patch)).min(i + w - ii);
                    let bits = [(0, 0), (0, dj), (di, dj), (di, 0)]
                        .iter()
                        .enumerate()
                        .map(|(k, &(a, b))| land.corner(ii + a, jj + b) << (3 * k))
                        .sum::<u32>();
                    sea_tops.push(Quad {
                        pos: pack_pos([ii as i32, top, jj as i32]),
                        size: dj as u32 | (di as u32) << 10 | 2 << 20,
                        colour: colour as u32 | (SEA_TOP | bits) << 16,
                    });
                    ii += di;
                }
                jj += dj;
            }
        }
    }
    sea_tops
}

/// The cliffs between cells of unequal height, and round the node.
fn sides(land: &Land, quads: &mut Vec<Quad>) {
    let n = CELLS as i64;
    // Sides, merged along each row of cells. Inside the node a side runs
    // down to the lower neighbour. Along the node's edge it runs down to
    // the node's floor instead (a skirt), and a wall is added wherever the
    // cell just outside is higher: neighbours drawn at another level, or
    // in full detail, never quite match, and these hide the cracks.
    for (dx, dz, face) in [(1, 0, 0u32), (-1, 0, 1), (0, 1, 4), (0, -1, 5)] {
        let along_z = dx != 0;
        for row in 0..n {
            // (face, low, high) per cell along the row, for both kinds.
            let mut out_spans = [None; CELLS];
            let mut in_spans = [None; CELLS];
            for k in 0..n {
                let (i, j) = if along_z { (row, k) } else { (k, row) };
                let (ni, nj) = (i + dx, j + dz);
                let top = land.h(i, j);
                let beyond = land.h(ni, nj);
                let edge = !(0..n).contains(&ni) || !(0..n).contains(&nj);
                let ours = (land.top_colour(i, j), land.side_colour(i, j));
                let theirs = (land.top_colour(ni, nj), land.side_colour(ni, nj));
                if edge && land.sea(i, j) && land.sea(ni, nj) {
                    // (Nothing to hide between waves, but it would show
                    // over their troughs.)
                } else if edge {
                    out_spans[k as usize] = Some((0, top, ours));
                    if beyond > top {
                        in_spans[k as usize] = Some((top, beyond, theirs));
                    }
                } else if beyond < top {
                    out_spans[k as usize] = Some((beyond, top, ours));
                }
            }
            for (spans, f) in [(&out_spans, face), (&in_spans, face ^ 1)] {
                let mut k = 0;
                while k < CELLS {
                    let Some((lo, hi, (band, side))) = spans[k] else {
                        k += 1;
                        continue;
                    };
                    let mut len = 1;
                    while k + len < CELLS && spans[k + len] == spans[k] {
                        len += 1;
                    }
                    let (i, j) = if along_z {
                        (row, k as i64)
                    } else {
                        (k as i64, row)
                    };
                    let plane = if along_z {
                        (i + dx.max(0)) as i32
                    } else {
                        (j + dz.max(0)) as i32
                    };
                    // Grass (or water, or a roof) on the top cell of every
                    // side, earth (or walls) below.
                    let split = (hi - 1).max(lo);
                    for (lo, hi, colour) in [(lo, split, side), (split, hi, band)] {
                        if hi <= lo {
                            continue;
                        }
                        if along_z {
                            // X faces: u is y, v is z.
                            put(quads, [plane, lo, j as i32], hi - lo, len as i32, f, colour);
                        } else {
                            // Z faces: u is x, v is y.
                            put(quads, [i as i32, lo, plane], len as i32, hi - lo, f, colour);
                        }
                    }
                    k += len;
                }
            }
        }
    }
}

/// The steps trees are drawn in, in units: plates' and studs' both, or only
/// studs'.
const BRICKS: i64 = 2;
const STUDS: i64 = 10;

/// From, to (units) and the colour.
type Block = (I64Vec3, I64Vec3, Colour);

/// Trees and rocks as boxes, near enough to still be seen.
fn woods(wg: &WorldGen, key: LodKey) -> Vec<Block> {
    let (ox, oz) = key.origin();
    let size = key.span() as i64 * SECTION_SIZE as i64;
    let (xs, zs) = ((ox, ox + size), (oz, oz + size));
    let mut out = Vec::new();
    rocks_in(wg, xs, zs, |r| {
        let (w, d) = r.footprint();
        let up = if r.big { 2 * 12 } else { 12 };
        let from = I64Vec3::new(r.x, r.ground, r.z);
        out.push((from, from + I64Vec3::new(w, up, d), ROCK));
    });
    railways::seen(wg, xs, zs, true, |b| out.push(b));
    city::bridges(wg.seed(), xs, zs, |b| {
        // (Each in the node it begins in.)
        if (xs.0..xs.1).contains(&b.0.x) && (zs.0..zs.1).contains(&b.0.z) {
            out.push(b);
        }
    });
    if key.level <= TIER_LEVEL {
        tree_boxes_in(wg, xs, zs, |lo, hi, c| out.push((lo, hi, c)));
        return out;
    }
    trees_in(wg, xs, zs, |t: Tree| {
        let from = I64Vec3::new(t.x, t.ground, t.z);
        let top = from + I64Vec3::Y * t.trunk;
        out.push((from, top + I64Vec3::new(t.width, 0, t.width), t.bark));
        // As wide as its tiers are, taken together.
        let wide = (t.canopy * 7 / 10).max(t.width + 2 * STUDS);
        let out_by = I64Vec3::new(1, 0, 1) * ((wide - t.width) / 2);
        let round = |lo: i64, hi: i64, c: Colour| {
            let (lo, hi) = (
                top + I64Vec3::Y * lo,
                top + I64Vec3::new(t.width, hi, t.width),
            );
            (lo - out_by, hi + out_by, c)
        };
        let mid = if t.over == t.leaves {
            t.crown
        } else {
            t.crown / 2
        };
        out.push(round(0, mid, t.leaves));
        if mid < t.crown {
            out.push(round(mid, t.crown, t.over));
        }
    });
    out
}

/// Put box `b` into a node of `unit`-sized steps from `o`.
fn stand(quads: &mut Vec<Quad>, o: I64Vec3, unit: i64, &(lo, hi, c): &Block) {
    let r = |v: I64Vec3| {
        (v - o + unit / 2)
            .div_euclid(I64Vec3::splat(unit))
            .as_ivec3()
    };
    // (A tree's leaves may reach over the node's edge.)
    let lo = r(lo).clamp(IVec3::ZERO, IVec3::splat(1022));
    let hi = r(hi).max(lo + 1).min(IVec3::splat(1023));
    let (p, s) = (lo, hi - lo);
    put(quads, [p.x, hi.y, p.z], s.z, s.x, 2, c.0);
    put(quads, [hi.x, p.y, p.z], s.y, s.z, 0, c.0);
    put(quads, [p.x, p.y, p.z], s.y, s.z, 1, c.0);
    put(quads, [p.x, p.y, hi.z], s.x, s.y, 4, c.0);
    put(quads, [p.x, p.y, p.z], s.x, s.y, 5, c.0);
}

/// Raise the cells (with a one-cell border, as in `mesh`) that towns and
/// cities build on: to where their pieces, stacked from the top down, cover half the
/// cell (so a lone lamp post doesn't make a spike), with that piece's
/// colour on top and the colour deeper down on the sides.
pub(super) fn raise_towns(
    wg: &WorldGen,
    key: LodKey,
    heights: &mut [i64],
    tops: &mut [u16],
    sides: &mut [u16],
) {
    const B: i64 = super::ground::B as i64;
    let cell = key.cell();
    let (ox, oz) = key.origin();
    let (x0, z0) = (ox - cell, oz - cell);
    let (x1, z1) = (x0 + B * cell, z0 + B * cell);
    // Per cell: (top, area covered, colour, and that of its sides if it's a
    // whole building) of each piece over it.
    type Piled = (i64, i64, u16, Option<u16>);
    let mut stacks: Vec<Vec<Piled>> = Vec::new();
    let mut stack = |min: glam::I64Vec3, max: glam::I64Vec3, colour: u16, side: Option<u16>| {
        if stacks.is_empty() {
            stacks.resize_with((B * B) as usize, Vec::new);
        }
        let i0 = ((min.x - x0).div_euclid(cell)).max(0);
        let i1 = ((max.x - 1 - x0).div_euclid(cell)).min(B - 1);
        let j0 = ((min.z - z0).div_euclid(cell)).max(0);
        let j1 = ((max.z - 1 - z0).div_euclid(cell)).min(B - 1);
        for j in j0..=j1 {
            let (cz0, cz1) = (z0 + j * cell, z0 + (j + 1) * cell);
            let dz = max.z.min(cz1) - min.z.max(cz0);
            for i in i0..=i1 {
                let (cx0, cx1) = (x0 + i * cell, x0 + (i + 1) * cell);
                let dx = max.x.min(cx1) - min.x.max(cx0);
                stacks[(j * B + i) as usize].push((max.y, dx * dz, colour, side));
            }
        }
    };
    towns::boxes_in(wg, (x0, x1), (z0, z1), |min, max, c| {
        stack(min, max, c.0, None)
    });
    city::masses(wg.seed(), (x0, x1), (z0, z1), |m| {
        stack(m.min, m.max, m.roof.0, Some(m.wall.0))
    });
    let area = cell * cell;
    for (k, stack) in stacks.iter_mut().enumerate() {
        stack.sort_unstable_by_key(|&(top, ..)| std::cmp::Reverse(top));
        let mut covered = 0;
        let mut roof = None;
        for &(top, a, colour, side) in stack.iter() {
            covered += a;
            if roof.is_none() && 2 * covered >= area {
                roof = Some((top, colour));
                tops[k] = colour;
                sides[k] = side.unwrap_or(colour);
                heights[k] = heights[k].max((top + cell / 2).div_euclid(cell));
                if side.is_some() {
                    break;
                }
            } else if roof.is_some_and(|(t, c)| covered >= 3 * area && colour != c && top < t) {
                sides[k] = colour;
                break;
            }
        }
    }
}
