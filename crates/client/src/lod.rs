//! Far terrain (§11): coarse stand-ins beyond the streamed area.
//!
//! A node at level *n* covers 2ⁿ⁻¹ × 2ⁿ⁻¹ section columns with a 32 × 32
//! grid of cells 20·2ⁿ⁻¹ units wide. For now the terrain is a pure height
//! field, so the client builds nodes itself from the generator's heights
//! (§10.3): each cell is a box up to the plate-rounded height, meshed as
//! merged tops and cliff sides in the ordinary quad format, in cell units.
//! Player edits don't show in the distance yet.

use std::sync::atomic::{AtomicI32, Ordering};

use glam::{DVec2, DVec3, IVec2, IVec3};
use superbrick_common::colour::{BARK, ROCK, SOIL, WATER};
use superbrick_common::lattice::SECTION_SIZE;
use superbrick_common::layer::Layer;
use superbrick_common::shape::Colour;
use superbrick_worldgen::SEA_LEVEL;
use superbrick_worldgen::realms::{self, Isles, Sheet};
use superbrick_worldgen::swell;
use superbrick_worldgen::{Tree, WorldGen, biome, city, rocks_in, towns, trees_in};

use crate::mesh::{Quad, SectionMesh, pack_pos};

/// Cells per node side.
const CELLS: usize = 32;
/// Cell width at level 1, in units (2 studs).
const CELL: i64 = 20;
/// The coarsest level; a node there covers 32 × 32 columns.
pub const MAX_LEVEL: u8 = 6;
/// Trees and rocks are drawn up to this level; beyond it they'd be under
/// a pixel.
const TREE_LEVEL: u8 = 3;
/// A node is split while the camera is closer than this many node widths.
const SPLIT: f64 = 4.0;
/// Coarsest nodes are drawn out to this many node widths.
const VIEW: f64 = 6.0;
/// How many columns off there's full detail: as the server sends them, or
/// fewer with light graphics.
static REACH: AtomicI32 = AtomicI32::new(superbrick_server::STREAM_RADIUS);
pub const LIGHT_REACH: i32 = 5;

pub fn reach() -> i32 {
    REACH.load(Ordering::Relaxed)
}

pub fn set_reach(columns: i32) {
    REACH.store(columns, Ordering::Relaxed);
}

/// Distances from the camera (units) over which streamed sections give way
/// to far terrain, dithered. With 7 columns sent, and the 3 × 3
/// neighbourhood meshing needs, everything within 4.2 is meshed for a
/// camera anywhere in its column (2.8 with 5), and a circle fits that area
/// best, so full detail ends in a round, soft edge instead of a staircase
/// of columns.
pub fn fade() -> (f64, f64) {
    fade_for(reach())
}

fn fade_for(reach: i32) -> (f64, f64) {
    if reach > LIGHT_REACH {
        (2350.0, 2680.0)
    } else {
        (1500.0, 1800.0)
    }
}

/// Whether column `col` is near enough the camera, at `cam`, that far
/// terrain doesn't show there: wholly within the start of the fade.
pub fn hidden(col: IVec2, cam: DVec3) -> bool {
    let from = col.as_dvec2() * SECTION_SIZE as f64 - DVec2::new(cam.x, cam.z);
    let far = from.abs().max((from + SECTION_SIZE as f64).abs());
    far.length() <= fade().0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LodKey {
    pub layer: Layer,
    pub level: u8,
    /// Node coordinates: columns `x * span .. (x + 1) * span`.
    pub x: i32,
    pub z: i32,
}

impl LodKey {
    /// Columns per side.
    pub fn span(self) -> i32 {
        1 << (self.level - 1)
    }

    /// Cell width in units.
    pub fn cell(self) -> i64 {
        CELL << (self.level - 1)
    }

    /// Minimum corner, in units (x, z).
    fn origin(self) -> (i64, i64) {
        let s = self.span() as i64 * SECTION_SIZE as i64;
        (self.x as i64 * s, self.z as i64 * s)
    }

    fn children(self) -> [LodKey; 4] {
        let (x, z, level) = (self.x * 2, self.z * 2, self.level - 1);
        let layer = self.layer;
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dz)| LodKey {
            layer,
            level,
            x: x + dx,
            z: z + dz,
        })
    }

    /// Whether any of the same land is in both.
    pub fn overlaps(self, other: LodKey) -> bool {
        let (fine, coarse) = if self.level < other.level {
            (self, other)
        } else {
            (other, self)
        };
        let up = coarse.level - fine.level;
        self.layer == other.layer && (fine.x >> up, fine.z >> up) == (coarse.x, coarse.z)
    }

    /// Distance in columns from `p` (in columns) to the node's footprint.
    pub fn distance_to(self, p: DVec2) -> f64 {
        let s = self.span() as f64;
        let lo = DVec2::new(self.x as f64, self.z as f64) * s;
        let nearest = p.clamp(lo, lo + s);
        p.distance(nearest)
    }
}

