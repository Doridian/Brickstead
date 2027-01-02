//! The water in a section, and the other fluids: their surfaces, and how
//! much of the swell those have.

use std::collections::{BTreeMap, HashMap};

use brickstead_common::colour::is_clear;
use brickstead_common::lattice::{SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::water::{CELL, COLS, FILM, Fluid, HEIGHT, LEAP, Q, Span, Water};
use brickstead_common::world::{Brick, World};
use brickstead_worldgen::{SEA_LEVEL, swell};
use glam::I64Vec3;

use super::reach::{Reach, SIZES, Walls};
use super::side::{Emitter, Planes, Rect};
use super::{Quad, pack_pos};
use crate::glide::{Gliding, MOST};
use crate::trails::Falls;

/// The world's seed, for the rivers' currents (`rivers.rs`); `u64::MAX`
/// until a world is open.
pub static RIVER_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// How far down (units) from one of the columns at a corner to another
/// water still runs as a smooth sheet. Past that it falls free.
const SLOPE: i64 = 160;
/// Like `LEAP`, for what has run there: as it falls over an edge the cells under
/// that are wet too, so there's no more of a gap than a step or two.
const STEP: i64 = 24;
/// Water with air in it (`Piece::falls`) for more than this far (units) is a
/// fall, standing on the pool at its foot; less, and it's one with that.
const FREE: i64 = 24;
/// Where some fell a moment ago it's one with that over gaps twice as tall: it
/// falls by up to 32 units from one word of the server to the next.
const FELL: i64 = 2 * FREE;
/// Water no deeper than this (units) is a sheet.
const THIN: i64 = 8;
/// The same of lava, which has a thick front.
const THICK: i64 = 12;
/// How far it goes down there for it to be white.
const FALLS: i64 = 16;
/// Lava told to run this fast (`creeping.rs` in the server) is as hot as it
/// gets.
const HOTTEST: f32 = 190.0;
/// How far (units) under what it lies on a thin sheet is drawn at its edge:
/// less than a plate, or it would be seen under a floor of those.
const DIVES: i64 = 3;
/// Water drawn off its level by less than this (units) lies still.
const STILL: f32 = 0.25;
/// How far up and down (units) the water meeting at a corner is looked at.
const SLOPE_SEEN: i64 = 3 * SLOPE;
/// In the upper bits of a top that isn't the sea's: it has a current
/// (`top_bits`).
const RUNS: u16 = 1 << 15;
/// In those of a wall: its top moves, by half units in six bits (signed) at
/// each end (`move_walls`).
const MOVING: u16 = 1 << 13;
/// That its top slants, and which of `Slopes::slants` says how in the bits up to
/// `STANDS` of side.rs.
const SLANTED: u16 = 1 << 15;
/// Most of those a section has: the rest go up to where they're lowest.
const MOST_SLANTED: usize = 1 << 14;
/// The face of a quad that isn't one, but says how the one before it moves
/// (`MOVES` in terrain.wgsl).
pub(crate) const MOVES: u32 = 7;
const SECTION_TOP: i32 = brickstead_common::lattice::SECTION_SIZE;

impl Quad {
    /// What goes after a quad of water that moves: how far (units) its
    /// corners are drawn over where they are, in the shader's order, quarter
    /// units in eight bits each where other quads have their place; how much
    /// they foam, in sixteenths; and when that is (`Gliding::stamp`).
    fn moves(lift: [f32; 4], foam: [f32; 4], stamp: u32) -> Self {
        let bits = |v: f32| ((v.clamp(-MOST, MOST) * 4.0).round() as i32 + 128) as u32;
        let much = |v: f32| (v.clamp(0.0, 1.0) * 15.0).round() as u32;
        let pack = |f: &dyn Fn(usize) -> u32, by: usize| (0..4).map(|k| f(k) << (by * k)).sum();
        Quad {
            pos: pack(&|k| bits(lift[k]), 8),
            size: pack(&|k| much(foam[k]), 4) | MOVES << 20,
            colour: brickstead_common::colour::WATER.0 as u32 | stamp << 16,
        }
    }

    /// What's left of wall `q` of water under a top that slants: this high at
    /// either end, and `wide`. Sides say their size in bits tops have theirs
    /// in, with 27 set as in those (`slope`); their width goes where others
    /// have their edges.
    fn slanted(q: Quad, tops: [i32; 2], wide: i32) -> Self {
        let [a, b] = tops.map(|t| t.clamp(0, 1023) as u32);
        Quad {
            pos: q.pos,
            size: a | b << 10 | q.size & 7 << 20 | (wide as u32 & 15) << 23 | 1 << 27,
            colour: q.colour & 0xffff,
        }
    }

    /// Whether it's only there to say how another moves.
    pub(crate) fn is_moves(&self) -> bool {
        self.size >> 20 & 7 == MOVES
    }

    /// A stud of water's top with its corner at `p`, each of its corners
    /// (in the shader's order) as far over `p` as `corners` has it: eight bits
    /// each, in the bits other quads have their sides and `top_bits` in.
    /// Bit 27 of `size` says so, and those over it which of them are where
    /// it falls. `thin`: it's lava no deeper than a tongue of it, not a pool, or
    /// water that's only a sheet or falls, whatever is seen behind it.
    /// (`part` has it smaller.)
    fn slope(
        p: [i32; 3],
        corners: [(i32, bool); 4],
        (fluid, river, thin): (Fluid, bool, bool),
    ) -> Self {
        let r = corners.map(|(r, _)| (r + 128).clamp(0, 255) as u32);
        let falls: u32 = (0..4).map(|k| (corners[k].1 as u32) << k).sum();
        Quad {
            pos: pack_pos(p),
            size: r[0] | r[1] << 8 | (r[2] & 15) << 16 | 2 << 20 | 1 << 27 | falls << 28,
            colour: fluid.colour().0 as u32
                | (r[2] >> 4) << 16
                | r[3] << 20
                | (thin as u32) << 28
                | (river as u32) << 31,
        }
    }
}

impl Quad {
    /// That `slope`, but only so big (along x and z), as one of `SIZES`: which, in
    /// bits 23 to 25 of `size`, and 26 with the two at 29 of `colour`.
    fn part(mut self, size: [usize; 2]) -> Self {
        let [x, z] = size.map(|s| SIZES.iter().position(|k| *k == s).unwrap_or(0) as u32);
        self.size |= z << 23 | (x & 1) << 26;
        self.colour |= (x >> 1) << 29;
        self
    }
}

/// The faces of section `pos`'s water that don't meet more water, as
/// emitters on `planes`: a column's top unless water goes on above it, its
/// bottom, and its sides where the column beside it isn't wet. Levels in
/// steps of `1 / Q` unit are drawn to the nearest unit.
///
/// Where water steps down from column to column (a fall, a stream down a
/// slope) it's drawn as one smooth sheet: the columns meeting at a corner
/// share its height, and there's no wall between them. Such tops are given
/// back as quads of their own (`slope`), with what `fit_walls` needs.
pub(super) fn water_faces(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    planes: &mut Planes,
    glide: &Gliding,
) -> Slopes {
    let none = Slopes {
        quads: Vec::new(),
        slants: Vec::new(),
    };
    let Some(section) = world.section(pos) else {
        return none;
    };
    let n = COLS as i64;
    let origin = pos.origin();
    let mut faces = WaterFaces {
        reg,
        world,
        water: section.water(),
        origin,
        sx: pos.0.x as i64 * n,
        sz: pos.0.z as i64 * n,
        base: origin.y * Q,
        sea: SEA_LEVEL - origin.y,
        seen: HashMap::new(),
        near: HashMap::new(),
        of: Fluid::Water,
        planes,
        glide,
        fell: glide.fell.columns(),
        slopes: none,
        reaches: BTreeMap::new(),
    };
    let columns = section.water().columns().flat_map(|(x, z, spans)| {
        Fluid::ALL
            .into_iter()
            .filter(|f| spans.iter().any(|s| s.fluid == *f))
            .map(move |f| (x, z, f))
    });
    // (And those it only fell down a moment ago.)
    let fell = (faces.fell.keys().copied()).filter(|&(x, z)| {
        let inside = (0..n).contains(&x) && (0..n).contains(&z);
        let wet = |s: &Span| s.fluid == Fluid::Water;
        inside && !(section.water().column(x as usize, z as usize).iter()).any(wet)
    });
    let mut fell: Vec<_> = fell
        .map(|(x, z)| (x as usize, z as usize, Fluid::Water))
        .collect();
    fell.sort_unstable_by_key(|c| (c.1, c.0));
    for (x, z, fluid) in columns.chain(fell) {
        faces.of = fluid;
        for piece in faces.pieces(fluid, x as i64, z as i64, 0, TOP) {
            faces.add(x, z, fluid, piece);
        }
    }
    faces.fill_reaches();
    faces.slopes
}

/// The height of a section, in its water's steps.
const TOP: i64 = HEIGHT as i64;

/// `v` steps of water to the nearest unit.
fn unit(v: i64) -> i32 {
    ((v + Q / 2).div_euclid(Q)) as i32
}

/// Part of a run of fluid (section steps): what lies in a column, or what
/// falls down it onto that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    lo: i64,
    hi: i64,
    falls: bool,
    /// Whether it has run there, rather than being the land's.
    loose: bool,
}

