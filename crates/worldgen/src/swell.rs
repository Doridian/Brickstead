//! The swell: long waves the wind raises on open water, the same for the
//! server (what floats rides them) and every client (the surface is drawn
//! moving with them), worked out from where and when alone.
//!
//! A few travelling waves at deep-water speeds, all running roughly the
//! way the weather's wind blows, as high as the weather there is rough
//! and the waters are open: out on the great oceans two longer ones run
//! under them, metres high in a storm, whose crests break and can roll a
//! ship over. Where storms do damage (`wild`) those run on every open sea,
//! as high as real ones by a minifigure's measure. They die down where the
//! water is shallow and next to anything standing in it, by a factor worked
//! out on a grid of `CELL` units: each grid corner takes the least of the
//! four cells round it, each cell the least of its stud columns (by how deep
//! the water is there, nothing where it's not water), and a point in between
//! is interpolated from its cell's corners. So wherever the surface is cut
//! into quads along that grid, the quads agree where they meet.

use std::collections::HashMap;

use glam::{DVec3, I64Vec3};

use crate::SEA_LEVEL;
use crate::noise::smoothstep;
use crate::weather::{Look, WIND};
use brickstead_common::lattice::{UNITS_PER_STUD, WorldBox};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;

/// Units per second² (the player's 11 m/s²).
pub const GRAVITY: f64 = 1100.0;
/// The calm-down grid, in units (4 studs).
pub const CELL: i64 = 40;
/// Water this deep (units) or more has the whole of the highest swell.
pub const FULL_DEPTH: f64 = 600.0;
/// Waves: angle off the wind (radians), length (units), share of the wind
/// waves' height, and of the great oceans' heave.
const WAVES: [(f64, f64, f64, f64); 6] = [
    (0.0, 1700.0, 1.0, 0.0),
    (0.45, 1100.0, 0.55, 0.0),
    (-0.5, 780.0, 0.4, 0.0),
    (0.9, 560.0, 0.25, 0.0),
    (0.1, 5200.0, 0.0, 1.0),
    (-0.25, 3400.0, 0.0, 0.65),
];
pub const COUNT: usize = WAVES.len();

/// Whether wave `i` is one of the long ones (from `LONG_WAVES` on in
/// parts/globals.wgsl).
pub fn is_long(i: usize) -> bool {
    WAVES[i].3 > 0.0
}

/// The swell at one place and weather: each wave's wave vector (radians
/// per unit along x and z), angular speed and height (units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sea {
    pub k: [(f64, f64); COUNT],
    pub omega: [f64; COUNT],
    pub amp: [f64; COUNT],
    /// How long each wave vector is.
    kl: [f64; COUNT],
}

/// How high (units) the first wave is in weather `look`, on waters of
/// `roughness`: gentle, from a few units in fair weather to about ten in
/// a storm.
pub fn strength(look: Look, roughness: f64) -> f64 {
    let l = |v: f32| v.clamp(0.0, 1.0) as f64;
    (2.5 + 2.5 * l(look.cover) + 3.0 * l(look.rain) + 3.0 * l(look.storm)) * roughness
}

/// How rough the waters at (x, z) are: 1, and more on the great oceans.
pub fn roughness(seed: u64, x: f64, z: f64) -> f64 {
    1.0 + 2.3 * crate::biome::vastness(seed, x, z)
}

/// How high (units) the long waves of the great oceans are in weather
/// `look`: a slow heave when it's fair, over a metre in a storm.
fn heave(look: Look) -> f64 {
    let l = |v: f32| v.clamp(0.0, 1.0) as f64;
    // (A hurricane's wind raises the highest of all.)
    let blows = ((look.blows() as f64 - 800.0) / 1200.0).clamp(0.0, 1.0);
    12.0 + 8.0 * l(look.cover) + 25.0 * l(look.rain) + 95.0 * l(look.storm) + 12.0 * blows
}

/// How hard (0 to 1) it blows a hurricane's gale in weather `look`.
fn gale(look: Look) -> f64 {
    ((look.blows() as f64 - 800.0) / 1000.0).clamp(0.0, 1.0)
}

/// Where storms do damage, how high (units) the long waves of a hurricane are
/// on an open sea. With what else runs there, the highest third of its waves
/// are some 450 units from trough to crest: 15 m at 3.5 cm a unit, a
/// hurricane's. A storm's are half that, and a great ocean's hurricane (`FULL`)
/// has them as high as the water bears.
const HURRICANE: f64 = 130.0;
const FULL: f64 = 152.0;
/// How much rougher a storm's wind makes an open sea there.
const ROUGHER: f64 = 1.3;