/// A meshed node: draw `mesh` scaled by `scale` with its origin at `origin`.
pub struct LodMesh {
    pub origin: DVec3,
    pub scale: f32,
    pub mesh: SectionMesh,
    /// Its lamps, for the night: where from the origin (units) and how
    /// strong, negative for a fire (`Light` in lights.wgsl).
    pub lights: Vec<[f32; 4]>,
}

/// In a quad's upper bits (`terrain.wgsl`): a piece of the sea's top, its
/// corners' shares of the swell under it.
const SEA_TOP: u32 = 1 << 12;

fn is_water_top(q: &Quad) -> bool {
    (q.size >> 20) & 7 == 2 && q.colour & 0xffff == superbrick_common::colour::WATER.0 as u32
}

impl LodMesh {
    /// How many of the last quads are water's surface.
    pub fn water_quads(&self) -> u32 {
        let water = self.mesh.quads.iter().rev();
        water.take_while(|q| is_water_top(q)).count() as u32
    }
}

/// The nodes of `layer` to draw around `cam`: finer near it, coarser further
/// out. Also where there's full detail, to stand in for it until it's here;
/// nodes there are a column each.
pub fn select(layer: Layer, cam: DVec3) -> Vec<LodKey> {
    let p = DVec2::new(cam.x, cam.z) / SECTION_SIZE as f64;
    // Full-detail columns are within this many columns of the camera.
    let full_reach = reach() as f64 + 1.0;
    let top = LodKey {
        layer,
        level: MAX_LEVEL,
        x: 0,
        z: 0,
    }
    .span() as f64;
    let reach = (VIEW + 1.0) as i32;
    let centre = (p / top).floor().as_ivec2();
    let mut out = Vec::new();
    let mut stack: Vec<LodKey> = Vec::new();
    for z in -reach..=reach {
        for x in -reach..=reach {
            let key = LodKey {
                layer,
                level: MAX_LEVEL,
                x: centre.x + x,
                z: centre.y + z,
            };
            if key.distance_to(p) < VIEW * top {
                stack.push(key);
            }
        }
    }
    while let Some(key) = stack.pop() {
        let d = key.distance_to(p);
        if layer == Layer::Hell && d * SECTION_SIZE as f64 > HELL_VIEW {
            continue;
        }
        if key.level == 1 {
            out.push(key);
        } else if d < SPLIT * key.span() as f64 || d < full_reach {
            stack.extend(key.children());
        } else {
            out.push(key);
        }
    }
    out
}

