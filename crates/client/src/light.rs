//! Light (§5.1): daylight from the sky and the glow of lamps and crystals,
//! flooded through the space bricks leave open, so caves, mines and rooms
//! are dark unless something lights them.
//!
//! Light lives in cells of 20 units (2 studs), 32 to a section side. A
//! cell is *opaque* when the solid boxes of the bricks in it cover it seen
//! along some axis (at stud × plate resolution), so a wall one stud thick
//! or a floor of plates stops light, a fence or a lamp post doesn't; through
//! what's open of such a cell light goes on as well (`flood.rs`). Each
//! of three channels runs 0..=15: sky light, straight down from an open
//! sky without fading (dimmed by water it passes), then one step less per
//! cell sideways or around corners; and lamp and crystal light, 15 at the
//! source and one less per cell. A fourth, lava's, starts at 31 and so
//! reaches twice as far: there's a lot of it where there is any.
//!
//! A section's light is worked out with its mesh, from the same 3 × 3 × 3
//! neighbourhood: light reaches at most 15 cells, so everything that can
//! light the section is within the box of 16 cells around it. What's above
//! the neighbourhood arrives as [`Roofs`]: the cell columns something
//! opaque covers higher up, kept per section on the main thread.
//!
//! The result is a `DIM`³ RGBA texture: the section's cells and a one-cell
//! border, so filtering is seamless across sections, and past its far sides
//! as many cells as its bricks can reach out over them (`PAST`). Opaque cells take one
//! less than their brightest neighbour, so filtering towards them darkens
//! corners a little rather than to black. They're marked as opaque in the last
//! bits of their sky light, for what has a dark room on its other side
//! (`kept_out` in parts/light.wgsl).

use brickstead_common::colour;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, UnitBox};
use brickstead_common::section::Section;
use brickstead_common::shape::{Colour, Look, ShapeRegistry};
use brickstead_common::water::Fluid;
use brickstead_common::world::World;
use glam::IVec3;

use crate::flood::{Buckets, Slots, flood, opaque, queue_edges};
use crate::gi::{self, Paint};

/// Cell size in units.
pub const CELL: i32 = 20;
/// Cells per section side.
pub const N: i32 = SECTION_SIZE / CELL;
/// Cells past a section's far borders that its light has as well. A brick is
/// its lowest corner's section's, and all of its faces are lit by that one's
/// light: those of a `brick_4x8` can be 70 units outside. (Looked up at the
/// border instead they'd be inside the rock beside them, and black.)
pub const PAST: i32 = 4;
/// Texture side: the section's cells, a border, and those.
pub const DIM: usize = (N + 2 + PAST) as usize;
/// Brightest light level.
pub const MAX: u8 = 15;
/// What's left of daylight straight down under any depth of water: the sea's
/// bed is dim, not dark as a cave.
const DEEP_SEA: u8 = 3;
/// Lava's brightest: as far as its neighbours can light a section from.
pub const LAVA_MAX: u8 = N as u8 - 1;
/// Cells around a section that can still light it, and with lava about.
const MARGIN: i32 = MAX as i32 + 1;
const LAVA_MARGIN: i32 = LAVA_MAX as i32 + 1;
/// How far (units) light reaches: a change can relight this far around.
/// (Lava's further, but what's left of it there is too little to see it
/// change.)
pub const REACH: i32 = MARGIN * CELL;

/// Cell columns (bit `x + 32 z`) that something opaque in a section covers.
pub type Roof = [u64; 16];
/// For a section's 3 × 3 columns (index `(dz + 1) * 3 + dx + 1`): the cell
/// columns covered higher up than its neighbourhood.
pub type Roofs = [Roof; 9];

/// Sub-cells occupied, bit `sx + 2 sz + 4 sy` (2 studs × 5 plates × 2 studs).
pub const SOLID: u32 = (1 << 20) - 1;
pub const WATER: u32 = 1 << 20;
const LAMP: u32 = 1 << 21;
const CRYSTAL: u32 = 1 << 22;
const LAVA: u32 = 1 << 23;
/// Something see-through: nothing to light, but it's lit itself.
const GLASS: u32 = 1 << 24;
/// A brick of the section itself, not one next to it.
const OWN: u32 = 1 << 25;

/// The sky light of a texel, marked as an opaque cell's or not.
fn marked(sky: u8, solid: bool) -> u8 {
    match solid {
        true => sky & !3 | 1,
        // (No more than one off.)
        false => sky + (sky & 3 == 1) as u8,
    }
}

/// Whether a texel with sky light `sky` is an opaque cell's.
pub fn marked_solid(sky: u8) -> bool {
    sky & 3 == 1
}

/// What a brick of colour `c` is to light: a flag, or solid (0).
fn kind(c: Colour) -> u32 {
    if colour::is_glass(c) {
        GLASS
    } else if colour::is_water(c) {
        WATER
    } else if c == colour::LAMP || colour::is_fire(c) || c == colour::MAGMA {
        // Unlit lamps come recoloured (power.rs).
        LAMP
    } else if colour::is_crystal(c) {
        CRYSTAL
    } else {
        0
    }
}

/// Whether bricks of colour `c` stop light.
pub fn stops(c: Colour) -> bool {
    kind(c) == 0
}

/// Whether a brick of colour `c` is lit as lamps and fire are.
pub fn burns(c: Colour) -> bool {
    kind(c) == LAMP
}

