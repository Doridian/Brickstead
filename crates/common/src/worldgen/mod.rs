//! World generation v0: a height field laid out in bricks.
//!
//! Generation is a pure function of `(seed, GEN_VERSION, section)` and is
//! bit-identical on every platform (see [`noise`]), so clients can
//! regenerate pristine sections instead of downloading them.
//!
//! # Brick layout
//!
//! Terrain is laid in courses one brick (12 units) tall. Each course uses
//! a fixed global grid of **slots**, and alternate courses turn 90° so
//! they interlock. A slot is filled with one brick if it is entirely
//! below the surface. If the surface cuts through it, it is split per stud
//! column into bricks and plates that follow the surface. Deep below
//! the surface, 4×8 bricks replace the 2×4s; every small slot lies inside
//! exactly one big slot, so the two tiers never overlap.
//!
//! A section generates every slot that overlaps it, and keeps the pieces
//! whose origin lies inside it. No section depends on its neighbours.

pub mod biome;
pub mod city;
mod cover;
mod features;
mod footing;
mod groves;
mod harbour;
pub use harbour::Berth;
pub mod kept;
pub mod noise;
pub mod realms;
pub mod relief;
pub mod rivers;
pub mod roads;
mod structures;
pub mod towns;
mod tunnels;
pub mod underground;
pub mod volcano;

pub use biome::Biome;
pub use structures::{Rock, Tree, rocks_in, trees_in};

use std::sync::Arc;

use glam::I64Vec3;

use crate::colour;
use crate::lattice::{
    LocalPos, SECTION_SIZE, SectionPos, UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox,
};
use crate::orientation::Orientation;
use crate::section::{BrickFlags, Section, SectionBrick};
use crate::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use crate::sunlight::{self, Point};
use crate::threads::OnceLock;
use crate::water::{Fluid, Span, Water};

/// Bump whenever output changes for any input.
pub const GEN_VERSION: u16 = 50;
/// The first generator with harbours' small boats afloat, as constructs
/// (`WorldGen::berths`): sections saved by one before have theirs built in,
/// so none are put out there.
pub const BOATS_SINCE: u16 = 49;

/// The water surface, in units. Columns whose terrain ends below it are
/// filled with water bricks up to here.
pub const SEA_LEVEL: i64 = -160;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;
const COURSE: i64 = UNITS_PER_BRICK as i64;
const SIZE: i64 = SECTION_SIZE as i64;

/// The bottom of the world: nothing is generated below it, and its
/// lowest courses are black bedrock.
pub const FLOOR: i64 = -3240;
const BEDROCK: i64 = 2 * COURSE;
/// Around where the deep layers' basalt takes over from grey stone.
const DEEP_STONE: i64 = -1500;
const DEEP_SALT: u64 = 0xdee9_0000_0000_0042;

/// A big slot is used when its top is at least this far below the surface.
const DEEP: i64 = 8 * COURSE;
/// Depth below the surface (measured from a piece's top) of each material.
const GRASS_DEPTH: i64 = COURSE;
/// Ground less than this far above the sea (and the lake beds under it)
/// is sand instead of grass.
pub const BEACH_HEIGHT: i64 = COURSE;
const DIRT_DEPTH: i64 = 8 * COURSE;
/// Largest slot footprint, in units: the heightmap margin a section needs.
const MAX_SLOT: i64 = 8 * STUD;

/// Land height-field octaves as (wavelength, amplitude), in units.
pub(crate) const OCTAVES: &[(f64, f64)] = &[
    (16000.0, 700.0),
    (4000.0, 500.0),
    (1500.0, 200.0),
    (600.0, 80.0),
    (200.0, 20.0),
];

/// Piece footprints (studs in x, z) tried when splitting a slot, largest first.
const PIECES: &[(i64, i64)] = &[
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

/// One course's slot grid.
#[derive(Clone, Copy, Debug)]
struct Pattern {
    /// Slot footprint in units (x, z).
    size: (i64, i64),
    /// Origin of slot (0, 0) in units (x, z).
    offset: (i64, i64),
    shape: ShapeId,
    orient: Orientation,
}

impl Pattern {
    /// Slot origins along one axis that overlap `[from, from + SIZE)`.
    fn slots(size: i64, offset: i64, from: i64) -> impl Iterator<Item = i64> {
        let first = (from - offset - size).div_euclid(size) + 1;
        let last = (from + SIZE - 1 - offset).div_euclid(size);
        (first..=last).map(move |n| offset + n * size)
    }

    fn for_each_slot(&self, origin: I64Vec3, mut f: impl FnMut(i64, i64)) {
        for z in Self::slots(self.size.1, self.offset.1, origin.z) {
            for x in Self::slots(self.size.0, self.offset.0, origin.x) {
                f(x, z);
            }
        }
    }

    /// Origin of the slot containing the point (x, z).
    fn containing(&self, x: i64, z: i64) -> (i64, i64) {
        let snap = |p: i64, size: i64, off: i64| (p - off).div_euclid(size) * size + off;
        (
            snap(x, self.size.0, self.offset.0),
            snap(z, self.size.1, self.offset.1),
        )
    }
}

type Blocked = kept::Set<(i64, i64, i64)>;

/// Which plate cells of a region are hollowed out, as bits.
struct Open {
    /// The region's first stud column and plate, in cells.
    x0: i64,
    y0: i64,
    z0: i64,
    w: i64,
    h: i64,
    bits: Vec<u64>,
    any: bool,
}

impl Open {
    fn new(x: (i64, i64), y: (i64, i64), z: (i64, i64), used: bool) -> Self {
        let (w, h) = ((x.1 - x.0) / STUD, (y.1 - y.0) / PLATE);
        let d = (z.1 - z.0) / STUD;
        let n = if used { (w * h * d + 63) / 64 } else { 0 };
        Self {
            x0: x.0 / STUD,
            y0: y.0.div_euclid(PLATE),
            z0: z.0 / STUD,
            w,
            h,
            bits: vec![0; n as usize],
            any: false,
        }
    }

    fn index(&self, x: i64, y: i64, z: i64) -> Option<usize> {
        let (i, k, j) = (x - self.x0, y - self.y0, z - self.z0);
        let inside = (0..self.w).contains(&i) && (0..self.h).contains(&k) && j >= 0;
        let at = ((j * self.h + k) * self.w + i) as usize;
        (inside && at / 64 < self.bits.len()).then_some(at)
    }

    /// Mark the cell (x / STUD, y / PLATE, z / STUD).
    fn set(&mut self, x: i64, y: i64, z: i64) {
        if let Some(at) = self.index(x, y, z) {
            self.bits[at / 64] |= 1 << (at % 64);
            self.any = true;
        }
    }

    fn get(&self, x: i64, y: i64, z: i64) -> bool {
        self.any
            && self
                .index(x, y, z)
                .is_some_and(|at| self.bits[at / 64] >> (at % 64) & 1 != 0)
    }

    fn is_empty(&self) -> bool {
        !self.any
    }
}

/// The ground around a section: surface heights, and the cells hollowed
/// out of it.
struct Ground<'a> {
    heights: &'a Heights,
    open: &'a Open,
    carver: &'a underground::Carver<'a>,
}

