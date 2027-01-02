//! World generation: a height field laid out in bricks.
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
mod calm;
mod cells;
pub mod city;
mod columns;
mod cover;
pub mod danger;
pub mod eruption;
mod features;
mod footing;
mod ground;
mod groves;
mod harbour;
pub use harbour::Berth;
pub mod kept;
pub mod lighthouses;
mod make;
pub mod noise;
pub mod railways;
pub mod realms;
pub mod relief;
pub mod rivers;
pub mod roads;
mod structures;
pub mod swell;
pub mod towns;
mod tunnels;
pub mod underground;
pub mod volcano;
pub mod waves;
pub mod weather;

pub use biome::Biome;
pub use brickstead_common::layer::FLOOR;
pub use structures::{Rock, Tree, rocks_in, tree_boxes_in, trees_in};

use glam::I64Vec3;

use brickstead_common::colour;
use brickstead_common::lattice::{
    SECTION_SIZE, SectionPos, UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD,
};
use brickstead_common::shape::{Colour, ShapeRegistry};

use ground::{Pattern, Pieces};

/// Bump whenever output changes for any input.
pub const GEN_VERSION: u16 = 7;

/// The water surface, in units. Columns whose terrain ends below it are
/// filled with water bricks up to here.
pub const SEA_LEVEL: i64 = -160;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;
const COURSE: i64 = UNITS_PER_BRICK as i64;
const SIZE: i64 = SECTION_SIZE as i64;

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

pub struct WorldGen {
    seed: u64,
    /// Indexed by course parity.
    small: [Pattern; 2],
    big: [Pattern; 2],
    pieces: Pieces,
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

/// How strong a lighthouse's lamp is, of a street lamp: nothing else is.
pub const LIGHTHOUSE: f32 = 3.0;

/// A light that shows from afar at night.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beacon {
    pub at: I64Vec3,
    /// How strong it is, of a street lamp.
    pub strength: f32,
    /// A fire, not a lamp.
    pub fire: bool,
}

impl WorldGen {
    /// The lights above ground in an area as generated: lamps and fires in
    /// towns, street lamps along roads, and lighthouses.
    pub fn beacons(&self, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Beacon)) {
        let mut lights = Vec::new();
        lighthouses::each(self, x, z, |l| lights.push(l.at()));
        towns::boxes_in(self, x, z, |min, max, colour| {
            let fire = colour == colour::FLAME;
            let inside = (x.0..x.1).contains(&min.x) && (z.0..z.1).contains(&min.z);
            let at = (min + max) / 2;
            // (A harbour's lighthouse is a stronger one, below.)
            let lamp = colour == colour::LAMP && !lights.contains(&at);
            if inside && (fire || lamp) {
                emit(Beacon {
                    at,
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
        railways::lights_in(self.seed, x, z, |at| lamp(at, 1.0));
        city::lamps(self.seed, x, z, &mut lamp);
        lights.into_iter().for_each(|at| lamp(at, LIGHTHOUSE));
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn new(seed: u64, reg: &ShapeRegistry) -> Self {
        let shape = |name: &str| {
            reg.by_name(name)
                .unwrap_or_else(|| panic!("worldgen needs builtin shape {name}"))
        };
        Self {
            seed,
            small: ground::patterns(shape("brick_2x4"), (2, 4), 0),
            big: ground::patterns(shape("brick_4x8"), (4, 8), 4),
            pieces: Pieces::new(shape),
            structures: structures::Shapes::new(reg),
        }
    }

    /// Terrain surface height at a point, in units.
    pub fn surface_height(&self, x: i64, z: i64) -> i64 {
        self.column(x, z).height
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
        // Paved towns; the others keep the land's own colour.
        let paved = towns::at(self.seed, x, z, false).is_some_and(|t| {
            t.as_ref().as_ref().is_some_and(|t| {
                !matches!(
                    t.kind,
                    towns::Kind::Village
                        | towns::Kind::Castle
                        | towns::Kind::Harbour
                        | towns::Kind::Airstrip
                )
            })
        });
        let colour = if paved {
            colour::LIGHT_GREY
        } else if let Some(c) = roads::paving(self.seed, x - STUD / 2, z - STUD / 2) {
            c
        } else if let Some(c) = railways::paving(self.seed, x - STUD / 2, z - STUD / 2) {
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
            .max(railways::top_in(self.seed, x, z))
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
                .max(brickstead_common::layer::GROUND_FROM as i64 * SIZE)
                .div_euclid(SIZE) as i32,
            top.div_euclid(SIZE) as i32,
        )
    }

    /// The boats tied up at jetties, the jets in hangars and the minecarts at
    /// stations that are at a place in an area (units): they're constructs, not in the sections generated.
    pub fn berths(&self, reg: &ShapeRegistry, x: (i64, i64), z: (i64, i64)) -> Vec<harbour::Berth> {
        let mut out = towns::berths(self, reg, x, z);
        out.extend(city::berths(self, reg, x, z));
        out.extend(railways::berths(self.seed, reg, x, z));
        out.retain(|b| {
            let at = (b.at.0 * STUD, b.at.1 * STUD);
            (x.0..x.1).contains(&at.0) && (z.0..z.1).contains(&at.1)
        });
        out
    }
}

/// Section containing the surface above world (0, 0), for tests and tools.
pub fn surface_section(wg: &WorldGen) -> SectionPos {
    SectionPos::containing(I64Vec3::new(0, wg.surface_height(0, 0), 0))
}

#[cfg(test)]
mod tests;
