//! The realms over and under the world: islands floating in the sky far
//! above the clouds, and a burning land far below the bedrock. They're
//! part of the one world, with only empty air in between: a player can
//! fly there, or build a staircase. What's streamed goes by how near it
//! is, up and down too, in slabs ([`Layer`]).
//!
//! Both are drawn on a [`Canvas`], a section's worth of cells a stud
//! across and a plate high: first the ground, column by column, then what
//! stands on it, each thing whole (and clipped), so sections agree along
//! their borders. The canvas is then laid in bricks: the largest that fit,
//! turned the other way every other course.

use std::sync::Arc;

use glam::{DVec2, DVec3, I64Vec3, IVec2, IVec3, Vec3Swizzles};

use super::kept::Kept;
use super::noise::{fbm2, gradient2, hash2, mix};
use super::{COURSE, FLOOR, PIECES, PLATE, SIZE, STUD, WorldGen};
use crate::cable::{Cable, CableKind, LocalCable};
use crate::colour;
use crate::lattice::{LocalPos, SectionPos};
use crate::orientation::{Dir, Orientation};
use crate::section::{BrickFlags, Section, SectionBrick};
use crate::shape::{BrickKind, Colour, ShapeRegistry};
use crate::water::{Fluid, Q, RISE, Span, Water};

const ISLE_SALT: u64 = 0x5ca1_0000_0000_0041;
const SKY_SALT: u64 = 0x5ca1_0000_0000_0042;
const DRIFT_SALT: u64 = 0x5ca1_0000_0000_0046;
const GREAT_SALT: u64 = 0x5ca1_0000_0000_0045;
const HELL_SALT: u64 = 0x4e11_0000_0000_0043;
const DEEP_SALT: u64 = 0x4e11_0000_0000_0044;

/// The first section (its y) of the sky, and the last of the depths.
const SKY_FROM: i32 = 80;
const SKY_TO: i32 = SKY_FROM + 15;
const HELL_TO: i32 = -76;
const HELL_FROM: i32 = HELL_TO - 6;

/// The level of the depths' sea of lava, and the bottom of everything.
pub const LAVA_LEVEL: i64 = HELL_FROM as i64 * SIZE + 1120;
pub const ABYSS: i64 = HELL_FROM as i64 * SIZE;

/// The ground's lowest and highest sections: nothing the generator makes
/// there reaches higher (the highest peaks end in the seventh).
const GROUND_FROM: i32 = FLOOR.div_euclid(SIZE) as i32;
const GROUND_TO: i32 = 8;

/// A slab of the world's heights. It's all one world: these only say what
/// is streamed together, each on its own as somebody comes near it (or
/// goes away), up and down as they do sideways. They're cut where the
/// generator leaves empty air, though what players build may cross.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    bitcode::Encode,
    bitcode::Decode,
)]
pub enum Layer {
    /// The burning land under the bedrock.
    Hell,
    /// The empty dark between it and the bedrock.
    Void,
    #[default]
    Ground,
    /// The open air up to the islands.
    Air,
    /// Islands over the clouds.
    Sky,
}

/// A layer's part of a column: what's sent, and forgotten, at once.
pub type Slab = (Layer, IVec2);

/// The slab section `pos` is in.
pub fn slab(pos: SectionPos) -> Slab {
    (Layer::of(pos.0.y), IVec2::new(pos.0.x, pos.0.z))
}

impl Layer {
    pub const ALL: [Layer; 5] = [
        Layer::Hell,
        Layer::Void,
        Layer::Ground,
        Layer::Air,
        Layer::Sky,
    ];

    /// The one sections `y` high are in.
    pub fn of(y: i32) -> Self {
        Self::ALL
            .into_iter()
            .find(|l| y <= l.span().1)
            .expect("the last has no end")
    }

    /// Its first and last sections.
    pub fn span(self) -> (i32, i32) {
        match self {
            Layer::Hell => (i32::MIN, HELL_TO),
            Layer::Void => (HELL_TO + 1, GROUND_FROM - 1),
            Layer::Ground => (GROUND_FROM, GROUND_TO),
            Layer::Air => (GROUND_TO + 1, SKY_FROM - 1),
            Layer::Sky => (SKY_FROM, i32::MAX),
        }
    }

    /// The next one up.
    pub fn above(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
    }

    /// How far height `y` (units) is from it.
    pub fn distance(self, y: f64) -> f64 {
        let (lo, hi) = self.span();
        let (lo, hi) = (lo as f64 * SIZE as f64, (hi as f64 + 1.0) * SIZE as f64);
        (lo - y).max(y - hi).max(0.0)
    }

    /// Whether its far terrain shows to somebody at height `y`.
    pub fn seen_from(self, y: f64) -> bool {
        match self {
            Layer::Ground => (FLOOR as f64 - 1000.0..SKY_NEAR).contains(&y),
            Layer::Sky => y > SKY_NEAR - 6000.0,
            Layer::Hell => y < HELL_NEAR,
            Layer::Void | Layer::Air => false,
        }
    }
}

/// By these heights the sky, or the depths, is all there is to see; there's
/// a long way of empty air to them from the ground.
const SKY_NEAR: f64 = SKY_FROM as f64 * SIZE as f64 - 7000.0;
const HELL_NEAR: f64 = (HELL_TO + 1) as f64 * SIZE as f64 + 9000.0;

/// How far into the sky, and into the depths, height `y` is: 0 to 1 each,
/// for the sky, fog and light there.
pub fn depth(y: f64) -> (f32, f32) {
    let ease = |from: f64, to: f64| {
        let t = ((y - from) / (to - from)).clamp(0.0, 1.0);
        (t * t * (3.0 - 2.0 * t)) as f32
    };
    (
        ease(14_000.0, SKY_NEAR),
        ease(FLOOR as f64 - 50.0, HELL_NEAR),
    )
}

/// How much of the world's weather there is at height `y`, 1 to 0: none in
/// the realms over and under it, which have none of their own.
pub fn weather(y: f64) -> f32 {
    let (above, below) = depth(y);
    1.0 - (above + below).min(1.0)
}

/// How thick the veil of haze is between the world and the sky islands at
/// height `y`, 0 to 1: the ground's gone in it before the islands are out.
pub fn veil(y: f64) -> f32 {
    let t = (1.0 - ((y - (SKY_NEAR - 3000.0)) / 9000.0).abs()).max(0.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rnd(h: u64, k: u64) -> u64 {
    mix(h ^ k.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// A number from `lo` to `hi` from `h`'s `k`th draw.
fn pick(h: u64, k: u64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * (rnd(h, k) & 0xffff) as f64 / 65535.0
}

/// Which way the `k`th draw of `h` points (not sines: they differ from
/// machine to machine).
fn way(h: u64, k: u64) -> DVec2 {
    let v = DVec2::new(pick(h, k, -1.0, 1.0), pick(h, k + 1000, -1.0, 1.0));
    v.normalize_or(DVec2::X)
}

/// Cells of a section, a stud across and a plate high.
const N: i64 = SIZE / STUD;
const H: i64 = SIZE / PLATE;

/// What's drawn of a section.
struct Canvas {
    origin: I64Vec3,
    /// Colour + 1, or 0: by x, then z, then y.
    cells: Vec<u16>,
    water: Water,
    /// Special pieces to stand in it where there's room: which, its corner
    /// (units), and its colour.
    loose: Vec<(&'static str, I64Vec3, Colour)>,
    /// The height of the foot of what's being drawn, and its columns (in
    /// studs) and their colours there.
    foot: Option<f64>,
    feet: Vec<(i64, i64, Colour)>,
}

impl Canvas {
    fn new(origin: I64Vec3) -> Self {
        Self {
            origin,
            cells: vec![0; (N * N * H) as usize],
            water: Water::default(),
            loose: Vec::new(),
            foot: None,
            feet: Vec::new(),
        }
    }

    fn at(x: i64, y: i64, z: i64) -> usize {
        ((y * N + z) * N + x) as usize
    }

    /// Fill the column of cells at world stud (x, z) between heights `lo`
    /// and `hi` (units, to the nearest plate), coloured by plate height.
    fn column(&mut self, x: i64, z: i64, lo: i64, hi: i64, colour: impl Fn(i64) -> Colour) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        for k in plate(lo)..plate(hi) {
            self.cells[Self::at(i, k, j)] = colour(self.origin.y + k * PLATE).0 + 1;
        }
    }

    /// Empty the column of cells at world stud (x, z) between two heights.
    fn clear(&mut self, x: i64, z: i64, lo: i64, hi: i64) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        for k in plate(lo)..plate(hi) {
            self.cells[Self::at(i, k, j)] = 0;
        }
    }

    /// Fill what of column (x, z) from `lo` to `hi` is empty with `fluid`.
    fn pour(&mut self, x: i64, z: i64, lo: i64, hi: i64, fluid: Fluid) {
        let (i, j) = (x - self.origin.x / STUD, z - self.origin.z / STUD);
        if !(0..N).contains(&i) || !(0..N).contains(&j) {
            return;
        }
        let plate = |y: i64| {
            (y - self.origin.y + PLATE / 2)
                .div_euclid(PLATE)
                .clamp(0, H)
        };
        let mut spans = self.water.column(i as usize, j as usize).to_vec();
        for k in plate(lo)..plate(hi) {
            if self.cells[Self::at(i, k, j)] == 0 {
                spans.push(Span {
                    lo: (k * PLATE * Q) as u16,
                    hi: ((k + 1) * PLATE * Q) as u16,
                    natural: true,
                    fluid,
                });
            }
        }
        self.water.set(i as usize, j as usize, spans);
    }

    /// Fill the cells whose middles (units) `f` gives a colour, of those
    /// within a box.
    fn draw(&mut self, lo: DVec3, hi: DVec3, f: impl Fn(DVec3) -> Option<Colour>) {
        let o = self.origin.as_dvec3();
        let cell = DVec3::new(STUD as f64, PLATE as f64, STUD as f64);
        let size = I64Vec3::new(N, H, N);
        let a = ((lo - o) / cell).floor().as_i64vec3().max(I64Vec3::ZERO);
        let b = ((hi - o) / cell).ceil().as_i64vec3().min(size);
        if let Some(y) = self
            .foot
            .map(|y| y + 2.0)
            .filter(|y| (lo.y..hi.y).contains(y))
        {
            for z in a.z..b.z {
                for x in a.x..b.x {
                    let p = o + (I64Vec3::new(x, 0, z).as_dvec3() + 0.5) * cell;
                    if let Some(c) = f(p.with_y(y)) {
                        let (i, j) = (self.origin.x / STUD, self.origin.z / STUD);
                        self.feet.push((x + i, z + j, c));
                    }
                }
            }
        }
        for y in a.y..b.y {
            for z in a.z..b.z {
                for x in a.x..b.x {
                    let p = o + (I64Vec3::new(x, y, z).as_dvec3() + 0.5) * cell;
                    if let Some(c) = f(p) {
                        self.cells[Self::at(x, y, z)] = c.0 + 1;
                    }
                }
            }
        }
    }

    /// Draw a feature, and under its foot down to the ground where that
    /// falls away: `tops(x, z)` are its heights at a point.
    fn stand<T: IntoIterator<Item = i64>>(&mut self, f: &Feature, tops: impl Fn(i64, i64) -> T) {
        self.foot = Some(f.at.y);
        f.draw(self);
        self.foot = None;
        let y = f.at.y as i64;
        for (x, z, c) in std::mem::take(&mut self.feet) {
            if let Some(from) = footing(tops(x * STUD + STUD / 2, z * STUD + STUD / 2), y) {
                self.column(x, z, from, y, |_| c);
            }
        }
    }

    /// Take fluid out from where something's since been drawn over it.
    fn drain(&mut self) {
        for j in 0..N {
            for i in 0..N {
                let spans = self.water.column(i as usize, j as usize);
                let step = PLATE * Q;
                let filled = |k: i64| self.cells[Self::at(i, k, j)] != 0;
                let plates = |s: &Span| s.lo as i64 / step..(s.hi as i64 + step - 1) / step;
                if !spans.iter().any(|s| plates(s).any(filled)) {
                    continue;
                }
                let left = (spans.iter())
                    .flat_map(|s| {
                        plates(s).filter(|&k| !filled(k)).map(|k| Span {
                            lo: s.lo.max((k * step) as u16),
                            hi: s.hi.min(((k + 1) * step) as u16),
                            ..*s
                        })
                    })
                    .collect();
                self.water.set(i as usize, j as usize, left);
            }
        }
    }

    /// The loose pieces that lie wholly in this section, on something, with
    /// nothing in their way.
    fn standing(&self, wg: &WorldGen) -> Vec<SectionBrick> {
        let mut taken: Vec<(I64Vec3, I64Vec3)> = Vec::new();
        let mut out = Vec::new();
        for &(name, at, colour) in &self.loose {
            let shape = wg.structures.get(name);
            let unit = I64Vec3::new(STUD, PLATE, STUD);
            let size = wg.structures.size(shape, Orientation::yaw(0)).as_i64vec3();
            let lo = at - self.origin;
            let hi = lo + size;
            if lo.min_element() < 0 || hi.max_element() > SIZE {
                continue;
            }
            let (a, b) = (lo / unit, (hi + unit - 1) / unit);
            let filled = |y: i64| {
                (a.z..b.z)
                    .flat_map(|z| (a.x..b.x).map(move |x| (x, z)))
                    .filter(|&(x, z)| self.cells[Self::at(x, y, z)] != 0)
                    .count() as i64
            };
            // (At the section's bottom what's under it can't be seen, but a
            // stud's own column is ground.)
            let studs = (b.x - a.x) * (b.z - a.z);
            let on = if a.y == 0 {
                studs == 1
            } else {
                filled(a.y - 1) == studs
            };
            let clash = |&(p, q): &(I64Vec3, I64Vec3)| lo.cmplt(q).all() && hi.cmpgt(p).all();
            if !on || (a.y..b.y).any(|y| filled(y) > 0) || taken.iter().any(clash) {
                continue;
            }
            taken.push((lo, hi));
            out.push(SectionBrick {
                kind: BrickKind { shape, colour },
                pos: LocalPos::new(lo.as_ivec3()),
                orient: Orientation::yaw(0),
                flags: BrickFlags::NATURAL,
                state: 0,
            });
        }
        out
    }

    /// Lay it in bricks.
    fn build(mut self, wg: &WorldGen, reg: &ShapeRegistry) -> Section {
        self.drain();
        let mut out = Section::new();
        for piece in self.standing(wg) {
            out.insert(reg, piece);
        }
        let mut lay = |x: i64, y: i64, z: i64, sx: i64, sz: i64, brick: bool, c: u16| {
            let shape = if (sx.min(sz), sx.max(sz)) == (4, 8) {
                wg.big[0].shape
            } else {
                wg.pieces[&(sx.min(sz), sx.max(sz), brick)]
            };
            out.insert(
                reg,
                SectionBrick {
                    kind: BrickKind {
                        shape,
                        colour: Colour(c - 1),
                    },
                    pos: LocalPos::new(IVec3::new(
                        (x * STUD) as i32,
                        (y * PLATE) as i32,
                        (z * STUD) as i32,
                    )),
                    orient: Orientation::yaw((sx > sz) as u8),
                    flags: BrickFlags::NATURAL,
                    state: 0,
                },
            );
        };
        let layer = (N * N) as usize;
        let mut whole = vec![0u16; layer];
        let mut y = 0;
        while y < H {
            let from = (y * N * N) as usize;
            // Whole courses in bricks, the rest plate by plate.
            if y + 3 <= H {
                for (k, w) in whole.iter_mut().enumerate() {
                    let c = self.cells[from + k];
                    let same = c != 0
                        && self.cells[from + layer + k] == c
                        && self.cells[from + 2 * layer + k] == c;
                    *w = if same { c } else { 0 };
                    if same {
                        for l in 0..3 {
                            self.cells[from + l * layer + k] = 0;
                        }
                    }
                }
                let turned = (y / 3) % 2 == 1;
                tile(&mut whole, turned, true, |x, z, sx, sz, c| {
                    lay(x, y, z, sx, sz, true, c)
                });
            }
            for l in y..(y + 3).min(H) {
                let row = &mut self.cells[(l * N * N) as usize..][..layer];
                tile(row, l % 2 == 1, false, |x, z, sx, sz, c| {
                    lay(x, l, z, sx, sz, false, c)
                });
            }
            y += 3;
        }
        out.put_water(self.water);
        out
    }
}

/// Cover the coloured cells of a layer with pieces of one colour each,
/// clearing them.
fn tile(cells: &mut [u16], turned: bool, big: bool, mut f: impl FnMut(i64, i64, i64, i64, u16)) {
    let sizes = big
        .then_some((4, 8))
        .into_iter()
        .chain(PIECES.iter().copied());
    let mut left = cells.iter().filter(|&&c| c != 0).count();
    for (a, b) in sizes {
        if left == 0 {
            return;
        }
        let (sx, sz) = if turned { (b, a) } else { (a, b) };
        // Set off from the course under it (and what that leaves at the
        // start of the row after).
        let off = if turned { sx / 2 } else { 0 };
        let step = |s: i64| if s >= 4 { 2 } else { 1 };
        let mut z = 0;
        while z + sz <= N {
            let mut x = off;
            let mut again = off > 0;
            loop {
                if x + sx > N {
                    if !std::mem::take(&mut again) {
                        break;
                    }
                    x = 0;
                }
                let c = cells[(z * N + x) as usize];
                let fits = c != 0
                    && (z..z + sz).all(|j| {
                        cells[(j * N + x) as usize..][..sx as usize]
                            .iter()
                            .all(|&v| v == c)
                    });
                if fits {
                    for j in z..z + sz {
                        cells[(j * N + x) as usize..][..sx as usize].fill(0);
                    }
                    left -= (sx * sz) as usize;
                    f(x, z, sx, sz, c);
                    x += sx;
                } else {
                    x += step(sx);
                }
            }
            z += step(sz);
        }
    }
}

// ---------------------------------------------------------------------------
// The sky.

/// At most one big island in each cell this big, with smaller ones by it.
const ISLES: f64 = 3400.0;
/// How big they get.
const ISLE_MAX: f64 = 1350.0;
/// Others drift over and under those, at most one in each cell this big.
const DRIFTERS: f64 = 4600.0;
/// At most one great island in each cell this big, and how big they get.
const GREATS: f64 = 15_000.0;
const GREAT_MAX: f64 = 4600.0;
/// The furthest a small island's middle is from the middle of its big one.
const APART: f64 = 2400.0;
/// How high the sky's islands go, and the most one's top rises over its
/// edge, in radii.
const SKY_TALL: f64 = ((SKY_TO - SKY_FROM + 1) as i64 * SIZE) as f64;
const RISES: f64 = 0.62;
/// How far out from its middle one's edge may be, in radii.
const RAGGED: f64 = 1.4;
/// The furthest a feature reaches from where it stands.
const FEATURE_REACH: i64 = 200;
/// The furthest one reaches up from it.
const FEATURE_TALL: i64 = 420;

/// What an island is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Isle {
    /// Grass, flowers and trees in blossom.
    Meadow,
    /// Lavender turf, with spires of glowing crystal.
    Crystal,
    /// Pale stone and the ruins of a white and golden city.
    Ruins,
    /// Trees in the colours of autumn.
    Autumn,
}

#[derive(Clone, Copy, Debug)]
struct Island {
    c: DVec2,
    /// The height of its edge.
    y: f64,
    r: f64,
    depth: f64,
    kind: Isle,
    seed: u64,
    /// The colour most of its crystals are.
    gem: Colour,
    /// Where two would run into each other, the one of the higher rank
    /// isn't there.
    rank: u8,
    great: Option<Great>,
}

/// How an island's top is shaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Relief {
    /// Hills.
    Rolling,
    /// Sharp ridges and peaks.
    Peaks,
    /// Steps with steep risers, that ease into slopes here and there.
    Terraces,
    /// Meadows on top of cliffs, one over another.
    Cliffs,
}

/// What a great island has: an upside-down lake at the top of a hollow
/// under its middle, a shaft from that up through the island, and rivers
/// of aether from it, along the ceilings of caves, out to the island's
/// edge, where they pour up into the sky.
#[derive(Clone, Copy, Debug)]
struct Great {
    /// The lake's level, and the rivers' where they come out.
    lake: f64,
    mouth: f64,
    rivers: [River; 3],
}

#[derive(Clone, Copy, Debug)]
struct River {
    dir: DVec2,
    /// Half its width, and half its cave's.
    wide: f64,
    cave: f64,
    seed: u64,
}

/// How wide (from its middle) a great island's shaft is, and how far (units)
/// from the edge a river still rises.
const SHAFT: f64 = 78.0;
const POURS: f64 = 75.0;

/// A column of ground: from, up to, and which island's (in the list it
/// was asked of); and whether there's a cave over it.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub bottom: i64,
    pub top: i64,
    pub of: usize,
    pub cave: bool,
}