/// A box of cells, in cells relative to a section's origin.
struct Grid {
    lo: IVec3,
    size: IVec3,
    cells: Vec<u32>,
    /// The colours of the solid sub-cells of the cells `gi.rs` looks at, if
    /// anything's to bounce off them. (Of all of them they'd take 17 MB with
    /// lava about, and a browser never gives memory back.)
    paint: Vec<Paint>,
    /// Set in every cell anything's rastered to.
    mark: u32,
}

impl Grid {
    fn new(lo: IVec3, size: IVec3) -> Self {
        Self {
            lo,
            size,
            cells: vec![0; (size.x * size.y * size.z) as usize],
            paint: Vec::new(),
            mark: 0,
        }
    }

    fn index(&self, c: IVec3) -> usize {
        (c.x + self.size.x * (c.y + self.size.y * c.z)) as usize
    }

    /// The box in section-local units it covers.
    fn units(&self) -> UnitBox {
        UnitBox::new(self.lo * CELL, (self.lo + self.size) * CELL)
    }

    /// Mark what `b` (section-local units) fills: its sub-cells as solid,
    /// of colour `c`, or with `flag`, every cell it reaches into.
    fn raster(&mut self, b: UnitBox, flag: u32, c: Colour) {
        // Sub-cells per cell and their size, per axis.
        const PER: [i32; 3] = [2, 5, 2];
        const SUB: [i32; 3] = [10, 4, 10];
        // From and to which of the grid's sub-cells it has the middles of.
        let (mut from, mut to) = ([0u32; 3], [0u32; 3]);
        for a in 0..3 {
            let (sub, lo) = (SUB[a], self.lo[a] * CELL);
            let first = |v: i32| (v - lo - sub / 2 + sub - 1).max(0) as u32 / sub as u32;
            from[a] = first(b.min[a]);
            to[a] = first(b.max[a]).min((self.size[a] * PER[a]) as u32);
            if from[a] >= to[a] {
                return;
            }
        }
        // Which cells those are in, and a bit for each in one of these.
        let cells = |a: usize| from[a] / PER[a] as u32..=(to[a] - 1) / PER[a] as u32;
        let bits = |a: usize, cell: u32| {
            let (per, at) = (PER[a] as u32, cell * PER[a] as u32);
            let (lo, hi) = (from[a].max(at) - at, to[a].min(at + per) - at);
            (1u32 << hi) - (1 << lo)
        };
        // (Each axis's bits spread out to where they go in a cell's, so that
        // times each other they're the box's. This is done for some hundred
        // thousand bricks a mesh: no branches or lists.)
        for z in cells(2) {
            let zs = [0, 1, 4, 5][bits(2, z) as usize];
            for y in cells(1) {
                let b = bits(1, y);
                let ys = b & 1 | (b & 2) << 3 | (b & 4) << 6 | (b & 8) << 9 | (b & 16) << 12;
                for x in cells(0) {
                    let m = bits(0, x) * zs * ys;
                    let at = IVec3::new(x as i32, y as i32, z as i32);
                    let i = self.index(at);
                    self.cells[i] |= self.mark | if flag == 0 { m } else { flag };
                    if flag == 0 && !self.paint.is_empty() {
                        self.paint(at, m, c);
                    }
                }
            }
        }
    }

    /// The solid sub-cells `m` of the cell `at` are of colour `c`.
    fn paint(&mut self, at: IVec3, m: u32, c: Colour) {
        let Some(at) = gi::index(at + self.lo) else {
            return;
        };
        if m == SOLID {
            self.paint[at] = [c.0 as u8; 20];
            return;
        }
        let mut left = m;
        while left != 0 {
            self.paint[at][left.trailing_zeros() as usize] = c.0 as u8;
            left &= left - 1;
        }
    }

    /// Every brick of `section`, whose origin is `offset` units from ours,
    /// that reaches into the grid.
    fn add(&mut self, reg: &ShapeRegistry, section: &Section, offset: IVec3) {
        self.add_bricks(reg, section, offset);
        self.add_water(section, offset);
    }

    fn add_bricks(&mut self, reg: &ShapeRegistry, section: &Section, offset: IVec3) {
        let units = self.units();
        let query = UnitBox::new(units.min - offset, units.max - offset);
        section.query(reg, query, |_, b| {
            let Some(shape) = reg.get(b.kind.shape) else {
                return;
            };
            // (A logic part at work comes in a colour there's none of.)
            let base = (shape.paint.as_ref()).map_or(b.kind.colour, |p| p.base());
            let flag = kind(base);
            let at = b.pos.get() + offset;
            let own = shape.paint.as_ref().map_or(&[][..], |p| &p.boxes);
            let tank =
                (shape.paint.as_ref()).is_some_and(|p| p.looks.iter().any(|l| l.1 == Look::Level));
            for (i, s) in shape.placed_solid(b.orient).enumerate() {
                // (Only a torch's flame lights of itself.)
                match own.get(i) {
                    // (Light goes through a tank's glass, and its water.)
                    Some(&c) if tank && c != colour::METAL => {
                        self.raster(s.translate(at), kind(colour::GLASS), colour::GLASS)
                    }
                    Some(&c) if c == colour::FLAME => self.raster(s.translate(at), LAMP, c),
                    _ => self.raster(s.translate(at), flag, base),
                }
            }
        });
    }