/// How high (units) the waves the wind raises (the first of them) and the
/// longest wave are at (x, z) in weather `look`; `wild` where storms do damage.
pub fn size(seed: u64, x: f64, z: f64, look: Look, wild: bool) -> (f64, f64) {
    let vast = crate::biome::vastness(seed, x, z);
    let rough = 1.0 + 2.3 * vast;
    let long = if vast > 0.0 { vast * heave(look) } else { 0.0 };
    let l = |v: f32| v.clamp(0.0, 1.0) as f64;
    let stormy = l(look.storm).max(gale(look));
    if !wild || (stormy == 0.0 && look.rain <= 0.0) {
        return (strength(look, rough), long);
    }
    // (A gale raises them between its bands of rain as well.)
    let raised = |high: f64, most: f64| high + (most - high).max(0.0) * gale(look);
    let open = openness(seed, x, z);
    let here = open * raised(10.0 * l(look.rain) + 55.0 * l(look.storm), HURRICANE);
    let rough = rough.max(1.0 + ROUGHER * open * stormy);
    let great = if vast > 0.0 {
        vast * raised(heave(look), FULL)
    } else {
        0.0
    };
    (strength(look, rough), here.max(great))
}

/// The open sea's looked at this often (units, whole `LOOK`s), and how far
/// round a place counts. The client has the waves' `size` as far apart.
pub const APART: i64 = 3200;
const FETCH: i64 = 4800;
const SOUND: i64 = 1600;

/// How open the sea is at (x, z): 1 far from land, 0 in a harbour, a river or
/// a lake, where there's no room for a storm to raise long waves. It says so
/// of the land by the sea too.
pub fn openness(seed: u64, x: f64, z: f64) -> f64 {
    type Seen = (u64, HashMap<(i64, i64), f64>);
    thread_local! {
        static SEEN: std::cell::RefCell<Seen> = Default::default();
    }
    let point = |gx: i64, gz: i64| {
        SEEN.with_borrow_mut(|(of, seen)| {
            if *of != seed || seen.len() > 10_000 {
                *of = seed;
                seen.clear();
            }
            *(seen.entry((gx, gz))).or_insert_with(|| open_round(seed, gx * APART, gz * APART))
        })
    };
    let a = APART as f64;
    let (gx, gz) = ((x / a).floor(), (z / a).floor());
    let (fx, fz) = (x / a - gx, z / a - gz);
    let (gx, gz) = (gx as i64, gz as i64);
    let near = point(gx, gz) * (1.0 - fx) + point(gx + 1, gz) * fx;
    let far = point(gx, gz + 1) * (1.0 - fx) + point(gx + 1, gz + 1) * fx;
    near * (1.0 - fz) + far * fz
}

/// The waves' `size` round a place, every `APART` units, for a client: what
/// it sees of the sea off a harbour is higher than what's in it.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    /// The first point, in `APART`s.
    pub first: (i64, i64),
    /// By z, then x.
    pub of: [[(f64, f64); SIZES]; SIZES],
}

/// Points of `Sizes` along a side (as in parts/globals.wgsl).
pub const SIZES: usize = 4;

impl Sizes {
    /// Those round (x, z), in the weather there is by `look`: just as they are
    /// there, and nearly round about.
    pub fn round(seed: u64, x: f64, z: f64, wild: bool, look: impl Fn(f64, f64) -> Look) -> Self {
        let on = |v: f64| (v / APART as f64).floor() as i64 - 1;
        let first = (on(x), on(z));
        let of = std::array::from_fn(|j| {
            std::array::from_fn(|i| {
                let at = |first: i64, k: usize| ((first + k as i64) * APART) as f64;
                let (x, z) = (at(first.0, i), at(first.1, j));
                size(seed, x, z, look(x, z), wild)
            })
        });
        let mut sizes: Self = Self { first, of };
        let (is, has) = (size(seed, x, z, look(x, z), wild), sizes.at(x, z));
        for of in sizes.of.as_flattened_mut() {
            of.0 += is.0 - has.0;
            of.1 += is.1 - has.1;
        }
        sizes
    }

    /// The size at (x, z); past them, as at their edge.
    pub fn at(&self, x: f64, z: f64) -> (f64, f64) {
        let on = |v: f64, first: i64| {
            let f = (v / APART as f64 - first as f64).clamp(0.0, SIZES as f64 - 1.0);
            let i = (f as usize).min(SIZES - 2);
            (i, f - i as f64)
        };
        let ((i, tx), (j, tz)) = (on(x, self.first.0), on(z, self.first.1));
        let mix =
            |a: (f64, f64), b: (f64, f64), t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let row = |j: usize| mix(self.of[j][i], self.of[j][i + 1], tx);
        let (wind, long) = mix(row(j), row(j + 1), tz);
        (wind.max(0.0), long.max(0.0))
    }
}

/// How much of what's round (x, z) is deep sea, as `openness` has it.
fn open_round(seed: u64, x: i64, z: i64) -> f64 {
    let n = FETCH / SOUND;
    let (mut deep, mut all) = (0.0, 0.0);
    for (i, j) in (-n..=n).flat_map(|j| (-n..=n).map(move |i| (i, j))) {
        if i * i + j * j > n * n {
            continue;
        }
        let at = |v: i64, k: i64| (v + k * SOUND) / LOOK;
        let depth = SEA_LEVEL as f64 - looked(seed, at(x, i), at(z, j));
        deep += (depth / FULL_DEPTH).clamp(0.0, 1.0);
        all += 1.0;
    }
    smoothstep(0.15, 0.6, deep / all)
}