/// Ground that goes up or down more than this much a stud is bare.
const CLIFF: i64 = 16;

impl Sheet {
    /// Whether it's the face of a cliff, going by the ground `beside` it,
    /// `apart` units off.
    pub fn steep<'a>(&self, beside: impl IntoIterator<Item = &'a Sheet>, apart: i64) -> bool {
        let mut beside = beside.into_iter().filter(|o| o.of == self.of && !o.cave);
        beside.any(|o| (o.top - self.top).abs() * STUD > CLIFF * apart)
    }
}

/// The islands that reach into a box.
pub struct Isles(Vec<Island>);

/// The grids islands are strewn on, strongest first.
#[derive(Clone, Copy)]
enum Grid {
    Great,
    Main,
    Drift,
}

type Few = Arc<Vec<Island>>;
/// Each cell's islands before and after those that run into others are
/// taken out.
static DRAWN: [Kept<Few>; 3] = [const { Kept::new(20_000) }; 3];
static LEFT: [Kept<Few>; 3] = [const { Kept::new(20_000) }; 3];

impl Grid {
    const ALL: [Grid; 3] = [Grid::Great, Grid::Main, Grid::Drift];

    /// How big its cells are, the most one of its islands' middles is out of
    /// its cell, and the biggest it has.
    fn size(self) -> (f64, f64, f64) {
        match self {
            Grid::Great => (GREATS, 0.0, GREAT_MAX),
            Grid::Main => (ISLES, APART, ISLE_MAX),
            Grid::Drift => (DRIFTERS, APART, ISLE_MAX),
        }
    }

    /// The islands drawn for a cell.
    fn drawn(self, seed: u64, x: i64, z: i64) -> Few {
        DRAWN[self as usize].get((seed, x, z), || {
            Arc::new(match self {
                Grid::Great => Isles::great(seed, x, z).into_iter().collect(),
                Grid::Main => Isles::cell(seed, x, z),
                Grid::Drift => Isles::drift(seed, x, z),
            })
        })
    }

    /// Those of them that are there: that keep clear of all stronger ones.
    /// (Of all drawn, whether they're there or not: so it doesn't go on
    /// from cell to cell.)
    fn left(self, seed: u64, x: i64, z: i64) -> Few {
        LEFT[self as usize].get((seed, x, z), || {
            let mut out = self.drawn(seed, x, z).as_ref().clone();
            out.retain(|i| {
                let mut clear = true;
                for grid in Grid::ALL {
                    let (size, out_of, biggest) = grid.size();
                    let reach = out_of + CLEAR * (i.r + biggest);
                    cells(i.c, i.c, reach, size, |x, z| {
                        clear = clear && !grid.drawn(seed, x, z).iter().any(|j| j.ousts(i));
                    });
                }
                clear
            });
            Arc::new(out)
        })
    }

    /// Everything that's there with its middle within `reach` (and its own
    /// size, in radii, times `sizes`) of a box.
    fn all(seed: u64, (lo, hi): (DVec2, DVec2), reach: f64, sizes: f64) -> Vec<Island> {
        let mut out = Vec::new();
        for grid in Grid::ALL {
            let (size, out_of, biggest) = grid.size();
            cells(lo, hi, out_of + reach + sizes * biggest, size, |x, z| {
                let few = grid.left(seed, x, z);
                out.extend(
                    few.iter()
                        .filter(|i| i.c.distance(i.c.clamp(lo, hi)) < i.r * sizes + reach),
                );
            });
        }
        out
    }
}

/// How far apart (in the sum of their radii) islands have to be if neither's
/// over the other.
const CLEAR: f64 = 1.12;
/// And how much air there is between two if one is.
const HEADROOM: f64 = 260.0;

const KINDS: [Isle; 4] = [Isle::Meadow, Isle::Crystal, Isle::Ruins, Isle::Autumn];

impl Isles {
    pub fn near(seed: u64, x: (i64, i64), z: (i64, i64)) -> Self {
        let (lo, hi) = (
            DVec2::new(x.0 as f64, z.0 as f64),
            DVec2::new(x.1 as f64, z.1 as f64),
        );
        Self(Grid::all(seed, (lo, hi), 0.0, RAGGED))
    }

    /// The great island of a cell, if there's one.
    fn great(seed: u64, cx: i64, cz: i64) -> Option<Island> {
        // (`hash2` alone is the same for (-1, -1) as for (1, 1).)
        let h = mix(hash2(seed ^ GREAT_SALT, cx, cz).wrapping_add(cx as u64));
        if h % 5 > 2 {
            return None;
        }
        let r = pick(h, 1, 2700.0, GREAT_MAX);
        let c = (DVec2::new(cx as f64, cz as f64)
            + DVec2::new(pick(h, 2, 0.35, 0.65), pick(h, 3, 0.35, 0.65)))
            * GREATS;
        let y = (SKY_FROM as i64 * SIZE) as f64 + pick(h, 5, 3300.0, 6900.0);
        let depth = pick(h, 6, 1900.0, 2300.0);
        let first = way(h, 8);
        let rivers = std::array::from_fn(|k| {
            let s = rnd(h, 30 + k as u64);
            // A third of the way round from each other, about.
            let third = DVec2::new(-0.5, 0.866_025_403_784);
            let dir = (0..k).fold(first, |d, _| d.rotate(third));
            let wide = pick(s, 1, 85.0, 170.0);
            River {
                dir: (dir + way(s, 2) * 0.3).normalize(),
                wide,
                cave: wide * pick(s, 3, 1.7, 2.3),
                seed: s,
            }
        });
        Some(Island {
            c,
            y,
            r,
            depth,
            kind: KINDS[(rnd(h, 4) % 4) as usize],
            seed: rnd(h, 7),
            gem: gem(seed, c, h),
            rank: 0,
            great: Some(Great {
                lake: y - depth * 0.36,
                mouth: y - 72.0,
                rivers,
            }),
        })
    }

    /// An island `up` (0 to 1) the way from as low as it can be to as high.
    fn one(seed: u64, h: u64, c: DVec2, (r, depth): (f64, f64), up: f64, rank: u8) -> Island {
        let lowest = 1.4 * depth + 0.1 * r + 160.0;
        let highest = SKY_TALL - RISES * r - 700.0;
        Island {
            c,
            y: (SKY_FROM as i64 * SIZE) as f64 + lowest + (highest - lowest) * up.clamp(0.0, 1.0),
            r,
            depth,
            kind: KINDS[(rnd(h, 4) % 4) as usize],
            seed: rnd(h, 7),
            gem: gem(seed, c, h),
            rank,
            great: None,
        }
    }

    fn cell(seed: u64, cx: i64, cz: i64) -> Vec<Island> {
        let h = hash2(seed ^ ISLE_SALT, cx, cz);
        if h.is_multiple_of(5) {
            return Vec::new();
        }
        let r = pick(h, 1, 480.0, ISLE_MAX);
        let c = (DVec2::new(cx as f64, cz as f64)
            + DVec2::new(pick(h, 2, 0.25, 0.75), pick(h, 3, 0.25, 0.75)))
            * ISLES;
        // Whole parts of the sky lie higher or lower, and in each every
        // island does by itself.
        let up = 0.45
            + 0.7 * gradient2(seed ^ SKY_SALT, c.x / 9000.0, c.y / 9000.0)
            + pick(h, 5, -0.3, 0.3);
        let main = Self::one(seed, h, c, (r, r * pick(h, 6, 0.55, 1.25)), up, 1);
        let mut out = vec![main];
        main.company(rnd(h, 8), &mut out);
        out
    }

    /// The islands of a cell that drift over and under the others, at any
    /// height.
    fn drift(seed: u64, cx: i64, cz: i64) -> Vec<Island> {
        let h = mix(hash2(seed ^ DRIFT_SALT, cx, cz).wrapping_add(cx as u64));
        if h % 10 > 6 {
            return Vec::new();
        }
        let r = pick(h, 1, 240.0, 900.0);
        let c = (DVec2::new(cx as f64, cz as f64)
            + DVec2::new(pick(h, 2, 0.1, 0.9), pick(h, 3, 0.1, 0.9)))
            * DRIFTERS;
        let deep = r * pick(h, 6, 0.6, 1.5);
        let main = Self::one(seed, h, c, (r, deep), pick(h, 5, 0.0, 1.0), 2);
        let mut out = vec![main];
        main.company(rnd(h, 8), &mut out);
        out
    }

    /// The ground over and under (x, z), lowest first.
    pub fn at(&self, x: i64, z: i64) -> Vec<Sheet> {
        let p = DVec2::new(x as f64, z as f64);
        let mut out = Vec::new();
        for (of, i) in self.0.iter().enumerate() {
            i.sheets(p, |bottom, top, cave| {
                out.push(Sheet {
                    bottom,
                    top,
                    of,
                    cave,
                })
            });
        }
        out.sort_by_key(|s| s.bottom);
        out
    }

    /// The aether by (x, z), whatever's in its way: from, up to, and
    /// whether it rises free there.
    pub fn aether(&self, x: i64, z: i64) -> impl Iterator<Item = (i64, i64, bool)> {
        let p = DVec2::new(x as f64, z as f64);
        self.0.iter().filter_map(move |i| i.aether(p))
    }

    /// What the top, and the side, of ground of island `of` look like
    /// from far off.
    pub fn colours(&self, of: usize) -> (Colour, Colour) {
        let (top, _, rock) = self.0[of].kind.ground();
        (top, rock)
    }
}

/// The cells `size` big with their middles within reach of a box.
fn cells(lo: DVec2, hi: DVec2, reach: f64, size: f64, mut f: impl FnMut(i64, i64)) {
    let a = ((lo - reach) / size).floor().as_i64vec2();
    let b = ((hi + reach) / size).floor().as_i64vec2();
    for z in a.y..=b.y {
        for x in a.x..=b.x {
            f(x, z);
        }
    }
}

impl River {
    /// How far along it `v` (from the island's middle) is, and how far
    /// from the middle of it; none if that's behind it.
    fn at(&self, v: DVec2, lake: f64) -> Option<(f64, f64)> {
        let along = v.dot(self.dir);
        if along <= 0.0 {
            return None;
        }
        let bend = |a: f64| {
            let sway = 620.0 * gradient2(self.seed, a / 1150.0, 0.37)
                + 130.0 * gradient2(self.seed ^ 1, a / 330.0, 0.61);
            sway * smooth(lake * 0.7, lake * 2.2, a)
        };
        let here = bend(along);
        let slope = (bend(along + 20.0) - here) / 20.0;
        let off = (v.perp_dot(self.dir) - here).abs() / (1.0 + slope * slope).sqrt();
        Some((along, off))
    }
}

impl Isle {
    /// Its turf, what's under that, and its rock.
    fn ground(self) -> (Colour, Colour, Colour) {
        match self {
            Isle::Meadow => (colour::TURF, colour::SOIL, colour::ROCK_LIGHT),
            Isle::Crystal => (colour::LAVENDER, colour::PURPLE, colour::DARK_BLUE),
            Isle::Ruins => (colour::CREAM, colour::SANDSTONE, colour::TAN),
            Isle::Autumn => (colour::DARK_TAN, colour::REDDISH_BROWN, colour::ROCK),
        }
    }
}

/// The colour of crystal an island at `c` has: mostly what others round
/// there do.
fn gem(seed: u64, c: DVec2, h: u64) -> Colour {
    let at = (c / 8000.0).floor();
    let here = hash2(seed ^ DRIFT_SALT ^ 1, at.x as i64, at.y as i64);
    let own = rnd(h, 90);
    let from = if own % 100 < 55 { here } else { own };
    colour::CRYSTALS[(rnd(from, 91) % colour::CRYSTALS.len() as u64) as usize]
}

/// The colour that goes with a crystal's, for the few others among them.
fn companion(c: Colour) -> Colour {
    match c {
        colour::CRYSTAL_PINK => colour::CRYSTAL_AMETHYST,
        colour::CRYSTAL_AMETHYST => colour::CRYSTAL_PINK,
        colour::CRYSTAL_BLUE => colour::CRYSTAL_CLEAR,
        colour::CRYSTAL_EMERALD => colour::CRYSTAL_BLUE,
        colour::CRYSTAL_AMBER => colour::CRYSTAL_RUBY,
        colour::CRYSTAL_RUBY => colour::CRYSTAL_AMBER,
        colour::CRYSTAL_CLEAR => colour::CRYSTAL_SAPPHIRE,
        _ => colour::CRYSTAL_CLEAR,
    }
}

impl Island {
    /// The heights it keeps to, with what stands on it.
    fn span(&self) -> (i64, i64) {
        let r = self.r.min(ISLE_MAX);
        let low = self.y - 1.7 * self.depth - 0.25 * r;
        (low as i64, (self.y + RISES * r) as i64 + 460)
    }

    /// Whether `other` can't be there because of this one.
    fn ousts(&self, other: &Island) -> bool {
        if (self.rank, self.seed) >= (other.rank, other.seed) {
            return false;
        }
        let near = CLEAR * (self.r + other.r);
        // About where its rock is, and the trees on it.
        let rock = |i: &Island| {
            let r = i.r.min(ISLE_MAX);
            (i.y - 1.35 * i.depth - 0.1 * r, i.y + 0.4 * r)
        };
        let ((a, b), (c, d)) = (rock(self), rock(other));
        self.c.distance_squared(other.c) < near * near && a < d + HEADROOM && c < b + HEADROOM
    }