    /// Its water, each column's spans (to the unit).
    fn add_water(&mut self, section: &Section, offset: IVec3) {
        let units = self.units();
        let q = brickstead_common::water::Q as i32;
        let stud = brickstead_common::lattice::UNITS_PER_STUD;
        for (x, z, spans) in section.water().columns() {
            let (x, z) = (x as i32 * stud + offset.x, z as i32 * stud + offset.z);
            if x + stud <= units.min.x
                || x >= units.max.x
                || z + stud <= units.min.z
                || z >= units.max.z
            {
                continue;
            }
            for sp in spans {
                let (lo, hi) = (
                    sp.lo as i32 / q + offset.y,
                    (sp.hi as i32 + q - 1) / q + offset.y,
                );
                if hi <= units.min.y || lo >= units.max.y {
                    continue;
                }
                self.raster(
                    UnitBox::new(IVec3::new(x, lo, z), IVec3::new(x + stud, hi, z + stud)),
                    match sp.fluid {
                        Fluid::Water => WATER,
                        Fluid::Lava => LAVA,
                        Fluid::Aether => CRYSTAL,
                    },
                    sp.fluid.colour(),
                );
            }
        }
    }
}

/// The cell columns something opaque in `section` covers.
pub fn roof(reg: &ShapeRegistry, section: &Section) -> Roof {
    let mut out = [0; 16];
    let all = UnitBox::new(IVec3::ZERO, IVec3::splat(SECTION_SIZE));
    reroof(reg, section, all, &mut out);
    out
}

/// Bring `roof`, that of `section`, up to date where a brick in `changed`
/// (section-local units) came or went. Looking at all of the section takes
/// over a millisecond, and part of a building may fall in one frame: 200
/// bricks' worth take 5 ms like this, and 350 looking at all of it each time
/// (`a_fall_costs`).
pub fn reroof(reg: &ShapeRegistry, section: &Section, changed: UnitBox, roof: &mut Roof) {
    let cell = |v: IVec3| v.div_euclid(IVec3::splat(CELL));
    let lo = cell(changed.min).max(IVec3::ZERO).with_y(0);
    let hi = (cell(changed.max - 1) + 1).min(IVec3::splat(N)).with_y(N);
    if lo.cmpge(hi).any() {
        return;
    }
    let mut grid = Grid::new(lo, hi - lo);
    // (Water covers nothing.)
    grid.add_bricks(reg, section, IVec3::ZERO);
    for z in lo.z..hi.z {
        for x in lo.x..hi.x {
            let at = |y| grid.index(IVec3::new(x, y, z) - lo);
            let covered = (0..N).any(|y| opaque(grid.cells[at(y)]));
            let bit = (x + N * z) as usize;
            let (word, bit) = (&mut roof[bit / 64], 1 << (bit % 64));
            *word = if covered { *word | bit } else { *word & !bit };
        }
    }
}