impl Piece {
    /// Whether the water of two columns side by side (in units) goes on from
    /// one to the other. A fall does so only at its top, with what comes over
    /// the edge: what's at its foot isn't drawn up to that.
    fn meets(&self, o: &Piece) -> bool {
        if self.falls || o.falls {
            return (self.hi - o.hi).abs() <= STEP;
        }
        let leap = if self.loose || o.loose { STEP } else { LEAP };
        self.lo <= o.hi + leap && o.lo <= self.hi + leap
    }
}

/// One run of fluid in a column, as [`WaterFaces`] draws it.
struct Run {
    fluid: Fluid,
    x: i64,
    z: i64,
    lo: i64,
    hi: i64,
    /// Its `Emitter::fluid`.
    bits: u16,
    /// Whether its underside shows.
    surface: bool,
    /// Its top's corners, where it's not flat (in `Quad::slope`'s order: u
    /// is z, v is x).
    slope: Option<[Corner; 4]>,
}

/// Where the water of up to four columns meets.
#[derive(Clone, Copy, Default)]
struct Corner {
    /// The height (section units) they share; none if they don't go
    /// together, and each column keeps its own.
    height: Option<i64>,
    /// Whether it goes down there by so much that it's white; of lava, whether
    /// its edge is there.
    falls: bool,
    /// How far over that it's drawn, and how much it foams (`glide.rs`); how
    /// hot it is, if it's lava.
    lift: f32,
    foam: f32,
}

impl Corner {
    /// Whether that's to be seen.
    fn moves(&self) -> bool {
        self.lift != 0.0 || self.foam > 0.0
    }
}

/// How the top of a wall slants: its height (section units) at either end, and
/// how far over that it's drawn.
pub(super) struct Slant {
    tops: [i64; 2],
    lift: [f32; 2],
}

/// Water's faces that aren't on [`Planes`]: its tops that aren't flat, and how
/// walls on those end there.
pub(super) struct Slopes {
    pub quads: Vec<Quad>,
    slants: Vec<Slant>,
}

/// Have the walls among `quads` follow the tops they end at, where those
/// slant (`SLANTED`) or move (`MOVING`).
pub(super) fn fit_walls(quads: &mut Vec<Quad>, slopes: &Slopes, stamp: u32) {
    const STANDS: u16 = 0x4000;
    let [water, lava] = [Fluid::Water, Fluid::Lava].map(|f| f.colour().0);
    let fits = |q: &Quad| {
        let (face, bits) = (q.size >> 20 & 7, (q.colour >> 16) as u16);
        let side = [water, lava].contains(&(q.colour as u16)) && face / 2 != 1;
        (side && bits & STANDS == 0 && bits & (SLANTED | MOVING) != 0).then_some((face, bits))
    };
    if !quads.iter().any(|q| fits(q).is_some()) {
        return;
    }
    // Across x faces u is up, across z ones v.
    let moves = |face: u32, [a, b]: [f32; 2]| {
        let lift = if face < 2 {
            [0.0, a, b, 0.0]
        } else {
            [0.0, 0.0, b, a]
        };
        (a != 0.0 || b != 0.0).then(|| Quad::moves(lift, [0.0; 4], stamp))
    };
    let mut out = Vec::with_capacity(quads.len() + quads.len() / 4);
    let mut slanted = Vec::new();
    for mut q in std::mem::take(quads) {
        match fits(&q) {
            None => out.push(q),
            Some((_, bits)) if bits & SLANTED != 0 => slanted.push(Part::of(q, bits & !SLANTED)),
            Some((face, bits)) => {
                q.colour &= 0xffff;
                out.push(q);
                // (Six bits, signed.)
                let half = |v: u16| ((v as i16) << 10 >> 10) as f32 / 2.0;
                out.extend(moves(face, [half(bits & 63), half(bits >> 6 & 63)]));
            }
        }
    }
    // (One wall may have come cut in two, one part on the other: a slant that
    // goes through both has to be cut off them as one.)
    slanted.sort_unstable_by_key(|p| (p.which, p.along, p.low));
    slanted.dedup_by(|p, under| {
        let on = (p.which, p.along, p.wide) == (under.which, under.along, under.wide)
            && p.low == under.low + under.tall;
        if on {
            under.tall += p.tall;
        }
        on
    });
    for p in slanted {
        let slant = &slopes.slants[p.which as usize];
        let from = p.along % UNITS_PER_STUD;
        let [c0, c1] = slant.tops.map(|t| t as i32);
        let top = |at: i32| (c0 + (c1 - c0) * at / UNITS_PER_STUD - p.low).clamp(0, p.tall);
        let tops = [top(from), top(from + p.wide)];
        if tops != [0, 0] {
            out.push(Quad::slanted(p.quad, tops, p.wide));
            out.extend(moves(p.quad.size >> 20 & 7, slant.lift));
        }
    }
    *quads = out;
}

/// What bricks leave to be seen of a wall that slants, or a part of that.
struct Part {
    quad: Quad,
    /// Which of `Slopes::slants`.
    which: u16,
    /// Where it starts along the wall and how wide it is, and the same up.
    along: i32,
    wide: i32,
    low: i32,
    tall: i32,
}

