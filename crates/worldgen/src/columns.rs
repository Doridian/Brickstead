//! The land in stud columns: how high each is, what water stands over it
//! and what's left open in it, with all that shapes it (towns, roads,
//! rivers, cities) taken in turn. A section asks for those round it at once
//! ([`Heights`]).

use std::sync::Arc;

use brickstead_common::threads::OnceLock;
use glam::I64Vec3;

use super::biome::{self, Biome};
use super::kept::Kept;
use super::underground::{Carver, Hollow, hollows};
use super::{
    COURSE, MAX_SLOT, PLATE, SEA_LEVEL, SIZE, STUD, WorldGen, city, railways, rivers, roads, towns,
    volcano,
};

impl WorldGen {
    /// The terrain column at a point: its surface height, the plates left
    /// open in it under an overhang or through an arch (from, to), and
    /// whether its ground is bare rock.
    pub(crate) fn column(&self, x: i64, z: i64) -> Column {
        let (xf, zf) = (x as f64, z as f64);
        let natural = biome::natural_relief(self.seed, xf, zf);
        let land = towns::flatten(self.seed, xf, zf, natural.height).floor() as i64;
        let land = roads::adjust(self.seed, x, z, land);
        let mut height = railways::adjust(self.seed, x, z, land);
        // Towns, roads and railways fill and level the land: nothing hangs over them,
        // and rivers stop at them (but run under bridges, also where the land's
        // cut away to fit under one, and beside roads).
        let mut untouched = height == natural.height.floor() as i64;
        let mut water = SEA_LEVEL;
        let city = city::spot(self.seed, x, z);
        let settled = city.filter(|s| s.height.is_some());
        if settled.is_none()
            && (untouched
                || !railways::dams(self.seed, x, z)
                    && (!roads::covers(self.seed, (x, x + 1), (z, z + 1))
                        || roads::bridged(self.seed, x, z)))
            && let Some((shaped, level)) = rivers::shape(self.seed, xf, zf, height)
            && !volcano::covers(self.seed, (x, x + 1), (z, z + 1), 300)
            && !towns::at(self.seed, x, z, true).is_some_and(|t| t.is_some())
        {
            water = level.unwrap_or(SEA_LEVEL);
            untouched &= shaped == height;
            height = shaped;
        }
        if let Some((dug, level)) = towns::dug(self.seed, x, z) {
            untouched = false;
            height = dug;
            water = level.unwrap_or(water);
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
}

/// A terrain column: see [`WorldGen::column`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Column {
    pub height: i64,
    pub carve: Option<(i64, i64)>,
    pub rock: bool,
    /// The level water stands at over it (the sea's, or a river's).
    pub water: i64,
    /// Whether a city's streets, houses or gardens are on it.
    pub built: bool,
}

/// A column steeper than this many units to the next stud column is
/// bare rock.
const STEEP: i64 = 2 * COURSE;

/// Surface heights per stud column around a section, including the
/// margin that overlapping slots reach into.
pub(crate) struct Heights {
    /// World x, z of the first stud column.
    pub x0: i64,
    pub z0: i64,
    pub width: i64,
    pub data: Vec<i64>,
    /// The biome of each stud column, once any is asked for (what's deep
    /// down doesn't).
    biomes: OnceLock<Vec<Biome>>,
    seed: u64,
    /// Each column's open band, if any, whether it's bare rock, and how
    /// steep it is (the most it differs from a neighbour, in units).
    pub carves: Vec<(i64, i64, i64)>,
    rocky: Vec<bool>,
    slope: Vec<i64>,
    /// Whether a city has built on each.
    built: Vec<bool>,
    /// The level water stands at over each column.
    pub water: Vec<i64>,
    pub max: i64,
    /// The hollows that reach into the area, once any section asks.
    hollows: OnceLock<Arc<Vec<Hollow>>>,
}

/// Columns are worked out in tiles this wide, in studs: as wide as the margin
/// round a section, so that is shared with the sections beside it, and no
/// more is worked out for one alone than it needs.
const TILE: i64 = MAX_SLOT / STUD;
type Tile = [Column; (TILE * TILE) as usize];
static TILES: Kept<Arc<Tile>> = Kept::new(1 << 12);

/// The tile whose first stud column is at world (x, z).
fn tile(wg: &WorldGen, x: i64, z: i64) -> Arc<Tile> {
    TILES.get((wg.seed, x, z), || {
        Arc::new(std::array::from_fn(|k| {
            let (i, j) = (k as i64 % TILE, k as i64 / TILE);
            wg.column(x + i * STUD + STUD / 2, z + j * STUD + STUD / 2)
        }))
    })
}

/// The latest columns' heights: their sections are mostly made together, by
/// different threads.
static HEIGHTS: Kept<Arc<Heights>> = Kept::new(256);

impl Heights {
    /// Those round the section at `origin`, kept a while.
    pub fn near(wg: &WorldGen, origin: I64Vec3) -> Arc<Self> {
        let key = (wg.seed, origin.x, origin.z);
        HEIGHTS.get(key, || Arc::new(Self::new(wg, origin)))
    }