impl Sea {
    /// The swell with its first wave `strength` units high.
    pub fn new(strength: f64) -> Self {
        Self::rough(strength, 0.0)
    }

    /// As that, with the longest wave `heave` units high.
    pub fn rough(strength: f64, heave: f64) -> Self {
        let wind = WIND.1.atan2(WIND.0);
        let mut sea = Sea {
            k: [(0.0, 0.0); COUNT],
            omega: [0.0; COUNT],
            amp: [0.0; COUNT],
            kl: [0.0; COUNT],
        };
        for (i, &(turn, length, wind_waves, long)) in WAVES.iter().enumerate() {
            let kl = std::f64::consts::TAU / length;
            let a = wind + turn;
            sea.k[i] = (kl * a.cos(), kl * a.sin());
            sea.kl[i] = kl;
            sea.omega[i] = (GRAVITY * kl).sqrt();
            sea.amp[i] = strength * wind_waves + heave * long;
        }
        sea
    }

    /// The swell at (x, z) at `secs` on the weather clock, in weather
    /// `look`, `wild` where storms do damage (`size`).
    pub fn at(seed: u64, x: f64, z: f64, look: Look, wild: bool) -> Self {
        Self::sized(size(seed, x, z, look, wild), look.wind)
    }

    /// The swell with waves of that `size`, in a `wind`.
    pub fn sized((strength, heave): (f64, f64), wind: [f32; 2]) -> Self {
        let mut sea = Self::rough(strength, heave);
        sea.lean(wind);
        sea
    }

    /// Of the waves the wind raises, those that go its way are higher, and
    /// the others lower, all as high together. (Their ways are fixed: far
    /// from the world's origin they'd race about if those turned.)
    fn lean(&mut self, [wx, wz]: [f32; 2]) {
        let (wx, wz) = (wx as f64, wz as f64);
        let blows = (wx * wx + wz * wz).sqrt() + 60.0;
        let (mut was, mut is) = (0.0, 0.0);
        let mut by = [1.0; COUNT];
        for (i, &(_, length, wind_waves, _)) in WAVES.iter().enumerate() {
            if wind_waves > 0.0 {
                let kl = std::f64::consts::TAU / length;
                let along = (self.k[i].0 * wx + self.k[i].1 * wz) / (kl * blows);
                by[i] = 0.62 + 0.38 * along;
                was += self.amp[i];
                is += self.amp[i] * by[i];
            }
        }
        for (i, by) in by.into_iter().enumerate() {
            if WAVES[i].2 > 0.0 && is > 0.0 {
                self.amp[i] *= by * was / is;
            }
        }
    }

    /// Each wave's phase at (x, z) at `secs`, wrapped to a turn.
    pub fn phases(&self, x: f64, z: f64, secs: f64) -> [f64; COUNT] {
        std::array::from_fn(|i| {
            (self.k[i].0 * x + self.k[i].1 * z - self.omega[i] * secs)
                .rem_euclid(std::f64::consts::TAU)
        })
    }

    /// How far (units) the open surface is raised at (x, z) at `secs`.
    pub fn height(&self, x: f64, z: f64, secs: f64) -> f64 {
        self.there(x, z, secs).height
    }

    /// How much of the swell the sea has where its `share` is that (0 at
    /// a beach, 1 out in deep water or under a high cliff): never higher than
    /// the water there is deep, nor (but for a `SURGE`) than the land
    /// beside it, so in a storm it isn't lifted off the beach.
    pub fn part(&self, share: f64) -> f64 {
        (SURGE.max(DEEP_HIGH * share * share) / self.most().max(0.1)).min(1.0)
    }

    /// How hard the sea is breaking where it stands `height` over its level
    /// (0 to 1): only the highest crests of the great oceans' storms do.
    pub fn breaking(&self, height: f64) -> f64 {
        let most = self.most();
        if most <= BREAKS.0 {
            return 0.0;
        }
        smoothstep(BREAKS.0, BREAKS.1, most) * smoothstep(0.35, 0.6, height / most)
    }

    /// The highest the swell can raise the surface.
    pub fn most(&self) -> f64 {
        self.amp.iter().sum()
    }

    /// The swell as the sea at (x, z) really has it, as it's drawn
    /// (`surge` in parts/sea.wgsl): made more of when it's calm, and none
    /// where the sea freezes over.
    pub fn felt(seed: u64, x: f64, z: f64, look: Look, wild: bool) -> Self {
        use crate::biome;
        if biome::icebound(seed, x, z) {
            return Self::new(0.0);
        }
        Self::at(seed, x, z, look, wild).surging()
    }

    /// As high as a `SURGE` at the least.
    pub fn surging(mut self) -> Self {
        let more = (SURGE / self.most().max(0.1)).max(1.0);
        for a in &mut self.amp {
            *a *= more;
        }
        self
    }