impl Part {
    fn of(quad: Quad, which: u16) -> Self {
        let (u, v) = ((quad.size & 1023) as i32, (quad.size >> 10 & 1023) as i32);
        let across_x = (quad.size >> 20 & 7) < 2;
        let (tall, wide) = if across_x { (u, v) } else { (v, u) };
        let along = (quad.pos >> if across_x { 20 } else { 0 }) & 1023;
        Part {
            quad,
            which,
            along: along as i32,
            wide,
            low: (quad.pos >> 10 & 1023) as i32,
            tall,
        }
    }
}

/// Aether from the first to the second (steps), and whether it rises free.
type AetherRun = (i64, i64, bool);

/// [`water_faces`] at work on a section.
struct WaterFaces<'a> {
    reg: &'a ShapeRegistry,
    world: &'a World,
    water: &'a Water,
    origin: I64Vec3,
    /// The section's first column, and its bottom in steps.
    sx: i64,
    sz: i64,
    base: i64,
    /// The sea's height over the section's bottom (units).
    sea: i64,
    /// Aether's runs by column, with whether they rise free, and water's as
    /// seen from a height, as they've been looked up.
    seen: HashMap<(i64, i64), Vec<AetherRun>>,
    near: HashMap<(i64, i64, i64, Fluid), Vec<Piece>>,
    /// Which of them is being drawn.
    of: Fluid,
    planes: &'a mut Planes,
    glide: &'a Gliding,
    /// Where water fell a moment ago, by column.
    fell: HashMap<(i64, i64), Vec<Falls>>,
    slopes: Slopes,
    /// Where what runs goes on into what holds it in (`reach`): by column and
    /// about how high.
    reaches: BTreeMap<(i64, i64, i64, Fluid), Reach>,
}