    /// The area they're of (units), along x and z.
    pub fn region(&self) -> ((i64, i64), (i64, i64)) {
        let of = |v: i64| (v, v + self.width * STUD);
        (of(self.x0), of(self.z0))
    }

    pub fn new(wg: &WorldGen, origin: I64Vec3) -> Self {
        let (x0, z0) = (origin.x - MAX_SLOT, origin.z - MAX_SLOT);
        let width = (SIZE + 2 * MAX_SLOT) / STUD;
        let mut data = Vec::with_capacity((width * width) as usize);
        let mut carves = Vec::new();
        let mut rocky = Vec::with_capacity((width * width) as usize);
        let mut water = Vec::with_capacity((width * width) as usize);
        let mut built = Vec::with_capacity((width * width) as usize);
        let tiles: Vec<_> = (0..width * width / (TILE * TILE))
            .map(|k| (k / (width / TILE), k % (width / TILE)))
            .map(|(j, i)| tile(wg, x0 + i * TILE * STUD, z0 + j * TILE * STUD))
            .collect();
        for j in 0..width {
            for i in 0..width {
                let tile = &tiles[(j / TILE * (width / TILE) + i / TILE) as usize];
                let c = tile[(j % TILE * TILE + i % TILE) as usize];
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
            hollows: OnceLock::new(),
        }
    }

    /// Those round a section of the deep: rock all the way up.
    pub fn buried(wg: &WorldGen, origin: I64Vec3) -> Self {
        // (Halved, so that nothing worked out from it overflows.)
        const UP: i64 = i64::MAX / 2;
        let width = (SIZE + 2 * MAX_SLOT) / STUD;
        let n = (width * width) as usize;
        Self {
            x0: origin.x - MAX_SLOT,
            z0: origin.z - MAX_SLOT,
            width,
            data: vec![UP; n],
            biomes: OnceLock::new(),
            seed: wg.seed,
            carves: Vec::new(),
            rocky: vec![false; n],
            slope: vec![0; n],
            built: vec![false; n],
            water: vec![SEA_LEVEL; n],
            max: UP,
            hollows: OnceLock::new(),
        }
    }

    /// What answers which cells of the area are hollowed out.
    pub fn carver<'a>(&self, wg: &'a WorldGen) -> Carver<'a> {
        let (x, z) = self.region();
        let hollows = self.hollows.get_or_init(|| Arc::new(hollows(wg, x, z)));
        Carver::of(wg, hollows.clone())
    }

    /// The level water stands at over the stud column at world (x, z).
    pub fn water_at(&self, x: i64, z: i64) -> i64 {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        self.water[(j * self.width + i) as usize]
    }

    /// Whether a city has built on the stud column starting at world (x, z).
    pub fn built_at(&self, x: i64, z: i64) -> bool {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        self.built[(j * self.width + i) as usize]
    }

    /// Height of the stud column starting at world (x, z).
    pub fn at(&self, x: i64, z: i64) -> i64 {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        debug_assert!((0..self.width).contains(&i) && (0..self.width).contains(&j));
        self.data[(j * self.width + i) as usize]
    }

    /// Biome of the stud column starting at world (x, z).
    pub fn biome_at(&self, x: i64, z: i64) -> Biome {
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
    pub fn rocky_at(&self, x: i64, z: i64) -> (bool, i64) {
        let (i, j) = ((x - self.x0) / STUD, (z - self.z0) / STUD);
        let k = (j * self.width + i) as usize;
        (self.rocky[k], self.slope[k])
    }
}