    /// The sea at (x, z) at `secs`: for its height there and how its water
    /// moves.
    pub fn there(&self, x: f64, z: f64, secs: f64) -> There<'_> {
        let mut there = There {
            sea: self,
            turn: self.turn(|i| self.k[i].0 * x + self.k[i].1 * z - self.omega[i] * secs),
            height: 0.0,
        };
        there.rise();
        there
    }

    /// How the waves turn over a step of `x`, `z` (units), for `There::go`.
    pub fn step(&self, x: f64, z: f64) -> Turn {
        self.turn(|i| self.k[i].0 * x + self.k[i].1 * z)
    }

    /// Of the waves there are, by `angle`; nothing of the others.
    fn turn(&self, angle: impl Fn(usize) -> f64) -> Turn {
        let mut turn = Turn {
            sin: [0.0; COUNT],
            cos: [0.0; COUNT],
        };
        for i in (0..COUNT).filter(|&i| self.amp[i] > 0.0) {
            (turn.sin[i], turn.cos[i]) = angle(i).sin_cos();
        }
        turn
    }

    /// How the water there moves (`There::motion`), `depth` units down.
    pub fn motion(&self, x: f64, z: f64, secs: f64, depth: f64) -> DVec3 {
        self.there(x, z, secs).motion(depth)
    }
}

/// An angle for each wave: its sine and cosine.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    sin: [f64; COUNT],
    cos: [f64; COUNT],
}

/// The sea at one place and time.
#[derive(Clone, Copy, Debug)]
pub struct There<'a> {
    sea: &'a Sea,
    /// Each wave's phase.
    turn: Turn,
    /// How far (units) the open surface is raised.
    pub height: f64,
}

impl There<'_> {
    /// On to a place a `step` away (`Sea::step`). It's a fifth of the work of
    /// asking for the sea there, and as good for hundreds of steps.
    pub fn go(&mut self, step: &Turn) {
        let Turn { sin, cos } = self.turn;
        for i in 0..COUNT {
            self.turn.sin[i] = sin[i] * step.cos[i] + cos[i] * step.sin[i];
            self.turn.cos[i] = cos[i] * step.cos[i] - sin[i] * step.sin[i];
        }
        self.rise();
    }

    fn rise(&mut self) {
        self.height = (0..COUNT).map(|i| self.sea.amp[i] * self.turn.cos[i]).sum();
    }

    /// How the water moves (units a second), `depth` units under its
    /// surface: round and round, along with a crest and back under a
    /// trough, less the deeper.
    pub fn motion(&self, depth: f64) -> DVec3 {
        let less = fades(depth.max(0.0));
        let mut v = DVec3::ZERO;
        for i in 0..COUNT {
            let (sin, cos) = (self.turn.sin[i], self.turn.cos[i]);
            if self.sea.amp[i] <= 0.0 {
                continue;
            }
            let (kx, kz) = self.sea.k[i];
            let kl = self.sea.kl[i];
            let fast = self.sea.amp[i] * self.sea.omega[i] * less[i];
            v += fast * DVec3::new(cos * kx / kl, sin, cos * kz / kl);
        }
        v
    }

    /// What a breaking crest adds to that: a roller, its water thrown
    /// forward over the top and down in front, and up again behind. It's
    /// what turns ships over.
    pub fn roller(&self, depth: f64) -> DVec3 {
        let breaks = self.sea.breaking(self.height);
        if breaks <= 0.0 {
            return DVec3::ZERO;
        }
        let way = DVec3::new(WIND.0, 0.0, WIND.1).normalize();
        // How steeply the sea falls away ahead.
        let falls: f64 = (0..COUNT)
            .map(|i| {
                let (kx, kz) = self.sea.k[i];
                self.sea.amp[i] * self.turn.sin[i] * (kx * way.x + kz * way.z)
            })
            .sum();
        let front = (falls / 0.1).clamp(-1.0, 1.0);
        let on = breaks * (-depth.max(0.0) / BREAKER_DEEP).exp();
        on * (BREAKER * way - ROLL * front * DVec3::Y)
    }
}

/// How much of each wave's motion there is left `depth` units down. It's asked
/// for each stud of what floats, so it's looked up: right to a three thousandth.
fn fades(depth: f64) -> [f64; COUNT] {
    const APART: f64 = 4.0;
    const ROWS: usize = 256;
    static ROW: std::sync::LazyLock<Vec<[f64; COUNT]>> =
        std::sync::LazyLock::new(|| (0..=ROWS).map(|k| exactly(k as f64 * APART)).collect());
    fn exactly(depth: f64) -> [f64; COUNT] {
        WAVES.map(|(_, length, ..)| (-std::f64::consts::TAU / length * depth).exp())
    }
    let at = depth / APART;
    let k = at as usize;
    if k >= ROWS {
        return exactly(depth);
    }
    let (t, rows) = (at - k as f64, &*ROW);
    std::array::from_fn(|i| rows[k][i] + (rows[k + 1][i] - rows[k][i]) * t)
}

