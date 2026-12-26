//! The ground in bricks: courses of slots, whole ones deep down and cut to
//! the surface near it, coloured by what's there, less what's hollowed out;
//! and the water in and over it.

use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{Colour, ShapeId, ShapeRegistry};
use brickstead_common::water::{Fluid, Q, Span, Water};
use glam::I64Vec3;

use super::biome::{self, Biome};
use super::cells::{Bits, Cells};
use super::columns::Heights;
use super::noise;
use super::realms::DeepBed;
use super::{
    COURSE, DEEP, DEEP_SALT, DEEP_STONE, DIRT_DEPTH, GRASS_DEPTH, PLATE, SEA_LEVEL, SIZE, STUD,
    WorldGen, relief, underground, volcano,
};

/// Piece footprints (studs in x, z) tried when splitting a slot, largest first.
pub(crate) const PIECES: &[(i64, i64)] = &[
    (2, 4),
    (4, 2),
    (2, 3),
    (3, 2),
    (1, 4),
    (4, 1),
    (2, 2),
    (1, 3),
    (3, 1),
    (1, 2),
    (2, 1),
    (1, 1),
];

/// The shapes of [`PIECES`]: plates and bricks, by the studs of the short
/// side and of the long one, less one each.
pub(crate) struct Pieces([[[ShapeId; 4]; 2]; 2]);

impl Pieces {
    pub fn new(shape: impl Fn(&str) -> ShapeId) -> Self {
        Self(["plate", "brick"].map(|kind| {
            [1, 2].map(|a: i64| {
                [1, 2, 3, 4].map(|b: i64| shape(&format!("{kind}_{}x{}", a.min(b), a.max(b))))
            })
        }))
    }

    /// The one `sx` by `sz` studs, and how it's turned for that.
    pub fn get(&self, sx: i64, sz: i64, brick: bool) -> (ShapeId, Orientation) {
        let (a, b) = (sx.min(sz) as usize, sx.max(sz) as usize);
        (
            self.0[brick as usize][a - 1][b - 1],
            Orientation::yaw((sx > sz) as u8),
        )
    }
}

/// One course's slot grid.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pattern {
    /// Slot footprint in units (x, z).
    size: (i64, i64),
    /// Origin of slot (0, 0) in units (x, z).
    offset: (i64, i64),
    pub shape: ShapeId,
    orient: Orientation,
}

/// The slots of one kind (2×4, or 4×8 deep down), by course parity.
pub(crate) fn patterns(shape: ShapeId, (w, d): (i64, i64), offset: i64) -> [Pattern; 2] {
    let (w, d) = (w * STUD, d * STUD);
    [((w, d), 0), ((d, w), offset * STUD)].map(|(size, x)| Pattern {
        size,
        offset: (x, 0),
        shape,
        orient: Orientation::yaw((size.0 > size.1) as u8),
    })
}

/// What of a slot's columns counts for how it's laid.
#[derive(Clone, Copy)]
struct Slot {
    x: i64,
    z: i64,
    /// Its lowest and highest column.
    low: i64,
    high: i64,
    /// What's open in any of them.
    open: Bits,
}

/// The slots of a pattern that overlap a section, by z, then x. A section
/// has some 14 courses of each, so what they share is worked out once.
struct Slots {
    pattern: Pattern,
    /// How many there are in a row along x.
    row: usize,
    all: Vec<Slot>,
}