/// Build a node from the generator's height field.
pub fn mesh(wg: &WorldGen, key: LodKey) -> LodMesh {
    if key.layer == Layer::Sky {
        return sky_mesh(wg, key);
    }
    if key.layer == Layer::Hell {
        return hell_mesh(wg, key);
    }
    let cell = key.cell();
    let (ox, oz) = key.origin();
    // Heights in cells, with a one-cell border for the sides.
    const B: usize = CELLS + 2;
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
            land[j * B + i] = swell::against((top - SEA_LEVEL).min(swell::BANK) as f64);
            heights[j * B + i] = (top + cell / 2).div_euclid(cell);
        }
    }
    raise_towns(wg, key, &mut heights, &mut tops, &mut sides);
    let top_colour = |i: i64, j: i64| tops[(j + 1) as usize * B + (i + 1) as usize];
    let side_colour = |i: i64, j: i64| sides[(j + 1) as usize * B + (i + 1) as usize];
    let base = *heights.iter().min().expect("non-empty");
    // Inner cell (i, j) relative to the base.
    let h = |i: i64, j: i64| -> i32 {
        (heights[(j + 1) as usize * B + (i + 1) as usize] - base).min(1023) as i32
    };

    let mut quads = Vec::new();
    let mut quad = |p: [i32; 3], u: i32, v: i32, face: u32, colour: u16| {
        quads.push(Quad {
            pos: pack_pos(p),
            size: u as u32 | (v as u32) << 10 | face << 20,
            colour: colour as u32,
        });
    };
    let share = |i: i64, j: i64| shares[(j + 1) as usize * B + (i + 1) as usize];
    let sea = |i: i64, j: i64| share(i, j).is_some();
    // A corner's, in sevenths: the least of the cells round it.
    let corner = |i: i64, j: i64| -> u32 {
        let least = [(i - 1, j - 1), (i, j - 1), (i - 1, j), (i, j)]
            .into_iter()
            .map(|(i, j)| share(i, j).unwrap_or(land[(j + 1) as usize * B + (i + 1) as usize]))
            .fold(1.0, f64::min);
        (least * 7.0) as u32
    };
    // How many cells across the sea's pieces are at most: far off, only the
    // great oceans have waves long enough to see.
    let mid = (ox + 16 * cell, oz + 16 * cell);
    let mut sea_tops = Vec::new();
    let patch = match cell {
        ..=80 => 80 / cell,
        160 => 1,
        _ if biome::vastness(wg.seed(), mid.0 as f64, mid.1 as f64) > 0.0 => 2,
        _ => CELLS as i64,
    };

    // Tops (+Y: u is z, v is x), merged into rectangles of equal height.
    let n = CELLS as i64;
    let mut done = [false; CELLS * CELLS];
    for j in 0..n {
        for i in 0..n {
            if done[(j * n + i) as usize] {
                continue;
            }
            let top = h(i, j);
            let colour = top_colour(i, j);
            let same = |i: i64, j: i64| {
                !done[(j * n + i) as usize] && h(i, j) == top && top_colour(i, j) == colour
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
            if !sea(i, j) {
                quad([i as i32, top, j as i32], d as i32, w as i32, 2, colour);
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
                        .map(|(k, &(a, b))| corner(ii + a, jj + b) << (3 * k))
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
                let top = h(i, j);
                let beyond = h(ni, nj);
                let edge = !(0..n).contains(&ni) || !(0..n).contains(&nj);
                let ours = (top_colour(i, j), side_colour(i, j));
                let theirs = (top_colour(ni, nj), side_colour(ni, nj));
                if edge && sea(i, j) && sea(ni, nj) {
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
                            quad([plane, lo, j as i32], hi - lo, len as i32, f, colour);
                        } else {
                            // Z faces: u is x, v is y.
                            quad([i as i32, lo, plane], len as i32, hi - lo, f, colour);
                        }
                    }
                    k += len;
                }
            }
        }
    }

    // Trees as boxes, near enough to still be seen.
    if key.level <= TREE_LEVEL {
        let size = key.span() as i64 * SECTION_SIZE as i64;
        // A box in units, relative to the node origin, rounded to cells.
        let mut cuboid = |min: [i64; 3], max: [i64; 3], colour: u16| {
            let c = |v: i64| v.div_euclid(cell);
            let r = |v: i64| (v + cell / 2).div_euclid(cell);
            let (x0, z0) = (r(min[0]), r(min[2]));
            let (x1, z1) = (r(max[0]).max(x0 + 1), r(max[2]).max(z0 + 1));
            let y0 = (r(min[1]) - base).clamp(0, 1022);
            let y1 = (c(max[1] + cell - 1) - base).clamp(y0 + 1, 1023);
            let [x0, x1, y0, y1, z0, z1] = [x0, x1, y0, y1, z0, z1].map(|v| v as i32);
            let (w, h, d) = (x1 - x0, y1 - y0, z1 - z0);
            quad([x0, y1, z0], d, w, 2, colour);
            quad([x1, y0, z0], h, d, 0, colour);
            quad([x0, y0, z0], h, d, 1, colour);
            quad([x0, y0, z1], w, h, 4, colour);
            quad([x0, y0, z0], w, h, 5, colour);
        };
        let (xs, zs) = ((ox, ox + size), (oz, oz + size));
        rocks_in(wg, xs, zs, |r| {
            let (w, d) = r.footprint();
            let (x, z) = (r.x - ox, r.z - oz);
            let top = r.ground + if r.big { 2 * 12 } else { 12 };
            cuboid([x, r.ground, z], [x + w, top, z + d], ROCK.0);
        });
        trees_in(wg, xs, zs, |t: Tree| {
            let (x, z) = (t.x - ox, t.z - oz);
            let top = t.ground + t.trunk;
            let w = t.width;
            cuboid([x, t.ground, z], [x + w, top, z + w], BARK.0);
            let inset = (t.canopy - w) / 2;
            cuboid(
                [x - inset, top, z - inset],
                [x + w + inset, top + t.crown, z + w + inset],
                t.leaves.0,
            );
        });
    }

    let mut lights = Vec::new();
    let size = key.span() as i64 * SECTION_SIZE as i64;
    wg.beacons((ox, ox + size), (oz, oz + size), |b| {
        // Over the land as it's drawn, which is coarser than it is.
        let (i, j) = ((b.at.x - ox) / cell, (b.at.z - oz) / cell);
        let ground = (h(i, j) as i64 + base) * cell;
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
    LodMesh {
        origin: DVec3::new(ox as f64, (base * cell) as f64, oz as f64),
        scale: cell as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights,
    }
}

/// Build a node of the sky: its islands' tops, undersides and sides, and
/// what stands on them.
fn sky_mesh(wg: &WorldGen, key: LodKey) -> LodMesh {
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
    const B: i64 = CELLS as i64 + 2;
    let ground: Vec<Vec<Sheet>> = (0..B * B)
        .map(|k| {
            let at = |o: i64, i: i64| o + (i - 1) * cell + cell / 2;
            isles.at(at(ox, k % B), at(oz, k / B))
        })
        .collect();
    let slabs: Vec<Vec<(i32, i32, usize, bool)>> = (0..B * B)
        .map(|k| {
            let sheets = ground[k as usize].iter();
            sheets
                .map(|s| {
                    let lo = (s.bottom + cell / 2).div_euclid(cell);
                    let hi = (s.top + cell / 2).div_euclid(cell).max(lo + 1);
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
    let Some(base) = slabs.iter().flatten().map(|s| s.0).chain(lowest).min() else {
        return empty(cell as f32);
    };
    let at = |i: i64, j: i64| &slabs[((j + 1) * B + i + 1) as usize];
    // Drawn in parts of a cell, so what stands on them keeps its shape.
    let part = if key.level == 1 { 2 } else { 4 };
    let unit = cell / part;
    let part = part as i32;
    let mut quads = Vec::new();
    // Aether under them, and where it pours up: as far as it's level with
    // the parts drawn in. Over the colour: how high it's gone (in parts),
    // and a bit to say it rises free, as in `water_faces`.
    let wet: Vec<Option<(i32, i32, bool)>> = (0..B * B)
        .map(|k| {
            let at = |o: i64, i: i64| o + (i - 1) * cell + cell / 2;
            let (lo, hi, free) = isles.aether(at(ox, k % B), at(oz, k / B)).next()?;
            let y = |v: i64| (v + unit / 2).div_euclid(unit) as i32 - base * part;
            let lo = y(lo).max(0);
            Some((lo, y(hi).max(lo + 1), free))
        })
        .collect();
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
                    colour: superbrick_common::colour::AETHER.0 as u32 | over << 16,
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
    let mut quad = |p: [i32; 3], u: i32, v: i32, face: u32, colour: Colour| {
        quads.push(Quad {
            pos: pack_pos(p.map(|v| v.min(1023))),
            size: u as u32 | (v as u32) << 10 | face << 20,
            colour: colour.0 as u32,
        });
    };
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
                    quad(
                        [i as i32, level - base, j as i32].map(|v| v * part),
                        part,
                        w as i32 * part,
                        face,
                        colour,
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
                                quad(at, (b - a) * part, part, face, colour);
                            } else {
                                quad(at, part, (b - a) * part, face, colour);
                            }
                        }
                    }
                }
            }
        }
    }
    if key.level <= TREE_LEVEL {
        let mut cuboid = |a: DVec3, b: DVec3, c: Colour| {
            let o = DVec3::new(ox as f64, base as f64 * cell as f64, oz as f64);
            let r = |v: DVec3| ((v - o) / unit as f64).round().as_ivec3();
            let lo = r(a).clamp(IVec3::ZERO, IVec3::splat(1000));
            let hi = r(b).max(lo + 1).min(IVec3::splat(1023));
            let (p, s) = (lo, hi - lo);
            quad([p.x, hi.y, p.z], s.z, s.x, 2, c);
            quad([p.x, p.y, p.z], s.z, s.x, 3, c);
            quad([hi.x, p.y, p.z], s.y, s.z, 0, c);
            quad([p.x, p.y, p.z], s.y, s.z, 1, c);
            quad([p.x, p.y, hi.z], s.x, s.y, 4, c);
            quad([p.x, p.y, p.z], s.x, s.y, 5, c);
        };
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
    let faces = Some(crate::mesh::by_face(&mut quads));
    LodMesh {
        origin: DVec3::new(ox as f64, (base as i64 * cell) as f64, oz as f64),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights: Vec::new(),
    }
}