/// At the least, how high (units) the sea surges at its highest, however
/// calm (`SURGE` in parts/sea.wgsl too).
pub const SURGE: f64 = 7.0;
/// The swell is never higher than this (units).
pub const HIGHEST: f64 = 335.0;
/// How high it can stand in water `FULL_DEPTH` deep; where it's shallower,
/// as much less as that is (`DEEP_HIGH` in parts/sea.wgsl too).
const DEEP_HIGH: f64 = 350.0;
/// Seas break from the first of these heights (units, at most), and wholly
/// from the second (`BREAKS` in parts/sea.wgsl too).
const BREAKS: (f64, f64) = (110.0, 260.0);
/// How fast (units a second) a breaking crest throws its water forward, and
/// how far down that goes.
const BREAKER: f64 = 1000.0;
const BREAKER_DEEP: f64 = 80.0;
/// How fast it goes down in front, and up behind.
const ROLL: f64 = 1200.0;

/// The share of the swell (as `Sea::part` takes it) water `depth` units
/// deep has.
pub fn calm(depth: f64) -> f64 {
    (depth / FULL_DEPTH).clamp(0.0, 1.0).sqrt()
}

/// The share of the swell the sea has against land (or anything) standing
/// `height` units out of it: waves run right up a cliff, but no higher than
/// its top.
pub fn against(height: f64) -> f64 {
    (height / DEEP_HIGH).clamp(0.0, 1.0).sqrt()
}

/// How far up (units) `standing` looks: to the top of the sea level's
/// sections, so it's the same whatever's loaded over them.
pub const BANK: i64 = 160;

/// What stands out of the sea in stud columns `x` and `z`: how high (units,
/// up to `BANK`) each is solid without a gap.
pub fn standing(
    reg: &ShapeRegistry,
    world: &World,
    x: std::ops::Range<i64>,
    z: std::ops::Range<i64>,
) -> HashMap<(i64, i64), i64> {
    let stud = UNITS_PER_STUD as i64;
    let region = WorldBox {
        min: I64Vec3::new(x.start * stud, SEA_LEVEL - 1, z.start * stud),
        max: I64Vec3::new(x.end * stud, SEA_LEVEL + BANK, z.end * stud),
    };
    let mut columns: HashMap<(i64, i64), Vec<(i64, i64)>> = HashMap::new();
    world.query(reg, region, |_, b| {
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            return;
        };
        let b = shape.placed_bounds(b.orient).to_world(b.pos);
        for cz in
            b.min.z.div_euclid(stud).max(z.start)..=(b.max.z - 1).div_euclid(stud).min(z.end - 1)
        {
            for cx in b.min.x.div_euclid(stud).max(x.start)
                ..=(b.max.x - 1).div_euclid(stud).min(x.end - 1)
            {
                columns
                    .entry((cx, cz))
                    .or_default()
                    .push((b.min.y, b.max.y));
            }
        }
    });
    columns
        .into_iter()
        .map(|(at, mut bricks)| {
            bricks.sort_unstable();
            let mut top = SEA_LEVEL;
            for (lo, hi) in bricks {
                if lo <= top {
                    top = top.max(hi);
                }
            }
            (at, (top - SEA_LEVEL).min(BANK))
        })
        .collect()
}

/// A grid corner's share of the swell: the least of the four cells
/// round it (cells by their corner / `CELL`).
pub fn corner(mut cell: impl FnMut(i64, i64) -> f64, gx: i64, gz: i64) -> f64 {
    cell(gx - 1, gz - 1)
        .min(cell(gx, gz - 1))
        .min(cell(gx - 1, gz))
        .min(cell(gx, gz))
}

/// The share of the swell at (x, z), interpolated from its cell's corners
/// (corners by grid index).
pub fn share_at(mut corner: impl FnMut(i64, i64) -> f64, x: f64, z: f64) -> f64 {
    let c = CELL as f64;
    let (gx, gz) = ((x / c).floor(), (z / c).floor());
    let (fx, fz) = (x / c - gx, z / c - gz);
    let (gx, gz) = (gx as i64, gz as i64);
    let a = corner(gx, gz) * (1.0 - fx) + corner(gx + 1, gz) * fx;
    let b = corner(gx, gz + 1) * (1.0 - fx) + corner(gx + 1, gz + 1) * fx;
    a * (1.0 - fz) + b * fz
}

/// How far (units) from deep water its waves still have some of its height,
/// and from high land they can still run up it.
const REACH: f64 = 480.0;
/// The land's looked at this often (units) for that.
const LOOK: i64 = 80;

/// What a place by the sea has round it, as the land naturally lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shore {
    /// How deep (units) its water is as far as waves go: that of the deep
    /// water off it, the less the further that is. So they run up against a
    /// steep bank much as they were, and die down over a gentle one.
    pub deep: f64,
    /// And how high its land, likewise.
    pub high: f64,
}