    /// The small islands round it, and over some a stack of them, winding
    /// up.
    fn company(&self, h: u64, out: &mut Vec<Island>) {
        let small = |h: u64, c: DVec2, y: f64, r: f64| {
            let depth = r * pick(h, 5, 0.8, 1.7);
            let base = (SKY_FROM as i64 * SIZE) as f64;
            Island {
                c,
                y: y.clamp(
                    base + 1.4 * depth + 0.1 * r + 160.0,
                    base + SKY_TALL - RISES * r - 700.0,
                ),
                r,
                depth,
                seed: rnd(h, 6),
                rank: self.rank + 2,
                ..*self
            }
        };
        for k in 0..rnd(h, 1) % 6 {
            let h = rnd(h, 20 + k);
            let r = pick(h, 1, 90.0, 320.0);
            let out_by = self.r * 1.15 + r + pick(h, 3, 40.0, 420.0);
            let y = self.y + pick(h, 4, -750.0, 850.0);
            out.push(small(h, self.c + way(h, 2) * out_by, y, r));
        }
        if rnd(h, 2) % 10 < 4 {
            let mut d = way(h, 3);
            let mut y = self.y + 0.4 * self.r;
            let turn = DVec2::new(0.62, 0.784_601_809_837);
            for k in 0..2 + rnd(h, 4) % 3 {
                let h = rnd(h, 40 + k);
                let r = self.r * pick(h, 1, 0.24, 0.42);
                y += r * 1.6 + pick(h, 2, 330.0, 620.0);
                out.push(small(h, self.c + d * self.r * pick(h, 3, 0.35, 0.95), y, r));
                y += 0.4 * r;
                d = d.rotate(turn);
            }
        }
    }

    /// The colour of its crystal by draw `h`: mostly its own, with some that
    /// goes with it; and a few islands have three.
    fn crystal(&self, h: u64) -> Colour {
        let k = rnd(h, 24) % 100;
        let second = companion(self.gem);
        if rnd(self.seed, 12).is_multiple_of(7) {
            let third = colour::CRYSTALS[(rnd(self.seed, 13) % 8) as usize];
            return [self.gem, second, third][(k % 3) as usize];
        }
        if k < 86 { self.gem } else { second }
    }

    fn relief(&self) -> Relief {
        use Relief::*;
        let k = (rnd(self.seed, 11) % 10) as usize;
        match self.kind {
            Isle::Meadow => [
                Rolling, Rolling, Rolling, Cliffs, Cliffs, Cliffs, Terraces, Terraces, Terraces,
                Peaks,
            ][k],
            Isle::Crystal => [
                Peaks, Peaks, Peaks, Peaks, Rolling, Rolling, Cliffs, Cliffs, Terraces, Terraces,
            ][k],
            Isle::Ruins => Terraces,
            Isle::Autumn => [
                Peaks, Peaks, Peaks, Rolling, Rolling, Cliffs, Cliffs, Cliffs, Terraces, Terraces,
            ][k],
        }
    }

    /// How high its ground is at `p` over its edge, `body` (0 to 1) in from
    /// that.
    fn rise(&self, p: DVec2, body: f64) -> f64 {
        // (Hills on a great one are no steeper, only more.)
        let r = self.r.min(ISLE_MAX);
        let hills = match self.kind {
            Isle::Meadow => [(520.0, 0.13), (170.0, 0.035)],
            Isle::Crystal => [(380.0, 0.16), (120.0, 0.05)],
            Isle::Ruins => [(700.0, 0.08), (200.0, 0.01)],
            Isle::Autumn => [(430.0, 0.17), (150.0, 0.04)],
        }
        .map(|(wave, share)| (wave, share * r));
        let mut rise = (fbm2(self.seed ^ 2, p.x, p.y, &hills) + 0.09 * r) * body;
        if self.great.is_some() {
            rise += 230.0 * gradient2(self.seed ^ 5, p.x / 1900.0, p.y / 1900.0) * body;
        }
        let broad = |k: u64, wave: f64| {
            let wave = wave * r;
            gradient2(self.seed ^ k, p.x / wave, p.y / wave)
        };
        rise = match self.relief() {
            Relief::Rolling => rise * 1.5,
            Relief::Peaks => {
                let ridge = (1.0 - 2.6 * broad(6, 0.75).abs()).max(0.0);
                let here = smooth(-0.25, 0.3, broad(7, 1.1)) * smooth(0.15, 0.85, body);
                rise + ridge * ridge * here * 0.6 * r
            }
            Relief::Terraces => {
                let up = (0.45 + 1.1 * broad(6, 0.95)).max(0.0) * smooth(0.0, 0.7, body);
                let step = if self.kind == Isle::Ruins { 4 } else { 6 };
                let step = (step * COURSE) as f64;
                let u = (rise + up * 0.4 * r).max(0.0) / step;
                // How much of each step is flat: all but its riser, or
                // less where there's a way up.
                let flat = 0.62 + 0.6 * gradient2(self.seed ^ 7, p.x / 210.0, p.y / 210.0);
                (u.floor() + smooth(flat.clamp(0.1, 0.9), 1.0, u.fract())) * step
            }
            Relief::Cliffs => {
                let k = broad(6, 0.95) + 0.05 * gradient2(self.seed ^ 7, p.x / 90.0, p.y / 90.0);
                let inland = smooth(0.05, 0.3, body);
                rise + (0.27 * smooth(-0.06, 0.0, k) + 0.2 * smooth(0.24, 0.3, k)) * r * inland
            }
        };
        // Eased off at the top.
        let most = RISES * r;
        let rise = if rise > 0.7 * most {
            0.7 * most + (rise - 0.7 * most) * 0.4
        } else {
            rise
        };
        rise.clamp(0.0, most)
    }

    /// How far out `p` is: 0 in the middle, 1 at the edge.
    fn out(&self, p: DVec2) -> f64 {
        let v = p - self.c;
        let far = v.length() / self.r;
        if far >= RAGGED {
            return far;
        }
        let q = v / self.r * 1.8;
        let ragged = 1.0
            + 0.34 * gradient2(self.seed, q.x, q.y)
            + 0.12
                * (ISLE_MAX / self.r).min(1.0)
                * gradient2(self.seed ^ 1, v.x / 110.0, v.y / 110.0);
        far / ragged.clamp(0.6, RAGGED)
    }

    /// The upside-down lake under it: its radius and level, if it has one.
    fn lake(&self) -> Option<(f64, f64)> {
        if let Some(g) = &self.great {
            return Some((self.r * 0.22, g.lake));
        }
        (self.r > 650.0 && self.seed & 3 != 0)
            .then_some((self.r * 0.27, self.y - self.depth * 0.72))
    }

    /// The river of a great island whose cave `p` is in or by: its level
    /// there, how far off its middle is, and it.
    fn river(&self, p: DVec2) -> Option<(f64, f64, &River)> {
        let g = self.great.as_ref()?;
        let lake = self.r * 0.22;
        let near = |river| {
            let (along, off) = River::at(river, p - self.c, lake)?;
            if off > river.cave * 1.25 || along < lake * 0.8 {
                return None;
            }
            // Level for a way, then up a rapid, and so on.
            const STEPS: f64 = 4.0;
            let u = ((along - lake) / (self.r - lake)).clamp(0.0, 1.0) * STEPS;
            let up = (u.floor() + smooth(0.74, 1.0, u.fract())) / STEPS;
            Some((g.lake + (g.mouth - g.lake) * up, off, river))
        };
        (g.rivers.iter())
            .filter_map(near)
            .min_by(|a, b| (a.1 / a.2.cave).total_cmp(&(b.1 / b.2.cave)))
    }

    /// The aether at `p`: from, up to (what's in its way aside), and
    /// whether it rises free.
    fn aether(&self, p: DVec2) -> Option<(i64, i64, bool)> {
        let far = p.distance(self.c);
        if let Some((r, level)) = self.lake()
            && far < r
        {
            let (bottom, top) = self.body(p)?;
            if self.great.is_some() && far < SHAFT {
                return Some((level as i64, top + RISE, true));
            }
            // (As high as a river leaving it cuts, too: what's in the way of
            // that is rock.)
            return Some((level as i64, bottom.max(level as i64 + 60), false));
        }
        self.great.as_ref()?;
        if far >= self.r * RAGGED {
            return None;
        }
        let (level, off, river) = self.river(p)?;
        if off >= river.wide {
            return None;
        }
        let d = self.out(p);
        if d < 1.0 {
            return Some((level as i64, level as i64 + 60, false));
        }
        (d < 1.0 + POURS / self.r).then_some((level as i64, level as i64 + RISE, true))
    }

    /// Its ground at `p`, lowest first: from, up to, and whether a cave's
    /// over it.
    fn sheets(&self, p: DVec2, mut f: impl FnMut(i64, i64, bool)) {
        let Some((mut bottom, mut top)) = self.body(p) else {
            return;
        };
        if self.great.is_none() {
            return f(bottom, top, false);
        }
        let far = p.distance(self.c);
        if far < SHAFT {
            return;
        }
        if far < SHAFT + 34.0 {
            top += 2 * COURSE;
        }
        if let Some((level, off, river)) = self.river(p) {
            // Rock hangs down either side of it, holding it in where the
            // island's too thin for a cave.
            // (Not in the lake.)
            if self.lake().is_none_or(|(r, _)| far > r) {
                bottom = bottom.min((level - 34.0) as i64);
            }
            let k = off / river.cave;
            if k < 1.0 {
                let rough = 0.8 + 0.5 * gradient2(river.seed ^ 2, p.x / 130.0, p.y / 130.0);
                let floor = level - 2.1 * river.cave * (1.0 - k * k).sqrt() * rough;
                let ceiling = if off < river.wide {
                    let t = off / river.wide;
                    level + 46.0 * (1.0 - t * t)
                } else {
                    let t = (off - river.wide) / (river.cave - river.wide);
                    level - 8.0 - river.cave * t * t
                };
                let (floor, ceiling) = (floor as i64, ceiling as i64);
                if floor < ceiling {
                    // (Slivers of it wouldn't hold.)
                    if floor > bottom + 4 * COURSE {
                        f(bottom, floor, true);
                    }
                    bottom = bottom.max(ceiling);
                }
            }
        }
        if bottom < top {
            f(bottom, top, false);
        }
    }

    /// From where to where it's ground at `p`, caves aside.
    fn body(&self, p: DVec2) -> Option<(i64, i64)> {
        let d = self.out(p);
        if d >= 1.0 {
            return None;
        }
        let body = 1.0 - d * d;
        let r = self.r.min(ISLE_MAX);
        let top = self.y + self.rise(p, body);
        let wave = if self.great.is_some() { 640.0 } else { 210.0 };
        let rough = 0.85 + 0.45 * gradient2(self.seed ^ 3, p.x / wave, p.y / wave);
        let spikes = 1.0 - 3.0 * gradient2(self.seed ^ 4, p.x / 62.0, p.y / 62.0).abs();
        let mut bottom = self.y
            - 14.0
            - self.depth * (0.55 * (1.0 - d) + 0.45 * body) * rough
            - spikes.max(0.0) * 0.16 * r * body;
        if let Some((r, level)) = self.lake() {
            let q = p.distance(self.c) / r;
            if q < 1.0 {
                bottom = level + (1.0 - q * q) * r * 0.45;
            } else {
                // Its rim, holding it in all round.
                let rim = level - 26.0 - 18.0 * (q - 1.0);
                if self.great.is_some() {
                    // At the top of a hollow that opens out downwards.
                    let k = (q - 1.0) / 0.85;
                    let hollow = bottom.max(rim - 1500.0 * k * k.sqrt());
                    bottom = hollow.min(rim + smooth(1.25, 3.2, q) * self.depth);
                } else {
                    bottom = bottom.min(rim + smooth(1.12, 1.6, q) * self.depth);
                }
            }
        }
        // No lower than the sky goes.
        let low = (SKY_FROM as i64 * SIZE + 40) as f64;
        Some((bottom.max(low) as i64, top as i64))
    }
}

/// How far down a feature's foot reaches for ground that falls away.
const DROP: i64 = 80;

/// Of the ground's `tops` at a column, the one a foot at `y` goes down to
/// (or is in already), if there's any near enough: to the plate.
fn footing(tops: impl IntoIterator<Item = i64>, y: i64) -> Option<i64> {
    tops.into_iter()
        .map(|t| (t + PLATE / 2).div_euclid(PLATE) * PLATE)
        .filter(|t| (y - DROP..y + DROP).contains(t))
        .max()
}

/// Something standing in one of the realms.
#[derive(Clone, Copy, Debug)]
pub struct Feature {
    pub what: What,
    /// The middle of its foot, on the ground.
    pub at: DVec3,
    /// How tall, and how far across from its middle.
    pub tall: f64,
    pub wide: f64,
    pub colour: Colour,
    seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Tree,
    Flower,
    Crystal,
    Pillar,
    Well,
    Fungus,
    Snag,
    Rib,
    /// An arch of rock (or crystal), worn through.
    Arch,
    /// A needle of rock.
    Needle,
}

impl Feature {
    /// Its rough shape from far off: boxes, and their colours; more of them
    /// if it's `fine`.
    pub fn boxes(&self, fine: bool) -> Vec<(DVec3, DVec3, Colour)> {
        let b = |from: f64, to: f64, wide: f64, c: Colour| {
            let side = DVec3::new(wide, 0.0, wide);
            (
                self.at - side + DVec3::Y * from,
                self.at + side + DVec3::Y * to,
                c,
            )
        };
        let (t, w) = (self.tall, self.wide);
        match self.what {
            What::Tree => {
                let tree = Tree::new(self);
                let mid = tree.lean / 4.0;
                let mut out = vec![b(0.0, t - w * 0.9, 9.0, tree.bark)];
                let mid = DVec3::new(mid.x, 0.0, mid.y);
                out[0].0 += mid;
                out[0].1 += mid;
                // Each blob: a cross of two broad boxes, and two narrower
                // and taller through its middle.
                let parts: &[[f64; 3]] = if fine {
                    &[
                        [0.95, 0.38, 0.6],
                        [0.6, 0.38, 0.95],
                        [0.68, 0.72, 0.68],
                        [0.38, 0.95, 0.38],
                    ]
                } else {
                    &[[0.8, 0.72, 0.8]]
                };
                for (at, r) in tree.blobs {
                    out.extend(parts.iter().map(|&p| {
                        let half = DVec3::from(p) * DVec3::new(r, r / SQUAT, r);
                        (at - half, at + half, self.colour)
                    }));
                }
                out
            }
            What::Crystal => {
                let cuts: &[f64] = if fine {
                    &[0.0, 0.25, 0.5, 0.72, 0.86, 1.0]
                } else {
                    &[0.0, 0.5, 1.0]
                };
                let mut out = Vec::new();
                for s in spikes(self) {
                    for c in cuts.windows(2) {
                        let (mid, r) = s.across((c[0] + c[1]) / 2.0);
                        let r = r.max(5.0) * 0.9;
                        out.push((
                            self.at + DVec3::new(mid.x - r, c[0] * s.tall, mid.y - r),
                            self.at + DVec3::new(mid.x + r, c[1] * s.tall, mid.y + r),
                            s.colour,
                        ));
                    }
                }
                out
            }
            What::Fungus => {
                let f = Fungus::new(self);
                let stems = f.stems.iter().flat_map(|s| {
                    // Two boxes a stem: up to its middle, and on.
                    let (a, m, b) = (s.at(0.0), s.at(0.5), s.at(1.0));
                    let r = DVec3::new(s.thick.0, 0.0, s.thick.0);
                    [(a, m), (m, b)]
                        .map(|(a, b)| (a.min(b) - r * 0.8, a.max(b) + r * 0.8, colour::CREAM))
                });
                let caps = f.caps.iter().map(|c| {
                    let r = c.wide * 0.85;
                    (
                        c.at + DVec3::new(-r, c.kind.rise() * c.wide * 0.1 - 8.0, -r),
                        c.at + DVec3::new(r, c.kind.rise() * c.wide * 0.8, r),
                        c.colour,
                    )
                });
                stems.chain(caps).collect()
            }
            What::Snag => vec![b(0.0, t * 0.75, w * 0.5, self.colour)],
            What::Pillar => vec![b(0.0, t, w, self.colour)],
            What::Needle => {
                let lean = self.lean();
                [0.0, 0.25, 0.5, 0.75, 1.0]
                    .windows(2)
                    .map(|k| {
                        let mid = lean * (k[0] + k[1]) / 2.0;
                        let mut b = b(
                            k[0] * t,
                            k[1] * t,
                            needle((k[0] + k[1]) / 2.0) * w,
                            self.colour,
                        );
                        b.0 += DVec3::new(mid.x, 0.0, mid.y);
                        b.1 += DVec3::new(mid.x, 0.0, mid.y);
                        b
                    })
                    .collect()
            }
            What::Arch => {
                // Its two legs, and stones from one up over to the other.
                let along = way(self.seed, 1);
                const RING: [(f64, f64); 7] = [
                    (-0.9, 0.0),
                    (-0.85, 0.35),
                    (-0.6, 0.65),
                    (0.0, 0.86),
                    (0.6, 0.65),
                    (0.85, 0.35),
                    (0.9, 0.0),
                ];
                RING.iter()
                    .map(|&(a, y)| {
                        let mid = self.at + DVec3::new(along.x * a * w, y * t, along.y * a * w);
                        let r = DVec3::new(0.2 * w + 6.0, 0.2 * t, 0.2 * w + 6.0);
                        (mid - r, mid + r, self.colour)
                    })
                    .collect()
            }
            What::Flower | What::Well | What::Rib => Vec::new(),
        }
    }

    /// How far off its foot a needle's tip is.
    fn lean(&self) -> DVec2 {
        way(self.seed, 1) * pick(self.seed, 2, 0.0, 0.22) * self.tall
    }