impl Slots {
    fn new(pattern: Pattern, origin: I64Vec3, heights: &Heights, open: &Cells) -> Self {
        // Slot origins along one axis that overlap `[from, from + SIZE)`.
        let along = |size: i64, offset: i64, from: i64| {
            let first = (from - offset - size).div_euclid(size) + 1;
            let last = (from + SIZE - 1 - offset).div_euclid(size);
            (first..=last).map(move |n| offset + n * size)
        };
        let xs = along(pattern.size.0, pattern.offset.0, origin.x);
        let mut all = Vec::new();
        for z in along(pattern.size.1, pattern.offset.1, origin.z) {
            for x in xs.clone() {
                let mut slot = Slot {
                    x,
                    z,
                    low: i64::MAX,
                    high: i64::MIN,
                    open: Bits::NONE,
                };
                for cz in (z..z + pattern.size.1).step_by(STUD as usize) {
                    for cx in (x..x + pattern.size.0).step_by(STUD as usize) {
                        let h = heights.at(cx, cz);
                        slot.low = slot.low.min(h);
                        slot.high = slot.high.max(h);
                        slot.open = slot.open.or(open.column(cx / STUD, cz / STUD));
                    }
                }
                all.push(slot);
            }
        }
        Self {
            pattern,
            row: xs.count(),
            all,
        }
    }

    /// The one the point (x, z) is in: some of it has to be in the section.
    fn containing(&self, x: i64, z: i64) -> usize {
        let first = self.all[0];
        let i = (x - first.x) / self.pattern.size.0;
        let j = (z - first.z) / self.pattern.size.1;
        j as usize * self.row + i as usize
    }
}

/// The ground round a section.
pub(crate) struct Ground<'a> {
    pub wg: &'a WorldGen,
    /// The section's corner.
    pub origin: I64Vec3,
    /// How high it is.
    pub heights: &'a Heights,
    /// The cells hollowed out of it, from some course's bottom up.
    pub open: &'a Cells,
    pub carver: &'a underground::Carver<'a>,
    /// Whether some of it is a volcano's cone.
    pub volcanic: bool,
    /// The deep's rock, where some of the section may be of that.
    pub deep: Option<DeepBed>,
}