/// The land's height at look (x, z) of world `seed`, remembered.
fn looked(seed: u64, x: i64, z: i64) -> f64 {
    type Seen = (u64, HashMap<(i64, i64), f32>);
    thread_local! {
        static SEEN: std::cell::RefCell<Seen> = Default::default();
    }
    SEEN.with_borrow_mut(|(of, seen)| {
        if *of != seed || seen.len() > 50_000 {
            *of = seed;
            seen.clear();
        }
        *seen.entry((x, z)).or_insert_with(|| {
            let (x, z) = ((x * LOOK) as f64, (z * LOOK) as f64);
            crate::biome::natural_height(seed, x, z) as f32
        }) as f64
    })
}

/// The shore round (x, z).
pub fn shore(seed: u64, x: f64, z: f64) -> Shore {
    let mut shore = Shore::default();
    let looks = |v: f64| {
        let l = LOOK as f64;
        ((v - REACH) / l).ceil() as i64..=((v + REACH) / l).floor() as i64
    };
    for lz in looks(z) {
        for lx in looks(x) {
            let (dx, dz) = ((lx * LOOK) as f64 - x, (lz * LOOK) as f64 - z);
            let near = 1.0 - (dx * dx + dz * dz) / (REACH * REACH);
            if near > 0.0 {
                let up = looked(seed, lx, lz) - SEA_LEVEL as f64;
                shore.deep = shore.deep.max(near * (-up).min(FULL_DEPTH));
                shore.high = shore.high.max(near * up);
            }
        }
    }
    shore
}

/// Whether the sea's waves reach any of the square `side` units wide at
/// (x, z).
pub fn by_sea(seed: u64, x: i64, z: i64, side: i64) -> bool {
    let reach = REACH as i64;
    let looks = |v: i64| (v - reach).div_euclid(LOOK)..=(v + side + reach).div_euclid(LOOK);
    looks(z).any(|lz| looks(x).any(|lx| looked(seed, lx, lz) < SEA_LEVEL as f64))
}

/// The highest (units) the sea could stand by `shore` in any weather.
pub fn highest_by(shore: Shore) -> f64 {
    (DEEP_HIGH * shore.deep / FULL_DEPTH).max(SURGE)
}

/// A stud column by the sea.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Column {
    /// Sea this deep (units).
    Wet(f64),
    /// Something standing this high (units) out of it.
    Dry(f64),
    /// Nothing at all: the sea lies still by it.
    Open,
}