impl Ground<'_> {
    fn is_open(&self, x: i64, y: i64, z: i64) -> bool {
        self.open.get(x / STUD, y.div_euclid(PLATE), z / STUD)
    }

    fn any_open(&self, x: i64, y0: i64, z: i64, size: (i64, i64)) -> bool {
        !self.open.is_empty()
            && (0..size.1 / STUD).any(|j| {
                (0..size.0 / STUD).any(|i| {
                    (0..3).any(|k| self.is_open(x + i * STUD, y0 + k * PLATE, z + j * STUD))
                })
            })
    }

    fn tint(&self, p: glam::DVec3) -> Option<Colour> {
        if self.carver.is_empty() {
            None
        } else {
            self.carver.tint(p)
        }
    }
}

pub struct WorldGen {
    seed: u64,
    /// Indexed by course parity.
    small: [Pattern; 2],
    big: [Pattern; 2],
    /// (studs x ≤ studs z, is brick) → shape.
    pieces: kept::Map<(i64, i64, bool), ShapeId>,
    structures: structures::Shapes,
}

/// A column of terrain, as far as is seen of it from far away.
#[derive(Clone, Copy, Debug)]
pub struct Far {
    pub height: i64,
    /// The level of the water over it, if it's under any.
    pub water: Option<i64>,
    /// What its top looks like.
    pub colour: Colour,
}

/// A light that shows from afar at night.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beacon {
    pub at: glam::I64Vec3,
    /// How strong it is, of a street lamp.
    pub strength: f32,
    /// A fire, not a lamp.
    pub fire: bool,
}