impl WaterFaces<'_> {
    /// Runs of `fluid` in column (x, z) (section-local, may be outside the
    /// section) between `lo` and `hi`, local steps, natural or not. Falling
    /// (aether: rising), a stream's cells are only part full (`flow.rs`), each
    /// with air over what it holds: that's one run, however thin it is.
    fn runs(&self, fluid: Fluid, x: i64, z: i64, lo: i64, hi: i64) -> Vec<(i64, i64)> {
        (self.joined(fluid, x, z, lo, hi).into_iter())
            .map(|(p, _)| (p.lo.max(lo), p.hi.min(hi)))
            .filter(|(a, b)| a < b)
            .collect()
    }

    /// [`runs`](Self::runs), with water that falls free apart from what it
    /// falls onto.
    fn pieces(&self, fluid: Fluid, x: i64, z: i64, lo: i64, hi: i64) -> Vec<Piece> {
        let mut out = Vec::new();
        for (p, foot) in self.joined(fluid, x, z, lo, hi) {
            let falls = !fluid.rises() && (p.falls || p.hi - foot > FREE * Q);
            let parts = if falls {
                [
                    Some(Piece {
                        hi: foot,
                        falls: false,
                        ..p
                    }),
                    Some(Piece {
                        lo: foot,
                        falls,
                        ..p
                    }),
                ]
            } else {
                [Some(p), None]
            };
            out.extend(parts.into_iter().flatten().filter_map(|p| {
                let (lo, hi) = (p.lo.max(lo), p.hi.min(hi));
                (lo < hi).then_some(Piece { lo, hi, ..p })
            }));
        }
        out
    }

    /// Runs of `fluid` in column (x, z) that reach between `lo` and `hi`,
    /// each with how high up it there's no air in it. They go on a little
    /// past those. What falls thin leaves cells empty between its drops, so it's
    /// joined over those too, if there's no brick in between; it `falls` then.
    fn joined(&self, fluid: Fluid, x: i64, z: i64, lo: i64, hi: i64) -> Vec<(Piece, i64)> {
        let n = COLS as i64;
        let inside = (0..n).contains(&x) && (0..n).contains(&z) && lo >= 0 && hi <= TOP;
        let own = || {
            (self.water.column(x as usize, z as usize).iter())
                .filter(|s| s.fluid == fluid)
                .map(|s| (s.lo as i64, s.hi as i64, s.natural))
        };
        // (Whether one may go on past the section's edge over such a gap.)
        let part = |v: i64| (1..CELL).contains(&v);
        let near = |v: i64| (0..FREE * Q).contains(&v);
        let clear = |from: i64, to: i64| {
            (unit(from)..unit(to))
                .step_by(UNITS_PER_PLATE as usize)
                .all(|y| !self.solid(x, z, y as i64, |_| true))
        };
        // Of what fell lately only what's sure to have fallen: it hung in the air, or
        // was in drops (and not just a pool going up and down).
        let fell = self.fell.get(&(x, z)).filter(|_| fluid == Fluid::Water);
        let fell: Vec<(i64, i64)> = (fell.into_iter().flatten())
            .filter(|&&(a, b, foot, drops)| {
                let under = unit(foot) as i64 - 1;
                // (A pool goes on below the section's border, where it's cut.)
                let (w, at) = (self.world, self.base + foot);
                let wet = || {
                    !w.fluid_spans(self.sx + x, self.sz + z, at - 1, at)
                        .is_empty()
                };
                let hung = || !self.solid(x, z, under, |_| true) && !wet();
                (drops && b - a >= 2 * CELL || hung()) && clear(a, b)
            })
            .map(|&(a, b, ..)| (a, b))
            .collect();
        let most = if fell.is_empty() { FREE } else { FELL } * Q;
        let mut out: Vec<(Piece, i64)> = Vec::new();
        let mut join = |(a, mut b, natural): (i64, i64, bool), fell: bool| {
            // (A film that runs is seen, however thin.)
            if !fluid.rises() && !natural && b - a >= FILM {
                b = b.max(a + Q);
            }
            match out.last_mut() {
                Some((l, foot)) if a - l.hi < CELL => {
                    if fell {
                        l.falls |= b > l.hi;
                    } else if a <= l.hi && *foot == l.hi {
                        *foot = b.max(l.hi);
                    }
                    l.hi = l.hi.max(b);
                    l.loose |= !natural;
                }
                Some((l, _))
                    if fluid == Fluid::Water && !natural && a - l.hi < most && clear(l.hi, a) =>
                {
                    l.hi = b;
                    l.loose = true;
                    l.falls = true;
                }
                _ => out.push((
                    Piece {
                        lo: a,
                        hi: b,
                        falls: fell,
                        loose: !natural,
                    },
                    if fell { a } else { b },
                )),
            }
        };
        // (Nor if it's in drops at its edge, as those may be a fall's.)
        let whole = |(a, b, natural): (i64, i64, bool)| {
            let drops = fluid == Fluid::Water && !natural && (near(a) || near(TOP - b));
            !(drops || part(a) || part(TOP - b) || a == 0 && part(b) || b == TOP && part(TOP - a))
        };
        if inside && fell.is_empty() && own().all(whole) {
            own().for_each(|s| join(s, false));
        } else {
            // (Far enough to tell a fall from a step.)
            let past = most + CELL;
            let (from, to) = (self.base + lo - past, self.base + hi + past);
            let spans = self.world.fluid_spans(self.sx + x, self.sz + z, from, to);
            let mut all: Vec<_> = (spans.into_iter().filter(|s| s.3 == fluid))
                .map(|s| ((s.0 - self.base, s.1 - self.base, s.2), false))
                .collect();
            if !fell.is_empty() {
                all.extend(fell.into_iter().map(|(a, b)| ((a, b, false), true)));
                all.sort_unstable();
            }
            all.into_iter().for_each(|(s, fell)| join(s, fell));
        }
        out
    }

    /// Aether that rises free fades out towards its top: how high that is
    /// over the section's bottom (units), and a bit to say so.
    fn fade(&self, x: i64, z: i64, hi: i64) -> u16 {
        let stud = UNITS_PER_STUD;
        let reach = brickstead_common::water::RISE * Q;
        let top = match self.runs(Fluid::Aether, x, z, hi - 1, hi + reach).first() {
            Some(&(a, b)) if a < hi => b,
            _ => hi,
        };
        let y = (self.base + top).div_euclid(Q);
        let (wx, wz) = ((self.sx + x) * stud as i64, (self.sz + z) * stud as i64);
        let over = brickstead_common::lattice::WorldBox {
            min: I64Vec3::new(wx, y, wz),
            max: I64Vec3::new(wx + stud as i64, y + 4, wz + stud as i64),
        };
        let mut held = false;
        self.world.query(self.reg, over, |_, _| held = true);
        if held {
            0
        } else {
            1 << 15 | (top.div_euclid(Q)).clamp(0, 2047) as u16
        }
    }

    /// Aether's surface, hanging under it, moves in waves: how far each of
    /// its corners (between four columns, at height `y`) may, in sevenths.
    /// Not where it's only a film, nor where it rises free.
    fn share(&mut self, x: i64, z: i64, y: i64) -> u16 {
        let top = TOP;
        const NEAR: i64 = 44 * Q;
        const DEEP: i64 = 36 * Q;
        let mut least = 7;
        for (x, z) in [(x - 1, z - 1), (x, z - 1), (x - 1, z), (x, z)] {
            if !self.seen.contains_key(&(x, z)) {
                let all = self
                    .runs(Fluid::Aether, x, z, -2 * NEAR, top + 2 * NEAR)
                    .into_iter()
                    .map(|(lo, hi)| (lo, hi, self.fade(x, z, hi) != 0))
                    .collect();
                self.seen.insert((x, z), all);
            }
            let all = &self.seen[&(x, z)];
            for &(lo, hi, free) in all.iter().filter(|r| (r.0 - y).abs() <= NEAR) {
                let deep = if free { 0 } else { (hi - lo) * 7 / DEEP };
                least = least.min(deep);
            }
        }
        least.max(0) as u16
    }

    /// Whether a brick lies on the water's top at `y` in column (x, z).
    fn covered(&self, x: i64, z: i64, y: i64) -> bool {
        self.solid(x, z, y, |_| true)
    }

    /// Whether there's something of a brick in column (x, z) at `y`, of those
    /// that are `of`. (By its boxes: water runs in what's hollow, too.)
    fn solid(&self, x: i64, z: i64, y: i64, of: impl Fn(&Brick) -> bool) -> bool {
        self.shape_at(x, z, y, of).0
    }

    /// Whether what's in column (x, z) at `y` may look smaller than the boxes
    /// it's taken for: it's round, or slopes.
    fn rounder(&self, x: i64, z: i64, y: i64) -> bool {
        let (there, full) = self.shape_at(x, z, y, |b| !is_clear(b.kind.colour));
        there && !full
    }

    /// Whether there's something of a brick as `solid` has it, and whether
    /// one is there that fills its boxes.
    fn shape_at(&self, x: i64, z: i64, y: i64, of: impl Fn(&Brick) -> bool) -> (bool, bool) {
        let stud = UNITS_PER_STUD;
        let (wx, wz) = ((self.sx + x) * stud as i64, (self.sz + z) * stud as i64);
        let y = self.origin.y + y;
        let over = brickstead_common::lattice::WorldBox {
            min: I64Vec3::new(wx, y, wz),
            max: I64Vec3::new(wx + stud as i64, y + 1, wz + stud as i64),
        };
        let (mut found, mut full) = (false, false);
        self.world.query(self.reg, over, |_, b| {
            let shape = self.reg.get(b.kind.shape);
            if let Some(s) = shape.filter(|s| !s.is_soft() && of(&b)) {
                let meets = |x: UnitBox| x.to_world(b.pos).intersects(over);
                found |= s.placed_boxes(b.orient).any(meets);
                full |= s.placed_solid(b.orient).any(meets);
            }
        });
        (found, full)
    }

    /// Whether that bit of water in column (x, z) is only on its way down
    /// beside a fall, which goes on over and under it: there are such now and
    /// then, and they'd look like bricks of it.
    fn is_drop(&self, x: i64, z: i64, piece: Piece) -> bool {
        let Piece { lo, hi, .. } = piece;
        hi - lo < 2 * CELL
            && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
                let (lo, hi) = (lo - CELL, hi + CELL);
                let beside = self.runs(self.of, x + dx, z + dz, lo, hi);
                beside == [(lo, hi)]
            })
            && (1..=2).all(|under| !self.solid(x, z, unit(lo) as i64 - under, |_| true))
    }

    /// Whether the water in column (x, z) is on its way down at `y` (units),
    /// rather than deep there: it's open to a side, where it couldn't stand.
    /// (What falls from a full spring has no air in it to tell it by.)
    fn comes_down(&self, x: i64, z: i64, y: i64) -> bool {
        [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
            let (x, z) = (x + dx, z + dz);
            self.runs(self.of, x, z, (y - 1) * Q, y * Q).is_empty()
                && !self.solid(x, z, y - 1, |_| true)
        })
    }

    /// The surface whose corners `c` has, of what runs in column (x, z) with
    /// its top at `own`: where what holds it in may look smaller than its
    /// boxes, it goes on into that, and ends where that's really seen to
    /// begin. Otherwise it would end a stud at a time, short of it.
    fn reach(&mut self, (x, z): (i64, i64), own: i64, c: [Corner; 4]) {
        let n = COLS as i64;
        let corners = [(0, 0), (0, 1), (1, 1), (1, 0)];
        for (dx, dz) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz))) {
            let (bx, bz) = (x + dx, z + dz);
            if (dx, dz) == (0, 0) || !(0..n).contains(&bx) || !(0..n).contains(&bz) {
                continue;
            }
            let wet = (own * Q - 2 * CELL, own * Q + 2 * CELL);
            if !self.rounder(bx, bz, own) || !self.runs(self.of, bx, bz, wet.0, wet.1).is_empty() {
                continue;
            }
            // (Two sheets one over the other in a column are further apart.)
            let near = (bx, bz, own.div_euclid(2 * STEP), self.of);
            let known = self.reaches.entry(near).or_default();
            for (k, (ex, ez)) in corners.into_iter().enumerate() {
                let of_ours = corners
                    .iter()
                    .position(|&(cx, cz)| (x + cx, z + cz) == (bx + ex, bz + ez));
                if let Some(i) = of_ours {
                    let h = c[i].height.unwrap_or(own);
                    let old = &mut known.heights[k];
                    *old = Some(old.map_or(h, |o| o.max(h)));
                }
            }
            match (dx, dz) {
                (_, 0) => known.sides[usize::from(dx < 0)] = true,
                (0, _) => known.sides[2 + usize::from(dz < 0)] = true,
                _ => {}
            }
        }
    }

    /// Draw those.
    fn fill_reaches(&mut self) {
        let stud = UNITS_PER_STUD;
        for ((x, z, _, fluid), reach) in std::mem::take(&mut self.reaches) {
            let all = || reach.heights.iter().flatten().map(|h| *h as i32);
            let (Some(low), Some(high)) = (all().min(), all().max()) else {
                continue;
            };
            let walls = self.walls(x, z, (low - 1, high + 1));
            let lava = fluid == Fluid::Lava;
            let (x, z) = (x as i32 * stud, z as i32 * stud);
            for p in reach.parts(&walls) {
                let at = [x + p.at[0] as i32, high, z + p.at[1] as i32];
                let corners = p.heights.map(|h| (h - high, lava));
                let quad = Quad::slope(at, corners, (fluid, true, lava));
                self.slopes.quads.push(quad.part(p.size));
            }
        }
    }

    /// What's seen of bricks in column (x, z) at such heights.
    fn walls(&self, x: i64, z: i64, (low, high): (i32, i32)) -> Walls {
        let stud = UNITS_PER_STUD as i64;
        let corner = self.origin + I64Vec3::new(x * stud, 0, z * stud);
        let over = brickstead_common::lattice::WorldBox {
            min: corner + I64Vec3::new(-5, low as i64, -5),
            max: corner + I64Vec3::new(stud + 5, high as i64, stud + 5),
        };
        let mut walls = Walls::default();
        self.world.query(self.reg, over, |_, b| {
            if let Some(s) = self.reg.get(b.kind.shape).filter(|s| !s.is_soft()) {
                let at = (b.pos - corner).as_ivec3();
                walls.add(s, b.orient, at, (low, high));
            }
        });
        walls
    }

    /// What's in column (x, z) that may meet what has its top at `y` beside it,
    /// in units.
    fn near(&mut self, x: i64, z: i64, y: i64) -> &[Piece] {
        let key = (x, z, y, self.of);
        if !self.near.contains_key(&key) {
            let (lo, hi) = ((y - SLOPE_SEEN) * Q, (y + SLOPE_SEEN) * Q);
            let there = self
                .pieces(self.of, x, z, lo, hi)
                .into_iter()
                .map(|p| Piece {
                    lo: unit(p.lo) as i64,
                    hi: unit(p.hi) as i64,
                    ..p
                });
            let there = there.filter(|p| p.lo < p.hi).collect();
            self.near.insert(key, there);
        }
        &self.near[&key]
    }

    /// How much of what's round corner (gx, gz) of a tongue of lava, a stud on,
    /// is its like at about `y`, 0 to 1: less by its edges, where it's colder.
    fn within(&mut self, (gx, gz): (i64, i64), y: i64) -> f32 {
        let round = (-2..2).flat_map(|dx| (-2..2).map(move |dz| (dx, dz)));
        let outer = round.filter(|&(dx, dz)| !(-1..1).contains(&dx) || !(-1..1).contains(&dz));
        let there = |f: &mut Self, (dx, dz): (i64, i64)| {
            let near = f.near(gx + dx, gz + dz, y);
            near.iter().any(|p| (p.hi - y).abs() <= STEP)
        };
        outer.filter(|&d| there(self, d)).count() as f32 / 12.0
    }

    /// How the water with its top at `y` in one of the four columns at a
    /// corner meets what's in the others.
    fn corner(&mut self, gx: i64, gz: i64, y: i64) -> Corner {
        let sea = self.sea;
        let mut all: Vec<(usize, Piece)> = Vec::new();
        for (k, (x, z)) in [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)]
            .into_iter()
            .enumerate()
        {
            let there = self.near(x, z, y);
            all.extend(there.iter().map(|&p| (k, p)));
        }
        // What touches the one at `y`, and what touches that.
        let mut one: Vec<(usize, Piece)> = Vec::new();
        let Some(start) = all.iter().position(|r| r.1.hi == y) else {
            return Corner::default();
        };
        one.push(all.swap_remove(start));
        let mut i = 0;
        while i < one.len() {
            let r = one[i];
            let mut j = 0;
            while j < all.len() {
                if all[j].0 != r.0 && all[j].1.meets(&r.1) {
                    one.push(all.swap_remove(j));
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        let own = one[0];
        let ends = |one: &[(usize, Piece)]| {
            let tops = || one.iter().map(|r| r.1.hi);
            (tops().min().unwrap_or(y), tops().max().unwrap_or(y))
        };
        let (lo, hi) = ends(&one);
        let at = |k: usize| [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)][k];
        // How those move, all together.
        let lava = self.of == Fluid::Lava;
        let moving = |one: &[(usize, Piece)]| {
            if self.glide.is_empty() && !lava {
                return (0.0, 0.0);
            }
            let (mut lift, mut foam) = (0.0, 0.0f32);
            for r in one {
                let (x, z) = at(r.0);
                let (l, f) = (self.glide).at(self.sx + x, self.sz + z, self.origin.y + r.1.hi);
                lift += l;
                foam += if lava { self.heat(x, z, r.1.hi) } else { f };
            }
            let (lift, foam) = (lift / one.len() as f32, foam / one.len() as f32);
            // (Each corner says for itself whether it moves enough to be seen: by
            // the whole tile, one would move and the flat one beside it not, with
            // a crack between them to be seen from under water.)
            (if lift.abs() < STILL { 0.0 } else { lift }, foam)
        };
        let apart = |lo: i64, hi: i64| {
            let (lift, foam) = moving(&[own]);
            Corner {
                height: None,
                falls: hi - lo > FALLS,
                lift,
                foam,
            }
        };
        // What's further down in a column, under a ledge, isn't what meets
        // the others at the surface.
        let all = one.clone();
        one.retain(|r| !all.iter().any(|o| o.0 == r.0 && o.1.hi > r.1.hi));
        if !one.contains(&own) {
            return apart(lo, hi);
        }
        let (lo, hi) = ends(&one);
        // Nor is what comes down on it from high up: that falls into it, and
        // the rest go together without. (By the lowest, so that they agree.)
        if hi - lo > SLOPE {
            one.retain(|r| r.1.hi <= lo + SLOPE);
            if !one.contains(&own) {
                return apart(lo, hi);
            }
        }
        let (lo, hi) = ends(&one);
        // (One going up past what's looked at would look different from the
        // columns beside it, and they all have to agree.)
        if hi - lo > SLOPE || one.iter().any(|r| r.1.hi >= y + SLOPE_SEEN) {
            return apart(lo, hi);
        }
        // The sea stays as it is, and what runs into it comes down to it.
        if !lava && one.iter().any(|r| r.1.hi == sea) {
            return Corner {
                height: Some(sea),
                falls: hi - lo > FALLS,
                ..Corner::default()
            };
        }
        // (So does the land's lava.)
        if let Some(r) = one.iter().find(|r| lava && !r.1.loose) {
            return Corner {
                height: Some(r.1.hi),
                ..Corner::default()
            };
        }
        let n = one.len() as i64;
        if hi > lo
            && one
                .iter()
                .any(|r| self.covered(at(r.0).0, at(r.0).1, r.1.hi))
        {
            return apart(lo, hi);
        }
        // At its edge a thin sheet runs out: it ends where it meets the floor
        // that goes on beside it, and has no side a stud wide.
        let thin = if lava { THICK } else { THIN };
        let loose = one.iter().all(|r| r.1.loose && r.1.hi - r.1.lo <= thin);
        if loose && n < 4 {
            let here = |k: usize| one.iter().any(|r| r.0 == k);
            let bed = one.iter().map(|r| r.1.lo).min().unwrap_or(lo);
            let open = (0..4).any(|k| {
                // (Columns 1 and 2 on are the ones right beside one.)
                let beside = here(k ^ 1) || here(k ^ 2);
                let solid = |y: i64| self.solid(at(k).0, at(k).1, y, |_| true);
                !here(k) && beside && !solid(lo) && (solid(bed - 1) || solid(bed - 5))
            });
            if open {
                let beds = one.iter().map(|r| r.1.lo).sum::<i64>().div_euclid(n);
                let (lift, foam) = moving(&one);
                return Corner {
                    height: Some(beds - DIVES),
                    falls: lava || hi - lo > FALLS,
                    // (Nor is it drawn lower than that on its way up.)
                    lift: lift.max(0.0),
                    foam,
                };
            }
        }
        // Where there's only what's on its way down it's white: from the edge it
        // came over it gets so by here, and not at once at its side.
        let down = !lava
            && n < 4
            && one.iter().all(|&(k, p)| {
                let deep = p.loose && p.hi - p.lo > THICK;
                deep && (p.falls || self.comes_down(at(k).0, at(k).1, p.hi - THICK))
            });
        // (Clear of what it runs over.)
        let bed = one.iter().map(|r| r.1.lo).max().unwrap_or(lo);
        let mean = (one.iter().map(|r| r.1.hi).sum::<i64>() + n / 2).div_euclid(n);
        let (lift, foam) = moving(&one);
        Corner {
            height: Some(mean.max((bed + 3).min(hi))),
            falls: if lava { n < 4 } else { down || hi - lo > FALLS },
            lift,
            foam,
        }
    }

    /// How hot the lava with its top at `top` in column (x, z) is, 0 to 1: as
    /// it runs.
    fn heat(&self, x: i64, z: i64, top: i64) -> f32 {
        let top = (self.origin.y + top) * Q;
        (self.world.run_at(self.sx + x, self.sz + z, top))
            .map_or(0.0, |[x, z]| (x.hypot(z) / HOTTEST).min(1.0))
    }

    fn push(&mut self, face: u8, plane: i32, rect: Rect, fluid: Fluid, bits: u16) {
        self.planes.side(face, plane).emit.push(Emitter {
            rect,
            colour: fluid.colour().0,
            under: None,
            grain: 0,
            fluid: bits,
        });
    }

    /// The faces of a piece of `fluid` in column (cx, cz).
    fn add(&mut self, cx: usize, cz: usize, fluid: Fluid, piece: Piece) {
        let Piece { lo, hi, .. } = piece;
        let stud = UNITS_PER_STUD;
        let (x, z) = (cx as i64, cz as i64);
        let (x0, z0) = (cx as i32 * stud, cz as i32 * stud);
        let flat = Rect {
            u0: z0,
            v0: x0,
            u1: z0 + stud,
            v1: x0 + stud,
        };
        let (ul, uh) = (unit(lo), unit(hi));
        if uh <= ul {
            return;
        }
        if !fluid.rises() && piece.loose && self.is_drop(x, z, piece) {
            return;
        }
        let bits = if fluid == Fluid::Aether {
            self.fade(x, z, hi)
        } else {
            0
        };
        // (Unless it goes on past the section's top, or bottom.)
        let open_top = hi < TOP || self.runs(fluid, x, z, TOP, TOP + 1).is_empty();
        // Its top's corners, where it's not flat (in `Quad::slope`'s
        // order: u is z, v is x).
        let mut slope = None;
        let own = uh as i64;
        // (The land's lava stays as it is.)
        let sheet = fluid == Fluid::Water && own != self.sea || fluid == Fluid::Lava && piece.loose;
        // (A tongue of it has one look all over, where it lies flat too.)
        let shallow = piece.loose && own - ul as i64 <= THICK;
        let tongue = fluid == Fluid::Lava && shallow;
        let thin = tongue
            || fluid == Fluid::Water
                && piece.loose
                && (shallow || piece.falls || self.comes_down(x, z, own - THICK));
        if open_top && sheet {
            let c = [(x, z), (x, z + 1), (x + 1, z + 1), (x + 1, z)].map(|(gx, gz)| {
                let mut c = self.corner(gx, gz, own);
                if fluid == Fluid::Lava && c.foam > 0.0 {
                    c.foam *= 0.25 + 0.75 * self.within((gx, gz), c.height.unwrap_or(own));
                }
                c
            });
            if c.iter()
                .any(|c| c.height.is_some_and(|h| h != own || c.falls) || c.moves())
                // (Flat quads can't say that they're thin. A puddle shows its bed anyway.)
                || thin && !(shallow && fluid == Fluid::Water)
            {
                slope = Some(c);
            }
        }
        // What has run here runs on, by how it slopes (`runoff.rs`).
        let loose = (self.water.column(cx, cz).iter()).any(|s| {
            s.fluid == fluid
                && !fluid.rises()
                && !s.natural
                && (lo..hi).contains(&(s.hi as i64 - 1))
        });
        if loose && open_top && sheet && !piece.falls {
            self.reach((x, z), own, slope.unwrap_or_default());
        }
        if let Some(c) = slope {
            let at = self.origin + I64Vec3::new(x0 as i64, uh as i64, z0 as i64);
            let (wx, wz) = (at.x as f64 + 5.0, at.z as f64 + 5.0);
            let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
            let river = loose
                || seed != u64::MAX
                    && brickstead_worldgen::rivers::at(seed, wx, wz)
                        .is_some_and(|r| r.stands_at(at.y));
            self.slopes.quads.push(Quad::slope(
                [x0, uh, z0],
                c.map(|c| ((c.height.unwrap_or(own) - own) as i32, c.falls)),
                (fluid, river, thin),
            ));
            if c.iter().any(Corner::moves) {
                let stamp = self.glide.stamp();
                let moves = Quad::moves(c.map(|c| c.lift), c.map(|c| c.foam), stamp);
                self.slopes.quads.push(moves);
            }
        } else if open_top {
            let runs = loose && fluid == Fluid::Water && own != self.sea;
            self.push(2, uh, flat, fluid, bits | if runs { RUNS } else { 0 });
        }
        // (Nor where a fall meets its pool.)
        let pool = |p: &Piece| p.hi == lo;
        let surface = if piece.falls {
            !self.pieces(fluid, x, z, lo - CELL, lo).iter().any(pool)
        } else {
            lo > 0 || self.runs(fluid, x, z, -1, 0).is_empty()
        };
        let waves = fluid == Fluid::Aether;
        if surface {
            // (Its corners' shares, in the order the shader draws them:
            // u is z, v is x.)
            let bits = if waves {
                self.share(x, z, lo)
                    | self.share(x, z + 1, lo) << 3
                    | self.share(x + 1, z + 1, lo) << 6
                    | self.share(x + 1, z, lo) << 9
            } else {
                bits
            };
            self.push(3, ul, flat, fluid, bits);
        }
        self.sides(Run {
            fluid,
            x,
            z,
            lo,
            hi,
            bits,
            surface,
            slope,
        });
    }

    /// How high what's in column (x, z) is drawn at the corners `at`, whatever of it
    /// is near `lo` to `hi` (steps).
    fn edges(
        &mut self,
        (x, z): (i64, i64),
        at: [(i64, i64); 2],
        (lo, hi): (i64, i64),
    ) -> Vec<[i64; 2]> {
        let near = self.pieces(self.of, x, z, lo - LEAP * Q, hi + LEAP * Q);
        (near.iter())
            .map(|r| {
                let top = unit(r.hi) as i64;
                at.map(|(gx, gz)| self.corner(gx, gz, top).height.unwrap_or(top))
            })
            .collect()
    }

    /// The sides of a run, where the column beside it isn't wet.
    fn sides(&mut self, run: Run) {
        let stud = UNITS_PER_STUD;
        let Run {
            fluid,
            x,
            z,
            lo,
            hi,
            bits,
            surface,
            slope,
        } = run;
        let (x0, z0) = (x as i32 * stud, z as i32 * stud);
        let waves = fluid == Fluid::Aether;
        for (face, dx, dz) in [(0u8, 1i64, 0i64), (1, -1, 0), (4, 0, 1), (5, 0, -1)] {
            let beside = self.runs(fluid, x + dx, z + dz, lo, hi);
            // The parts of lo..hi not wet beside.
            let mut at = lo;
            let mut open = Vec::new();
            for (a, b) in beside.into_iter().chain([(hi, hi)]) {
                if a > at {
                    open.push((at, a));
                }
                at = at.max(b);
            }
            for (a, b) in open {
                let (mut ua, mut ub) = (unit(a), unit(b));
                // (A thin sheet's edge isn't seen against what holds it in,
                // rounder than its boxes as that may be.)
                let thin = !fluid.rises() && hi - lo <= THIN * Q;
                let mid = (ua as i64 + ub as i64) / 2;
                if thin && self.solid(x + dx, z + dz, mid, |b| !is_clear(b.kind.colour)) {
                    continue;
                }
                let mut bits = bits;
                let ends = match face {
                    0 => [(x + 1, z), (x + 1, z + 1)],
                    1 => [(x, z), (x, z + 1)],
                    4 => [(x, z + 1), (x + 1, z + 1)],
                    _ => [(x, z), (x + 1, z)],
                };
                if !fluid.rises() && a > lo {
                    // Down to where the water beside it has its edge, which
                    // may slope down from its top.
                    let top = ua as i64;
                    let edges = ends.map(|(gx, gz)| self.corner(gx, gz, top).height);
                    let under = edges.iter().flatten().min().copied().unwrap_or(top);
                    ua = ua.min(under as i32).max(unit(lo));
                }
                // (A flat one may be what the water beside it slopes up to.)
                if b == hi && slope.is_none() && !fluid.rises() {
                    let own = unit(hi) as i64;
                    let edges = self.edges((x + dx, z + dz), ends, (lo, hi));
                    if edges.contains(&[own, own]) {
                        continue;
                    }
                }
                if b == hi
                    && let Some(c) = slope
                {
                    // (Its corners along this side.)
                    let (ends, at) = match face {
                        0 => ([c[3], c[2]], [(x + 1, z), (x + 1, z + 1)]),
                        1 => ([c[0], c[1]], [(x, z), (x, z + 1)]),
                        4 => ([c[1], c[2]], [(x, z + 1), (x + 1, z + 1)]),
                        _ => ([c[0], c[3]], [(x, z), (x + 1, z)]),
                    };
                    if ends.iter().any(|c| c.lift.abs() >= 0.25) {
                        let half = |v: f32| (v * 2.0).round().clamp(-31.0, 31.0) as i32 as u16 & 63;
                        bits = MOVING | half(ends[0].lift) | half(ends[1].lift) << 6;
                    }
                    if let [Some(c0), Some(c1)] = ends.map(|c: Corner| c.height) {
                        // One sheet with the water beside it, if that comes
                        // to the same edge. (Under a ledge it may not.)
                        let edges = self.edges((x + dx, z + dz), at, (lo, hi));
                        if edges.contains(&[c0, c1]) {
                            continue;
                        }
                        // (Where it slants, as far as it's highest, to be
                        // cut to it once it's known what hides it.)
                        let slants = &mut self.slopes.slants;
                        let slant = c0 != c1 && slants.len() < MOST_SLANTED;
                        let top = if slant { c0.max(c1) } else { c0.min(c1) };
                        ub = (top as i32).min(SECTION_TOP);
                        if slant {
                            bits = SLANTED | slants.len() as u16;
                            slants.push(Slant {
                                tops: [c0, c1],
                                lift: ends.map(|c| c.lift),
                            });
                        }
                        if a > lo {
                            let under = edges.iter().flatten().filter(|&&e| e < ua as i64);
                            ua = under.fold(ua, |l, &e| l.min(e as i32)).max(unit(lo));
                        }
                    }
                }
                if ub <= ua {
                    continue;
                }
                let (plane, rect) = match face {
                    0 | 1 => (
                        x0 + if face == 0 { stud } else { 0 },
                        Rect {
                            u0: ua,
                            v0: z0,
                            u1: ub,
                            v1: z0 + stud,
                        },
                    ),
                    _ => (
                        z0 + if face == 4 { stud } else { 0 },
                        Rect {
                            u0: x0,
                            v0: ua,
                            u1: x0 + stud,
                            v1: ub,
                        },
                    ),
                };
                // Where a wall of it ends at its surface, or at that of
                // what's beside it, it follows it: the shares of its
                // lower corners, then its upper ones.
                if waves && bits == 0 {
                    let ends = match face {
                        0 => [(x + 1, z), (x + 1, z + 1)],
                        1 => [(x, z), (x, z + 1)],
                        4 => [(x, z + 1), (x + 1, z + 1)],
                        _ => [(x, z), (x + 1, z)],
                    };
                    for (k, (cx, cz)) in ends.into_iter().enumerate() {
                        if a == lo && surface {
                            bits |= self.share(cx, cz, a) << (3 * k);
                        }
                        if b < hi {
                            bits |= self.share(cx, cz, b) << (6 + 3 * k);
                        }
                    }
                }
                self.push(face, plane, rect, fluid, bits);
            }
        }
    }
}