/// A cell's share of the swell from its stud columns: that of the shallowest,
/// or of the land there as high as it is on the whole (a cliff has a ledge
/// at its foot more often than not), whichever's less. Or by the `shore`
/// there, if that has more of it.
pub fn cell_share(columns: impl IntoIterator<Item = Column>, shore: impl FnOnce() -> Shore) -> f64 {
    let (mut shallowest, mut land, mut dry) = (FULL_DEPTH, 0.0, 0);
    for c in columns {
        match c {
            Column::Wet(depth) => shallowest = shallowest.min(depth),
            Column::Dry(height) => {
                land += height;
                dry += 1;
            }
            Column::Open => return 0.0,
        }
    }
    if dry == 0 && shallowest >= FULL_DEPTH {
        return 1.0;
    }
    let shore = shore();
    if dry == 0 {
        return calm(shallowest.max(shore.deep));
    }
    // (Water let in where there was only land goes by itself alone.)
    let deep = if shore.deep > 0.0 && (dry == 16 || shallowest < shore.deep) {
        shore.deep
    } else {
        shallowest
    };
    calm(deep).min(against((land / dry as f64).max(shore.high)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The swell is gentle, runs the wind's way at deep-water speed, and
    /// changes smoothly.
    #[test]
    fn the_swell_is_gentle_and_travels_with_the_wind() {
        let calm_sea = Sea::new(strength(Look::forced(Weather::Clear), 1.0));
        let storm = Sea::new(strength(Look::forced(Weather::Storm), 1.0));
        assert!(
            calm_sea.most() > 3.0 && calm_sea.most() < 10.0,
            "{}",
            calm_sea.most()
        );
        assert!(
            storm.most() > 15.0 && storm.most() < 30.0,
            "{}",
            storm.most()
        );
        // The first wave's crest moves along the wind at sqrt(g / k).
        let (kx, kz) = storm.k[0];
        let kl = (kx * kx + kz * kz).sqrt();
        let speed = storm.omega[0] / kl;
        assert!((speed - (GRAVITY / kl).sqrt()).abs() < 1e-9);
        assert!(kx * WIND.0 + kz * WIND.1 > 0.0, "with the wind");
        // Steps of a stud change the height by a little.
        let mut most_step: f64 = 0.0;
        for i in 0..1000 {
            let x = i as f64 * 10.0;
            most_step =
                most_step.max((storm.height(x + 10.0, 0.0, 5.0) - storm.height(x, 0.0, 5.0)).abs());
        }
        assert!(most_step < 2.0, "{most_step}");
    }

    /// The first place out from the origin of seed 1 that `is` so.
    fn somewhere(is: impl Fn(f64, f64) -> bool) -> (f64, f64) {
        (0..40_000)
            .map(|i| {
                let (r, a) = (300.0 * (i as f64).sqrt(), i as f64 * 2.4);
                (r * a.cos(), r * a.sin())
            })
            .find(|&(x, z)| is(x, z))
            .expect("somewhere")
    }

    fn depth(x: f64, z: f64) -> f64 {
        SEA_LEVEL as f64 - crate::biome::natural_height(1, x, z)
    }

    /// The highest third of the waves, trough to crest, at `size`.
    fn from_trough(size: (f64, f64)) -> f64 {
        let sea = Sea::sized(size, [260.0, 90.0]);
        4.0 * (sea.amp.iter().map(|a| a * a / 2.0).sum::<f64>()).sqrt()
    }

    /// A hurricane's weather, in its wall.
    fn hurricane() -> Look {
        Look {
            wind: [1700.0, 700.0],
            ..Look::forced(Weather::Storm)
        }
    }

    /// Where storms do damage, open seas have real storms' waves, 8 m and 15 m
    /// high at a minifigure's 3.5 cm a unit; bays and lakes don't, and nothing
    /// changes elsewhere, nor in fair weather.
    #[test]
    fn damaging_storms_raise_real_waves_on_open_seas() {
        let (storm, fair) = (Look::forced(Weather::Storm), Look::forced(Weather::Clear));
        let vast = |x, z| crate::biome::vastness(1, x, z);
        let open = somewhere(|x, z| {
            depth(x, z) > FULL_DEPTH && openness(1, x, z) > 0.99 && vast(x, z) == 0.0
        });
        let bay = somewhere(|x, z| depth(x, z) > 100.0 && openness(1, x, z) == 0.0);
        let ocean = crate::biome::Ocean::Any.nearest(1, 0.0, 0.0).unwrap();
        let metres =
            |(x, z): (f64, f64), look, wild| 0.035 * from_trough(size(1, x, z, look, wild));
        for at in [open, bay, ocean] {
            assert_eq!(metres(at, fair, true), metres(at, fair, false));
        }
        for look in [storm, hurricane()] {
            assert_eq!(metres(bay, look, true), metres(bay, look, false));
            assert!(metres(bay, look, true) < 2.0);
        }
        assert!(metres(open, storm, false) < 2.0);
        let high = [storm, hurricane()].map(|look| metres(open, look, true));
        eprintln!("open {high:?}, ocean {}", metres(ocean, hurricane(), true));
        assert!((7.0..9.5).contains(&high[0]) && (14.0..17.0).contains(&high[1]));
        assert!(metres(ocean, hurricane(), true) >= high[1]);
        let most = |(x, z): (f64, f64)| Sea::at(1, x, z, hurricane(), true).most();
        assert!(most(ocean) < HIGHEST && most(open) > 200.0);
    }

    /// What clients go by is what the server has: right there, and all but
    /// that as far as one sees a boat ride the waves.
    #[test]
    fn sizes_round_a_place_are_the_places_own() {
        for (far, most) in [(0.0, 1e-6), (400.0, 6.0), (3000.0, 30.0)] {
            let mut worst: f64 = 0.0;
            for i in 0..2000 {
                let (x, z) = (i as f64 * 361.0 - 3e5, i as f64 * -279.0 + 2e5);
                let sizes = Sizes::round(1, x, z, true, |_, _| hurricane());
                for (dx, dz) in [(far, 0.0), (0.0, far), (-far, far), (0.0, -far)] {
                    let (x, z) = (x + dx, z + dz);
                    let (a, b) = (sizes.at(x, z), size(1, x, z, hurricane(), true));
                    worst = worst.max((a.0 - b.0).abs()).max((a.1 - b.1).abs());
                }
            }
            eprintln!("{far} away: off by {worst:.2} at most");
            assert!(worst < most, "{worst} {far} away");
        }
    }

    /// What's looked up of how the waves' motion fades is what it is, as near
    /// as anything floating could tell.
    #[test]
    fn waves_fade_with_depth_as_they_should() {
        for k in 0..12_000 {
            let depth = k as f64 * 0.1;
            for (i, fade) in fades(depth).into_iter().enumerate() {
                let is = (-std::f64::consts::TAU / WAVES[i].1 * depth).exp();
                assert!((fade - is).abs() < 3.4e-4, "{fade} for {is} at {depth}");
            }
        }
    }

    use brickstead_common::weather::Weather;

    /// The water moves as its surface does: up as fast as it rises, and
    /// forward on a crest.
    #[test]
    fn the_water_moves_with_its_waves() {
        let sea = Sea::new(strength(Look::forced(Weather::Storm), 1.0));
        for i in 0..200 {
            let (x, z, t) = (i as f64 * 37.0, i as f64 * -13.0, i as f64 * 0.21);
            let rising = (sea.height(x, z, t + 1e-4) - sea.height(x, z, t - 1e-4)) / 2e-4;
            let v = sea.motion(x, z, t, 0.0);
            assert!((v.y - rising).abs() < 1e-3, "{} {rising}", v.y);
            assert!(sea.motion(x, z, t, 500.0).length() < 0.5 * v.length().max(1.0) + 6.0);
        }
        // In a storm the water's edge moves no more than on a calm day.
        assert!((sea.part(0.0) * sea.most() - SURGE).abs() < 1e-9);
        assert_eq!(sea.part(1.0), 1.0);
        let crest = Sea {
            amp: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..sea
        }
        .motion(0.0, 0.0, 0.0, 0.0);
        assert!(crest.x * WIND.0 + crest.z * WIND.1 > 0.0, "{crest}");
        assert!(sea.most() < HIGHEST);
    }

    /// Waves reach the foot of a cliff that goes on down under water, as
    /// steep as it is, still high; and change little from place to place.
    #[test]
    fn waves_reach_a_steep_bank() {
        // (A cliff of seed 55, falling off to the north-east.)
        let (x, z) = (-39_285.0, 42_036.0);
        let edge = (0..60)
            .map(|i| i as f64 * 10.0)
            .find(|d| crate::biome::natural_height(55, x - d, z + d) < SEA_LEVEL as f64)
            .expect("the sea");
        let there = shore(55, x - edge, z + edge);
        assert!(there.deep > 200.0 && there.high > 100.0, "{there:?}");
        for i in 0..100 {
            let at = |i: i32| shore(55, x - 500.0 + i as f64 * 10.0, z).deep;
            assert!((at(i) - at(i + 1)).abs() < 40.0, "{i}");
        }
        assert!(by_sea(55, x as i64, z as i64, 640));
    }

    /// Shallow or blocked cells calm the corners round them, and points in
    /// a cell blend its corners, agreeing along shared edges.
    #[test]
    fn the_swell_calms_near_shores() {
        let cell_share = |c: &[Column]| cell_share(c.iter().copied(), Shore::default);
        assert_eq!(cell_share(&[Column::Wet(700.0); 16]), 1.0);
        assert_eq!(cell_share(&[Column::Wet(700.0), Column::Dry(0.0)]), 0.0);
        assert!(cell_share(&[Column::Wet(20.0)]) < 0.2);
        // Nor where the land's been dug away, whatever it was like.
        let cliff = || Shore {
            deep: 600.0,
            high: 600.0,
        };
        assert_eq!(super::cell_share([Column::Dry(0.0)], cliff), 1.0);
        assert_eq!(
            super::cell_share([Column::Dry(0.0), Column::Open], cliff),
            0.0
        );
        // However rough, no trough is deeper than the water.
        let sea = Sea::rough(36.0, heave(Look::forced(Weather::Storm)));
        assert!((250.0..HIGHEST).contains(&sea.most()), "{}", sea.most());
        for d in 8..900 {
            let d = d as f64;
            assert!(sea.part(calm(d)) * sea.most() < d.max(SURGE + 1.0), "{d}");
        }
        assert_eq!(sea.part(1.0), 1.0);
        // Up a cliff it runs, but not over the top of it.
        for h in 8..BANK {
            let high = sea.part(against(h as f64)) * sea.most();
            assert!((high - h as f64).abs() < 1e-6, "{h} {high}");
        }
        // Its crests break; no other sea's do.
        assert!(sea.breaking(0.7 * sea.most()) > 0.9);
        let other = Sea::new(strength(Look::forced(Weather::Storm), 1.0));
        assert_eq!(other.breaking(other.most()), 0.0);
        // Rollers go with the wind, down ahead of the crest and up behind.
        let (mut down, mut up) = (0, 0);
        for i in 0..4000 {
            let (x, t) = (i as f64 * 53.0, i as f64 * 0.37);
            let v = sea.there(x, 0.0, t).roller(0.0);
            assert!(v.x >= 0.0 && other.there(x, 0.0, t).roller(0.0) == DVec3::ZERO);
            down += (v.y < -100.0) as u32;
            up += (v.y > 100.0) as u32;
        }
        assert!(down > 20 && up > 20, "{down} {up}");
        // Land in cell (0, 0): its corners calm, the next ring not.
        let cell = |cx: i64, cz: i64| if (cx, cz) == (0, 0) { 0.0 } else { 1.0 };
        assert_eq!(corner(cell, 1, 1), 0.0);
        assert_eq!(corner(cell, 2, 2), 1.0);
        let c = |gx, gz| corner(cell, gx, gz);
        assert_eq!(share_at(c, 40.0, 40.0), 0.0);
        assert!((share_at(c, 60.0, 40.0) - 0.5).abs() < 1e-9);
        assert!((share_at(c, 60.0, 60.0) - 0.75).abs() < 1e-9);
        assert_eq!(share_at(c, 80.0, 80.0), 1.0);
    }
}