    fn draw(&self, c: &mut Canvas) {
        let (at, t, w, h) = (self.at, self.tall, self.wide, self.seed);
        let side = DVec3::new(w, 0.0, w);
        let flat = |p: DVec3| DVec2::new(p.x - at.x, p.z - at.z);
        match self.what {
            What::Flower => {
                let piece = match self.colour {
                    c if colour::is_crystal(c) && h >> 30 & 3 == 0 => "crystal_2x2",
                    c if colour::is_crystal(c) => "crystal_1x1",
                    // Its turf's colour: grass.
                    colour::TURF if h >> 30 & 3 == 0 => "grass_tall",
                    colour::TURF => "grass_short",
                    _ if h >> 31 & 1 == 0 => "flower_tall",
                    _ => "flower",
                };
                let corner = at.floor().as_i64vec3() - I64Vec3::new(STUD / 2, 0, STUD / 2);
                let colour = if self.colour == colour::TURF {
                    colour::GREEN
                } else {
                    self.colour
                };
                c.loose.push((piece, corner, colour));
            }
            What::Tree => {
                // A trunk that leans as it goes up, and a crown of a few
                // blobs.
                let Tree { lean, bark, blobs } = Tree::new(self);
                let trunk = t - w * 0.9;
                let lo = at - DVec3::new(FEATURE_REACH as f64, 8.0, FEATURE_REACH as f64);
                let hi = at + DVec3::new(FEATURE_REACH as f64, trunk, FEATURE_REACH as f64);
                c.draw(lo, hi, |p| {
                    let k = ((p.y - at.y) / t).max(0.0);
                    let r = 11.0 - 4.0 * k + 9.0 * (1.0 - k * 7.0).max(0.0);
                    (flat(p) - lean * k * k).length().lt(&r).then_some(bark)
                });
                let crown = at + DVec3::new(lean.x, t - w * 0.75, lean.y);
                let reach = DVec3::splat(w * 1.4);
                c.draw(crown - reach, crown + reach, |p| {
                    let inside = blobs.iter().any(|&(b, r)| {
                        let v = (p - b) * DVec3::new(1.0, SQUAT, 1.0);
                        v.length_squared() < r * r
                    });
                    inside.then_some(self.colour)
                });
            }
            What::Crystal => {
                for s in spikes(self) {
                    let (a, b) = (s.foot, s.foot + s.lean);
                    let r = DVec2::splat(s.thick * 1.6);
                    let (lo, hi) = (a.min(b) - r, a.max(b) + r);
                    c.draw(
                        at + DVec3::new(lo.x, -12.0, lo.y),
                        at + DVec3::new(hi.x, s.tall, hi.y),
                        |p| {
                            let (mid, r) = s.across(((p.y - at.y) / s.tall).clamp(0.0, 1.0));
                            let v = flat(p) - mid;
                            // Six-sided.
                            let (x, y) = (v.dot(s.turn).abs(), v.perp_dot(s.turn).abs());
                            (x.max(x * 0.5 + y * 0.866) < r).then_some(s.colour)
                        },
                    );
                }
            }
            What::Pillar => {
                // Standing whole, with a golden capital, or broken off.
                let broken = h % 3 == 0;
                let reach = side + 10.0;
                c.draw(at - reach.with_y(8.0), at + reach.with_y(t), |p| {
                    let v = flat(p).abs();
                    let y = p.y - at.y;
                    let cap = !broken && y > t - 16.0;
                    let foot = y < 12.0;
                    if cap || foot {
                        return (v.max_element() < w + 5.0).then_some(if cap {
                            colour::GOLD
                        } else {
                            colour::LIGHT_GREY
                        });
                    }
                    let jag = if broken {
                        ((v.x * 3.0 + v.y * 5.0) % 24.0) - 4.0
                    } else {
                        0.0
                    };
                    (v.length() < w && y < t - jag).then_some(colour::WHITE)
                });
            }
            What::Well => {
                // A kerb round a pool the aether wells up out of.
                let r = w + 14.0;
                let reach = DVec3::new(r, 0.0, r);
                let rim = if self.colour == colour::CREAM {
                    colour::GOLD
                } else {
                    colour::WHITE
                };
                c.draw(
                    at - reach - DVec3::Y * 40.0,
                    at + reach + DVec3::Y * 12.0,
                    |p| {
                        let d = flat(p).length();
                        (d < r && (p.y < at.y - 4.0 || d >= w)).then_some(rim)
                    },
                );
                let n = (w / STUD as f64).ceil() as i64 + 1;
                let (sx, sz) = (
                    (at.x / STUD as f64).floor() as i64,
                    (at.z / STUD as f64).floor() as i64,
                );
                for z in sz - n..=sz + n {
                    for x in sx - n..=sx + n {
                        let mid = DVec2::new((x * STUD) as f64 + 5.0, (z * STUD) as f64 + 5.0);
                        let d = mid.distance(DVec2::new(at.x, at.z));
                        if d < w {
                            let y = at.y as i64 - PLATE;
                            c.pour(x, z, y, y + RISE, Fluid::Aether);
                        }
                    }
                }
            }
            What::Fungus => {
                let f = Fungus::new(self);
                f.stems.iter().for_each(|s| s.draw(c));
                // (No cap stands on the ground.)
                c.foot = None;
                f.caps.iter().for_each(|cap| cap.draw(c, h));
            }
            What::Snag => {
                // A burnt tree: a trunk and a few bare limbs.
                let limb = |c: &mut Canvas, a: DVec3, b: DVec3, r: f64| {
                    let grow = DVec3::splat(r + 5.0);
                    c.draw(a.min(b) - grow, a.max(b) + grow, |p| {
                        let ab = b - a;
                        let k = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                        let r = r * (1.0 - 0.6 * k);
                        ((a + ab * k - p).length() < r).then_some(self.colour)
                    });
                };
                let tip = at + DVec3::new(way(h, 1).x * w * 0.3, t, way(h, 1).y * w * 0.3);
                limb(c, at - DVec3::Y * 6.0, tip, 13.0);
                for k in 0..3 + h % 3 {
                    let from = at.lerp(tip, pick(h, 20 + k, 0.35, 0.85));
                    let d = way(h, 30 + k) * pick(h, 40 + k, 0.5, 1.0) * w;
                    limb(c, from, from + DVec3::new(d.x, d.length() * 0.8, d.y), 8.0);
                }
            }
            What::Needle => {
                let lean = self.lean();
                let reach = side * 1.4 + DVec3::new(lean.x.abs(), 0.0, lean.y.abs());
                c.draw(
                    at - reach - DVec3::Y * 40.0,
                    at + reach + DVec3::Y * t,
                    |p| {
                        let k = ((p.y - at.y) / t).max(0.0);
                        let rough =
                            1.0 + 0.45 * gradient2(h, (p.x + p.y) / 42.0, (p.z - p.y) / 42.0);
                        ((flat(p) - lean * k).length() < needle(k) * w * rough)
                            .then_some(self.colour)
                    },
                );
            }
            What::Arch => {
                let along = way(h, 1);
                let thick = pick(h, 3, 0.2, 0.32);
                let reach = side * 1.15;
                c.draw(
                    at - reach - DVec3::Y * 60.0,
                    at + reach + DVec3::Y * t,
                    |p| {
                        let v = flat(p);
                        let (a, b) = (v.dot(along) / w, v.perp_dot(along) / w);
                        let y = ((p.y - at.y) / t).max(0.0);
                        let worn = 0.09 * gradient2(h, (p.x + p.y) / 48.0, (p.z - p.y) / 48.0);
                        let ring = (a * a + y * y).sqrt() + worn;
                        // Thinnest at the top, and spreading at its feet.
                        let hole = 0.62 + 0.14 * y;
                        (ring < 0.98 && ring > hole && b.abs() + worn < thick * (1.0 - 0.45 * y))
                            .then_some(self.colour)
                    },
                );
            }
            What::Rib => {
                // Ribs of something huge, in pairs along its spine.
                let along = way(h, 1);
                let across = along.perp();
                for k in 0..7 {
                    let s = (k as f64 - 3.0) * 34.0;
                    let size = 1.0 - (k as f64 - 3.0).abs() * 0.12;
                    let mid = at + DVec3::new(along.x * s, 0.0, along.y * s);
                    let reach = DVec3::new(w, 0.0, w) * 1.1;
                    c.draw(
                        mid - reach - DVec3::Y * 20.0,
                        mid + reach + DVec3::Y * t,
                        |p| {
                            let v = DVec2::new(p.x - mid.x, p.z - mid.z);
                            let (a, b) = (v.dot(along), v.dot(across));
                            let q = DVec2::new(b / (w * size), (p.y - at.y) / (t * size));
                            let ring = q.length();
                            (a.abs() < 6.5
                                && ring < 1.0
                                && ring > 0.84
                                && q.y > -0.1
                                && b.abs() > 9.0)
                                .then_some(colour::CREAM)
                        },
                    );
                }
            }
        }
    }
}

/// How thick a needle of rock is `k` of the way up, of its foot.
fn needle(k: f64) -> f64 {
    (1.0 - k) * (1.0 - 0.45 * k) * (1.0 - 0.3 * smooth(0.0, 0.25, k)) + 0.1
}

/// How a fungus's caps are shaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CapKind {
    Dome,
    /// Wide and flat.
    Parasol,
    /// Tall and pointed.
    Bell,
    /// Turned up, its rim the highest.
    Funnel,
}

impl CapKind {
    /// How high it goes over the top of its stem, in its radius.
    fn rise(self) -> f64 {
        match self {
            CapKind::Dome => 0.42,
            CapKind::Parasol => 0.18,
            CapKind::Bell => 0.8,
            CapKind::Funnel => 0.4,
        }
    }
}

struct Cap {
    kind: CapKind,
    /// The top of its stem.
    at: DVec3,
    wide: f64,
    colour: Colour,
}

impl Cap {
    /// Hollow under, with glowing spots by `seed`.
    fn draw(&self, c: &mut Canvas, seed: u64) {
        let w = self.wide;
        let rise = self.kind.rise() * w;
        let reach = DVec3::new(w, 0.0, w);
        let (lo, hi) = (
            self.at - reach - DVec3::Y * (w * 0.4 + 12.0),
            self.at + reach + DVec3::Y * (rise + 24.0),
        );
        c.draw(lo, hi, |p| {
            let v = p - self.at;
            let d = DVec2::new(v.x, v.z).length() / w;
            let over = 1.0 - d * d;
            if over <= 0.0 {
                return None;
            }
            // From where to where it's cap here, and how much of that is
            // its underside (never spotted).
            let (lo, hi, under) = match self.kind {
                CapKind::Dome => {
                    let lip = if d > 0.8 { w * 0.1 } else { 0.0 };
                    let lo = over * rise - 2.0 - w * 0.12 - lip;
                    (lo - w * 0.1, over * rise + 8.0, w * 0.1)
                }
                CapKind::Parasol => {
                    let lo = over * rise - 2.0 - w * 0.06;
                    (lo - 4.0, over * rise + 8.0, 4.0)
                }
                CapKind::Bell => {
                    let top = (1.0 - d) * (1.0 + 0.6 * d) * rise + 8.0;
                    (top - 14.0 - w * 0.3, top, w * 0.12)
                }
                CapKind::Funnel => {
                    let top = d * d * rise + 8.0;
                    (top - 10.0 - w * 0.1, top, 4.0)
                }
            };
            let spot = gradient2(seed, p.x / 26.0, p.z / 26.0) > 0.36;
            (v.y > lo && v.y < hi).then_some(if spot && v.y > lo + under {
                colour::FLAME
            } else {
                self.colour
            })
        });
    }
}

/// A stem: a curve from its foot to its tip by way of a point it bends
/// towards, and how thick it is at either end.
struct Stem {
    foot: DVec3,
    bend: DVec3,
    tip: DVec3,
    thick: (f64, f64),
}

impl Stem {
    fn at(&self, k: f64) -> DVec3 {
        self.foot
            .lerp(self.bend, k)
            .lerp(self.bend.lerp(self.tip, k), k)
    }

    fn draw(&self, c: &mut Canvas) {
        const PARTS: usize = 6;
        let k = |i: usize| i as f64 / PARTS as f64;
        let thick = |k: f64| self.thick.0 + (self.thick.1 - self.thick.0) * k;
        for i in 0..PARTS {
            let (a, b) = (self.at(k(i)), self.at(k(i + 1)));
            let (ra, rb) = (thick(k(i)), thick(k(i + 1)));
            let grow = DVec3::splat(ra.max(rb));
            let ab = b - a;
            c.draw(a.min(b) - grow, a.max(b) + grow, |p| {
                let k = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                ((a + ab * k - p).length() < ra + (rb - ra) * k).then_some(colour::CREAM)
            });
        }
    }
}

/// A giant fungus: a stem, others growing out of it on a slant (and now
/// and then more out of those), little ones round its foot, and a cap on
/// each.
struct Fungus {
    stems: Vec<Stem>,
    caps: Vec<Cap>,
}

impl Fungus {
    fn new(f: &Feature) -> Self {
        let (at, t, w, h) = (f.at, f.tall, f.wide, f.seed);
        let kind = match rnd(h, 60) % 10 {
            0..=4 => CapKind::Dome,
            5..=6 => CapKind::Parasol,
            7..=8 => CapKind::Bell,
            _ => CapKind::Funnel,
        };
        // (No taller, cap and all, than a feature may be.)
        let t = t.min(FEATURE_TALL as f64 - 30.0 - kind.rise() * w);
        let lean = way(h, 1) * pick(h, 2, 0.0, 0.22) * t;
        let r = 9.0 + w * 0.09;
        let main = Stem {
            foot: at - DVec3::Y * 8.0,
            bend: at + DVec3::Y * t * 0.5,
            tip: at + DVec3::new(lean.x, t, lean.y),
            thick: (r + 4.0, r),
        };
        let mut out = Self {
            caps: vec![Cap {
                kind,
                at: main.tip,
                wide: w,
                colour: f.colour,
            }],
            stems: vec![main],
        };
        // Where a flared foot meets the ground.
        out.stems.push(Stem {
            foot: at - DVec3::Y * 8.0,
            bend: at + DVec3::Y * 6.0,
            tip: at + DVec3::Y * t * 0.2,
            thick: (r + 10.0, r),
        });
        // Under the rim of the cap over them.
        let under = at.y + t
            - if kind == CapKind::Funnel {
                0.0
            } else {
                w * 0.3
            };
        let branches = [0, 1, 1, 2, 2, 3, 4][(rnd(h, 61) % 7) as usize];
        for k in 0..branches {
            let h = rnd(h, 70 + k);
            let from = out.stems[0].at(pick(h, 1, 0.12, 0.6));
            if let Some((tip, wide)) = out.branch(h, at, from, r * 0.75, w, under) {
                // Another out of its side.
                if rnd(h, 2) % 5 < 2 {
                    let from = out.stems.last().unwrap().at(pick(h, 3, 0.35, 0.65));
                    out.branch(rnd(h, 4), at, from, r * 0.6, wide, tip.y - wide * 0.3);
                }
            }
        }
        // Little ones round its foot.
        for k in 0..rnd(h, 62) % 4 {
            let h = rnd(h, 80 + k);
            let d = way(h, 1) * (r + pick(h, 2, 22.0, 60.0));
            let foot = at + DVec3::new(d.x, -24.0, d.y);
            let tall = pick(h, 3, 20.0, 56.0);
            let tip = at + DVec3::new(d.x * 1.15, tall, d.y * 1.15);
            out.stems.push(Stem {
                foot,
                bend: foot.lerp(tip, 0.5),
                tip,
                thick: (8.0, 7.5),
            });
            out.caps.push(Cap {
                kind,
                at: tip,
                wide: pick(h, 4, 16.0, 28.0),
                colour: f.colour,
            });
        }
        out
    }

    /// Grow a stem out of another at `from`, on a slant and then up, with
    /// a cap a share of `wide` across, its top no higher than `under`, on a
    /// fungus standing at `at`. Its tip and cap's size; none if there's no
    /// room for it.
    fn branch(
        &mut self,
        h: u64,
        at: DVec3,
        from: DVec3,
        thick: f64,
        wide: f64,
        under: f64,
    ) -> Option<(DVec3, f64)> {
        let main = &self.caps[0];
        let kind = main.kind;
        let w = (wide * pick(h, 10, 0.3, 0.62)).max(20.0);
        let highest = under - kind.rise() * w - 16.0;
        let rise = pick(h, 11, 0.7, 1.5) * (w + 30.0);
        let y = (from.y + rise).min(highest);
        if y < from.y + 24.0 {
            return None;
        }
        // Out past the stem it's on, no further than a feature reaches.
        let d = way(h, 12);
        let away = w * 0.8 + thick + pick(h, 13, 6.0, 60.0);
        let most = FEATURE_REACH as f64 - 4.0 - w;
        let tip = DVec2::new(from.x - at.x, from.z - at.z) + d * away;
        if tip.length() > most {
            return None;
        }
        let tip = DVec3::new(at.x + tip.x, y, at.z + tip.y);
        let up = tip.y - from.y;
        // Now and then of another colour.
        let colour = match rnd(h, 14) % 6 {
            0 => colour::PURPLE,
            1 => colour::ORANGE,
            _ => main.colour,
        };
        self.stems.push(Stem {
            foot: from,
            bend: DVec3::new(
                from.x + (tip.x - from.x) * 0.85,
                from.y + up * 0.4,
                from.z + (tip.z - from.z) * 0.85,
            ),
            tip,
            thick: (thick.max(8.0), (thick * 0.8).max(7.5)),
        });
        self.caps.push(Cap {
            kind,
            at: tip,
            wide: w,
            colour,
        });
        Some((tip, w))
    }
}