/// How much of the swell (`swell.rs`) the water's surface has, cached for
/// one section's meshing: by grid corner (world grid index and height),
/// and by cell.
#[derive(Default)]
pub(super) struct Shares {
    corners: HashMap<(i64, i64), f64>,
    cells: HashMap<(i64, i64), f64>,
}

impl Shares {
    /// The share at world (x, z) of the sea, in
    /// sixteenths (0 to 15).
    fn at(&mut self, reg: &ShapeRegistry, world: &World, x: i64, z: i64) -> u8 {
        let cells = &mut self.cells;
        let corners = &mut self.corners;
        let mut cell = |cx: i64, cz: i64| {
            *cells
                .entry((cx, cz))
                .or_insert_with(|| cell_share(reg, world, cx, cz))
        };
        let share = swell::share_at(
            |gx, gz| {
                *corners
                    .entry((gx, gz))
                    .or_insert_with(|| swell::corner(&mut cell, gx, gz))
            },
            x as f64,
            z as f64,
        );
        (share * 15.0).round() as u8
    }
}

/// What a quad of water's top surface at height `y`, with corners `c`
/// (section-local u = z, v = x, in the shader's order), carries in its
/// colour's upper 16 bits. At sea level, how much of the swell each corner
/// has, in eighths (3 bits each). Elsewhere, on a river, `RUNS`: the
/// shader reads its current from `water::Currents`.
pub(super) fn top_bits(
    shares: &mut Shares,
    reg: &ShapeRegistry,
    world: &World,
    origin: I64Vec3,
    y: i64,
    c: [(i32, i32); 4],
) -> u32 {
    use brickstead_worldgen::{SEA_LEVEL, rivers};
    if y == SEA_LEVEL {
        return c
            .iter()
            .enumerate()
            .map(|(k, &(u, v))| {
                let s = shares.at(reg, world, origin.x + v as i64, origin.z + u as i64);
                // (Rounded down: never over the land beside it.)
                (s as u32 * 7 / 15) << (3 * k)
            })
            .sum();
    }
    let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
    if seed == u64::MAX {
        return 0;
    }
    // On the river if its middle or a corner is (a quad may straddle the
    // edge of a fall).
    let (u, v) = ((c[0].0 + c[2].0) / 2, (c[0].1 + c[2].1) / 2);
    let river = std::iter::once((u, v)).chain(c).any(|(u, v)| {
        rivers::at(
            seed,
            (origin.x + v as i64) as f64,
            (origin.z + u as i64) as f64,
        )
        .is_some_and(|r| r.stands_at(y))
    });
    if river { RUNS as u32 } else { 0 }
}

