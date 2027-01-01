//! The water in a section, and the other fluids: their surfaces, and how
//! much of the swell those have.

use std::collections::HashMap;

use brickstead_common::colour::is_clear;
use brickstead_common::lattice::{SectionPos, UNITS_PER_STUD};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::water::{CELL, COLS, Fluid, HEIGHT, Q, Water};
use brickstead_common::world::World;
use brickstead_worldgen::{SEA_LEVEL, swell};
use glam::I64Vec3;

use super::side::{Emitter, Planes, Rect};
use super::{Quad, pack_pos};
use crate::glide::{Gliding, MOST};

/// The world's seed, for the rivers' currents (`rivers.rs`); `u64::MAX`
/// until a world is open.
pub static RIVER_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// How far down (units) from one of the columns at a corner to another
/// water still runs as a smooth sheet. Past that it falls free.
const SLOPE: i64 = 160;
/// How far (units) over a column's water that beside it may end and still run
/// on into it, over the edge of its bed.
const LEAP: i64 = 60;
/// How far it goes down there for it to be white.
const FALLS: i64 = 16;
/// How far up and down (units) the water meeting at a corner is looked at.
const SLOPE_SEEN: i64 = 3 * SLOPE;
/// In the upper bits of a top that isn't the sea's: it has a current
/// (`top_bits`).
const RUNS: u16 = 1 << 15;
/// In those of a wall: its top moves, by half units in six bits (signed) at
/// each end (`move_walls`).
const MOVING: u16 = 1 << 13;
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

    /// Whether it's only there to say how another moves.
    pub(crate) fn is_moves(&self) -> bool {
        self.size >> 20 & 7 == MOVES
    }

    /// A stud of water's top with its corner at `p`, each of its corners
    /// (in the shader's order) as far over `p` as `corners` has it: eight bits
    /// each, in the bits other quads have their sides and `top_bits` in.
    /// Bit 27 of `size` says so, and those over it which of them are where
    /// it falls.
    fn slope(p: [i32; 3], corners: [(i32, bool); 4], river: bool) -> Self {
        let r = corners.map(|(r, _)| (r + 128).clamp(0, 255) as u32);
        let falls: u32 = (0..4).map(|k| (corners[k].1 as u32) << k).sum();
        Quad {
            pos: pack_pos(p),
            size: r[0] | r[1] << 8 | (r[2] & 15) << 16 | 2 << 20 | 1 << 27 | falls << 28,
            colour: brickstead_common::colour::WATER.0 as u32
                | (r[2] >> 4) << 16
                | r[3] << 20
                | (river as u32) << 31,
        }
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
/// back as quads of their own (`slope`).
pub(super) fn water_faces(
    reg: &ShapeRegistry,
    world: &World,
    pos: SectionPos,
    planes: &mut Planes,
    glide: &Gliding,
) -> Vec<Quad> {
    let Some(section) = world.section(pos) else {
        return Vec::new();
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
        planes,
        glide,
        slopes: Vec::new(),
    };
    let columns = section.water().columns().flat_map(|(x, z, spans)| {
        Fluid::ALL
            .into_iter()
            .filter(|f| spans.iter().any(|s| s.fluid == *f))
            .map(move |f| (x, z, f))
    });
    for (x, z, fluid) in columns {
        for (lo, hi) in faces.runs(fluid, x as i64, z as i64, 0, TOP) {
            faces.add(x, z, fluid, lo, hi);
        }
    }
    faces.slopes
}

/// The height of a section, in its water's steps.
const TOP: i64 = HEIGHT as i64;

/// `v` steps of water to the nearest unit.
fn unit(v: i64) -> i32 {
    ((v + Q / 2).div_euclid(Q)) as i32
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
    /// Whether it goes down there by so much that it's white.
    falls: bool,
    /// How far over that it's drawn, and how much it foams (`glide.rs`).
    lift: f32,
    foam: f32,
}

impl Corner {
    /// Whether that's to be seen.
    fn moves(&self) -> bool {
        self.lift.abs() >= 0.25 || self.foam > 0.0
    }
}

/// Have the walls among `quads` whose tops move do so (`MOVING`).
pub(super) fn move_walls(quads: &mut Vec<Quad>, stamp: u32) {
    let water = brickstead_common::colour::WATER.0;
    let moves = |q: &Quad| {
        let (face, bits) = (q.size >> 20 & 7, (q.colour >> 16) as u16);
        let side = q.colour as u16 == water && q.size >> 27 & 1 == 0 && face / 2 != 1;
        (side && bits & (MOVING | 0x4000) == MOVING).then_some((face, bits))
    };
    if !quads.iter().any(|q| moves(q).is_some()) {
        return;
    }
    let mut out = Vec::with_capacity(quads.len() + quads.len() / 4);
    for mut q in std::mem::take(quads) {
        let Some((face, bits)) = moves(&q) else {
            out.push(q);
            continue;
        };
        q.colour &= 0xffff;
        out.push(q);
        // (Six bits, signed.)
        let half = |v: u16| ((v as i16) << 10 >> 10) as f32 / 2.0;
        let (a, b) = (half(bits & 63), half(bits >> 6 & 63));
        // Its upper corners: across x faces u is up, across z ones v.
        let lift = if face < 2 {
            [0.0, a, b, 0.0]
        } else {
            [0.0, 0.0, b, a]
        };
        out.push(Quad::moves(lift, [0.0; 4], stamp));
    }
    *quads = out;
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
    near: HashMap<(i64, i64, i64), Vec<(i64, i64)>>,
    planes: &'a mut Planes,
    glide: &'a Gliding,
    slopes: Vec<Quad>,
}

impl WaterFaces<'_> {
    /// Runs of `fluid` in column (x, z) (section-local, may be outside the
    /// section) between `lo` and `hi`, local steps, natural or not. Falling
    /// (aether: rising), a stream's cells are only part full (`flow.rs`), each
    /// with air over what it holds: that's one run, however thin it is.
    fn runs(&self, fluid: Fluid, x: i64, z: i64, lo: i64, hi: i64) -> Vec<(i64, i64)> {
        let n = COLS as i64;
        let inside = (0..n).contains(&x) && (0..n).contains(&z) && lo >= 0 && hi <= TOP;
        let own = || {
            (self.water.column(x as usize, z as usize).iter())
                .filter(|s| s.fluid == fluid)
                .map(|s| (s.lo as i64, s.hi as i64))
        };
        // (Whether one may go on past the section's edge over such a gap.)
        let part = |v: i64| (1..CELL).contains(&v);
        let mut out: Vec<(i64, i64)> = Vec::new();
        let mut join = |(a, b): (i64, i64)| match out.last_mut() {
            Some(l) if a - l.1 < CELL => l.1 = l.1.max(b),
            _ => out.push((a, b)),
        };
        if inside && !own().any(|(a, b)| part(a) || part(TOP - b)) {
            own().for_each(&mut join);
        } else {
            let (from, to) = (self.base + lo - CELL, self.base + hi + CELL);
            (self.world.fluid_spans(self.sx + x, self.sz + z, from, to))
                .into_iter()
                .filter(|s| s.3 == fluid)
                .for_each(|s| join((s.0 - self.base, s.1 - self.base)));
        }
        (out.into_iter())
            .map(|(a, b)| (a.max(lo), b.min(hi)))
            .filter(|(a, b)| a < b)
            .collect()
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
        let stud = UNITS_PER_STUD;
        let (wx, wz) = ((self.sx + x) * stud as i64, (self.sz + z) * stud as i64);
        let y = self.origin.y + y;
        let over = brickstead_common::lattice::WorldBox {
            min: I64Vec3::new(wx, y, wz),
            max: I64Vec3::new(wx + stud as i64, y + 1, wz + stud as i64),
        };
        let mut found = false;
        self.world.query(self.reg, over, |_, b| {
            found |= self.reg.get(b.kind.shape).is_some_and(|s| !s.is_soft());
        });
        found
    }

    /// How the water with its top at `y` in one of the four columns at a
    /// corner meets what's in the others.
    fn corner(&mut self, gx: i64, gz: i64, y: i64) -> Corner {
        let sea = self.sea;
        let mut all: Vec<(usize, i64, i64)> = Vec::new();
        for (k, (x, z)) in [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)]
            .into_iter()
            .enumerate()
        {
            if !self.near.contains_key(&(x, z, y)) {
                let there = self
                    .runs(
                        Fluid::Water,
                        x,
                        z,
                        (y - SLOPE_SEEN) * Q,
                        (y + SLOPE_SEEN) * Q,
                    )
                    .into_iter()
                    .map(|(a, b)| (unit(a) as i64, unit(b) as i64))
                    .collect();
                self.near.insert((x, z, y), there);
            }
            let there = &self.near[&(x, z, y)];
            all.extend(there.iter().map(|&(a, b)| (k, a, b)));
        }
        // What touches the one at `y`, and what touches that.
        let mut one: Vec<(usize, i64, i64)> = Vec::new();
        let Some(start) = all.iter().position(|r| r.2 == y) else {
            return Corner::default();
        };
        one.push(all.swap_remove(start));
        let mut i = 0;
        while i < one.len() {
            let r = one[i];
            let mut j = 0;
            while j < all.len() {
                if all[j].1 <= r.2 + LEAP && all[j].2 + LEAP >= r.1 && all[j].0 != r.0 {
                    one.push(all.swap_remove(j));
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
        let own = one[0];
        let ends = |one: &[(usize, i64, i64)]| {
            let tops = || one.iter().map(|r| r.2);
            (tops().min().unwrap_or(y), tops().max().unwrap_or(y))
        };
        let (lo, hi) = ends(&one);
        let at = |k: usize| [(gx - 1, gz - 1), (gx, gz - 1), (gx - 1, gz), (gx, gz)][k];
        // How those move, all together.
        let moving = |one: &[(usize, i64, i64)]| {
            if self.glide.is_empty() {
                return (0.0, 0.0);
            }
            let (mut lift, mut foam) = (0.0, 0.0f32);
            for r in one {
                let (x, z) = at(r.0);
                let (l, f) = (self.glide).at(self.sx + x, self.sz + z, self.origin.y + r.2);
                lift += l;
                foam += f;
            }
            (lift / one.len() as f32, foam / one.len() as f32)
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
        one.retain(|r| !all.iter().any(|o| o.0 == r.0 && o.2 > r.2));
        if !one.contains(&own) {
            return apart(lo, hi);
        }
        let (lo, hi) = ends(&one);
        // Nor is what comes down on it from high up: that falls into it, and
        // the rest go together without. (By the lowest, so that they agree.)
        if hi - lo > SLOPE {
            one.retain(|r| r.2 <= lo + SLOPE);
            if !one.contains(&own) {
                return apart(lo, hi);
            }
        }
        let (lo, hi) = ends(&one);
        // (One going up past what's looked at would look different from the
        // columns beside it, and they all have to agree.)
        if hi - lo > SLOPE || one.iter().any(|r| r.2 >= y + SLOPE_SEEN) {
            return apart(lo, hi);
        }
        // The sea stays as it is, and what runs into it comes down to it.
        if one.iter().any(|r| r.2 == sea) {
            return Corner {
                height: Some(sea),
                falls: hi - lo > FALLS,
                ..Corner::default()
            };
        }
        let n = one.len() as i64;
        if hi > lo && one.iter().any(|r| self.covered(at(r.0).0, at(r.0).1, r.2)) {
            return apart(lo, hi);
        }
        // (Clear of what it runs over.)
        let bed = one.iter().map(|r| r.1).max().unwrap_or(lo);
        let mean = (one.iter().map(|r| r.2).sum::<i64>() + n / 2).div_euclid(n);
        let (lift, foam) = moving(&one);
        Corner {
            height: Some(mean.max((bed + 3).min(hi))),
            falls: hi - lo > FALLS,
            lift,
            foam,
        }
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

    /// The faces of a run of `fluid` from `lo` to `hi` in column (cx, cz).
    fn add(&mut self, cx: usize, cz: usize, fluid: Fluid, lo: i64, hi: i64) {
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
        if open_top && fluid == Fluid::Water && own != self.sea {
            let c = [(x, z), (x, z + 1), (x + 1, z + 1), (x + 1, z)]
                .map(|(gx, gz)| self.corner(gx, gz, own));
            if c.iter()
                .any(|c| c.height.is_some_and(|h| h != own || c.falls) || c.moves())
            {
                slope = Some(c);
            }
        }
        // What has run here runs on, by how it slopes (`runoff.rs`).
        let loose = (self.water.column(cx, cz).iter())
            .any(|s| s.fluid == Fluid::Water && !s.natural && s.hi as i64 == hi);
        if let Some(c) = slope {
            let at = self.origin + I64Vec3::new(x0 as i64, uh as i64, z0 as i64);
            let (wx, wz) = (at.x as f64 + 5.0, at.z as f64 + 5.0);
            let seed = RIVER_SEED.load(std::sync::atomic::Ordering::Relaxed);
            let river = loose
                || seed != u64::MAX
                    && brickstead_worldgen::rivers::at(seed, wx, wz)
                        .is_some_and(|r| r.stands_at(at.y));
            self.slopes.push(Quad::slope(
                [x0, uh, z0],
                c.map(|c| ((c.height.unwrap_or(own) - own) as i32, c.falls)),
                river,
            ));
            if c.iter().any(Corner::moves) {
                let stamp = self.glide.stamp();
                let moves = Quad::moves(c.map(|c| c.lift), c.map(|c| c.foam), stamp);
                self.slopes.push(moves);
            }
        } else if open_top {
            let runs = loose && own != self.sea;
            self.push(2, uh, flat, fluid, bits | if runs { RUNS } else { 0 });
        }
        let surface = lo > 0 || self.runs(fluid, x, z, -1, 0).is_empty();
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
                let mut bits = bits;
                let ends = match face {
                    0 => [(x + 1, z), (x + 1, z + 1)],
                    1 => [(x, z), (x, z + 1)],
                    4 => [(x, z + 1), (x + 1, z + 1)],
                    _ => [(x, z), (x + 1, z)],
                };
                if fluid == Fluid::Water && a > lo {
                    // Down to where the water beside it has its edge, which
                    // may slope down from its top.
                    let top = ua as i64;
                    let edges = ends.map(|(gx, gz)| self.corner(gx, gz, top).height);
                    let under = edges.iter().flatten().min().copied().unwrap_or(top);
                    ua = ua.min(under as i32).max(unit(lo));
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
                    if ends.iter().any(|c| c.lift.abs() >= 0.5) {
                        let half = |v: f32| (v * 2.0).round().clamp(-31.0, 31.0) as i32 as u16 & 63;
                        bits = MOVING | half(ends[0].lift) | half(ends[1].lift) << 6;
                    }
                    if let [Some(c0), Some(c1)] = ends.map(|c: Corner| c.height) {
                        // One sheet with the water beside it, if that comes
                        // to the same edge. (Under a ledge it may not.)
                        let (from, to) = (lo - LEAP * Q, hi + LEAP * Q);
                        let near = self.runs(fluid, x + dx, z + dz, from, to);
                        let edges: Vec<_> = (near.iter())
                            .map(|r| {
                                let top = unit(r.1) as i64;
                                at.map(|(gx, gz)| self.corner(gx, gz, top).height.unwrap_or(top))
                            })
                            .collect();
                        if edges.contains(&[c0, c1]) {
                            continue;
                        }
                        ub = (c0.max(c1) as i32).min(SECTION_TOP);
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