/// How much flatter than round a tree's blobs are.
const SQUAT: f64 = 1.45;

/// An island's tree: which way its trunk has bent by the top, and the blobs
/// (middle, radius) of its crown.
struct Tree {
    lean: DVec2,
    bark: Colour,
    blobs: [(DVec3, f64); 5],
}

impl Tree {
    fn new(f: &Feature) -> Self {
        let (t, w, h) = (f.tall, f.wide, f.seed);
        let lean = way(h, 1) * pick(h, 2, 0.0, 0.18) * t;
        let crown = f.at + DVec3::new(lean.x, t - w * 0.75, lean.y);
        let blobs = std::array::from_fn(|k| {
            let k = k as u64;
            let d = way(h, 10 + k) * w * if k == 0 { 0.0 } else { 0.55 };
            let y = pick(h, 20 + k, -0.25, 0.35) * w;
            (
                crown + DVec3::new(d.x, y, d.y),
                w * pick(h, 30 + k, 0.5, 0.72),
            )
        });
        let bark = if f.colour == colour::LEAF_PINK || f.colour == colour::LEAF_WHITE {
            colour::BIRCH
        } else {
            colour::BARK_DARK
        };
        Self { lean, bark, blobs }
    }
}

/// One crystal of a cluster: six-sided, widening a little up to its
/// shoulder, and from there to a point that's off to one side.
struct Spike {
    /// From the middle of the cluster's foot.
    foot: DVec2,
    lean: DVec2,
    tall: f64,
    thick: f64,
    /// The way one of its sides faces, and how far off its point is.
    turn: DVec2,
    tip: DVec2,
    colour: Colour,
}

impl Spike {
    /// Its middle, and how far that is from its sides, `u` of the way up.
    fn across(&self, u: f64) -> (DVec2, f64) {
        const SHOULDER: f64 = 0.72;
        let mid = self.foot + self.lean * u;
        if u < SHOULDER {
            (mid, self.thick * (0.8 + 0.2 * u / SHOULDER))
        } else {
            let k = (u - SHOULDER) / (1.0 - SHOULDER);
            (mid + self.tip * k, self.thick * (1.0 - k))
        }
    }
}

/// The crystals of a cluster: bursting out from one place, one great spire
/// with little ones round it, a row like a comb, or two crossed.
fn spikes(f: &Feature) -> Vec<Spike> {
    let (t, w, h) = (f.tall, f.wide, f.seed);
    let other = companion(f.colour);
    // Some have a few of another colour among them.
    let mixed = rnd(h, 40).is_multiple_of(6);
    let along = way(h, 41);
    let form = rnd(h, 42) % 100;
    let n = 4 + rnd(h, 43) % 4;
    (0..n)
        .map(|k| {
            let s = rnd(h, 50 + k);
            let d = way(s, 2);
            let small = pick(s, 1, 0.25, 0.7);
            // Where, leaning how (of its height), how tall and how thick.
            let (foot, lean, tall, thick) = match (form, k) {
                (0..=44, 0) => (DVec2::ZERO, d * pick(s, 4, 0.02, 0.2), 1.0, 0.45),
                (0..=44, _) => (
                    d * w * pick(s, 3, 0.35, 0.7),
                    d * pick(s, 4, 0.25, 0.75),
                    small,
                    pick(s, 5, 0.24, 0.42),
                ),
                (45..=69, 0) => (DVec2::ZERO, d * 0.05, 1.25, 0.6),
                (45..=69, _) => (
                    d * w * pick(s, 3, 0.65, 1.0),
                    d * pick(s, 4, 0.1, 0.5),
                    small * 0.5,
                    pick(s, 5, 0.2, 0.34),
                ),
                (70..=87, _) => {
                    let off = k as f64 - (n - 1) as f64 / 2.0;
                    let fall = 1.0 - 0.7 * off.abs() / n as f64 * 2.0;
                    (
                        along * off * w * 0.6 + d * w * 0.12,
                        along * off * 0.12 + d * 0.06,
                        fall * pick(s, 1, 0.75, 1.0),
                        pick(s, 5, 0.3, 0.42),
                    )
                }
                (_, 0 | 1) => {
                    let side = along * if k == 0 { 1.0 } else { -1.0 };
                    let up = if k == 0 { 1.0 } else { pick(s, 1, 0.7, 0.95) };
                    (side * w * 0.3, side * pick(s, 4, 0.3, 0.5), up, 0.42)
                }
                _ => (
                    d * w * pick(s, 3, 0.4, 0.9),
                    d * pick(s, 4, 0.1, 0.4),
                    small * 0.6,
                    pick(s, 5, 0.2, 0.32),
                ),
            };
            let (tall, thick) = ((tall * t).max(24.0), (thick * w).max(8.0));
            let most = FEATURE_REACH as f64 - 10.0 - foot.length() - 2.0 * thick;
            Spike {
                foot,
                lean: (lean * tall).clamp_length_max(most),
                tall,
                thick,
                turn: way(s, 6),
                tip: way(s, 7) * thick * 0.5,
                colour: if mixed && k % 3 == 1 { other } else { f.colour },
            }
        })
        .collect()
}

/// Everything that stands on the islands within a box (or reaches in).
pub fn sky_features(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Feature)) {
    const GRID: i64 = 110;
    let reach = FEATURE_REACH;
    let isles = Isles::near(seed, (x.0 - reach, x.1 + reach), (z.0 - reach, z.1 + reach));
    if isles.0.is_empty() {
        return;
    }
    // (Nothing stands in the way onto a bridge.)
    let bridges = bridges(
        seed,
        (x.0 - 2 * reach, x.1 + 2 * reach),
        (z.0 - 2 * reach, z.1 + 2 * reach),
    );
    let mut f = |feature: Feature| {
        if !bridges.iter().any(|b| b.blocked_by(&feature)) {
            f(feature);
        }
    };
    for gz in (z.0 - reach).div_euclid(GRID)..=(z.1 + reach).div_euclid(GRID) {
        for gx in (x.0 - reach).div_euclid(GRID)..=(x.1 + reach).div_euclid(GRID) {
            let h = hash2(seed ^ SKY_SALT, gx, gz);
            let stud = |g: i64, k: u64| {
                let v = g * GRID + (rnd(h, k) % GRID as u64) as i64;
                v.div_euclid(STUD) * STUD + STUD / 2
            };
            let (px, pz) = (stud(gx, 1), stud(gz, 2));
            for s in isles.at(px, pz) {
                let i = &isles.0[s.of];
                // (By the island's own seed: its place in the list depends
                // on the area asked about.)
                let h = rnd(h, i.seed);
                let edge = i.out(DVec2::new(px as f64, pz as f64));
                if edge > 0.93 {
                    continue;
                }
                let foot = (s.top + PLATE / 2).div_euclid(PLATE) * PLATE;
                let at = DVec3::new(px as f64, foot as f64, pz as f64);
                let one = |what, tall, wide, colour| Feature {
                    what,
                    at,
                    tall,
                    wide,
                    colour,
                    seed: h,
                };
                let flower = [
                    colour::YELLOW,
                    colour::WHITE,
                    colour::MAGENTA,
                    colour::MEDIUM_BLUE,
                ][((h >> 20) % 4) as usize];
                let roll = h % 100;
                if s.cave {
                    // Only small ones, on the floors of caves.
                    if roll < 30 {
                        f(one(What::Flower, 8.0, 5.0, i.crystal(h)));
                    }
                    continue;
                }
                // Arches and needles of its rock, or of crystal.
                if (97..=98).contains(&roll) && edge < 0.8 && i.r > 280.0 {
                    let c = if i.kind == Isle::Crystal && h >> 24 & 1 == 0 {
                        i.crystal(h)
                    } else {
                        i.kind.ground().2
                    };
                    let size = pick(h, 9, 0.0, 1.0);
                    f(if roll == 97 {
                        let w = 70.0 + 85.0 * size;
                        one(What::Arch, w * pick(h, 10, 0.9, 1.6), w, c)
                    } else {
                        one(
                            What::Needle,
                            110.0 + 260.0 * size * size,
                            24.0 + 40.0 * size,
                            c,
                        )
                    });
                    continue;
                }
                if roll == 99 && edge < 0.75 && i.r > 300.0 {
                    f(one(
                        What::Well,
                        RISE as f64,
                        if i.great.is_some() {
                            pick(h, 9, 22.0, 56.0)
                        } else {
                            pick(h, 9, 14.0, 26.0)
                        },
                        i.kind.ground().0,
                    ));
                    continue;
                }
                match i.kind {
                    Isle::Meadow => match roll {
                        0..=17 => {
                            let c = [
                                colour::LEAF_PINK,
                                colour::LEAF_PINK,
                                colour::LEAF_WHITE,
                                colour::LEAF_LIGHT,
                            ];
                            let w = pick(h, 9, 45.0, 95.0);
                            let c = c[((h >> 24) % 4) as usize];
                            f(one(What::Tree, w * 1.5 + pick(h, 10, 60.0, 130.0), w, c));
                        }
                        18..=45 => f(one(What::Flower, 8.0, 5.0, flower)),
                        46..=98 => f(one(What::Flower, 8.0, 5.0, colour::TURF)),
                        _ => {}
                    },
                    Isle::Autumn => match roll {
                        0..=27 => {
                            let c = [
                                colour::LEAF_ORANGE,
                                colour::LEAF_RED,
                                colour::LEAF_YELLOW,
                                colour::LEAF_CORAL,
                            ];
                            let w = pick(h, 9, 45.0, 90.0);
                            let c = c[((h >> 24) % 4) as usize];
                            f(one(What::Tree, w * 1.5 + pick(h, 10, 80.0, 170.0), w, c));
                        }
                        28..=36 => f(one(What::Flower, 8.0, 5.0, colour::RED)),
                        _ => {}
                    },
                    Isle::Crystal => match roll {
                        0..=11 => {
                            let c = i.crystal(h);
                            let tall = pick(h, 9, 0.0, 1.0);
                            f(one(
                                What::Crystal,
                                60.0 + 260.0 * tall * tall,
                                22.0 + 34.0 * tall,
                                c,
                            ));
                        }
                        12..=44 => {
                            f(one(What::Flower, 8.0, 5.0, i.crystal(h)));
                        }
                        _ => {}
                    },
                    Isle::Ruins => match roll {
                        0..=11 => f(one(
                            What::Pillar,
                            pick(h, 9, 70.0, 230.0),
                            pick(h, 10, 11.0, 18.0),
                            colour::WHITE,
                        )),
                        12..=15 => {
                            let w = pick(h, 9, 40.0, 60.0);
                            f(one(What::Tree, w * 1.4 + 70.0, w, colour::LEAF_PALE));
                        }
                        16..=24 => f(one(What::Flower, 8.0, 5.0, colour::WHITE)),
                        _ => {}
                    },
                }
            }
        }
    }
}