/// A swell cell's share (cell `(cx, cz)` of the sea): by how deep the water
/// under each of its stud columns is, or how high what isn't water stands
/// out of it.
pub(crate) fn cell_share(reg: &ShapeRegistry, world: &World, cx: i64, cz: i64) -> f64 {
    use brickstead_common::water::Q;
    use brickstead_worldgen::SEA_LEVEL as Y;
    let n = swell::CELL / UNITS_PER_STUD as i64;
    let full = swell::FULL_DEPTH as i64;
    let (x0, z0) = (cx * n, cz * n);
    // (Looked up only by a shore.)
    let mut land = None;
    let columns = (0..n * n).map(|i| {
        let (x, z) = (x0 + i % n, z0 + i / n);
        let spans = world.water_spans(x, z, (Y - full) * Q, Y * Q + Q);
        // Wet just under the surface (to the nearest unit), and how deep.
        if spans.last().is_some_and(|s| (s.1 - Y * Q).abs() <= Q / 2) {
            let deep = spans.iter().map(|s| s.1.min(Y * Q) - s.0).sum::<i64>();
            return swell::Column::Wet(deep as f64 / Q as f64);
        }
        let land = land.get_or_insert_with(|| swell::standing(reg, world, x0..x0 + n, z0..z0 + n));
        land.get(&(x, z))
            .map_or(swell::Column::Open, |&h| swell::Column::Dry(h as f64))
    });
    swell::cell_share(columns, || {
        let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
        if seed == u64::MAX {
            return swell::Shore::default();
        }
        shore_of(seed, cx, cz)
    })
}