impl Ground<'_> {
    /// Lay the courses `first..=last`.
    pub fn lay(
        &self,
        (first, last): (i64, i64),
        emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
    ) {
        let slots = |p: Pattern| Slots::new(p, self.origin, self.heights, self.open);
        let (big, small) = (self.wg.big.map(slots), self.wg.small.map(slots));
        let mut deep = Vec::new();
        for course in first..=last {
            let y0 = course * COURSE;
            if y0 >= self.heights.max {
                break;
            }
            let parity = course.rem_euclid(2) as usize;
            let (big, small) = (&big[parity], &small[parity]);
            let level = self.open.level(y0.div_euclid(PLATE));
            deep.clear();
            deep.extend(
                (big.all.iter())
                    .map(|s| s.low - (y0 + COURSE) >= DEEP && s.open.course(level) == 0),
            );
            for (s, _) in big.all.iter().zip(&deep).filter(|(_, deep)| **deep) {
                let p = I64Vec3::new(s.x, y0, s.z);
                let Pattern {
                    size,
                    shape,
                    orient,
                    ..
                } = big.pattern;
                emit(p, shape, orient, self.deep_colour(p, size, y0 + COURSE));
            }
            for s in &small.all {
                if !deep[big.containing(s.x, s.z)] {
                    self.lay_slot(s, (y0, level), small.pattern, emit);
                }
            }
        }
    }

    /// Stone's colour for a piece at `p`, `size` across, its top at `top`:
    /// tinted by a cave near, or ore, or as it is there.
    fn deep_colour(&self, p: I64Vec3, size: (i64, i64), top: i64) -> Colour {
        if let Some(c) = self.of_the_deep(p, size) {
            return c;
        }
        self.tint(p, size, top)
            .or_else(|| underground::ore(self.wg, p))
            .unwrap_or_else(|| self.stone(p))
    }

    /// The colour of a piece at `p`, `size` across, if it's of the deep.
    fn of_the_deep(&self, p: I64Vec3, size: (i64, i64)) -> Option<Colour> {
        self.deep.as_ref()?.colour(self.wg, p, size)
    }

    /// The tint of walls by the middle of a piece's top.
    fn tint(&self, p: I64Vec3, size: (i64, i64), top: i64) -> Option<Colour> {
        self.carver.tint(glam::DVec3::new(
            (p.x + size.0 / 2) as f64,
            (top - PLATE / 2) as f64,
            (p.z + size.1 / 2) as f64,
        ))
    }

    /// Plain stone at `p`: grey, then basalt in the deep layers (and
    /// inside volcanoes).
    fn stone(&self, p: I64Vec3) -> Colour {
        const ROLL: [(f64, f64); 2] = [(1400.0, 160.0), (300.0, 40.0)];
        const MOST: i64 = 200;
        if self.volcanic
            && let Some(c) = volcano::stone(self.wg.seed, p.x, p.y, p.z)
        {
            return c;
        }
        // (Noise goes up to 1 at most, so mostly it needn't be asked.)
        let up = p.y - DEEP_STONE;
        let basalt = if up.abs() > MOST {
            up < 0
        } else {
            // (Not `up` against the noise: that rounds otherwise.)
            let roll = noise::fbm2(self.wg.seed ^ DEEP_SALT, p.x as f64, p.z as f64, &ROLL);
            (p.y as f64) < DEEP_STONE as f64 + roll
        };
        if basalt { colour::BASALT } else { colour::ROCK }
    }

    /// Fill one small slot of the course at `y0` (which of a column's cells
    /// its lowest are: `level`), following the surface per stud column.
    fn lay_slot(
        &self,
        s: &Slot,
        (y0, level): (i64, i64),
        pattern: Pattern,
        emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
    ) {
        // Plates of this course a column `h` high gets: those under the
        // surface rounded to the nearest plate.
        let plates = |h: i64| ((h - y0 + PLATE / 2).div_euclid(PLATE)).clamp(0, 3);
        if plates(s.high) == 0 {
            return;
        }
        let (wx, wz) = (pattern.size.0 / STUD, pattern.size.1 / STUD);
        let mut piece = |cx: i64, cz: i64, sx: i64, sz: i64, y: i64, brick: bool| {
            let p = I64Vec3::new(s.x + cx * STUD, y, s.z + cz * STUD);
            let (shape, orient) = self.wg.pieces.get(sx, sz, brick);
            let top = y + if brick { COURSE } else { PLATE };
            emit(p, shape, orient, self.colour(p, (sx, sz), top));
        };
        if plates(s.low) == 3 && s.open.course(level) == 0 {
            piece(0, 0, wx, wz, y0, true);
            return;
        }
        // Each column's, less any hollowed out.
        let mut cells = [0u8; 8];
        let cells = &mut cells[..(wx * wz) as usize];
        for (k, cell) in cells.iter_mut().enumerate() {
            let (x, z) = (s.x + k as i64 % wx * STUD, s.z + k as i64 / wx * STUD);
            let open = self.open.column(x / STUD, z / STUD).course(level);
            *cell = ((1u8 << plates(self.heights.at(x, z))) - 1) & !open;
        }
        if cells.iter().all(|&c| c == 0) {
            return;
        }
        let mut mask = [false; 8];
        let mask = &mut mask[..cells.len()];
        let mut of = |set: &dyn Fn(u8) -> bool, y: i64, brick: bool| {
            for (m, &c) in mask.iter_mut().zip(&*cells) {
                *m = set(c);
            }
            cover(mask, wx, wz, |cx, cz, sx, sz| {
                piece(cx, cz, sx, sz, y, brick)
            });
        };
        of(&|c| c == 0b111, y0, true);
        for layer in 0..3 {
            let set = |c: u8| c != 0b111 && c >> layer & 1 != 0;
            of(&set, y0 + layer * PLATE, false);
        }
    }

    /// The colour of a piece at `p`, `size` studs across, its top at `top`.
    fn colour(&self, p: I64Vec3, (sx, sz): (i64, i64), top: i64) -> Colour {
        let heights = self.heights;
        let (mut surface, mut rocky, mut steep) = (i64::MAX, false, 0);
        for z in (p.z..p.z + sz * STUD).step_by(STUD as usize) {
            for x in (p.x..p.x + sx * STUD).step_by(STUD as usize) {
                let (rock, slope) = heights.rocky_at(x, z);
                surface = surface.min(heights.at(x, z));
                rocky |= rock;
                steep = steep.max(slope);
            }
        }
        let depth = surface - top;
        let size = (sx * STUD, sz * STUD);
        if depth >= DIRT_DEPTH && !self.volcanic {
            // (Deeper, the ground is the same in all.)
            return self
                .of_the_deep(p, size)
                .or_else(|| self.tint(p, size, top))
                .or_else(|| underground::ore(self.wg, p))
                .unwrap_or_else(|| self.stone(p));
        }
        let colour = self.topsoil(
            p,
            size,
            relief::Ground {
                surface,
                depth,
                rocky,
                steep,
            },
        );
        if depth < GRASS_DEPTH {
            return colour;
        }
        self.tint(p, size, top)
            .or_else(|| (depth >= DIRT_DEPTH).then(|| underground::ore(self.wg, p))?)
            .unwrap_or(colour)
    }

    /// The colour of the ground near its surface, or in a volcano.
    fn topsoil(&self, p: I64Vec3, size: (i64, i64), ground: relief::Ground) -> Colour {
        let seed = self.wg.seed;
        let relief::Ground { surface, depth, .. } = ground;
        let shallow = depth < DIRT_DEPTH;
        let biome = if shallow {
            self.heights.biome_at(p.x, p.z)
        } else {
            Biome::Temperate
        };
        let volcanic = self
            .volcanic
            .then(|| volcano::ground(seed, p.x, p.z, surface, depth));
        let mut colour = volcanic
            .flatten()
            .or_else(|| relief::paint(seed, biome, p.x, p.y, p.z, ground))
            .unwrap_or_else(|| biome::ground(biome, surface, depth));
        // A city's streets and lots stand on concrete, where they're
        // higher than what's beside them.
        if ground.rocky && shallow && biome == Biome::City {
            colour = colour::LIGHT_GREY;
        }
        // River beds are gravel, and stones where a spring wells up.
        let river = self.heights.water_at(p.x, p.z);
        if river > SEA_LEVEL && river > surface && shallow {
            colour = match self.wg.river(p.x + size.0 / 2, p.z + size.1 / 2) {
                Some(r) if r.spring > 0.5 => colour::ROCK_LIGHT,
                _ => colour::DARK_TAN,
            };
        }
        if colour == colour::ROCK {
            colour = self.stone(p);
        }
        colour
    }

    /// The section's water: in each stud column, the plate cells from its
    /// terrain top up to the sea or its river, and the flooded cave cells
    /// (`flooded`, and with lava `molten`), but not those structures fill
    /// (`blocked`). Where it's cold the top plate of the sea is ice, a brick
    /// (`emit`ted, merged into the largest plates that fit).
    pub fn lay_water(
        &self,
        blocked: &Cells,
        (flooded, molten): (&Cells, &Cells),
        emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
    ) -> Water {
        const N: i64 = SIZE / STUD;
        let (origin, heights) = (self.origin, self.heights);
        let bottom = origin.y / PLATE;
        let mut water = Water::default();
        let mut ice = Vec::new();
        for k in 0..N * N {
            let (cx, cz) = (k % N, k / N);
            let (px, pz) = (origin.x + cx * STUD, origin.z + cz * STUD);
            let (sx, sz) = (px / STUD, pz / STUD);
            let level = heights.water_at(px, pz);
            let top = (heights.at(px, pz) + PLATE / 2).div_euclid(PLATE);
            // (Cells from here on count from the section's bottom.)
            let to = (level + PLATE - 1).div_euclid(PLATE) - bottom;
            let mut wet = Bits::range((top - bottom).max(0), to.min(SIZE / PLATE));
            let mut hot = Bits::NONE;
            if !flooded.is_empty() || !molten.is_empty() {
                let all = Bits::range(0, SIZE / PLATE);
                wet = wet.or(flooded.column_from(sx, sz, bottom).and(all));
                hot = molten.column_from(sx, sz, bottom).and(all).without(wet);
            }
            if wet.or(hot).is_none() {
                continue;
            }
            let full = blocked.column_from(sx, sz, bottom);
            (wet, hot) = (wet.without(full), hot.without(full));
            let surface = SEA_LEVEL / PLATE - 1;
            if wet.has(surface - bottom)
                && top <= surface
                && level == SEA_LEVEL
                && biome::iced(self.wg.seed, (px + STUD / 2) as f64, (pz + STUD / 2) as f64)
            {
                ice.resize((N * N) as usize, false);
                ice[k as usize] = true;
                let at = surface - bottom;
                wet = wet.without(Bits::range(at, at + 1));
            }
            let q = |cell: i64| (cell * PLATE * Q) as u16;
            let spans = [(wet, Fluid::Water), (hot, Fluid::Lava)];
            let spans = spans.into_iter().flat_map(|(cells, fluid)| {
                cells.runs().map(move |(lo, hi)| Span {
                    lo: q(lo),
                    hi: q(hi),
                    natural: true,
                    fluid,
                })
            });
            let spans: Vec<Span> = spans.collect();
            if !spans.is_empty() {
                water.set(cx as usize, cz as usize, spans);
            }
        }
        if !ice.is_empty() {
            cover(&mut ice, N, N, |cx, cz, sx, sz| {
                let (shape, orient) = self.wg.pieces.get(sx, sz, false);
                let p = I64Vec3::new(
                    origin.x + cx * STUD,
                    SEA_LEVEL - PLATE,
                    origin.z + cz * STUD,
                );
                emit(p, shape, orient, colour::ICE);
            });
        }
        water
    }
}