/// A section's light, as `DIM`³ texels of RGBA: sky, lamp, crystal and
/// lava light (0..=255), then what's bounced off bricks (`gi.rs`). `world`
/// holds the section's neighbourhood.
pub fn light(reg: &ShapeRegistry, world: &World, pos: SectionPos, roofs: &Roofs) -> Vec<u8> {
    // The section, the margin around it, and up to the top of the section
    // above (whose bricks shade it from straight above).
    let around = || {
        let near = (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z)));
        near.flat_map(|(x, z)| (-1..=1).map(move |y| IVec3::new(x, y, z)))
    };
    let has_lava = around().any(|d| {
        world.section(SectionPos(pos.0 + d)).is_some_and(|s| {
            let mut columns = s.water().columns();
            columns.any(|(_, _, spans)| spans.iter().any(|sp| sp.fluid == Fluid::Lava))
        })
    });
    let margin = if has_lava { LAVA_MARGIN } else { MARGIN };
    let lo = IVec3::splat(-margin);
    let size = IVec3::new(N + 2 * margin, margin + 2 * N, N + 2 * margin);
    let mut grid = Grid::new(lo, size);
    grid.paint = vec![Paint::default(); gi::CELLS];
    for d in around() {
        if let Some(s) = world.section(SectionPos(pos.0 + d)) {
            grid.mark = if d == IVec3::ZERO { OWN } else { 0 };
            grid.add(reg, s, d * SECTION_SIZE);
        }
    }
    let cells = &grid.cells;
    let len = cells.len();
    let (sx, sy) = (size.x as usize, size.y as usize);

    // Sky: straight down every column the roofs leave open.
    let mut sky = vec![0u8; len];
    let mut queue = Buckets::default();
    for k in 0..size.z {
        // (A row at a time, as they lie in memory.)
        let mut row: Vec<u8> = (0..size.x)
            .map(|i| {
                let (cx, cz) = (lo.x + i, lo.z + k);
                let roof = &roofs[((cz.div_euclid(N) + 1) * 3 + cx.div_euclid(N) + 1) as usize];
                let bit = (cx.rem_euclid(N) + N * cz.rem_euclid(N)) as usize;
                let covered = roof[bit / 64] >> (bit % 64) & 1 != 0;
                if covered { 0 } else { MAX }
            })
            .collect();
        for j in (0..size.y).rev() {
            let at = grid.index(IVec3::new(0, j, k));
            let to = &mut sky[at..at + sx];
            for ((level, to), &m) in row.iter_mut().zip(to).zip(&cells[at..]) {
                let dimmed = m & WATER != 0 && *level > DEEP_SEA;
                *level = if opaque(m) { 0 } else { *level - dimmed as u8 };
                *to = *level;
            }
        }
    }
    queue_edges(&sky, &mut queue, size);
    let sky_in = flood(&mut sky, cells, &mut queue, size);

    let kinds = cells.iter().fold(0, |all, m| all | m);
    let mut glow = |flag: u32, max: u8| {
        let mut levels = vec![0u8; len];
        if kinds & flag == 0 {
            return (levels, Slots::default());
        }
        for (idx, &m) in cells.iter().enumerate() {
            if m & flag != 0 {
                levels[idx] = max;
                queue.push(max, idx);
            }
        }
        let slots = flood(&mut levels, cells, &mut queue, size);
        (levels, slots)
    };
    let (lamp, lamp_in) = glow(LAMP, MAX);
    let (crystal, crystal_in) = glow(CRYSTAL, MAX);
    let (lava, lava_in) = glow(LAVA, LAVA_MAX);

    // The section, a border of one cell and what's past it.
    let mut out = vec![0u8; DIM * DIM * DIM * 4];
    let mut texel = 0;
    for z in -1..=N + PAST {
        for y in -1..=N + PAST {
            for x in -1..=N + PAST {
                let c = IVec3::new(x, y, z) - lo;
                let idx = grid.index(c);
                let solid = opaque(cells[idx]);
                let channels = [
                    (&sky, &sky_in, MAX),
                    (&lamp, &lamp_in, MAX),
                    (&crystal, &crystal_in, MAX),
                    (&lava, &lava_in, LAVA_MAX),
                ];
                for (ch, (levels, slots, max)) in channels.into_iter().enumerate() {
                    let mut v = levels[idx];
                    if solid {
                        let near = [
                            idx - 1,
                            idx + 1,
                            idx - sx,
                            idx + sx,
                            idx - sx * sy,
                            idx + sx * sy,
                        ];
                        // Inside the grid: the border is well within it.
                        v = near
                            .iter()
                            .map(|&n| levels[n])
                            .max()
                            .unwrap_or(0)
                            .saturating_sub(1)
                            .max(slots.level(idx));
                    }
                    out[texel + ch] = (v as u32 * 255 / max as u32) as u8;
                }
                out[texel] = marked(out[texel], solid);
                texel += 4;
            }
        }
    }
    // Only what's near enough to look at, and nothing else kept meanwhile.
    let near = |v: &[u8]| gi::cut(v, lo, size);
    let (sky, glow) = (near(&sky), [&lamp, &crystal, &lava].map(|v| near(v)));
    let cells = gi::cut(&grid.cells, lo, size);
    let paint = grid.paint;
    drop((grid.cells, lamp, crystal, lava));
    let opaque: Vec<bool> = cells.iter().map(|&m| opaque(m)).collect();
    let lit = gi::Lit {
        opaque: &opaque,
        filled: &|i, past| cells[i] & if past { OWN } else { !0 } != 0,
        solid: &|i| cells[i] & SOLID,
        paint: &paint,
        sky: &sky,
        glow: glow.each_ref().map(|v| &v[..]),
        lamp: gi::lamp_light(pos),
    };
    gi::look_round(&lit, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use brickstead_common::orientation::Orientation;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::BrickKind;
    use brickstead_common::world::Brick;
    use glam::I64Vec3;

    use super::*;

    fn place(world: &mut World, reg: &ShapeRegistry, name: &str, pos: [i64; 3], c: Colour) {
        world
            .place(
                reg,
                Brick {
                    kind: BrickKind {
                        shape: reg.by_name(name).unwrap(),
                        colour: c,
                    },
                    pos: I64Vec3::from_array(pos),
                    orient: Orientation::yaw(0),
                    flags: BrickFlags::default(),
                    state: 0,
                },
            )
            .unwrap();
    }

    /// What fills a cell is every sub-cell whose middle a box has.
    #[test]
    fn a_box_fills_the_sub_cells_whose_middles_it_has() {
        let (lo, size) = (IVec3::new(-3, -2, 1), IVec3::new(6, 5, 7));
        for n in 0..3000u64 {
            let r = |k: u64, lo: i32, hi: i32| {
                let h = brickstead_worldgen::noise::hash2(n, k as i64, 0);
                lo + (h % (hi - lo) as u64) as i32
            };
            let min = IVec3::new(r(0, -90, 90), r(1, -70, 90), r(2, -10, 180));
            let long = IVec3::new(r(3, 1, 90), r(4, 1, 60), r(5, 1, 90));
            let b = UnitBox::new(min, min + long);
            let mut grid = Grid::new(lo, size);
            grid.raster(b, 0, colour::ROCK);
            let mut flagged = Grid::new(lo, size);
            flagged.raster(b, WATER, colour::WATER);
            for i in 0..size.element_product() {
                let c = IVec3::new(i % size.x, i / size.x % size.y, i / (size.x * size.y));
                let mut m = 0;
                for s in 0..20 {
                    let sub = IVec3::new(s % 2 * 10 + 5, s / 4 * 4 + 2, s / 2 % 2 * 10 + 5);
                    let mid = (c + lo) * CELL + sub;
                    let has = mid.cmpge(b.min).all() && mid.cmplt(b.max).all();
                    m |= (has as u32) << s;
                }
                assert_eq!(grid.cells[i as usize], m, "{b:?} in {c}");
                let wet = if m == 0 { 0 } else { WATER };
                assert_eq!(flagged.cells[i as usize], wet, "{b:?} in {c}");
            }
        }
    }

    /// Light at section cell (x, y, z): sky, lamp, crystal (0..=255).
    fn at(light: &[u8], x: i32, y: i32, z: i32) -> [u8; 3] {
        let i = ((x + 1) as usize + DIM * ((y + 1) as usize + DIM * (z + 1) as usize)) * 4;
        [light[i], light[i + 1], light[i + 2]]
    }

    /// A closed box of 4 × 4 bricks (80 units, 4 cells) per side, hollow
    /// inside, with its corner at `o`, built from plates and 1-stud walls.
    fn hollow_box(world: &mut World, reg: &ShapeRegistry, o: [i64; 3], size: i64) {
        coloured_box(world, reg, o, size, colour::LIGHT_GREY);
    }

    fn coloured_box(world: &mut World, reg: &ShapeRegistry, o: [i64; 3], size: i64, c: Colour) {
        for y in (0..size).step_by(4) {
            for a in (0..size).step_by(10) {
                for b in (0..size).step_by(10) {
                    let edge = |v: i64| v == 0 || v == size - 10;
                    let wall = y == 0 || y == size - 4 || edge(a) || edge(b);
                    if wall {
                        place(world, reg, "plate_1x1", [o[0] + a, o[1] + y, o[2] + b], c);
                    }
                }
            }
        }
    }

    #[test]
    fn the_sky_lights_the_open_and_not_a_closed_room() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        hollow_box(&mut world, &reg, [200, 200, 200], 160);
        let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
        assert_eq!(at(&l, 2, 2, 2)[0], 255, "open air");
        assert_eq!(at(&l, 14, 14, 14)[0], 0, "inside the room");
        // Lit beside the room, under its overhang a little less.
        assert_eq!(at(&l, 9, 12, 14)[0], 255);
    }

    /// The sky light a face sees at `p` (units), facing along `axis`: as
    /// parts/light.wgsl looks it up, keeping out of walls (`kept_out`) or not.
    fn seen(light: &[u8], p: [f32; 3], axis: usize, way: f32, keeps_out: bool) -> f32 {
        seen_of(0, light, p, (axis, way), keeps_out)
    }

    /// The same of any `channel` of it.
    fn seen_of(
        channel: usize,
        light: &[u8],
        p: [f32; 3],
        (axis, way): (usize, f32),
        keeps_out: bool,
    ) -> f32 {
        let on = p.map(|v| v / CELL as f32 + 1.0);
        let cell = |c: [f32; 3], channel: usize| {
            let [x, y, z] = c.map(|v| (v.floor() as i32).clamp(0, DIM as i32 - 1) as usize);
            light[4 * (x + DIM * (y + DIM * z)) + channel]
        };
        let blocked = |c| marked_solid(cell(c, 0));
        let mut out = on;
        out[axis] += 0.5 * way;
        if keeps_out {
            let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut own = on;
            own[axis] = (on[axis] - 0.05 * way).floor();
            if blocked(own) {
                out[axis] = own[axis] + way + 0.5;
            }
            let mid = [out[b].floor(), out[c].floor()];
            let mut across = mid;
            let at = |across: [f32; 2], i: f32, j: f32| {
                let mut p = out;
                (p[b], p[c]) = (across[0] + i, across[1] + j);
                p
            };
            let to = [out[b], out[c]].map(|v| if v.fract() > 0.5 { 1.0 } else { -1.0 });
            if blocked(at(mid, 0.0, 0.0)) {
                let mut least = f32::MAX;
                for i in 0..9 {
                    let by = [(i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0];
                    let there = at(mid, by[0], by[1]);
                    if blocked(there) {
                        continue;
                    }
                    // (Up and down there's no wrong side.)
                    let wrong = |k: usize| [b, c][k] != 1 && by[k] == -to[k];
                    let far = 8.0 * (wrong(0) as u8 + wrong(1) as u8) as f32
                        + 0.25 * (by[0] * by[1]).abs();
                    let of = |channel| cell(there, channel) as f32 / 255.0;
                    let much = far + of(0) + 0.9 * of(1).max(of(2)).max(of(3));
                    if much < least {
                        least = much;
                        across = [mid[0] + by[0], mid[1] + by[1]];
                    }
                }
            }
            let beside = [at(across, to[0], 0.0), at(across, 0.0, to[1])].map(blocked);
            for (a, i) in [(b, 0), (c, 1)] {
                if across[i] != mid[i] || beside[i] {
                    out[a] = across[i] + 0.5;
                }
            }
        }
        let first = out.map(|v| (v - 0.5).floor());
        let mut sum = 0.0;
        for k in 0..8 {
            let d = [k & 1, k >> 1 & 1, k >> 2].map(|v| v as f32);
            let part = |a: usize| 1.0 - (out[a] - 0.5 - first[a] - d[a]).abs();
            let at = std::array::from_fn(|a| first[a] + d[a]);
            sum += cell(at, channel) as f32 / 255.0 * part(0) * part(1) * part(2);
        }
        sum
    }

    #[test]
    fn a_torch_lights_a_room_as_a_lamp_does() {
        let reg = ShapeRegistry::builtin();
        for name in ["torch", "torch_on_wall"] {
            let mut world = World::new();
            let kind = BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: colour::ROCK,
            };
            let torch = Brick {
                kind,
                pos: I64Vec3::new(300, 300, 300),
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            };
            world.place(&reg, torch).unwrap();
            let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
            let lamp = |x: usize| l[4 * (x / 20 + 1 + DIM * (16 + DIM * 16)) + 1];
            assert!(lamp(305) > 200 && lamp(365) < lamp(305), "{name}");
        }
    }

    /// A wall with a slot in it a brick high, lower than a cell: one sees
    /// through it, so what's behind it is lit too. With only a plate's gap
    /// there's less, and with none there's nothing.
    #[test]
    fn light_gets_through_a_slot_lower_than_a_cell() {
        let reg = ShapeRegistry::builtin();
        // How much is behind a wall two studs thick with that much left open,
        // wherever that is in a cell.
        let behind = |from: i64, high: i64| {
            let mut world = World::new();
            hollow_box(&mut world, &reg, [200, 200, 200], 160);
            place(&mut world, &reg, "brick_1x1", [240, 204, 280], colour::LAMP);
            for y in (204..356)
                .step_by(4)
                .filter(|y| !(from..from + high).contains(y))
            {
                for (x, z) in (210..350).step_by(10).flat_map(|z| [(280, z), (290, z)]) {
                    place(&mut world, &reg, "plate_1x1", [x, y, z], colour::LIGHT_GREY);
                }
            }
            at(
                &light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]),
                15,
                12,
                14,
            )[1]
        };
        for from in (220..244).step_by(4) {
            let (slot, crack, none) = (behind(from, 12), behind(from, 4), behind(from, 0));
            assert!(slot > 100, "{from}: {slot}");
            assert!(crack < slot, "{from}: {crack} of {slot}");
            assert_eq!(none, 0, "{from}");
        }
    }

    /// A wall's cells have the light of its bright side; the dark side must
    /// not show it, where it's thinner than a cell, nor along the floor beside.
    #[test]
    fn no_daylight_comes_through_a_thin_wall() {
        let reg = ShapeRegistry::builtin();
        // How much there is on the inside of a room's walls, floor and
        // ceiling, at most, and how little on the outside of a wall.
        let (mut before, mut inside, mut outside) = (0.0f32, 0.0f32, 1.0f32);
        for o in [200, 210] {
            let mut world = World::new();
            hollow_box(&mut world, &reg, [o, 200, o], 160);
            let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
            let (lo, hi) = (o as f32 + 10.0, o as f32 + 150.0);
            for i in 0..=28 {
                for j in 0..=28 {
                    let on = |v: i32| lo + 0.1 + (hi - lo - 0.2) * v as f32 / 28.0;
                    let y = 204.1 + 151.8 * j as f32 / 28.0;
                    for (p, axis, way) in [
                        ([lo, y, on(i)], 0, 1.0),
                        ([hi, y, on(i)], 0, -1.0),
                        ([on(i), y, lo], 2, 1.0),
                        ([on(i), 204.0, on(j)], 1, 1.0),
                        ([on(i), 356.0, on(j)], 1, -1.0),
                    ] {
                        before = before.max(seen(&l, p, axis, way, false));
                        inside = inside.max(seen(&l, p, axis, way, true));
                    }
                    outside = outside.min(seen(&l, [o as f32, y, on(i)], 0, -1.0, true));
                }
            }
        }
        assert!(before > 0.4, "it's not about anything: {before}");
        assert!(inside < 0.01, "{inside} inside");
        assert!(outside > 0.95, "{outside} outside");
    }

    /// Two rooms with a wall between that's thinner than a cell, and a lamp in
    /// one: the other's dark up to the wall, and the lit one bright.
    #[test]
    fn no_lamplight_comes_through_a_thin_wall() {
        let reg = ShapeRegistry::builtin();
        for o in [200, 210] {
            let mut world = World::new();
            hollow_box(&mut world, &reg, [o, 200, 200], 160);
            // (They share the wall.)
            for y in (0..160).step_by(4) {
                for a in (0..160).step_by(10) {
                    for b in (10..160).step_by(10) {
                        let edge = y == 0 || y == 156 || a == 0 || a == 150 || b == 150;
                        if edge {
                            let at = [o + 150 + b, 200 + y, 200 + a];
                            place(&mut world, &reg, "plate_1x1", at, colour::LIGHT_GREY);
                        }
                    }
                }
            }
            let lamp = [o + 230, 260, 270];
            place(&mut world, &reg, "brick_1x1", lamp, colour::LAMP);
            let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
            let wall = o as f32 + 150.0;
            for z in (212..348).step_by(3) {
                for off in [0.5, 3.0, 6.0, 9.5] {
                    for (y, way) in [(204.0, 1.0), (356.0, -1.0)] {
                        let at = |x: f32| seen_of(1, &l, [x, y, z as f32], (1, way), true);
                        assert!(at(wall - off) < 0.01, "{o}: {}", at(wall - off));
                        assert!(
                            at(wall + 10.0 + off) > 0.3,
                            "{o}: {}",
                            at(wall + 10.0 + off)
                        );
                    }
                }
            }
        }
    }

    /// (Its colour is only a sign then that its state is how it looks.)
    #[test]
    fn a_logic_part_at_work_sends_back_the_light_it_does_at_rest() {
        let reg = ShapeRegistry::builtin();
        let lit = |c: Colour| {
            let mut world = World::new();
            for x in 0..4 {
                place(&mut world, &reg, "gate_and", [200 + 40 * x, 200, 200], c);
            }
            light(&reg, &world, SectionPos::default(), &[[0; 16]; 9])
        };
        assert!(lit(colour::LOOKED) == lit(colour::LIGHT_GREY));
    }

    #[test]
    fn a_lamp_lights_its_room_with_distance() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        hollow_box(&mut world, &reg, [200, 200, 200], 240);
        place(&mut world, &reg, "brick_1x1", [300, 204, 300], colour::LAMP);
        let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
        let lamp = |x, y, z| at(&l, x, y, z)[1];
        // The lamp's cell also holds the floor, so is opaque; just above
        // it is one step from the lamp.
        assert_eq!(lamp(15, 11, 15), (14 * 255 / 15) as u8);
        assert!(lamp(15, 14, 15) < lamp(15, 11, 15));
        assert!(lamp(15, 14, 15) > 0);
        // None outside the walls.
        assert_eq!(lamp(15, 10, 8), 0);
        assert_eq!(at(&l, 15, 12, 15)[0], 0, "no sky inside");
    }

    #[test]
    fn a_roof_far_above_shades_the_column() {
        let reg = ShapeRegistry::builtin();
        let world = World::new();
        let mut roofs = [[0u64; 16]; 9];
        // Cell column (5, 5) of our own column is covered higher up.
        let bit = 5 + 32 * 5;
        roofs[4][bit / 64] |= 1 << (bit % 64);
        let l = light(&reg, &world, SectionPos::default(), &roofs);
        // Shaded below, but lit from the side: one step down per cell.
        assert_eq!(at(&l, 5, 10, 5)[0], (14 * 255 / 15) as u8);
        assert_eq!(at(&l, 6, 10, 5)[0], 255);
    }

    #[test]
    fn roofs_cover_only_where_bricks_are() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(
            &mut world,
            &reg,
            "plate_2x2",
            [100, 300, 100],
            colour::LIGHT_GREY,
        );
        // A single stud can't cover a 2-stud cell.
        place(
            &mut world,
            &reg,
            "plate_1x1",
            [300, 300, 300],
            colour::LIGHT_GREY,
        );
        let r = roof(&reg, world.section(SectionPos::default()).unwrap());
        let covered = |x: usize, z: usize| r[(x + 32 * z) / 64] >> ((x + 32 * z) % 64) & 1 != 0;
        assert!(covered(5, 5));
        assert!(!covered(15, 15));
        assert_eq!(r.iter().map(|w| w.count_ones()).sum::<u32>(), 1);
    }

    /// A shaft dug through real land brick by brick, and filled in again:
    /// looking only where each was finds the same roof as looking at all of
    /// it.
    #[test]
    fn a_roof_is_kept_up_brick_by_brick() {
        let reg = ShapeRegistry::builtin();
        let wg = brickstead_worldgen::WorldGen::new(1, &reg);
        let (_, top) = wg.column_bounds(0, 0);
        let pos = SectionPos(IVec3::new(0, top - 1, 0));
        let mut section = wg.generate(&reg, pos);
        let mut kept = roof(&reg, &section);
        let shaft = UnitBox::new(IVec3::new(195, 0, 195), IVec3::new(265, SECTION_SIZE, 265));
        let bricks: Vec<_> = (section.iter())
            .filter(|(_, b)| b.bounds(&reg).intersects(shaft))
            .collect();
        let (mut changes, mut done) = (0, 0);
        let mut check = |section: &Section, b: &brickstead_common::section::SectionBrick| {
            let was = kept;
            reroof(&reg, section, b.bounds(&reg), &mut kept);
            changes += (kept != was) as u32;
            // (Not each time: all of it's slow to look at.)
            done += 1;
            if done % 16 == 0 {
                assert_eq!(kept, roof(&reg, section), "{b:?}");
            }
        };
        for &(slot, b) in &bricks {
            section.remove(&reg, slot).unwrap();
            check(&section, &b);
        }
        for (_, b) in &bricks {
            section.insert(&reg, *b);
            check(&section, b);
        }
        assert_eq!(kept, roof(&reg, &section));
        assert!(changes > 1, "it never changed");
    }

    /// Cost on real terrain. Run with `cargo test --release -p
    /// brickstead-client light_cost -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn light_cost() {
        let reg = ShapeRegistry::builtin();
        let wg = brickstead_worldgen::WorldGen::new(1, &reg);
        for (x, z) in [(0, 0), (3, -2), (-5, 4)] {
            let (lo, hi) = wg.column_bounds(x, z);
            for y in lo..=hi {
                let pos = SectionPos(IVec3::new(x, y, z));
                let mut world = World::new();
                for dz in -1..=1 {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let p = SectionPos(pos.0 + IVec3::new(dx, dy, dz));
                            world.insert_section(p, wg.generate(&reg, p));
                        }
                    }
                }
                let t = web_time::Instant::now();
                let l = light(&reg, &world, pos, &[[0; 16]; 9]);
                let lit = t.elapsed();
                let t = web_time::Instant::now();
                let m = crate::mesh::mesh_section(&reg, &world, pos);
                let meshed = t.elapsed();
                let t = web_time::Instant::now();
                let r = roof(&reg, world.section(pos).unwrap());
                println!(
                    "{pos:?}: light {lit:?} mesh {meshed:?} roof {:?} ({} quads, {} roofed, sky sum {})",
                    t.elapsed(),
                    m.quads.len(),
                    r.iter().map(|w| w.count_ones()).sum::<u32>(),
                    l.chunks(4).map(|c| c[0] as u64).sum::<u64>()
                );
            }
        }
    }

    /// A section's light where it meets the next one's is the same as
    /// theirs, bounced light too (near enough: neither sees all that lights
    /// the other's far side), so there's no seam.
    #[test]
    fn sections_agree_where_they_meet() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        // A room across the border between two sections, with a lamp in it.
        hollow_box(&mut world, &reg, [560, 200, 200], 160);
        place(&mut world, &reg, "brick_1x1", [600, 204, 300], colour::LAMP);
        let of = |x| {
            let pos = SectionPos(IVec3::new(x, 0, 0));
            light(&reg, &world, pos, &[[0; 16]; 9])
        };
        let (a, b) = (of(0), of(1));
        assert_eq!(a.len(), DIM * DIM * DIM * 4 * 5);
        for row in 0..DIM * DIM * 5 {
            // Our last cell and border are its border and first cell.
            let first = N as usize;
            for (ours, theirs) in [(first, 0), (first + 1, 1)] {
                let (i, j) = ((row * DIM + ours) * 4, (row * DIM + theirs) * 4);
                for ch in 0..4 {
                    let off = a[i + ch].abs_diff(b[j + ch]);
                    assert!(off <= 6, "row {row} channel {ch}: {off}");
                }
            }
        }
    }

    /// A cliff of bricks that all start in the section and end well past it
    /// is lit there as the open is, not as the rock at the border.
    #[test]
    fn bricks_are_lit_where_they_reach_out_of_their_section() {
        let reg = ShapeRegistry::builtin();
        let long = reg.by_name("brick_4x8").unwrap();
        let size = reg.get(long).unwrap().bounds.max;
        let (axis, across) = if size.x > size.z { (0, 2) } else { (2, 0) };
        for reach in [10, 30, 50, 70] {
            let mut world = World::new();
            for k in 0..6 {
                for course in 0..12 {
                    let mut at = [0, 200 + course * size.y as i64, 0];
                    at[axis] = (SECTION_SIZE - size[axis] + reach) as i64;
                    at[across] = 200 + k * size[across] as i64;
                    place(&mut world, &reg, "brick_4x8", at, colour::ROCK);
                }
            }
            let l = light(&reg, &world, SectionPos::default(), &[[0; 16]; 9]);
            let mut p = [320.0, 272.0, 320.0];
            p[axis] = (SECTION_SIZE + reach) as f32;
            let sky = seen(&l, p, axis, 1.0, true);
            assert!(sky > 0.9, "{reach} units out: {sky}");
            // And has light from round it, as `gi.rs` finds it.
            let c = p.map(|v| (v / CELL as f32) as usize + 1);
            let slab = DIM * DIM * DIM;
            let t = 2 * slab + c[0] + DIM * (c[1] + DIM * c[2]);
            assert!(l[4 * t + 3] > 100, "{reach} units out: {}", l[4 * t + 3]);
        }
    }

    /// In a red room lit by a lamp, the light off the walls is red. Without
    /// one there's only daylight kept, and in the dark nothing.
    #[test]
    fn light_takes_the_colour_of_the_walls() {
        let reg = ShapeRegistry::builtin();
        let of = |lamp: bool, covered: bool| {
            let mut world = World::new();
            coloured_box(&mut world, &reg, [200, 200, 200], 240, colour::RED);
            if lamp {
                place(&mut world, &reg, "brick_1x1", [300, 204, 300], colour::LAMP);
            }
            let roofs = [[if covered { u64::MAX } else { 0 }; 16]; 9];
            light(&reg, &world, SectionPos::default(), &roofs)
        };
        const SLAB: usize = DIM * DIM * DIM * 4;
        let l = of(true, false);
        let [r, g, b] = at(&l[3 * SLAB..], 15, 14, 11);
        assert!(r > 20 && r > 2 * g && r > 2 * b, "{r} {g} {b}");
        assert_eq!(at(&l[SLAB..], 15, 14, 11), [0; 3], "and no daylight");
        assert_eq!(of(false, false).len(), 3 * SLAB);
    }

    /// A pool of lava lights what's round it, twice as far as a lamp would,
    /// and fading.
    #[test]
    fn lava_lights_the_cave_its_in() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        place(&mut world, &reg, "brick_2x4", [600, 0, 600], colour::ROCK);
        let q = brickstead_common::water::Q;
        for z in 0..4 {
            for x in 0..4 {
                let span = (40 * q, 60 * q, true, Fluid::Lava);
                world.set_fluid(x, z, 0, 640 * q, &[span]);
            }
        }
        let covered = [[u64::MAX; 16]; 9];
        let l = light(&reg, &world, SectionPos(IVec3::ZERO), &covered);
        let lava = |x, y, z| {
            let i = ((x + 1) as usize + DIM * ((y + 1) as usize + DIM * (z + 1) as usize)) * 4;
            l[i + 3]
        };
        assert_eq!(lava(0, 2, 0), 255);
        assert!(
            lava(10, 2, 0) > 150 && lava(20, 2, 0) > 60,
            "{}",
            lava(20, 2, 0)
        );
        assert!(lava(10, 2, 0) > lava(20, 2, 0));
        assert_eq!(at(&l, 0, 2, 0), [0, 0, 0], "and only by lava's own");
    }

    /// Queueing only cells beside darker ones comes to the same as queueing
    /// them all.
    #[test]
    fn only_the_edges_of_shade_need_spreading() {
        let size = IVec3::new(9, 7, 8);
        let len = (size.x * size.y * size.z) as usize;
        let mut rng = crate::sound::Rng::default();
        for _ in 0..200 {
            let cells: Vec<u32> = (0..len)
                .map(|_| match rng.next() {
                    r if r < 0.25 => SOLID,
                    r if r < 0.35 => WATER,
                    _ => 0,
                })
                .collect();
            let start: Vec<u8> = cells
                .iter()
                .map(|&m| {
                    let lit = m != SOLID && rng.next() < 0.6;
                    if lit {
                        MAX - (rng.next() * 3.0) as u8
                    } else {
                        0
                    }
                })
                .collect();
            let (mut all, mut some) = (start.clone(), start.clone());
            let mut queue = Buckets::default();
            for (i, &l) in start.iter().enumerate().filter(|(_, l)| **l > 1) {
                queue.push(l, i);
            }
            flood(&mut all, &cells, &mut queue, size);
            queue_edges(&some, &mut queue, size);
            flood(&mut some, &cells, &mut queue, size);
            assert_eq!(all, some);
        }
    }
}