/// How far off (units) the depths are drawn: past that there's nothing but
/// haze, and under their roof no sky to see anything against.
const HELL_VIEW: f64 = 52_000.0;

/// Build a node of the depths: the caves under them, the land, the roof
/// and what's in it, and what stands on the land.
fn hell_mesh(wg: &WorldGen, key: LodKey) -> LodMesh {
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
    #[derive(Clone, Copy, PartialEq)]
    struct Bed {
        lo: i32,
        hi: i32,
        top: Colour,
        under: Colour,
        side: Colour,
    }
    // With a one-cell border.
    const B: i64 = CELLS as i64 + 2;
    let from = (ox - cell + cell / 2, oz - cell + cell / 2);
    let beds: Vec<Vec<Bed>> = realms::hell_far(wg.seed(), from, B, cell)
        .into_iter()
        .map(|slabs| {
            let beds = slabs.into_iter().map(|s| {
                let lo = level(s.lo, false);
                Bed {
                    lo,
                    hi: level(s.hi, s.top == superbrick_common::colour::LAVA).max(lo + 1),
                    top: s.top,
                    under: s.under,
                    side: s.side,
                }
            });
            beds.collect()
        })
        .collect();
    let at = |i: i64, j: i64| &beds[((j + 1) * B + i + 1) as usize];
    let part = part as i32;
    let mut quads = Vec::new();
    let mut quad = |p: [i32; 3], u: i32, v: i32, face: u32, colour: Colour| {
        quads.push(Quad {
            pos: pack_pos(p.map(|v| v.min(1023))),
            size: u.min(1023) as u32 | (v.min(1023) as u32) << 10 | face << 20,
            colour: colour.0 as u32,
        });
    };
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
                quad(p, d as i32 * part, w as i32 * part, face, f.1);
            }
        }
    }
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
                                let lava = superbrick_common::colour::LAVA;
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
                        quad([plane, lo, since], hi - lo, long, face, colour);
                    } else {
                        quad([since, lo, plane], long, hi - lo, face, colour);
                    }
                    false
                });
                going.extend(now.into_iter().map(|s| (s, k)));
            }
        }
    }
    let mut cuboid = |a: DVec3, b: DVec3, c: Colour| {
        // Each belongs to the node its middle is in.
        let mid = (a + b) / 2.0;
        if !(ox..ox + size).contains(&(mid.x as i64)) || !(oz..oz + size).contains(&(mid.z as i64))
        {
            return;
        }
        let o = DVec3::new(ox as f64, base as f64, oz as f64);
        let r = |v: DVec3| ((v - o) / unit as f64).round().as_ivec3();
        let lo = r(a).clamp(IVec3::ZERO, IVec3::splat(1000));
        let hi = r(b).max(lo + 1).min(IVec3::splat(1023));
        let (p, s) = (lo, hi - lo);
        quad([p.x, hi.y, p.z], s.z, s.x, 2, c);
        quad([p.x, p.y, p.z], s.z, s.x, 3, c);
        quad([hi.x, p.y, p.z], s.y, s.z, 0, c);
        quad([p.x, p.y, p.z], s.y, s.z, 1, c);
        quad([p.x, p.y, hi.z], s.x, s.y, 4, c);
        quad([p.x, p.y, p.z], s.x, s.y, 5, c);
    };
    let (xs, zs) = ((ox, ox + size), (oz, oz + size));
    realms::falls_far(wg.seed(), xs, zs, |a, b| {
        cuboid(a, b, superbrick_common::colour::LAVA);
    });
    if key.level <= TREE_LEVEL {
        realms::hell_features(wg.seed(), xs, zs, |f| {
            for (a, b, c) in f.boxes(key.level <= 2) {
                cuboid(a, b, c);
            }
        });
    }
    let faces = Some(crate::mesh::by_face(&mut quads));
    LodMesh {
        origin: DVec3::new(ox as f64, base as f64, oz as f64),
        scale: unit as f32,
        mesh: SectionMesh {
            quads,
            faces,
            ..Default::default()
        },
        lights: Vec::new(),
    }
}

/// Raise the cells (with a one-cell border, as in `mesh`) that towns and
/// cities build on: to where their pieces, stacked from the top down, cover half the
/// cell (so a lone lamp post doesn't make a spike), with that piece's
/// colour on top and the colour deeper down on the sides.
fn raise_towns(
    wg: &WorldGen,
    key: LodKey,
    heights: &mut [i64],
    tops: &mut [u16],
    sides: &mut [u16],
) {
    const B: i64 = CELLS as i64 + 2;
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

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use superbrick_common::colour::{LEAF, LEAF_DARK, LEAF_LIGHT};
    use superbrick_common::shape::ShapeRegistry;

    use super::*;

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
        for r in [LIGHT_REACH, superbrick_server::STREAM_RADIUS] {
            let sent = |c: IVec2| c.length_squared() <= r * r;
            let round =
                |r: i32| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| IVec2::new(x, z)));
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
}