/// The shore round the middle of swell cell `(cx, cz)`.
pub(super) fn shore_of(seed: u64, cx: i64, cz: i64) -> swell::Shore {
    let mid = |c: i64| (c * swell::CELL + swell::CELL / 2) as f64;
    swell::shore(seed, mid(cx), mid(cz))
}

/// The land by the sea in section `pos` its waves can run up onto, a stud
/// column each. The sea's surface goes on there, level with the rest and so
/// inside the ground, and comes out over it as a wave does: the water's edge
/// is wherever that is.
pub(super) fn washed(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> Vec<Rect> {
    use brickstead_common::lattice::{SECTION_SIZE, WorldBox};
    use brickstead_worldgen::SEA_LEVEL;
    let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
    let (at, side) = (pos.origin(), SECTION_SIZE as i64);
    if seed == u64::MAX
        || !(at.y..at.y + side).contains(&SEA_LEVEL)
        || !swell::by_sea(seed, at.x, at.z, side)
    {
        return Vec::new();
    }
    let stud = UNITS_PER_STUD as i64;
    let n = side / stud;
    // What's solid in each column, as far down as the surface could go.
    const DOWN: i64 = 200;
    let region = WorldBox {
        min: I64Vec3::new(at.x, SEA_LEVEL - DOWN, at.z),
        max: I64Vec3::new(at.x + side, SEA_LEVEL + swell::BANK, at.z + side),
    };
    let mut columns: Vec<Vec<(i64, i64)>> = vec![Vec::new(); (n * n) as usize];
    world.query(reg, region, |_, b| {
        // (Not where it's ice, which the sea lies still by.)
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            return;
        };
        if is_clear(b.kind.colour) {
            return;
        }
        let w = shape.placed_bounds(b.orient).to_world(b.pos);
        let studs = |lo: i64, hi: i64, o: i64| {
            (lo - o).div_euclid(stud).max(0)..=(hi - 1 - o).div_euclid(stud).min(n - 1)
        };
        for z in studs(w.min.z, w.max.z, at.z) {
            for x in studs(w.min.x, w.max.x, at.x) {
                columns[(z * n + x) as usize].push((w.min.y, w.max.y));
            }
        }
    });
    let per = swell::CELL / stud;
    let mut highest: HashMap<(i64, i64), f64> = HashMap::new();
    let mut out = Vec::new();
    for (i, bricks) in columns.iter_mut().enumerate() {
        let (x, z) = (i as i64 % n, i as i64 / n);
        bricks.sort_unstable();
        // Solid from there up to its top, with nothing over that (a room
        // behind a wall stays dry).
        let mut top = SEA_LEVEL - DOWN;
        if bricks.iter().any(|&(lo, hi)| {
            let gap = lo > top;
            top = top.max(hi);
            gap
        }) || top < SEA_LEVEL
        {
            continue;
        }
        let most = *highest.entry((x / per, z / per)).or_insert_with(|| {
            let c = |v: i64, o: i64| o.div_euclid(swell::CELL) + v / per;
            let shore = shore_of(seed, c(x, at.x), c(z, at.z));
            if shore.deep > 0.0 {
                swell::highest_by(shore) + 6.0
            } else {
                0.0
            }
        });
        if ((top - SEA_LEVEL) as f64) < most {
            let (u, v) = ((z * stud) as i32, (x * stud) as i32);
            out.push(Rect {
                u0: u,
                v0: v,
                u1: u + stud as i32,
                v1: v + stud as i32,
            });
        }
    }
    out
}