/// The water structures build (fountains, pools; `pieces`) in the section
/// at `origin`, where it's inside it.
pub(crate) fn pour(
    reg: &ShapeRegistry,
    origin: I64Vec3,
    pieces: &[(I64Vec3, ShapeId, Orientation)],
    water: &mut Water,
) {
    for &(p, shape, orient) in pieces {
        let s = reg.get(shape).expect("built-in shape");
        for b in s.placed_boxes(orient) {
            let (lo, hi) = (
                p + b.min.as_i64vec3() - origin,
                p + b.max.as_i64vec3() - origin,
            );
            let (y0, y1) = (lo.y.clamp(0, SIZE), hi.y.clamp(0, SIZE));
            if y1 <= y0 {
                continue;
            }
            for z in (lo.z.max(0) / STUD)..(hi.z.min(SIZE) / STUD) {
                for x in (lo.x.max(0) / STUD)..(hi.x.min(SIZE) / STUD) {
                    let (y0, y1) = ((y0 * Q) as u16, (y1 * Q) as u16);
                    water.add(x as usize, z as usize, y0, y1, true);
                }
            }
        }
    }
}

/// Greedily cover the set cells of a `wx` × `wz` mask with [`PIECES`],
/// largest first, clearing them as it goes.
fn cover(mask: &mut [bool], wx: i64, wz: i64, mut f: impl FnMut(i64, i64, i64, i64)) {
    let mut left = mask.iter().filter(|&&m| m).count() as i64;
    let idx = |cx: i64, cz: i64| (cz * wx + cx) as usize;
    for &(sx, sz) in PIECES {
        if sx > wx || sz > wz || sx * sz > left {
            continue;
        }
        for cz in 0..=wz - sz {
            for cx in 0..=wx - sx {
                let cells = || (cz..cz + sz).flat_map(move |j| (cx..cx + sx).map(move |i| (i, j)));
                if cells().all(|(i, j)| mask[idx(i, j)]) {
                    cells().for_each(|(i, j)| mask[idx(i, j)] = false);
                    left -= sx * sz;
                    f(cx, cz, sx, sz);
                }
            }
        }
    }
}