impl WorldGen {
    /// The lights above ground in an area as generated: lamps and fires in
    /// towns, street lamps along roads, and lighthouses.
    pub fn beacons(&self, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Beacon)) {
        towns::boxes_in(self, x, z, |min, max, colour| {
            let fire = colour == crate::colour::FLAME;
            let inside = (x.0..x.1).contains(&min.x) && (z.0..z.1).contains(&min.z);
            if inside && (fire || colour == crate::colour::LAMP) {
                emit(Beacon {
                    at: (min + max) / 2,
                    strength: 1.0,
                    fire,
                });
            }
        });
        let mut lamp = |at, strength| {
            emit(Beacon {
                at,
                strength,
                fire: false,
            })
        };
        roads::lights_in(self, x, z, |at| lamp(at, 1.0));
        city::lamps(self.seed, x, z, &mut lamp);
        features::lights_in(self, x, z, |at| lamp(at, 3.0));
    }
    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn new(seed: u64, reg: &ShapeRegistry) -> Self {
        let shape = |name: &str| {
            reg.by_name(name)
                .unwrap_or_else(|| panic!("worldgen needs builtin shape {name}"))
        };
        let mut pieces = kept::Map::default();
        for &(x, z) in PIECES {
            let (a, b) = (x.min(z), x.max(z));
            pieces.insert((a, b, true), shape(&format!("brick_{a}x{b}")));
            pieces.insert((a, b, false), shape(&format!("plate_{a}x{b}")));
        }
        let (small, big) = (shape("brick_2x4"), shape("brick_4x8"));
        Self {
            seed,
            small: [
                Pattern {
                    size: (2 * STUD, 4 * STUD),
                    offset: (0, 0),
                    shape: small,
                    orient: Orientation::yaw(0),
                },
                Pattern {
                    size: (4 * STUD, 2 * STUD),
                    offset: (0, 0),
                    shape: small,
                    orient: Orientation::yaw(1),
                },
            ],
            big: [
                Pattern {
                    size: (4 * STUD, 8 * STUD),
                    offset: (0, 0),
                    shape: big,
                    orient: Orientation::yaw(0),
                },
                Pattern {
                    size: (8 * STUD, 4 * STUD),
                    offset: (4 * STUD, 0),
                    shape: big,
                    orient: Orientation::yaw(1),
                },
            ],
            pieces,
            structures: structures::Shapes::new(reg),
        }
    }

    /// Terrain surface height at a point, in units.
    pub fn surface_height(&self, x: i64, z: i64) -> i64 {
        self.column(x, z).height
    }

    /// The terrain column at a point: its surface height, the plates left
    /// open in it under an overhang or through an arch (from, to), and
    /// whether its ground is bare rock.
    fn column(&self, x: i64, z: i64) -> Column {
        let (xf, zf) = (x as f64, z as f64);
        let natural = biome::natural_relief(self.seed, xf, zf);
        let land = towns::flatten(self.seed, xf, zf, natural.height).floor() as i64;
        let mut height = roads::adjust(self.seed, x, z, land);
        // Towns and roads fill and level the land: nothing hangs over them,
        // and rivers stop at them (but run under bridges, where the land's
        // its own, and beside roads).
        let mut untouched = height == natural.height.floor() as i64;
        let mut water = SEA_LEVEL;
        let city = city::spot(self.seed, x, z);
        let settled = city.filter(|s| s.height.is_some());
        if settled.is_none()
            && (untouched || !roads::covers(self.seed, (x, x + 1), (z, z + 1)))
            && let Some((shaped, level)) = rivers::shape(self.seed, xf, zf, height)
            && !volcano::covers(self.seed, (x, x + 1), (z, z + 1), 300)
            && !towns::at(self.seed, x, z, true).is_some_and(|t| t.is_some())
        {
            water = level.unwrap_or(SEA_LEVEL);
            untouched &= shaped == height;
            height = shaped;
        }
        if let Some(s) = city {
            untouched = false;
            height = s.height.unwrap_or(height);
            water = s.water.unwrap_or(water);
            // Cut away under a bridge that's lower than the land.
            if let Some(deck) = s.deck {
                height = height.min(deck - 2 * PLATE - COURSE);
            }
        }
        let carve = natural.carve.filter(|_| untouched).and_then(|(lo, hi)| {
            let lo = (lo as i64 + PLATE / 2).div_euclid(PLATE) * PLATE;
            let hi = (hi as i64).div_euclid(PLATE) * PLATE;
            (hi - lo >= 2 * COURSE).then_some((lo, hi))
        });
        Column {
            height,
            carve,
            rock: natural.rock && untouched,
            water,
            built: city.is_some_and(|s| s.built),
        }
    }

    /// The level water stands at over the column at (x, z): the sea's, or
    /// a river's (above the land, the column is under water up to it).
    pub fn water_level(&self, x: i64, z: i64) -> i64 {
        self.column(x, z).water
    }

    /// The river at (x, z), if it's in one or in its valley.
    pub fn river(&self, x: i64, z: i64) -> Option<rivers::River> {
        rivers::at(self.seed, x as f64, z as f64)
    }

    /// Whether (x, z) is in a river or right by it: no place for a tree.
    pub(crate) fn by_river(&self, x: i64, z: i64) -> bool {
        self.river(x, z)
            .is_some_and(|r| r.off < r.width + STUD as f64)
    }

    /// Whether any of the `w` by `w` studs from corner (x, z) is `by_river`.
    pub(crate) fn by_river_any(&self, x: i64, z: i64, w: i64) -> bool {
        (0..w).any(|j| (0..w).any(|i| self.by_river(x + i * STUD, z + j * STUD)))
    }

    /// The biome at a point, blended with its neighbours at the borders.
    pub fn biome(&self, x: i64, z: i64) -> Biome {
        biome::blended(self.seed, x as f64, z as f64)
    }

    /// The column at (x, z) as seen from far away: water (or ice), sand,
    /// grass, snow...
    pub fn far(&self, x: i64, z: i64) -> Far {
        let c = self.column(x, z);
        let (height, water) = (c.height, c.water);
        if c.built
            && let Some(s) = city::spot(self.seed, x, z)
        {
            return Far {
                height: s.deck.unwrap_or(height),
                water: s.water,
                colour: s.colour,
            };
        }
        // Paved towns; villages and castles keep the land's own colour.
        let paved = towns::at(self.seed, x, z, false).is_some_and(|t| {
            t.as_ref().as_ref().is_some_and(|t| {
                !matches!(
                    t.kind,
                    towns::Kind::Village | towns::Kind::Castle | towns::Kind::Harbour
                )
            })
        });
        let colour = if paved {
            colour::LIGHT_GREY
        } else if let Some(c) = roads::paving(self.seed, x - STUD / 2, z - STUD / 2) {
            c
        } else if water > height.max(SEA_LEVEL) {
            // (A river's bed can be under the sea near its mouth.)
            colour::WATER
        } else {
            biome::top_colour(self.seed, x, z, height, c.rock)
        };
        Far {
            height,
            water: (water > height).then_some(water),
            colour,
        }
    }

    /// The top of what towns and roads build in the column of the section
    /// at `origin`, if they do: it can reach far above the ground.
    pub fn built_top(&self, origin: I64Vec3) -> Option<i64> {
        let (x, z) = ((origin.x, origin.x + SIZE), (origin.z, origin.z + SIZE));
        towns::top_in(self, x, z)
            .max(roads::top_in(self.seed, x, z))
            .max(city::top_in(self.seed, x, z))
    }

    /// Section y range `(lo, hi)` of column (x, z), in sections, that
    /// contains the terrain surface: everything above `hi` is empty, and
    /// sections below `lo` are buried under at least a few courses.
    /// Sampled, so cheap; the margins cover what sampling can miss.
    pub fn column_bounds(&self, x: i32, z: i32) -> (i32, i32) {
        const STEP: i64 = 40;
        let origin = SectionPos(glam::IVec3::new(x, 0, z)).origin();
        let (mut lo, mut hi) = (i64::MAX, i64::MIN);
        for j in -1..=SIZE / STEP + 1 {
            for i in -1..=SIZE / STEP + 1 {
                let h = self.surface_height(origin.x + i * STEP, origin.z + j * STEP);
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        // Down past the deepest cave, mine or vault under it too, so the
        // sections that can be seen from inside one are all streamed.
        let deepest = underground::hollows(
            self,
            (origin.x, origin.x + SIZE),
            (origin.z, origin.z + SIZE),
        )
        .iter()
        .map(|h| h.bottom())
        .min()
        .unwrap_or(i64::MAX);
        let built = self.built_top(origin);
        let top =
            (hi.max(SEA_LEVEL) + COURSE + structures::MAX_HEIGHT).max(built.unwrap_or(i64::MIN));
        (
            (lo - 4 * COURSE)
                .min(deepest - COURSE)
                .max(FLOOR)
                .div_euclid(SIZE) as i32,
            top.div_euclid(SIZE) as i32,
        )
    }

    /// Only what structures, towns and roads build in a section (no
    /// terrain, water or caves): enough to find its electrical parts
    /// (§5.2) without generating all of it.
    pub fn built(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        let origin = pos.origin();
        let mut out = Section::new();
        if realms::Layer::of(pos.0.y) != realms::Layer::Ground {
            return out;
        }
        let heights = Heights::near(self, origin);
        let heights = heights.get().expect("worked out");
        if origin.y >= heights.max.max(SEA_LEVEL) + structures::MAX_HEIGHT {
            let built = self.built_top(origin);
            if built.is_none_or(|top| origin.y >= top) {
                return out;
            }
        }
        let mut insert = |p: I64Vec3, shape: ShapeId, orient: Orientation, colour: Colour| {
            let local = p - origin;
            if local.cmpge(I64Vec3::ZERO).all() && local.cmplt(I64Vec3::splat(SIZE)).all() {
                out.insert(
                    reg,
                    SectionBrick {
                        kind: BrickKind { shape, colour },
                        pos: LocalPos::new(local.as_ivec3()),
                        orient,
                        flags: BrickFlags::default(),
                        state: 0,
                    },
                );
            }
        };
        let (xs, ys, zs) = (
            (origin.x, origin.x + SIZE),
            (origin.y, origin.y + SIZE),
            (origin.z, origin.z + SIZE),
        );
        structures::for_each(self, xs, ys, zs, &mut insert);
        towns::for_each(self, xs, ys, zs, &mut insert);
        roads::for_each(self, xs, zs, |(p, shape, orient, colour)| {
            insert(p, shape, orient, colour)
        });
        city::for_each(self, xs, ys, zs, |(p, shape, orient, colour)| {
            insert(p, shape, orient, colour)
        });
        out
    }

    /// Mark those of `points` (all in one layer) that have something solid
    /// of the generator's over them, leaving out the sections in `skip`.
    /// Cheap for what stands in the open: only under the ground (or in the
    /// realms) are whole sections made to look at.
    pub fn shade(
        &self,
        reg: &ShapeRegistry,
        points: &mut [Point],
        skip: &std::collections::HashSet<SectionPos>,
    ) {
        let Some(lowest) = points.iter().map(|p| p.at.y).min() else {
            return;
        };
        let layer = realms::Layer::of(lowest.div_euclid(SIZE) as i32);
        let top = match layer {
            // No sun gets down there.
            realms::Layer::Hell | realms::Layer::Void => {
                points.iter_mut().for_each(|p| p.shaded = true);
                return;
            }
            realms::Layer::Ground => layer.span().1,
            // (Nothing's generated there.)
            realms::Layer::Air => return,
            realms::Layer::Sky => {
                let at = |p: &Point| (p.at.x.div_euclid(SIZE), p.at.z.div_euclid(SIZE));
                let mut columns: Vec<_> = points.iter().map(at).collect();
                columns.sort_unstable();
                columns.dedup();
                (columns.iter())
                    .map(|&(x, z)| self.layer_bounds(layer, x as i32, z as i32).1)
                    .max()
                    .expect("some points")
            }
        };
        let land: Vec<i64> = (points.iter())
            .map(|p| match layer {
                realms::Layer::Ground => self.surface_height(p.at.x, p.at.z),
                _ => i64::MAX,
            })
            .collect();
        for pos in sunlight::sections_over(points, top) {
            if points.iter().all(|p| p.shaded) {
                return;
            }
            if skip.contains(&pos) {
                continue;
            }
            // Whether any of the ground here may be over one: caves and
            // pits are hollowed out of it, so its height alone won't say.
            let origin = pos.origin();
            let ground = points.iter().zip(&land).any(|(p, &land)| {
                let by = |v: i64, from: i64| (from..from + SIZE + MAX_SLOT).contains(&v);
                !p.shaded
                    && by(p.at.x, origin.x)
                    && by(p.at.z, origin.z)
                    && p.at.y < origin.y + SIZE + COURSE
                    && land > p.at.y.max(origin.y)
            });
            let section = if ground {
                self.generate(reg, pos)
            } else {
                self.built(reg, pos)
            };
            sunlight::shade(reg, pos, &section, points);
        }
    }

    /// The boats tied up at jetties whose corners are in an area (units):
    /// they're constructs, not in the sections generated.
    pub fn berths(&self, reg: &ShapeRegistry, x: (i64, i64), z: (i64, i64)) -> Vec<harbour::Berth> {
        let mut out = towns::berths(self, reg, x, z);
        out.extend(city::berths(self, reg, x, z));
        out.retain(|b| {
            let at = (b.at.0 * STUD, b.at.1 * STUD);
            (x.0..x.1).contains(&at.0) && (z.0..z.1).contains(&at.1)
        });
        out
    }

    pub fn generate(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        let origin = pos.origin();
        if realms::Layer::of(pos.0.y) != realms::Layer::Ground {
            return self.generate_realm(reg, pos);
        }
        let mut out = Section::new();
        if origin.y + SIZE <= FLOOR {
            return out;
        }
        let heights = Heights::near(self, origin);
        let heights = heights.get().expect("worked out");
        if origin.y >= heights.max.max(SEA_LEVEL) + structures::MAX_HEIGHT {
            let built = self.built_top(origin);
            if built.is_none_or(|top| origin.y >= top) {
                return out;
            }
        }
        // Water structures build (fountains, pools): the section's water,
        // where it's inside it.
        let mut built_water = Vec::new();
        let mut insert =
            |p: I64Vec3, shape: ShapeId, orient: Orientation, colour: Colour, flags| {
                let local = p - origin;
                if colour == colour::WATER {
                    built_water.push((p, shape, orient));
                    return;
                }
                if local.cmpge(I64Vec3::ZERO).all() && local.cmplt(I64Vec3::splat(SIZE)).all() {
                    out.insert(
                        reg,
                        SectionBrick {
                            kind: BrickKind { shape, colour },
                            pos: LocalPos::new(local.as_ivec3()),
                            orient,
                            flags,
                            state: 0,
                        },
                    );
                }
            };
        // Plate cells structures fill, (x / STUD, y / PLATE, z / STUD),
        // which water flows around. Water bricks can reach past the
        // section's sides, so look a little beyond them.
        let mut blocked = Blocked::default();
        const REACH: i64 = 16 * STUD;
        // And the boxes of all they build, which ground cover keeps off.
        let mut stands: Vec<WorldBox> = Vec::new();
        let mut built = |p: I64Vec3, shape: ShapeId, orient: Orientation, colour: Colour| {
            let s = reg.get(shape).expect("built-in shape");
            stands.extend(s.placed_boxes(orient).map(|b| b.to_world(p)));
            if p.y < SEA_LEVEL {
                for b in s.placed_boxes(orient) {
                    let (lo, hi) = (p + b.min.as_i64vec3(), p + b.max.as_i64vec3());
                    for y in lo.y.div_euclid(PLATE)..(hi.y + PLATE - 1).div_euclid(PLATE) {
                        for z in lo.z.div_euclid(STUD)..(hi.z + STUD - 1).div_euclid(STUD) {
                            for x in lo.x.div_euclid(STUD)..(hi.x + STUD - 1).div_euclid(STUD) {
                                blocked.insert((x, y, z));
                            }
                        }
                    }
                }
            }
            insert(p, shape, orient, colour, BrickFlags::default())
        };
        structures::for_each(
            self,
            (origin.x - REACH, origin.x + SIZE + REACH),
            // (And what's just over it, for tall grass to keep under.)
            (origin.y, origin.y + SIZE + cover::HEIGHT),
            (origin.z - REACH, origin.z + SIZE + REACH),
            &mut built,
        );
        // Roads too: bridge piers stand in water.
        roads::for_each(
            self,
            (origin.x - REACH, origin.x + SIZE + REACH),
            (origin.z - REACH, origin.z + SIZE + REACH),
            |(p, shape, orient, colour)| built(p, shape, orient, colour),
        );
        city::for_each(
            self,
            (origin.x, origin.x + SIZE),
            (origin.y, origin.y + SIZE + cover::HEIGHT),
            (origin.z, origin.z + SIZE),
            |(p, shape, orient, colour)| built(p, shape, orient, colour),
        );
        underground::for_each(
            self,
            (origin.x, origin.x + SIZE),
            (origin.y, origin.y + SIZE),
            (origin.z, origin.z + SIZE),
            |p, shape, orient, colour| insert(p, shape, orient, colour, BrickFlags::default()),
        );
        towns::for_each(
            self,
            (origin.x, origin.x + SIZE),
            (origin.y, origin.y + SIZE),
            (origin.z, origin.z + SIZE),
            |p, shape, orient, colour| insert(p, shape, orient, colour, BrickFlags::default()),
        );

        // Grass, once it's known where there's ground.
        let mut tufts = Vec::new();

        let mut emit = |p: I64Vec3, shape: ShapeId, orient: Orientation, colour: Colour| {
            insert(p, shape, orient, colour, BrickFlags::NATURAL)
        };

        let first = origin.y.max(FLOOR).div_euclid(COURSE);
        let last = (origin.y + SIZE - 1).div_euclid(COURSE);
        // Hollows: the plate cells caves and mines leave open.
        let region = (
            (heights.x0, heights.x0 + heights.width * STUD),
            (heights.z0, heights.z0 + heights.width * STUD),
        );
        let carver = underground::Carver::new(self, region.0, region.1);
        let ys = (first * COURSE, (last + 1) * COURSE);
        let carved = heights
            .carves
            .iter()
            .any(|&(_, lo, hi)| lo < ys.1 && hi > ys.0);
        let mut open = Open::new(region.0, ys, region.1, !carver.is_empty() || carved);
        // Those of them full of water, in flooded caves, and of lava.
        let mut flooded = Open::new(region.0, ys, region.1, !carver.is_empty());
        let mut molten = Open::new(region.0, ys, region.1, !carver.is_empty());
        if !carver.is_empty() {
            carver.each_open(
                region.0,
                ys,
                region.1,
                |x, z| heights.at(x, z),
                |x, y, z, full| {
                    open.set(x, y, z);
                    match full {
                        Some(Fluid::Lava) => molten.set(x, y, z),
                        Some(_) => flooded.set(x, y, z),
                        None => {}
                    }
                },
            );
        }
        // Under overhangs and through arches.
        for &(k, lo, hi) in &heights.carves {
            let (i, j) = (k % heights.width, k / heights.width);
            let (cx, cz) = (heights.x0 / STUD + i, heights.z0 / STUD + j);
            let mut y = lo.max(ys.0);
            while y < hi.min(ys.1) {
                open.set(cx, y.div_euclid(PLATE), cz);
                y += PLATE;
            }
        }
        cover::for_each(
            self,
            heights,
            origin,
            &stands,
            |x, y, z| open.get(x, y, z),
            |p, shape, colour| tufts.push((p, shape, colour)),
        );
        let ground = Ground {
            heights,
            open: &open,
            carver: &carver,
        };
        for course in first..=last {
            let y0 = course * COURSE;
            if y0 >= heights.max {
                break;
            }
            let parity = course.rem_euclid(2) as usize;
            let (big, small) = (self.big[parity], self.small[parity]);
            let deep = |x: i64, z: i64| {
                heights.min_over(x, z, big.size) - (y0 + COURSE) >= DEEP
                    && !ground.any_open(x, y0, z, big.size)
            };

            big.for_each_slot(origin, |x, z| {
                if deep(x, z) {
                    let p = I64Vec3::new(x, y0, z);
                    let mid = glam::DVec3::new(
                        (x + big.size.0 / 2) as f64,
                        (y0 + COURSE - PLATE / 2) as f64,
                        (z + big.size.1 / 2) as f64,
                    );
                    let colour = if p.y < FLOOR + BEDROCK {
                        colour::BLACK
                    } else {
                        ground
                            .tint(mid)
                            .or_else(|| underground::ore(self, p))
                            .unwrap_or_else(|| self.stone(p))
                    };
                    emit(p, big.shape, big.orient, colour);
                }
            });
            small.for_each_slot(origin, |x, z| {
                let (bx, bz) = big.containing(x, z);
                if !deep(bx, bz) {
                    self.lay_slot(&ground, x, y0, z, small, &mut emit);
                }
            });
        }

        // Water: from each column's terrain top up to the sea, and caves
        // under the sea full of it; around what structures build in it.
        let mut water = self.lay_water(origin, heights, &blocked, (&flooded, &molten), &mut emit);
        for (p, shape, colour) in tufts {
            insert(
                p,
                shape,
                Orientation::IDENTITY,
                colour,
                BrickFlags::default(),
            );
        }
        for (p, shape, orient) in built_water {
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
                let q = crate::water::Q;
                for z in (lo.z.max(0) / STUD)..(hi.z.min(SIZE) / STUD) {
                    for x in (lo.x.max(0) / STUD)..(hi.x.min(SIZE) / STUD) {
                        water.add(
                            x as usize,
                            z as usize,
                            (y0 * q) as u16,
                            (y1 * q) as u16,
                            true,
                        );
                    }
                }
            }
        }
        out.put_water(water);
        roads::ropes(
            self.seed,
            (origin.x, origin.x + SIZE),
            (origin.z, origin.z + SIZE),
            |c| {
                if c.section() == pos {
                    out.add_cable(crate::cable::LocalCable::local(&c));
                }
            },
        );
        out
    }

    /// The section at `origin`'s water: in each stud column, the plate
    /// cells from its terrain top up to the sea or its river, and the flooded cave
    /// cells, but not those structures fill. Where it's cold the top
    /// plate of the sea is ice, a brick (`emit`ted, merged into the
    /// largest plates that fit).
    fn lay_water(
        &self,
        origin: I64Vec3,
        heights: &Heights,
        blocked: &Blocked,
        (flooded, molten): (&Open, &Open),
        emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
    ) -> Water {
        let n = SIZE / STUD;
        let (y_lo, y_hi) = (origin.y, origin.y + SIZE);
        let mut water = Water::default();
        let mut ice = vec![false; (n * n) as usize];
        let q = |y: i64| ((y - origin.y) * crate::water::Q) as u16;
        for cz in 0..n {
            for cx in 0..n {
                let (px, pz) = (origin.x + cx * STUD, origin.z + cz * STUD);
                let (sx, sz) = (px / STUD, pz / STUD);
                let mut spans = Vec::new();
                let h = heights.at(px, pz);
                let level = heights.water_at(px, pz);
                let top = (h + PLATE / 2).div_euclid(PLATE) * PLATE;
                let frozen = top < SEA_LEVEL
                    && level == SEA_LEVEL
                    && biome::icebound(self.seed, (px + STUD / 2) as f64, (pz + STUD / 2) as f64);
                let mut y = top.max(y_lo.div_euclid(PLATE) * PLATE);
                while y < level.min(y_hi) {
                    if y >= y_lo && !blocked.contains(&(sx, y / PLATE, sz)) {
                        if frozen && y + PLATE == SEA_LEVEL {
                            ice[(cx + cz * n) as usize] = true;
                        } else {
                            spans.push(Span {
                                lo: q(y),
                                hi: q(y + PLATE),
                                natural: true,
                                fluid: Fluid::Water,
                            });
                        }
                    }
                    y += PLATE;
                }
                if !flooded.is_empty() || !molten.is_empty() {
                    let mut y = y_lo;
                    while y < y_hi {
                        let cell = y.div_euclid(PLATE);
                        let fluid = if flooded.get(sx, cell, sz) {
                            Some(Fluid::Water)
                        } else {
                            molten.get(sx, cell, sz).then_some(Fluid::Lava)
                        };
                        if let Some(fluid) = fluid
                            && !blocked.contains(&(sx, cell, sz))
                        {
                            spans.push(Span {
                                lo: q(y),
                                hi: q(y + PLATE),
                                natural: true,
                                fluid,
                            });
                        }
                        y += PLATE;
                    }
                }
                if !spans.is_empty() {
                    water.set(cx as usize, cz as usize, spans);
                }
            }
        }
        if ice.iter().any(|&b| b) {
            cover(&mut ice, n, n, |cx, cz, sx, sz| {
                let (shape, orient) = if sx <= sz {
                    (self.pieces[&(sx, sz, false)], Orientation::yaw(0))
                } else {
                    (self.pieces[&(sz, sx, false)], Orientation::yaw(1))
                };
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

    /// Plain stone at `p`: grey, then basalt in the deep layers (and
    /// inside volcanoes), and black bedrock at the bottom of the world.
    fn stone(&self, p: I64Vec3) -> Colour {
        if p.y < FLOOR + BEDROCK {
            return colour::BLACK;
        }
        if let Some(c) = volcano::stone(self.seed, p.x, p.y, p.z) {
            return c;
        }
        let line = DEEP_STONE as f64
            + noise::fbm2(
                self.seed ^ DEEP_SALT,
                p.x as f64,
                p.z as f64,
                &[(1400.0, 160.0), (300.0, 40.0)],
            );
        if (p.y as f64) < line {
            colour::BASALT
        } else {
            colour::ROCK
        }
    }

    /// Fill one small slot, following the surface per stud column.
    fn lay_slot(
        &self,
        ground: &Ground,
        x: i64,
        y0: i64,
        z: i64,
        slot: Pattern,
        emit: &mut impl FnMut(I64Vec3, ShapeId, Orientation, Colour),
    ) {
        let heights = ground.heights;
        let (wx, wz) = (slot.size.0 / STUD, slot.size.1 / STUD);
        let cell_h = |cx: i64, cz: i64| heights.at(x + cx * STUD, z + cz * STUD);
        // Plates of this course each stud column gets: those under the
        // surface rounded to the nearest plate, less any hollowed out.
        let plates: Vec<u8> = (0..wz)
            .flat_map(|cz| (0..wx).map(move |cx| (cx, cz)))
            .map(|(cx, cz)| {
                let n = ((cell_h(cx, cz) - y0 + PLATE / 2).div_euclid(PLATE)).clamp(0, 3);
                (0..n)
                    .filter(|&k| !ground.is_open(x + cx * STUD, y0 + k * PLATE, z + cz * STUD))
                    .fold(0u8, |bits, k| bits | 1 << k)
            })
            .collect();
        if plates.iter().all(|&bits| bits == 0) {
            return;
        }

        let mut piece = |cx: i64, cz: i64, sx: i64, sz: i64, y: i64, brick: bool| {
            let top = y + if brick { COURSE } else { PLATE };
            let surface = (cz..cz + sz)
                .flat_map(|j| (cx..cx + sx).map(move |i| (i, j)))
                .map(|(i, j)| cell_h(i, j))
                .min()
                .expect("pieces are not empty");
            let depth = surface - top;
            let p = I64Vec3::new(x + cx * STUD, y, z + cz * STUD);
            // (Deeper, the ground is the same in all.)
            let biome = if depth < DIRT_DEPTH {
                heights.biome_at(p.x, p.z)
            } else {
                Biome::Temperate
            };
            let (rocky, steep) = (cz..cz + sz)
                .flat_map(|j| (cx..cx + sx).map(move |i| (i, j)))
                .map(|(i, j)| heights.rocky_at(x + i * STUD, z + j * STUD))
                .fold((false, 0), |(r, s), (r2, s2)| (r || r2, s.max(s2)));
            let mut colour = volcano::ground(self.seed, p.x, p.z, surface, depth)
                .or_else(|| {
                    let ground = relief::Ground {
                        surface,
                        depth,
                        rocky,
                        steep,
                    };
                    relief::paint(self.seed, biome, p.x, y, p.z, ground)
                })
                .unwrap_or_else(|| biome::ground(biome, surface, depth));
            // A city's streets and lots stand on concrete, where they're
            // higher than what's beside them.
            if rocky && depth < DIRT_DEPTH && biome == Biome::City {
                colour = colour::LIGHT_GREY;
            }
            // River beds are gravel, and stones where a spring wells up.
            let river = heights.water_at(p.x, p.z);
            if river > SEA_LEVEL && river > surface && depth < DIRT_DEPTH {
                let mid = (p.x + sx * STUD / 2, p.z + sz * STUD / 2);
                colour = match self.river(mid.0, mid.1) {
                    Some(r) if r.spring > 0.5 => colour::ROCK_LIGHT,
                    _ => colour::DARK_TAN,
                };
            }
            if colour == colour::ROCK {
                colour = self.stone(p);
            }
            if depth >= GRASS_DEPTH {
                // Tinted by the middle of its top.
                let mid = glam::DVec3::new(
                    (p.x + sx * STUD / 2) as f64,
                    (top - PLATE / 2) as f64,
                    (p.z + sz * STUD / 2) as f64,
                );
                if let Some(tint) = ground.tint(mid) {
                    colour = tint;
                } else if depth >= DIRT_DEPTH
                    && let Some(ore) = underground::ore(self, p)
                {
                    colour = ore;
                }
            }
            let (shape, orient) = if sx <= sz {
                (self.pieces[&(sx, sz, brick)], Orientation::yaw(0))
            } else {
                (self.pieces[&(sz, sx, brick)], Orientation::yaw(1))
            };
            emit(
                I64Vec3::new(x + cx * STUD, y, z + cz * STUD),
                shape,
                orient,
                colour,
            );
        };

        let mut mask: Vec<bool> = plates.iter().map(|&bits| bits == 0b111).collect();
        cover(&mut mask, wx, wz, |cx, cz, sx, sz| {
            piece(cx, cz, sx, sz, y0, true)
        });
        for layer in 0..3 {
            let mut mask: Vec<bool> = plates
                .iter()
                .map(|&bits| bits != 0b111 && bits & 1 << layer != 0)
                .collect();
            cover(&mut mask, wx, wz, |cx, cz, sx, sz| {
                piece(cx, cz, sx, sz, y0 + layer * PLATE, false)
            });
        }
    }
}

/// Greedily cover the set cells of a `wx` × `wz` mask with [`PIECES`],
/// largest first, clearing them as it goes.
fn cover(mask: &mut [bool], wx: i64, wz: i64, mut f: impl FnMut(i64, i64, i64, i64)) {
    let idx = |cx: i64, cz: i64| (cz * wx + cx) as usize;
    for &(sx, sz) in PIECES {
        if sx > wx || sz > wz {
            continue;
        }
        for cz in 0..=wz - sz {
            for cx in 0..=wx - sx {
                let cells = || (cz..cz + sz).flat_map(move |j| (cx..cx + sx).map(move |i| (i, j)));
                if cells().all(|(i, j)| mask[idx(i, j)]) {
                    cells().for_each(|(i, j)| mask[idx(i, j)] = false);
                    f(cx, cz, sx, sz);
                }
            }
        }
    }
}

/// A terrain column: see [`WorldGen::column`].
#[derive(Clone, Copy, Debug)]
struct Column {
    height: i64,
    carve: Option<(i64, i64)>,
    rock: bool,
    /// The level water stands at over it (the sea's, or a river's).
    water: i64,
    /// Whether a city's streets, houses or gardens are on it.
    built: bool,
}

/// A column steeper than this many units to the next stud column is
/// bare rock.
const STEEP: i64 = 2 * COURSE;

/// Surface heights per stud column around a section, including the
/// margin that overlapping slots reach into.
struct Heights {
    /// World x, z of the first stud column.
    x0: i64,
    z0: i64,
    width: i64,
    data: Vec<i64>,
    /// The biome of each stud column, once any is asked for (what's deep
    /// down doesn't).
    biomes: OnceLock<Vec<Biome>>,
    seed: u64,
    /// Each column's open band, if any, whether it's bare rock, and how
    /// steep it is (the most it differs from a neighbour, in units).
    carves: Vec<(i64, i64, i64)>,
    rocky: Vec<bool>,
    slope: Vec<i64>,
    /// Whether a city has built on each.
    built: Vec<bool>,
    /// The level water stands at over each column.
    water: Vec<i64>,
    max: i64,
}

/// The latest columns' heights: their sections are mostly made together, by
/// different threads.
static HEIGHTS: kept::Kept<Arc<OnceLock<Heights>>> = kept::Kept::new(32);

impl Heights {
    /// Those round the section at `origin`, kept a while.
    fn near(wg: &WorldGen, origin: I64Vec3) -> Arc<OnceLock<Self>> {
        let kept = HEIGHTS.get((wg.seed, origin.x, origin.z), Default::default);
        kept.get_or_init(|| Self::new(wg, origin));
        kept
    }

    fn new(wg: &WorldGen, origin: I64Vec3) -> Self {
        let (x0, z0) = (origin.x - MAX_SLOT, origin.z - MAX_SLOT);
        let width = (SIZE + 2 * MAX_SLOT) / STUD;
        let mut data = Vec::with_capacity((width * width) as usize);
        let mut carves = Vec::new();
        let mut rocky = Vec::with_capacity((width * width) as usize);
        let mut water = Vec::with_capacity((width * width) as usize);
        let mut built = Vec::with_capacity((width * width) as usize);
        for j in 0..width {
            for i in 0..width {
                let (x, z) = (x0 + i * STUD + STUD / 2, z0 + j * STUD + STUD / 2);
                let c = wg.column(x, z);
                data.push(c.height);
                water.push(c.water);
                built.push(c.built);
                rocky.push(c.rock);
                if let Some((lo, hi)) = c.carve {
                    carves.push((j * width + i, lo, hi));
                }
            }
        }
        // Steep columns are rock too.
        let mut slope = vec![0; data.len()];
        for j in 0..width {
            for i in 0..width {
                let k = (j * width + i) as usize;
                let h = data[k];
                slope[k] = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .filter_map(|&(di, dj)| {
                        let (a, b) = (i + di, j + dj);
                        ((0..width).contains(&a) && (0..width).contains(&b))
                            .then(|| (data[(b * width + a) as usize] - h).abs())
                    })
                    .max()
                    .unwrap_or(0);
                rocky[k] |= slope[k] > STEEP;
            }
        }
        // Falls: where a river's bed ends over its next pool, that pool's
        // first column is full up to it, the water coming down.
        let top = |h: i64| (h + PLATE / 2).div_euclid(PLATE) * PLATE;
        let mut falls = Vec::new();
        for j in 0..width {
            for i in 0..width {
                let k = (j * width + i) as usize;
                if water[k] <= top(data[k]) {
                    continue;
                }
                let over = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .map(|&(di, dj)| (i + di, j + dj))
                    .filter(|&(a, b)| (0..width).contains(&a) && (0..width).contains(&b))
                    .map(|(a, b)| (b * width + a) as usize)
                    .filter(|&n| water[n] > top(data[n]))
                    .map(|n| top(data[n]))
                    .max();
                if let Some(over) = over
                    && over > water[k]
                {
                    falls.push((k, over));
                }
            }
        }
        for (k, over) in falls {
            water[k] = over;
        }
        let max = data
            .iter()
            .chain(water.iter().filter(|&&w| w > SEA_LEVEL))
            .copied()
            .max()
            .expect("heightmap is not empty");

        Self {
            x0,
            z0,
            width,
            data,
            biomes: OnceLock::new(),
            seed: wg.seed,
            carves,
            rocky,
            slope,
            built,
            water,
            max,
        }
    }

    /// The level water stands at over the stud column at world (x, z).
    fn water_at(&self, x: i64, z: i64) -> i64 {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        self.water[(j * self.width + i) as usize]
    }

    /// Whether a city has built on the stud column starting at world (x, z).
    fn built_at(&self, x: i64, z: i64) -> bool {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        self.built[(j * self.width + i) as usize]
    }

    /// Height of the stud column starting at world (x, z).
    fn at(&self, x: i64, z: i64) -> i64 {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        debug_assert!((0..self.width).contains(&i) && (0..self.width).contains(&j));
        self.data[(j * self.width + i) as usize]
    }

    /// Biome of the stud column starting at world (x, z).
    fn biome_at(&self, x: i64, z: i64) -> Biome {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        let biomes = self.biomes.get_or_init(|| {
            let at = |k: i64| (k * STUD + STUD / 2) as f64;
            (0..self.width * self.width)
                .map(|k| (k % self.width, k / self.width))
                .map(|(i, j)| {
                    // (No snow blown in over a city's gardens.)
                    if self.built[(j * self.width + i) as usize] {
                        return Biome::City;
                    }
                    let (x, z) = (self.x0 as f64 + at(i), self.z0 as f64 + at(j));
                    biome::blended(self.seed, x, z)
                })
                .collect()
        });
        biomes[(j * self.width + i) as usize]
    }

    /// Whether the stud column starting at world (x, z) is bare rock, and
    /// how steep it is.
    fn rocky_at(&self, x: i64, z: i64) -> (bool, i64) {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        let k = (j * self.width + i) as usize;
        (self.rocky[k], self.slope[k])
    }

    /// Lowest stud column in a footprint starting at (x, z).
    fn min_over(&self, x: i64, z: i64, size: (i64, i64)) -> i64 {
        (0..size.1 / STUD)
            .flat_map(|j| (0..size.0 / STUD).map(move |i| (i, j)))
            .map(|(i, j)| self.at(x + i * STUD, z + j * STUD))
            .min()
            .expect("footprints are not empty")
    }
}

/// Section containing the surface above world (0, 0), for tests and tools.
pub fn surface_section(wg: &WorldGen) -> SectionPos {
    SectionPos::containing(I64Vec3::new(0, wg.surface_height(0, 0), 0))
}

#[cfg(test)]
mod tests;