fn sky(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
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

/// The longest gap one spans, and the longest stone does.
const SPAN: f64 = 1700.0;
const ARCHED: f64 = 800.0;
/// Half how wide a rope bridge's deck is, and how far apart its posts are.
const DECK: f64 = 25.0;
const POSTS: f64 = 60.0;

/// A way from one island to another.
#[derive(Clone, Copy, Debug)]
pub struct Bridge {
    /// Its ends: on the ground, a little in from the islands' edges.
    a: DVec3,
    b: DVec3,
    kind: Way,
    /// What's on top of it, and what it's made of.
    top: [Colour; 2],
    rock: [Colour; 2],
    seed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Planks hung from ropes.
    Rope,
    /// An arch of rock or crystal that grew there.
    Arch,
}

type Bridges = Arc<Vec<Bridge>>;
/// The bridges of each cell's islands, before and after those that run into
/// others are taken out.
static PLANNED: [Kept<Bridges>; 3] = [const { Kept::new(20_000) }; 3];
static BRIDGES: [Kept<Bridges>; 3] = [const { Kept::new(20_000) }; 3];

/// Every bridge that reaches into an area.
pub fn bridges(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Bridge> {
    let lo = DVec2::new(x.0 as f64, z.0 as f64);
    let hi = DVec2::new(x.1 as f64, z.1 as f64);
    bridges_by((lo, hi), |grid, x, z| {
        BRIDGES[grid as usize].get((seed, x, z), || {
            let mut out = planned(seed, grid, x, z).as_ref().clone();
            out.retain(|b| {
                let (lo, hi) = (b.a.xz().min(b.b.xz()), b.a.xz().max(b.b.xz()));
                let near = bridges_by((lo, hi), |grid, x, z| planned(seed, grid, x, z));
                !near.iter().any(|o| o.seed < b.seed && o.meets(b))
            });
            Arc::new(out)
        })
    })
}

/// The bridges from a cell's islands to others, whatever other bridges
/// there are.
fn planned(seed: u64, grid: Grid, x: i64, z: i64) -> Bridges {
    PLANNED[grid as usize].get((seed, x, z), || {
        let from = grid.left(seed, x, z);
        Arc::new(from.iter().flat_map(|i| i.bridges(seed)).collect())
    })
}

/// Those that reach into a box, of what `of` says each cell has.
fn bridges_by((lo, hi): (DVec2, DVec2), of: impl Fn(Grid, i64, i64) -> Bridges) -> Vec<Bridge> {
    let mut out = Vec::new();
    for grid in Grid::ALL {
        let (size, out_of, biggest) = grid.size();
        cells(lo, hi, out_of + RAGGED * biggest + SPAN, size, |x, z| {
            out.extend(of(grid, x, z).iter().filter(|b| {
                let (a, b) = (b.a.xz(), b.b.xz());
                let r = 2.0 * DECK + 20.0;
                (a.min(b) - r).cmplt(hi).all() && (a.max(b) + r).cmpgt(lo).all()
            }));
        });
    }
    out
}

impl Island {
    /// Those it might have a bridge to, nearest first (by about how wide
    /// the gap is).
    fn neighbours(&self, seed: u64) -> Vec<(f64, Island)> {
        let mut out: Vec<(f64, Island)> = Grid::all(seed, (self.c, self.c), self.r + SPAN, 1.0)
            .into_iter()
            .filter(|j| j.seed != self.seed)
            .map(|j| (self.c.distance(j.c) - self.r - j.r, j))
            .filter(|(gap, j)| *gap > 0.0 && (j.y - self.y).abs() < 0.5 * (gap + 300.0))
            .collect();
        out.sort_by(|a, b| {
            (a.0, a.1.seed)
                .partial_cmp(&(b.0, b.1.seed))
                .expect("numbers")
        });
        out
    }

    /// The bridges to neighbours that aren't theirs to find: each of the
    /// two is among the other's nearest.
    fn bridges(&self, seed: u64) -> Vec<Bridge> {
        let most = |i: &Island| if i.great.is_some() { 8 } else { 3 };
        let (mine, me) = (self.neighbours(seed), self);
        mine.iter()
            .take(most(me))
            .filter(|(_, j)| me.seed < j.seed)
            .filter(|(_, j)| {
                let theirs = j.neighbours(seed);
                theirs.iter().take(most(j)).any(|(_, i)| i.seed == me.seed)
            })
            .filter_map(|(_, j)| Bridge::between(seed, me, j))
            .collect()
    }

    /// Where a bridge off towards `to` would start: some way in from its
    /// edge, on open ground.
    fn landing(&self, to: DVec2) -> Option<DVec3> {
        const STEP: f64 = 10.0;
        let d = (to - self.c).normalize();
        let mut t = self.r * RAGGED;
        while t > 0.0 && self.out(self.c + d * t) >= 1.0 {
            t -= STEP;
        }
        let p = self.c + d * (t - 35.0);
        let mut top = None;
        self.sheets(p, |_, y, _| top = Some(y));
        let wet = [0.0, 60.0]
            .iter()
            .any(|&k| self.aether(p + d * k).is_some());
        if wet || t < 60.0 {
            return None;
        }
        let y = (top? + PLATE / 2).div_euclid(PLATE) * PLATE;
        Some(DVec3::new(p.x, y as f64, p.y))
    }
}

impl Bridge {
    fn between(seed: u64, i: &Island, j: &Island) -> Option<Self> {
        let h = mix(i.seed ^ j.seed.rotate_left(17));
        let (a, b) = (i.landing(j.c)?, j.landing(i.c)?);
        let gap = a.xz().distance(b.xz());
        if !(130.0..SPAN).contains(&gap) || (a.y - b.y).abs() > 0.4 * gap {
            return None;
        }
        let kind = if gap < ARCHED && h % 100 < 60 {
            Way::Arch
        } else {
            Way::Rope
        };
        let rock = |i: &Island| match i.kind {
            Isle::Crystal => i.gem,
            k => k.ground().2,
        };
        let out = Self {
            a,
            b,
            kind,
            top: [i, j].map(|i| {
                if i.kind == Isle::Crystal {
                    i.gem
                } else {
                    i.kind.ground().0
                }
            }),
            rock: [i, j].map(rock),
            seed: h,
        };
        // Nothing in its way, over it or under.
        let (lo, hi) = (a.xz().min(b.xz()), a.xz().max(b.xz()));
        let near = Grid::all(seed, (lo, hi), DECK, RAGGED);
        let n = (gap / 30.0).ceil();
        let clear = (0..=n as i64).all(|k| {
            let u = k as f64 / n;
            let (p, y) = (a.xz().lerp(b.xz(), u), out.deck(u));
            let side = (b - a).xz().normalize().perp() * DECK;
            near.iter().all(|i| {
                [-side, side].iter().all(|&s| {
                    // (Near its ends it's on the ground.)
                    let off = 12.0 + 26.0 * smooth(90.0, 0.0, u.min(1.0 - u) * gap);
                    i.body(p + s)
                        .is_none_or(|(lo, hi)| (hi as f64) < y + off || lo as f64 > y + 110.0)
                })
            })
        });
        clear.then_some(out)
    }

    /// How high its deck is `u` of the way along.
    fn deck(&self, u: f64) -> f64 {
        let gap = self.a.xz().distance(self.b.xz());
        let bow = match self.kind {
            Way::Rope => -0.075,
            Way::Arch => 0.07,
        };
        self.a.y + (self.b.y - self.a.y) * u + 4.0 * bow * gap * u * (1.0 - u)
    }

    /// Whether the two run into each other somewhere.
    fn meets(&self, other: &Bridge) -> bool {
        let points = |b: &Bridge| -> Vec<DVec3> {
            let n = (b.a.xz().distance(b.b.xz()) / 40.0).ceil();
            (0..=n as i64)
                .map(|k| {
                    let u = k as f64 / n;
                    b.a.lerp(b.b, u).with_y(b.deck(u))
                })
                .collect()
        };
        let theirs = points(other);
        points(self).iter().any(|p| {
            theirs
                .iter()
                .any(|q| p.xz().distance_squared(q.xz()) < 90.0 * 90.0 && (p.y - q.y).abs() < 100.0)
        })
    }

    /// The lowest and highest it goes.
    fn heights(&self) -> (i64, i64) {
        let gap = self.a.xz().distance(self.b.xz());
        let (lo, hi) = (self.a.y.min(self.b.y), self.a.y.max(self.b.y));
        ((lo - 0.1 * gap) as i64 - 180, (hi + 0.1 * gap) as i64 + 100)
    }

    /// Whether something stands in the way onto it, or over it.
    fn blocked_by(&self, f: &Feature) -> bool {
        let ab = (self.b - self.a).xz();
        let v = f.at.xz() - self.a.xz();
        let len = ab.length();
        // (The way onto it is kept clear, too.)
        let k = (v.dot(ab) / len).clamp(-70.0, len + 70.0);
        let off = v.distance(ab / len * k);
        let y = self.deck((k / len).clamp(0.0, 1.0));
        off < f.wide * 1.3 + 45.0 && f.at.y < y + 90.0 && f.at.y + f.tall > y - 30.0
    }

    /// Its posts, down either side: the middle of the stud each is on, and
    /// its foot and top.
    fn posts(&self) -> [Vec<(I64Vec3, i64)>; 2] {
        let ab = (self.b - self.a).xz();
        let len = ab.length();
        let d = ab / len;
        let n = (len / POSTS).round().max(1.0);
        [-1.0, 1.0].map(|side| {
            (0..=n as i64)
                .map(|k| {
                    let u = k as f64 / n;
                    let p = self.a.xz() + ab * u + d.perp() * side * (DECK + 6.0);
                    let stud = |v: f64| (v as i64).div_euclid(STUD) * STUD + STUD / 2;
                    let y = plates(self.deck(u));
                    // Those at its ends are taller.
                    let tall = if k == 0 || k == n as i64 { 4 } else { 2 };
                    let foot = I64Vec3::new(stud(p.x), y - 3 * PLATE, stud(p.y));
                    (foot, y + tall * COURSE)
                })
                .collect()
        })
    }

    /// The ropes along its sides, from post to post.
    fn ropes(&self, mut f: impl FnMut(Cable)) {
        if self.kind != Way::Rope {
            return;
        }
        for side in self.posts() {
            for w in side.windows(2) {
                let end = |(p, top): (I64Vec3, i64)| (p.with_y(top), Dir::PosY);
                let c = Cable::new(end(w[0]), end(w[1]), CableKind::Rope, colour::TAN);
                if c.valid() {
                    f(c);
                }
            }
        }
    }

    fn draw(&self, c: &mut Canvas) {
        let ab = (self.b - self.a).xz();
        let len = ab.length();
        let d = ab / len;
        let reach = DVec2::splat(2.0 * DECK + 20.0);
        let (lo, hi) = (
            self.a.xz().min(self.b.xz()) - reach,
            self.a.xz().max(self.b.xz()) + reach,
        );
        let o = c.origin;
        let from = |v: f64, o: i64| (v as i64).max(o).div_euclid(STUD);
        let to = |v: f64, o: i64| (v as i64).min(o + SIZE - 1).div_euclid(STUD);
        for sz in from(lo.y, o.z)..=to(hi.y, o.z) {
            for sx in from(lo.x, o.x)..=to(hi.x, o.x) {
                let mid = I64Vec3::new(sx * STUD + STUD / 2, 0, sz * STUD + STUD / 2);
                let v = mid.as_dvec3().xz() - self.a.xz();
                let (along, off) = (v.dot(d), v.perp_dot(d).abs());
                if !(0.0..=len).contains(&along) {
                    continue;
                }
                let u = along / len;
                let y = plates(self.deck(u));
                match self.kind {
                    Way::Rope if off < DECK => {
                        c.clear(sx, sz, y, y + 5 * COURSE);
                        let plank = (along / 20.0) as u64;
                        let wood = match rnd(self.seed, 100 + plank) % 4 {
                            0 => colour::PLANKS_DARK,
                            _ => colour::PLANKS,
                        };
                        c.column(sx, sz, y - 2 * PLATE, y, |_| wood);
                    }
                    Way::Arch => {
                        // Widest and thickest where it grows out of the rock.
                        let k = (2.0 * u - 1.0).abs();
                        let p = mid.as_dvec3();
                        let rough = gradient2(self.seed, p.x / 55.0, p.z / 55.0);
                        if off > (24.0 + 18.0 * k * k) * (1.0 + 0.3 * rough) {
                            continue;
                        }
                        c.clear(sx, sz, y, y + 5 * COURSE);
                        let thick =
                            24.0 + 80.0 * k * k * k * (len / ARCHED + 0.2) * (1.0 + 0.7 * rough);
                        // One's rock runs over into the other's.
                        let of = (u + 0.25 * rough > 0.5) as usize;
                        c.column(sx, sz, y - thick as i64, y, |at| {
                            if y - at <= PLATE + PLATE / 2 {
                                self.top[of]
                            } else {
                                self.rock[of]
                            }
                        });
                    }
                    _ => {}
                }
            }
        }
        if self.kind == Way::Rope {
            for (foot, top) in self.posts().into_iter().flatten() {
                let (x, z) = (foot.x.div_euclid(STUD), foot.z.div_euclid(STUD));
                c.clear(x, z, top, top + 2 * COURSE);
                c.column(x, z, foot.y, top, |_| colour::BARK_DARK);
            }
        }
    }

    /// Its rough shape from far off: boxes along it, and their colours.
    pub fn boxes(&self) -> impl Iterator<Item = (DVec3, DVec3, Colour)> {
        let ab = (self.b - self.a).xz();
        let n = (ab.length() / 45.0).ceil() as i64;
        let half = ab.abs() / n as f64 / 2.0 + ab.normalize().perp().abs() * 20.0;
        (0..n).map(move |k| {
            let u = (k as f64 + 0.5) / n as f64;
            let (p, y) = (self.a.xz() + ab * u, self.deck(u));
            let (deep, c) = match self.kind {
                Way::Rope => (8.0, colour::PLANKS),
                Way::Arch => (
                    26.0 + 70.0 * (2.0 * u - 1.0).abs().powi(3),
                    self.rock[(u > 0.5) as usize],
                ),
            };
            (
                DVec3::new(p.x - half.x, y - deep, p.y - half.y),
                DVec3::new(p.x + half.x, y, p.y + half.y),
                c,
            )
        })
    }
}

/// A height to the nearest plate.
fn plates(y: f64) -> i64 {
    (y as i64 + PLATE / 2).div_euclid(PLATE) * PLATE
}

// ---------------------------------------------------------------------------
// The depths.

/// What the land down there is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burnt {
    /// Dunes of ash, burnt trees and old bones.
    Ash,
    /// Columns of basalt, stepped like a giant's stairs.
    Basalt,
    /// Red ground under huge glowing fungi.
    Crimson,
    /// Needles and blades of black glass.
    Obsidian,
}

/// The ground of the depths somewhere.
#[derive(Clone, Copy, Debug)]
pub struct Land {
    pub height: i64,
    pub kind: Burnt,
    /// How much of its kind it is: 1 well inside, down to a half (or, of
    /// ash, less) where it runs over into another.
    pub much: f64,
    /// How much of the crimson ground there is.
    crimson: f64,
    /// Its colour on top.
    pub top: Colour,
}

/// The ground of the depths at (x, z).
pub fn hell_ground(seed: u64, x: i64, z: i64) -> Land {
    hell_land(seed, x, z, 0)
}

/// The same, as seen from so far off that it's drawn in cells `cell` big:
/// without what's finer than those, which would only be noise.
fn hell_land(seed: u64, x: i64, z: i64, cell: i64) -> Land {
    let s = seed ^ HELL_SALT;
    let (px, pz) = (x as f64, z as f64);
    // Noise with waves this long, if they show.
    let wave = |k: u64, long: f64| {
        if long < 2.5 * cell as f64 {
            return 0.0;
        }
        gradient2(s ^ k, px / long, pz / long)
    };
    // How high over the lava, about.
    let broad = 50.0
        + fbm2(
            s,
            px,
            pz,
            &[(5200.0, 520.0), (1700.0, 330.0), (520.0, 90.0)],
        );
    // Smooth along the shore, so that's one line and not a lot of specks;
    // and there's a bank there, up out of the lava and down into it.
    let up = broad + 18.0 * wave(10, 150.0) * smooth(30.0, 180.0, broad.abs());
    let bank = |v: f64| 24.0 * smooth(3.0, 40.0, v);
    let up = up + bank(up) - bank(-up);
    let land = LAVA_LEVEL as f64 + up;
    // Ragged where they meet, in bays, tongues and nooks.
    let ragged = |k: u64| 0.1 * wave(k, 420.0) + 0.045 * wave(k ^ 16, 130.0);
    let a = wave(1, 3600.0) + ragged(2);
    let b = wave(3, 3000.0) + ragged(4);
    // How much of each there is; it's what there's most of.
    let basalt = smooth(0.0, 0.3, -a);
    let crimson = smooth(0.0, 0.3, a);
    let glass = smooth(0.0, 0.3, b) * (1.0 - basalt) * (1.0 - crimson);
    let ash = 1.0 - basalt.max(crimson).max(glass);
    let (kind, much) = if basalt > 0.5 {
        (Burnt::Basalt, basalt)
    } else if crimson > 0.5 {
        (Burnt::Crimson, crimson)
    } else if glass > 0.5 {
        (Burnt::Obsidian, glass)
    } else {
        (Burnt::Ash, ash)
    };
    let mut h = land;
    if basalt > 0.0 && cell < 80 {
        // The column it's in: the nearest of points strewn on a grid.
        const W: f64 = 46.0;
        let (gx, gz) = ((px / W).floor() as i64, (pz / W).floor() as i64);
        let mut best = (f64::MAX, 0u64);
        for j in gz - 1..=gz + 1 {
            for i in gx - 1..=gx + 1 {
                let k = hash2(s ^ 5, i, j);
                let p = DVec2::new(
                    (i as f64 + pick(k, 1, 0.15, 0.85)) * W,
                    (j as f64 + pick(k, 2, 0.15, 0.85)) * W,
                );
                let d = p.distance_squared(DVec2::new(px, pz));
                if d < best.0 {
                    best = (d, k);
                }
            }
        }
        // (Its steps keep to their side of the lava's level, and are lower
        // by the shore.)
        let step = ((up / 48.0).floor() + 0.5) * 48.0;
        let step = step + pick(best.1, 3, -50.0, 65.0) * smooth(40.0, 220.0, up.abs());
        h += (step - up) * basalt;
    }
    if glass > 0.0 {
        let blade = 1.0 - 2.6 * gradient2(s ^ 6, px / 170.0, pz / 170.0).abs();
        let where_ = smooth(-0.1, 0.35, gradient2(s ^ 7, px / 620.0, pz / 620.0));
        let blade = blade.max(0.0);
        h += blade * blade * blade * 900.0 * where_ * glass;
    }
    let h = h
        .min((HELL_TO as i64 * SIZE - 700) as f64)
        .max((ABYSS + 60) as f64) as i64;
    // Its colour: from one kind's to the next by way of what's between,
    // each running into the other in patches.
    let patch = 0.2 * wave(11, 300.0) + 0.16 * wave(12, 85.0);
    let v = 1.0 - ash + patch;
    let ground = if v < 0.26 {
        // (Darker in places.)
        if wave(13, 900.0) + 1.5 * patch > 0.34 {
            colour::CINDER
        } else {
            colour::ASH
        }
    } else if crimson > basalt.max(glass) {
        if v < 0.6 {
            colour::SCORCHED
        } else {
            colour::DARK_RED
        }
    } else if v < 0.52 {
        colour::CINDER
    } else if basalt > glass || v < 0.72 {
        colour::BASALT
    } else {
        colour::OBSIDIAN
    };
    let over = h - LAVA_LEVEL;
    let shore = over as f64 + 40.0 * patch;
    let top = if over < 2 * PLATE || shore < 13.0 {
        colour::MAGMA
    } else if shore < 62.0 {
        colour::LAVA_CRUST
    } else if shore < 100.0 && ground != colour::OBSIDIAN {
        colour::BASALT
    } else if kind == Burnt::Basalt || cell > 20 {
        ground
    } else {
        // Fields of cracks with the glow coming through, down by the lava.
        let low = 1.0 - smooth(120.0, 420.0, over as f64);
        let wide = 0.07 * low * smooth(0.12, 0.4, wave(9, 1100.0));
        let crack = gradient2(s ^ 8, px / 420.0, pz / 420.0).abs();
        // (No hairlines: they'd be specks from further off.)
        if wide < 0.025 {
            ground
        } else if crack < wide {
            colour::MAGMA
        } else if crack < 2.2 * wide + 0.03 * patch {
            colour::LAVA_CRUST
        } else {
            ground
        }
    };
    Land {
        height: h,
        kind,
        much,
        crimson,
        top,
    }
}

/// A crag with lava pouring from its top down its side into the sea:
/// where it stands, how thick and tall, and where the lava comes down.
#[derive(Clone, Copy, Debug)]
struct Crag {
    at: DVec2,
    r: f64,
    top: f64,
    fall: DVec2,
}

/// The most a crag is across.
const CRAG: f64 = 150.0;

fn crags(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Crag> {
    const GRID: i64 = 1500;
    let reach = CRAG as i64 + 60;
    let mut out = Vec::new();
    for gz in (z.0 - reach).div_euclid(GRID)..=(z.1 + reach).div_euclid(GRID) {
        for gx in (x.0 - reach).div_euclid(GRID)..=(x.1 + reach).div_euclid(GRID) {
            let h = hash2(seed ^ DEEP_SALT, gx, gz);
            let at = DVec2::new(
                gx as f64 * GRID as f64 + pick(h, 1, 0.0, GRID as f64),
                gz as f64 * GRID as f64 + pick(h, 2, 0.0, GRID as f64),
            );
            let r = pick(h, 3, 70.0, 105.0);
            // The side its lava comes down has to be over the sea.
            let Some(d) = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
                .into_iter()
                .map(|(dx, dz)| DVec2::new(dx, dz))
                .find(|&d| {
                    let sea = |k: f64, s: f64| {
                        let p = at + d * k + d.perp() * s;
                        hell_ground(seed, p.x as i64, p.y as i64).height < LAVA_LEVEL - 20
                    };
                    let side = [-40.0, 0.0, 40.0];
                    side.iter().all(|&s| sea(r + 15.0, s) && sea(r + 60.0, s))
                })
            else {
                continue;
            };
            out.push(Crag {
                at,
                r,
                top: LAVA_LEVEL as f64 + pick(h, 4, 320.0, 900.0),
                fall: d,
            });
        }
    }
    out
}

impl Crag {
    /// How high its rock is at `p`, if it's there; and how high the lava
    /// on it stands, if there's any.
    fn at(&self, p: DVec2) -> (Option<f64>, Option<f64>) {
        let v = p - self.at;
        let (along, across) = (v.dot(self.fall), v.dot(self.fall.perp()).abs());
        // The spout: a channel from the pool at its top to its side, and
        // over that down to the sea.
        const HALF: f64 = 20.0;
        let pool = v.length() < self.r * 0.42;
        let spout = along > 0.0 && across < HALF;
        let edge = self.r;
        if spout && along >= edge && along < edge + STUD as f64 {
            return (None, Some(self.top - 8.0));
        }
        let q = v / 60.0;
        let ragged = edge * (1.0 + 0.4 * gradient2(self.top.to_bits(), q.x, q.y));
        // (Rock on both sides of the channel all the way out, to hold it.)
        let beside = along > 0.0 && across < HALF + (2 * STUD) as f64;
        let inside = (beside && along < edge) || (!spout && v.length() < ragged.max(edge * 0.7));
        if !inside {
            return (None, None);
        }
        if pool || spout {
            return (Some(self.top - 20.0), Some(self.top - 8.0));
        }
        (
            Some(self.top + 14.0 + 40.0 * gradient2(7, p.x / 34.0, p.y / 34.0).max(0.0)),
            None,
        )
    }
}

/// Everything that stands on the ground of the depths within a box (or
/// reaches in).
pub fn hell_features(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Feature)) {
    const GRID: i64 = 150;
    let reach = FEATURE_REACH;
    for gz in (z.0 - reach).div_euclid(GRID)..=(z.1 + reach).div_euclid(GRID) {
        for gx in (x.0 - reach).div_euclid(GRID)..=(x.1 + reach).div_euclid(GRID) {
            let h = hash2(seed ^ DEEP_SALT ^ 1, gx, gz);
            let roll = h % 100;
            if roll >= 30 {
                continue;
            }
            let stud = |g: i64, k: u64| {
                let v = g * GRID + (rnd(h, k) % GRID as u64) as i64;
                v.div_euclid(STUD) * STUD + STUD / 2
            };
            let (px, pz) = (stud(gx, 1), stud(gz, 2));
            let land = hell_ground(seed, px, pz);
            let ground = land.height;
            if ground < LAVA_LEVEL + 4 * COURSE {
                continue;
            }
            let foot = (ground + PLATE / 2).div_euclid(PLATE) * PLATE;
            let at = DVec3::new(px as f64, foot as f64, pz as f64);
            // Fewer and smaller towards where another kind starts.
            let inside = smooth(0.45, 0.95, land.much);
            let size = 0.6 + 0.4 * inside;
            let few = |percent: f64| (roll as f64) < percent * (0.25 + 0.75 * inside);
            let one = |what, tall: f64, wide: f64, colour| Feature {
                what,
                at,
                tall: tall * size,
                wide: wide * size,
                colour,
                seed: h,
            };
            let fungus = |wide: f64| {
                let c = match (h >> 24) % 10 {
                    0..=2 => colour::RED,
                    3..=5 => colour::ORANGE,
                    6..=8 => colour::MAGENTA,
                    _ => colour::PURPLE,
                };
                one(What::Fungus, wide * 1.1 + pick(h, 10, 50.0, 190.0), wide, c)
            };
            let rib = || {
                let (tall, wide) = (pick(h, 9, 90.0, 150.0), pick(h, 10, 60.0, 90.0));
                one(What::Rib, tall, wide, colour::CREAM)
            };
            match land.kind {
                Burnt::Crimson if few(24.0) => f(fungus(pick(h, 9, 45.0, 130.0))),
                // The first small ones, before it's crimson all over.
                Burnt::Ash if land.crimson > 0.2 && roll < 7 => f(fungus(pick(h, 9, 36.0, 60.0))),
                Burnt::Ash if few(13.0) => f(one(
                    What::Snag,
                    pick(h, 9, 90.0, 210.0),
                    pick(h, 10, 40.0, 80.0),
                    colour::BLACK,
                )),
                Burnt::Ash if roll == 13 => f(rib()),
                Burnt::Basalt if roll == 0 => f(rib()),
                _ => {}
            }
        }
    }
}

fn hell(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let (x, z) = ((origin.x, origin.x + SIZE), (origin.z, origin.z + SIZE));
    let mut c = Canvas::new(origin);
    let crags = crags(wg.seed, x, z);
    for sz in z.0 / STUD..z.1 / STUD {
        for sx in x.0 / STUD..x.1 / STUD {
            let (px, pz) = (sx * STUD + STUD / 2, sz * STUD + STUD / 2);
            let Land {
                height: h,
                kind,
                top,
                ..
            } = hell_ground(wg.seed, px, pz);
            let rock = match kind {
                Burnt::Obsidian => colour::OBSIDIAN,
                _ => colour::BASALT,
            };
            let thick = if kind == Burnt::Basalt {
                PLATE
            } else {
                2 * COURSE
            };
            c.column(sx, sz, ABYSS, h, |y| {
                if y < ABYSS + 2 * COURSE {
                    colour::BLACK
                } else if h - y <= if top == colour::MAGMA { COURSE } else { thick } {
                    top
                } else {
                    rock
                }
            });
            c.pour(sx, sz, h, LAVA_LEVEL, Fluid::Lava);
            let p = DVec2::new(px as f64, pz as f64);
            for g in &crags {
                let (ground, lava) = g.at(p);
                if let Some(top) = ground {
                    c.column(sx, sz, h.min(LAVA_LEVEL - 40), top as i64, |y| {
                        if y < LAVA_LEVEL + 2 * COURSE {
                            colour::MAGMA
                        } else {
                            colour::BASALT
                        }
                    });
                }
                if let Some(level) = lava {
                    let from = ground.map_or(LAVA_LEVEL, |g| g as i64);
                    c.pour(sx, sz, from, level as i64, Fluid::Lava);
                }
            }
        }
    }
    hell_features(wg.seed, x, z, |f| {
        c.stand(&f, |x, z| [hell_ground(wg.seed, x, z).height]);
    });
    c.build(wg, reg)
}

impl WorldGen {
    /// Section `pos` of the sky or the depths.
    pub(super) fn generate_realm(&self, reg: &ShapeRegistry, pos: SectionPos) -> Section {
        match Layer::of(pos.0.y) {
            Layer::Sky if pos.0.y <= SKY_TO => sky(self, reg, pos.origin()),
            Layer::Hell if pos.0.y >= HELL_FROM => hell(self, reg, pos.origin()),
            _ => Section::new(),
        }
    }

    /// The lowest and highest sections of column (x, z) in `layer` with
    /// something of the generator's to see. Nothing at all: the highest is
    /// just under the layer.
    pub fn layer_bounds(&self, layer: Layer, x: i32, z: i32) -> (i32, i32) {
        let first = layer.span().0;
        match layer {
            Layer::Ground => self.column_bounds(x, z),
            Layer::Void | Layer::Air => (first, first - 1),
            Layer::Sky => {
                let (ox, oz) = (x as i64 * SIZE, z as i64 * SIZE);
                let reach = FEATURE_REACH;
                let isles = Isles::near(
                    self.seed,
                    (ox - reach, ox + SIZE + reach),
                    (oz - reach, oz + SIZE + reach),
                );
                let top = isles.0.iter().map(|i| i.span().1).max();
                let spans = bridges(self.seed, (ox, ox + SIZE), (oz, oz + SIZE));
                let top = top.max(spans.iter().map(|b| b.heights().1).max());
                // (From the layer's start: things may be built under the
                // islands. What's empty there is quick to make.)
                (
                    first,
                    top.map_or(first - 1, |t| (t.div_euclid(SIZE) as i32).min(SKY_TO)),
                )
            }
            Layer::Hell => {
                let (ox, oz) = (x as i64 * SIZE, z as i64 * SIZE);
                let (mut lo, mut hi) = (i64::MAX, LAVA_LEVEL);
                // (What stands outside may reach in.)
                const STEP: i64 = 40;
                let out = FEATURE_REACH / STEP;
                for j in -out..=SIZE / STEP + out {
                    for i in -out..=SIZE / STEP + out {
                        let h = hell_ground(self.seed, ox + i * STEP, oz + j * STEP).height;
                        lo = lo.min(h);
                        hi = hi.max(h + FEATURE_TALL);
                    }
                }
                for g in crags(self.seed, (ox, ox + SIZE), (oz, oz + SIZE)) {
                    hi = hi.max(g.top as i64 + 80);
                }
                let y = |v: i64| (v.div_euclid(SIZE) as i32).clamp(HELL_FROM, HELL_TO);
                (y(lo - 4 * COURSE), y(hi))
            }
        }
    }
}

/// The far terrain of the depths at (x, z), in cells `cell` big: how high,
/// and its colours on top and down its sides.
pub fn hell_far(seed: u64, x: i64, z: i64, cell: i64) -> (i64, Colour, Colour) {
    let Land {
        height: h,
        kind,
        top,
        ..
    } = hell_land(seed, x, z, cell);
    if h < LAVA_LEVEL {
        return (LAVA_LEVEL, colour::LAVA, colour::LAVA);
    }
    let rock = if kind == Burnt::Obsidian {
        colour::OBSIDIAN
    } else {
        colour::BASALT
    };
    (h, top, rock)
}

/// The crags in a box, from far off: boxes of rock and of falling lava.
pub fn crags_far(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(DVec3, DVec3, Colour)) {
    for g in crags(seed, x, z) {
        let b = |at: DVec2, r: DVec2, top: f64| {
            (
                DVec3::new(at.x - r.x, LAVA_LEVEL as f64 - 20.0, at.y - r.y),
                DVec3::new(at.x + r.x, top, at.y + r.y),
            )
        };
        let (lo, hi) = b(g.at, DVec2::splat(g.r * 0.85), g.top);
        f(lo, hi, colour::BASALT);
        let side = (g.fall.perp().abs() * 20.0) + g.fall.abs() * 12.0;
        let (lo, hi) = b(g.at + g.fall * g.r, side, g.top - 8.0);
        f(lo, hi, colour::LAVA);
    }
}

/// Where loose crystals stand on islands near the middle, `n` at most,
/// for tests.
#[cfg(test)]
pub(super) fn sample(seed: u64, n: usize) -> Vec<I64Vec3> {
    let mut out = Vec::new();
    for k in 0..n as i64 {
        let at = (k * 3000, k * 3000 + SIZE);
        sky_features(seed, at, at, |f| {
            if f.what == What::Flower && colour::is_crystal(f.colour) && out.len() <= k as usize {
                out.push(f.at.as_i64vec3());
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wg() -> (ShapeRegistry, WorldGen) {
        let reg = ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        (reg, wg)
    }

    /// Every fluid cell a section holds is held in: nothing it'd run to
    /// is open.
    fn held_in(reg: &ShapeRegistry, wg: &WorldGen, pos: SectionPos, fluid: Fluid) -> usize {
        let mut world = crate::world::World::new();
        for d in (0..27).map(|k| IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1)) {
            let p = SectionPos(pos.0 + d);
            world.insert_section(p, wg.generate(reg, p));
        }
        let o = pos.origin();
        let open = |x: i64, y: i64, z: i64| {
            let min = I64Vec3::new(x, y, z);
            let cell = crate::lattice::WorldBox {
                min,
                max: min + I64Vec3::new(STUD, PLATE, STUD),
            };
            let mut hit = world
                .fluid_at((min + I64Vec3::new(5, 2, 5)).as_dvec3())
                .is_some();
            world.query(reg, cell, |_, _| hit = true);
            !hit
        };
        let mut n = 0;
        for z in 0..N {
            for x in 0..N {
                let (wx, wz) = (o.x + x * STUD, o.z + z * STUD);
                let spans = world.fluid_spans(wx / STUD, wz / STUD, o.y * Q, (o.y + SIZE) * Q);
                for (lo, hi, _, f) in spans {
                    if f != fluid {
                        continue;
                    }
                    for y in (lo / Q..hi / Q).step_by(PLATE as usize) {
                        n += 1;
                        for (dx, dz) in [(STUD, 0), (-STUD, 0), (0, STUD), (0, -STUD)] {
                            assert!(
                                !open(wx + dx, y, wz + dz),
                                "{fluid:?} runs out at {wx}, {y}, {wz}"
                            );
                        }
                    }
                }
            }
        }
        n
    }

    #[test]
    fn layers_stack_up() {
        for w in Layer::ALL.windows(2) {
            assert_eq!(w[0].span().1 + 1, w[1].span().0, "{w:?}");
            assert_eq!(w[0].above(), Some(w[1]));
            assert_eq!(Layer::of(w[0].span().1), w[0]);
            assert_eq!(Layer::of(w[1].span().0), w[1]);
        }
        assert_eq!(Layer::Ground.distance(0.0), 0.0);
        assert_eq!(
            Layer::Sky.distance((SKY_FROM as i64 * SIZE - 50) as f64),
            50.0
        );
        assert_eq!(
            Layer::Hell.distance((HELL_TO as i64 * SIZE + 700) as f64),
            60.0
        );
        assert_eq!(depth(0.0), (0.0, 0.0));
        assert_eq!(depth(52_000.0), (1.0, 0.0));
        assert_eq!(depth(-50_000.0), (0.0, 1.0));
    }

    #[test]
    fn islands_float_in_the_sky() {
        let (reg, wg) = wg();
        let isles = Isles::near(wg.seed, (-20_000, 20_000), (-20_000, 20_000));
        assert!(isles.0.len() > 60, "{}", isles.0.len());
        for i in &isles.0 {
            let top = i.body(i.c).expect("ground in its middle");
            assert!(i.span().0 < top.0 && top.1 < i.span().1, "{i:?}");
            assert!(top.0 < top.1 && Layer::of((top.1 / SIZE) as i32) == Layer::Sky);
            assert!(top.1 + 500 < (SKY_TO as i64 + 1) * SIZE, "room for trees");
        }
        // A great one's rivers get to its edge, and pour up from it.
        let i = isles.0.iter().find(|i| i.great.is_some()).unwrap();
        for river in i.great.unwrap().rivers {
            let mut met = [false; 2];
            for k in 0..700 {
                let a = 10.0 * k as f64;
                for off in -90..=90 {
                    let p = i.c + river.dir * a + river.dir.perp() * (10 * off) as f64;
                    if let Some((_, _, free)) = i.aether(p)
                        && p.distance(i.c) > i.r * 0.3
                    {
                        met[free as usize] = true;
                    }
                }
            }
            assert_eq!(met, [true; 2], "{river:?}");
        }
        // Nowhere under its lake is dry.
        let (r, level) = i.lake().unwrap();
        let all = Isles::near(
            wg.seed,
            (i.c.x as i64 - 1200, i.c.x as i64 + 1200),
            (i.c.y as i64 - 1200, i.c.y as i64 + 1200),
        );
        for k in 0..4000 {
            let p = i.c + way(9, k) * pick(k, 1, SHAFT + 1.0, r - 12.0);
            let (x, z) = (p.x as i64, p.y as i64);
            let over = (all.at(x, z).iter().map(|s| s.bottom))
                .filter(|&b| b > level as i64 - 200)
                .min();
            let (lo, hi, _) = all.aether(x, z).next().expect("aether");
            assert!(
                over.is_some_and(|b| b >= lo && b <= hi),
                "{lo}..{hi} under {over:?}"
            );
        }
        // One with a lake under it: it holds.
        let i = (isles.0.iter())
            .find(|i| i.great.is_none() && i.lake().is_some())
            .unwrap();
        let (_, level) = i.lake().unwrap();
        let p = I64Vec3::new(i.c.x as i64, level as i64 + 8, i.c.y as i64);
        let n = held_in(&reg, &wg, SectionPos::containing(p), Fluid::Aether);
        assert!(n > 500, "{n} cells of aether");
    }

    /// Islands lie at all heights, some right over others, but none run into
    /// each other.
    #[test]
    fn islands_spread_up_and_down() {
        for seed in [55, 7] {
            let isles = Isles::near(seed, (-20_000, 20_000), (-20_000, 20_000)).0;
            let from = (SKY_FROM as i64 * SIZE) as f64;
            let mut at = [0; 5];
            for i in &isles {
                at[(((i.y - from) / SKY_TALL * 5.0) as usize).min(4)] += 1;
            }
            let few = isles.len() / 20;
            assert!(at.iter().all(|&n| n > few), "seed {seed}: {at:?}");
            let mut over = 0;
            for (k, i) in isles.iter().enumerate() {
                for j in &isles[..k] {
                    assert!(!i.ousts(j) && !j.ousts(i), "{i:?} runs into {j:?}");
                    over += (i.c.distance(j.c) < 0.7 * (i.r + j.r)) as usize;
                }
            }
            assert!(over > 60, "seed {seed}: only {over} over others");
        }
    }

    /// Bigger islands aren't flat: their tops differ in height, and how.
    #[test]
    fn islands_have_relief() {
        let isles = Isles::near(55, (-20_000, 20_000), (-20_000, 20_000)).0;
        let mut forms = std::collections::HashSet::new();
        let (mut tall, mut n) = (0, 0);
        for i in isles.iter().filter(|i| i.r > 700.0) {
            forms.insert(format!("{:?}", i.relief()));
            let tops = (0..400).filter_map(|k| {
                let p = i.c + way(3, k) * pick(3, k + 5000, 0.0, 0.8 * i.r);
                i.body(p).map(|b| b.1)
            });
            let tops: Vec<i64> = tops.collect();
            let up = tops.iter().max().unwrap() - tops.iter().min().unwrap();
            n += 1;
            tall += (up as f64 > 0.2 * i.r.min(ISLE_MAX)) as usize;
        }
        assert_eq!(forms.len(), 4, "{forms:?}");
        assert!(tall * 4 > n * 3, "{tall} of {n}");
    }

    /// The sections round `at`, as a world.
    fn around(reg: &ShapeRegistry, wg: &WorldGen, at: DVec3) -> crate::world::World {
        let mut world = crate::world::World::new();
        let mid = SectionPos::containing(at.as_i64vec3());
        for d in (0..27).map(|k| IVec3::new(k % 3 - 1, k / 3 % 3 - 1, k / 9 - 1)) {
            let p = SectionPos(mid.0 + d);
            world.insert_section(p, wg.generate(reg, p));
        }
        world
    }

    /// There are bridges of both kinds. Each ends on the ground of an island
    /// at both ends, with nothing in its way, and can be walked all along.
    #[test]
    fn bridges_join_islands() {
        let (reg, wg) = wg();
        let (x, z) = ((-15_000, 15_000), (-15_000, 15_000));
        let all = bridges(wg.seed, x, z);
        for kind in [Way::Rope, Way::Arch] {
            let n = all.iter().filter(|b| b.kind == kind).count();
            assert!(n > 10, "{n} of {kind:?}");
        }
        for b in &all {
            for end in [b.a, b.b] {
                let isles = Isles::near(
                    wg.seed,
                    (end.x as i64, end.x as i64 + 1),
                    (end.z as i64, end.z as i64 + 1),
                );
                let ground = isles.at(end.x as i64, end.z as i64);
                assert!(
                    ground.iter().any(|s| (s.top - end.y as i64).abs() <= PLATE),
                    "{b:?} ends in the air"
                );
            }
            let len = b.a.xz().distance(b.b.xz());
            let n = (len / 10.0) as i64;
            for k in 0..n {
                let y = |k: i64| b.deck(k as f64 / n as f64);
                assert!((y(k + 1) - y(k)).abs() < COURSE as f64, "too steep: {b:?}");
            }
        }
        // As built: a deck to stand on all the way, and air over it.
        for kind in [Way::Rope, Way::Arch] {
            let b = (all.iter())
                .filter(|b| b.kind == kind)
                .min_by_key(|b| b.a.distance(b.b) as i64)
                .unwrap();
            for k in 0..=8 {
                let u = 0.02 + 0.96 * k as f64 / 8.0;
                let at = b.a.lerp(b.b, u).with_y(b.deck(u));
                let world = around(&reg, &wg, at);
                let filled = |lo: i64, hi: i64| {
                    let y = plates(at.y);
                    let min = I64Vec3::new(at.x as i64, y + lo, at.z as i64);
                    let mut hit = false;
                    let max = min + I64Vec3::new(1, hi - lo, 1);
                    world.query(&reg, crate::lattice::WorldBox { min, max }, |_, _| {
                        hit = true
                    });
                    hit
                };
                assert!(filled(-PLATE - 2, 0), "a gap at {at} in {b:?}");
                assert!(!filled(PLATE + 2, 4 * COURSE), "in the way at {at}: {b:?}");
            }
        }
    }

    /// A rope bridge's ropes are tied to the studs of its posts.
    #[test]
    fn island_bridges_are_tied() {
        use crate::cable;
        let (reg, wg) = wg();
        let all = bridges(wg.seed, (-15_000, 15_000), (-15_000, 15_000));
        let b = all.iter().find(|b| b.kind == Way::Rope).unwrap();
        let mid = b.a.lerp(b.b, 0.5).with_y(b.deck(0.5));
        let world = around(&reg, &wg, mid);
        let ropes = world.cables_near(SectionPos::containing(mid.as_i64vec3()), 0);
        assert!(ropes.len() > 4, "{} ropes", ropes.len());
        for c in ropes {
            for (p, d) in [(c.a(), c.dir_a()), (c.b(), c.dir_b())] {
                let min = p - d.vec().as_i64vec3();
                let mut tied = false;
                let cell = crate::lattice::WorldBox { min, max: min + 1 };
                world.query(&reg, cell, |_, b| {
                    tied |= cable::exits_of(&reg, &b, CableKind::Rope)
                        .is_some_and(|e| e.contains(&(p, d)));
                });
                assert!(tied, "{c:?} isn't tied at {p}");
            }
        }
    }

    /// Crystals come in every colour, but mostly one to an island.
    #[test]
    fn crystals_vary_from_island_to_island() {
        let isles = Isles::near(55, (-30_000, 30_000), (-30_000, 30_000)).0;
        let mut seen: std::collections::HashMap<Colour, usize> = Default::default();
        let mut plain = 0;
        let crystal: Vec<_> = isles.iter().filter(|i| i.kind == Isle::Crystal).collect();
        for i in &crystal {
            *seen.entry(i.gem).or_default() += 1;
            let own = (0..200).filter(|&h| i.crystal(mix(h)) == i.gem).count();
            plain += (own > 150) as usize;
            for h in 0..50 {
                assert!(colour::is_crystal(i.crystal(mix(h))));
            }
        }
        assert_eq!(seen.len(), colour::CRYSTALS.len(), "{seen:?}");
        assert!(
            seen.values().all(|&n| 2 * n < crystal.len()),
            "mostly one: {seen:?}"
        );
        assert!(plain * 4 > crystal.len() * 3 && plain < crystal.len());
    }

    /// Fungi of every size keep within a feature's reach (sections further
    /// off don't look for them), and branch.
    #[test]
    fn fungi_keep_within_reach() {
        let mut branched = 0;
        for seed in 0..2000u64 {
            let h = crate::worldgen::noise::hash2(7, seed as i64, 3);
            let wide = pick(h, 9, 45.0, 130.0);
            let f = Feature {
                what: What::Fungus,
                at: DVec3::new(5.0, 0.0, 5.0),
                tall: wide * 1.1 + pick(h, 10, 50.0, 190.0),
                wide,
                colour: colour::RED,
                seed: h,
            };
            let fungus = Fungus::new(&f);
            for c in &fungus.caps {
                let v = c.at - f.at;
                let out = DVec2::new(v.x, v.z).length() + c.wide;
                assert!(out <= FEATURE_REACH as f64, "seed {seed}: {out} out");
                let top = v.y + c.kind.rise() * c.wide + 8.0;
                assert!(top <= FEATURE_TALL as f64, "seed {seed}: {top} up");
            }
            branched += fungus.stems.iter().any(|s| s.foot.y > 0.0) as usize;
        }
        assert!(branched > 1000, "{branched} of 2000 branch");
    }

    /// Crystals keep within a feature's reach, too.
    #[test]
    fn crystals_keep_within_reach() {
        for seed in 0..2000u64 {
            let h = crate::worldgen::noise::hash2(7, seed as i64, 3);
            let size = pick(h, 9, 0.0, 1.0);
            let f = Feature {
                what: What::Crystal,
                at: DVec3::new(5.0, 0.0, 5.0),
                tall: 60.0 + 260.0 * size * size,
                wide: 22.0 + 34.0 * size,
                colour: colour::CRYSTAL_BLUE,
                seed: h,
            };
            for s in spikes(&f) {
                for u in [0.0, 0.5, 0.72, 0.9, 1.0] {
                    let (mid, r) = s.across(u);
                    let out = mid.length() + r * 1.2;
                    assert!(out <= FEATURE_REACH as f64, "seed {seed}: {out} out");
                }
                assert!(s.tall <= FEATURE_TALL as f64, "seed {seed}: {}", s.tall);
            }
        }
    }

    /// What stands on the islands is the same whatever area is asked for,
    /// so sections agree along their borders.
    #[test]
    fn features_dont_depend_on_the_area() {
        let list = |x, z| {
            let mut v = Vec::new();
            sky_features(55, x, z, |f| v.push(format!("{f:?}")));
            v
        };
        let all: std::collections::HashSet<String> =
            list((-4000, 4000), (-6000, 0)).into_iter().collect();
        let mut n = 0;
        for k in 0..60 {
            let (x, z) = (-3000 + (k % 10) * 640, -5400 + (k / 10) * 640);
            for f in list((x, x + 640), (z, z + 640)) {
                n += 1;
                assert!(all.contains(&f), "{f}");
            }
        }
        assert!(n > 200, "{n}");
    }

    #[test]
    fn the_depths_burn() {
        let (reg, wg) = wg();
        let mut kinds = std::collections::HashSet::new();
        let (mut sea, mut land) = (0, 0);
        for k in 0..4000 {
            let (x, z) = ((k % 63) * 400 - 12_000, (k / 63) * 400 - 12_000);
            let Land {
                height: h, kind, ..
            } = hell_ground(wg.seed, x, z);
            kinds.insert(format!("{kind:?}"));
            if h < LAVA_LEVEL { sea += 1 } else { land += 1 }
        }
        eprintln!("{sea} of lava to {land} of land");
        assert_eq!(kinds.len(), 4, "{kinds:?}");
        assert!(sea * 5 > land && land * 3 > sea);
        // A crag's fall reaches the sea, and nothing runs off to a side.
        let crags = crags(wg.seed, (-12_000, 12_000), (-12_000, 12_000));
        assert!(crags.len() > 5, "{} crags", crags.len());
        let g = crags[0];
        eprintln!("{g:?}");
        let foot = g.at + g.fall * (g.r + 5.0);
        let world = {
            let foot = foot.floor().as_i64vec2();
            let p = I64Vec3::new(foot.x, LAVA_LEVEL + 60, foot.y);
            let pos = SectionPos::containing(p);
            let mut w = crate::world::World::new();
            w.insert_section(pos, wg.generate(&reg, pos));
            assert_eq!(w.fluid_at(p.as_dvec3()), Some(Fluid::Lava));
            w
        };
        drop(world);
    }

    /// The ground of the depths is in patches, not specks: hardly a stud
    /// differs in colour from all those round it. And lava has its bank.
    #[test]
    fn the_depths_arent_speckled() {
        for seed in [55, 7] {
            let at = |x: i64, z: i64| {
                let l = hell_ground(seed, 10 * x + 5, 10 * z + 5);
                (l.height < LAVA_LEVEL, l.top)
            };
            let (mut specks, mut bare) = (0, 0);
            const COUNT: i64 = 20_000;
            for k in 0..COUNT {
                let h = hash2(9, k, 0);
                let (x, z) = ((h % 6000) as i64 - 3000, (h >> 20) as i64 % 6000 - 3000);
                let (lava, top) = at(x, z);
                let beside = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(i, j)| at(x + i, z + j));
                specks += beside.iter().all(|b| *b != (lava, top)) as i64;
                // Right by the lava there's nothing but what it's burnt.
                let shore = !lava && beside.iter().any(|b| b.0);
                bare += (shore && matches!(top, colour::ASH | colour::DARK_RED)) as i64;
            }
            assert!(specks * 250 < COUNT, "seed {seed}: {specks} specks");
            assert_eq!(bare, 0, "seed {seed}");
        }
    }

    /// One kind of ground gives way to another by way of what's between:
    /// ash and crimson ground never meet.
    #[test]
    fn burnt_ground_blends() {
        let mut between = 0;
        for z in (-20_000..20_000).step_by(410) {
            let tops = (-2000..2000).map(|x| hell_land(55, 10 * x, z, 40).top);
            let tops: Vec<Colour> = tops.collect();
            for w in tops.windows(2) {
                let pair = |a, b| w == [a, b] || w == [b, a];
                assert!(!pair(colour::ASH, colour::DARK_RED));
                assert!(!pair(colour::ASH, colour::OBSIDIAN));
                between += pair(colour::ASH, colour::SCORCHED) as usize;
            }
        }
        assert!(between > 20, "{between}");
    }

    /// From far off the depths are the same land: as high, and mostly of
    /// the same colours.
    #[test]
    fn far_depths_match() {
        for cell in [20, 40, 80, 160] {
            let (mut same, mut n) = (0, 0);
            for k in 0..3000 {
                let h = hash2(4, k, 1);
                let (x, z) = ((h % 40_000) as i64, (h >> 20) as i64 % 40_000);
                let (near, far) = (hell_ground(55, x, z), hell_land(55, x, z, cell));
                assert!((near.height - far.height).abs() < 130, "{near:?} {far:?}");
                n += 1;
                same += (near.top == far.top) as i32;
            }
            assert!(same * 10 > n * 7, "cell {cell}: {same} of {n}");
        }
    }

    /// The spout of a crag has rock or lava on both sides, as far as it
    /// runs over rock.
    #[test]
    fn crags_hold_their_lava() {
        let mut n = 0;
        for g in crags(55, (-12_000, 12_000), (-12_000, 12_000)) {
            let out = (g.r * 1.5) as i64 / STUD;
            let stud = |i: i64, j: i64| {
                let c = (g.at / STUD as f64).floor() * STUD as f64 + STUD as f64 / 2.0;
                c + DVec2::new(i as f64, j as f64) * STUD as f64
            };
            for (i, j) in (-out..=out).flat_map(|j| (-out..=out).map(move |i| (i, j))) {
                let p = stud(i, j);
                let (Some(_), Some(level)) = g.at(p) else {
                    continue;
                };
                n += 1;
                for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (rock, lava) = g.at(stud(i + di, j + dj));
                    assert!(
                        lava.is_some() || rock.is_some_and(|r| r >= level),
                        "{g:?} runs out at {p}"
                    );
                }
            }
        }
        assert!(n > 500, "{n}");
    }

    /// Nothing's generated over what `layer_bounds` says, so all of it is
    /// streamed; and no brick has fluid in it.
    #[test]
    fn realms_keep_to_their_bounds() {
        let (reg, wg) = wg();
        let g = crags(wg.seed, (-12_000, 12_000), (-12_000, 12_000))[0].at;
        let i = Isles::near(wg.seed, (-20_000, 20_000), (-20_000, 20_000));
        let i = i.0.iter().find(|i| i.lake().is_some()).unwrap().c;
        let (mut bricks, mut wet) = (0, 0);
        for (layer, at) in [(Layer::Hell, g), (Layer::Sky, i)] {
            let (first, last) = match layer {
                Layer::Hell => (HELL_FROM, HELL_TO),
                _ => (SKY_FROM, SKY_TO),
            };
            let (cx, cz) = (at.x as i64 / SIZE, at.y as i64 / SIZE);
            for (dx, dz) in (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z))) {
                let (x, z) = (cx as i32 + dx, cz as i32 + dz);
                let (_, hi) = wg.layer_bounds(layer, x, z);
                for y in first..=last {
                    let s = wg.generate(&reg, SectionPos(IVec3::new(x, y, z)));
                    assert!(y <= hi || s.is_empty(), "{layer:?} {x}, {y}, {z} over {hi}");
                    bricks += s.len();
                    for (_, b) in s.iter() {
                        let size = reg.get(b.kind.shape).unwrap().placed_bounds(b.orient);
                        let (lo, hi) = (b.pos.get() + size.min, b.pos.get() + size.max);
                        for cz in lo.z / STUD as i32..hi.z / STUD as i32 {
                            for cx in lo.x / STUD as i32..hi.x / STUD as i32 {
                                for sp in s.water().column(cx as usize, cz as usize) {
                                    wet += 1;
                                    let q = Q as i32;
                                    assert!(
                                        sp.hi as i32 <= lo.y * q || sp.lo as i32 >= hi.y * q,
                                        "{layer:?} {x}, {y}, {z}: fluid in {b:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(bricks > 10_000 && wet > 1000, "{bricks} {wet}");
    }

    /// A section is laid whole: every cell drawn is under a brick, once.
    #[test]
    fn canvases_are_laid_whole() {
        let (reg, wg) = wg();
        let mut c = Canvas::new(I64Vec3::ZERO);
        c.draw(DVec3::ZERO, DVec3::splat(SIZE as f64), |p| {
            let v = p - DVec3::splat(320.0);
            (v.length() < 250.0).then_some(if p.x > 320.0 {
                colour::RED
            } else {
                colour::BLUE
            })
        });
        let cells = c.cells.iter().filter(|&&c| c != 0).count() as i64;
        let s = c.build(&wg, &reg);
        let volume: i64 = s
            .iter()
            .map(|(_, b)| {
                let size = reg
                    .get(b.kind.shape)
                    .unwrap()
                    .placed_bounds(b.orient)
                    .max
                    .as_i64vec3();
                size.x * size.y.div_euclid(PLATE) * PLATE * size.z
            })
            .sum();
        assert_eq!(volume, cells * STUD * STUD * PLATE);
        assert!(s.iter().count() < 9000, "{} bricks", s.iter().count());
    }

    /// What stands on an island or in the depths goes down to the ground
    /// all round its foot, on a slope too.
    #[test]
    fn features_reach_their_ground() {
        let (reg, wg) = wg();
        let (mut feet, mut hang) = (0, 0);
        let mut check = |f: &Feature, ground: &dyn Fn(i64, i64) -> Option<i64>| {
            if !matches!(
                f.what,
                What::Tree | What::Crystal | What::Pillar | What::Snag
            ) {
                return;
            }
            let at = f.at.as_i64vec3();
            let world = around(&reg, &wg, f.at);
            let filled = |x: i64, y: i64, z: i64| {
                let cell = crate::lattice::WorldBox {
                    min: I64Vec3::new(x, y + 1, z),
                    max: I64Vec3::new(x + 1, y + 2, z + 1),
                };
                let mut hit = false;
                world.query(&reg, cell, |_, _| hit = true);
                hit
            };
            for i in -3..=3 {
                for j in -3..=3 {
                    let (x, z) = (at.x + i * STUD, at.z + j * STUD);
                    let Some(g) = ground(x, z).filter(|&g| g < at.y) else {
                        continue;
                    };
                    if !filled(x, at.y, z) {
                        continue;
                    }
                    feet += 1;
                    hang += (g..at.y).step_by(PLATE as usize).any(|y| !filled(x, y, z)) as usize;
                }
            }
        };
        let r = (-4000, 4000);
        let isles = Isles::near(wg.seed, r, r);
        let mut n = 0;
        sky_features(wg.seed, r, r, |f| {
            n += 1;
            if n % 7 == 0 {
                check(&f, &|x, z| {
                    footing(isles.at(x, z).iter().map(|s| s.top), f.at.y as i64)
                });
            }
        });
        n = 0;
        hell_features(wg.seed, r, r, |f| {
            n += 1;
            if n % 7 == 0 {
                let top = |x, z| hell_ground(wg.seed, x, z).height;
                check(&f, &|x, z| footing([top(x, z)], f.at.y as i64));
            }
        });
        println!("{hang} of {feet} columns under feet are open");
        assert!(feet > 100, "{feet} columns");
        assert_eq!(hang, 0, "of {feet}");
    }
}
