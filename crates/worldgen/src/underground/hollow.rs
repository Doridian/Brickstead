//! One hollow: a stretch of tunnel, a cavern, a fissure or a room, and which
//! points are inside it.

use super::*;

/// The most lobes a cavern has.
pub(super) const LOBES: usize = 4;

/// A cavern: overlapping blobs round `c`, their surfaces warped by
/// noise, roughest overhead; a floor cut level (bumpy) through the lower
/// part; and here and there a pillar of rock from floor to ceiling.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cavern {
    pub(super) c: DVec3,
    /// Each lobe's offset from `c` and radii; the first is the main one.
    pub(super) lobes: [(DVec3, DVec3); LOBES],
    pub(super) n: usize,
    pub(super) floor: f64,
    pub(super) seed: u64,
    /// Whether pillars stand in it.
    pub(super) pillars: bool,
}

/// How far noise moves a cavern's surface, in the squared normalised
/// distance: up overhead, less underfoot.
pub(super) const WARP_UP: f64 = 0.55;
pub(super) const WARP_DOWN: f64 = 0.25;

/// A cavern, its walls grown by so many units, up and down one line:
/// most of what's asked is the same all along it.
struct CavernLine<'a> {
    cavern: &'a Cavern,
    x: f64,
    z: f64,
    grow: f64,
    /// How far off each lobe's middle it is along x and z, squared and
    /// normalised by its radii.
    off: [(f64, f64); LOBES],
    /// Where the floor is (over everything, in a pillar), once asked for.
    floor: Option<f64>,
    /// The noise its walls are warped by, once asked for.
    coarse: Option<Upright>,
    fine: Option<Upright>,
}

impl<'a> CavernLine<'a> {
    fn new(cavern: &'a Cavern, x: f64, z: f64, grow: f64) -> Self {
        Self {
            cavern,
            x,
            z,
            grow,
            off: cavern.lobes.map(|(off, r)| {
                let u = (x - cavern.c.x - off.x) / (r.x + grow);
                let v = (z - cavern.c.z - off.z) / (r.z + grow);
                (u * u, v * v)
            }),
            floor: None,
            coarse: None,
            fine: None,
        }
    }

    /// The squared normalised distance to the nearest lobe.
    fn field(&self, y: f64) -> f64 {
        let c = self.cavern;
        c.lobes[..c.n]
            .iter()
            .zip(self.off)
            .map(|(&(off, r), (xx, zz))| {
                let v = (y - c.c.y - off.y) / (r.y + self.grow);
                xx + v * v + zz
            })
            .fold(f64::MAX, f64::min)
    }

    /// Whether squared normalised distance `f` at `y` is inside the
    /// warped surface: two octaves of noise, the finer only asked for
    /// when the coarser leaves it in doubt.
    fn within(&mut self, y: f64, f: f64) -> bool {
        let c = self.cavern;
        let amp = if y > c.c.y { WARP_UP } else { WARP_DOWN };
        if f < 1.0 - amp {
            return true;
        }
        if f >= 1.0 + amp {
            return false;
        }
        let (x, z) = (self.x, self.z);
        let noise = |seed: u64, wide: f64| move || Upright::new(seed, x / wide, z / wide);
        let coarse = self.coarse.get_or_insert_with(noise(c.seed, 140.0));
        let coarse = 1.0 + coarse.at(y / 90.0) * 0.65 * amp;
        let fine = 0.35 * amp;
        if f < coarse - fine {
            return true;
        }
        if f >= coarse + fine {
            return false;
        }
        let noise = self.fine.get_or_insert_with(noise(c.seed ^ 1, 45.0));
        f < coarse + noise.at(y / 35.0) * fine
    }

    /// How high the floor is; over everything where a pillar stands.
    fn floor(&self) -> f64 {
        let (c, x, z) = (self.cavern, self.x, self.z);
        if self.grow == 0.0 && c.pillar(x, z) {
            return f64::INFINITY;
        }
        c.floor + 10.0 * gradient2(c.seed ^ 2, x / 70.0, z / 70.0)
    }

    /// Whether the point at `y` is inside.
    fn contains(&mut self, y: f64) -> bool {
        let f = self.field(y);
        if f >= 1.0 + WARP_UP {
            return false;
        }
        let floor = match self.floor {
            Some(floor) => floor,
            None => *self.floor.insert(self.floor()),
        };
        y >= floor - self.grow && self.within(y, f)
    }
}

impl Cavern {
    /// Whether one of its pillars stands on the line through (x, z).
    pub(super) fn pillar(&self, x: f64, z: f64) -> bool {
        self.pillars && gradient2(self.seed ^ 3, x / 90.0, z / 90.0) > 0.52
    }

    /// Whether `p` is inside, its walls grown by `grow`.
    fn contains(&self, p: DVec3, grow: f64) -> bool {
        CavernLine::new(self, p.x, p.z, grow).contains(p.y)
    }
}

/// A hollow up and down one line through it.
pub(super) struct Line<'a> {
    hollow: &'a Hollow,
    x: f64,
    z: f64,
    /// Whether it's within the hollow's box at all.
    by: bool,
    cavern: Option<CavernLine<'a>>,
    /// The noise other walls are warped by, once asked for.
    noise: Option<Upright>,
}

impl Line<'_> {
    pub fn contains(&mut self, y: f64) -> bool {
        let h = self.hollow;
        if !self.by || y < h.lo.y || y >= h.hi.y {
            return false;
        }
        let p = DVec3::new(self.x, y, self.z);
        match h.kind {
            Kind::Box => true,
            Kind::Cavern(_) => self.cavern.as_mut().is_some_and(|c| c.contains(y)),
            Kind::Tube { a, b, ra, rb, seed } => {
                let ab = b - a;
                let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                let axis = a + ab * t;
                let r = ra + (rb - ra) * t;
                let d2 = (axis - p).length_squared();
                // A flatter floor: nothing much below the axis.
                if p.y < axis.y - r * 0.62 {
                    return false;
                }
                let (lo, hi) = (r * (1.0 - TUBE_WOBBLE), r * (1.0 + TUBE_WOBBLE));
                if d2 < lo * lo {
                    return true;
                }
                if d2 >= hi * hi {
                    return false;
                }
                let noise = self
                    .noise
                    .get_or_insert_with(|| Upright::new(seed, p.x / 55.0, p.z / 55.0));
                let w = r * (1.0 + TUBE_WOBBLE * noise.at(p.y / 40.0));
                d2 < w * w
            }
            Kind::Fissure {
                a,
                dir,
                len,
                half,
                height,
                seed,
            } => {
                let (dx, dz) = (p.x - a.x, p.z - a.z);
                let t = dx * dir.x + dz * dir.z;
                if t <= 0.0 || t >= len {
                    return false;
                }
                let v = (p.y - a.y) / height;
                // Narrowing up and down, and to its ends.
                let along = (4.0 * t * (len - t) / (len * len)).min(1.0);
                let w = half * (1.0 - v * v) * along;
                if w <= 0.0 {
                    return false;
                }
                let noise = self
                    .noise
                    .get_or_insert_with(|| Upright::new(seed, p.x / 120.0, p.z / 120.0));
                let side = dz * dir.x - dx * dir.z + 30.0 * noise.at(p.y / 110.0);
                side.abs() < w
            }
        }
    }

    /// Whether the point at `y` is open: inside, and over any magma.
    pub fn opens(&mut self, y: f64) -> bool {
        self.contains(y) && (self.hollow.molten || self.hollow.lava.is_none_or(|l| y >= l))
    }
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    /// A stretch of tunnel from `a` to `b`, its radius going from `ra` to
    /// `rb` and wobbling, its floor flattened.
    Tube {
        a: DVec3,
        b: DVec3,
        ra: f64,
        rb: f64,
        seed: u64,
    },
    Cavern(Box<Cavern>),
    /// A tall narrow crack along `a` + t `dir` (t in 0..len) in plan,
    /// `a.y` its middle height: widest there and in its middle, closing
    /// up and down and at its ends, and wandering sideways.
    Fissure {
        a: DVec3,
        dir: DVec3,
        len: f64,
        half: f64,
        height: f64,
        seed: u64,
    },
    Box,
}

/// How much a tunnel's radius wobbles, as a share of it.
pub(crate) const TUBE_WOBBLE: f64 = 0.25;

#[derive(Clone, Debug)]
pub struct Hollow {
    pub(crate) lo: DVec3,
    pub(crate) hi: DVec3,
    pub(super) kind: Kind,
    /// Carved even close under (or over) the surface.
    pub(crate) roofless: bool,
    /// Walls within reach of it take this colour.
    pub(super) tint: Option<Colour>,
    /// Lava fills it up to here.
    pub(super) lava: Option<f64>,
    /// That lava's held in all round, so it's the real thing (`melt`);
    /// else those cells are solid magma, not open.
    pub(super) molten: bool,
    /// Under the sea somewhere: open to it through the seabed, and full
    /// of water up to sea level.
    pub(crate) wet: bool,
    /// Under the land, how high water stands in it, if it does.
    pub(super) water: Option<i64>,
    /// Water that stands in it is under this: where others come into it.
    pub(super) brim: f64,
    /// Which of its cell's caves it's part of: those run into each other,
    /// so water stands as high in all of them.
    pub(super) system: u64,
}

impl Hollow {
    pub(crate) fn tube(a: DVec3, b: DVec3, ra: f64, rb: f64, seed: u64) -> Self {
        let r = ra.max(rb) * (1.0 + TUBE_WOBBLE);
        Self {
            lo: a.min(b) - r,
            hi: a.max(b) + r,
            kind: Kind::Tube { a, b, ra, rb, seed },
            roofless: false,
            tint: None,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            brim: f64::MAX,
            system: 0,
        }
    }

    pub(super) fn cavern(cavern: Cavern, tint: Option<Colour>) -> Self {
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for &(off, r) in &cavern.lobes[..cavern.n] {
            // Warped out to at most √(1 + WARP_UP) < 1.25 of its radii,
            // and the shell round it reaches 60 further, for tints.
            let reach = (r + 60.0) * 1.25;
            lo = lo.min(cavern.c + off - reach);
            hi = hi.max(cavern.c + off + reach);
        }
        Self {
            lo,
            hi,
            kind: Kind::Cavern(Box::new(cavern)),
            roofless: false,
            tint,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            brim: f64::MAX,
            system: 0,
        }
    }

    pub(super) fn fissure(
        a: DVec3,
        dir: DVec3,
        len: f64,
        half: f64,
        height: f64,
        seed: u64,
    ) -> Self {
        let b = a + dir * len;
        let side = half + 40.0;
        Self {
            lo: DVec3::new(a.x.min(b.x) - side, a.y - height, a.z.min(b.z) - side),
            hi: DVec3::new(a.x.max(b.x) + side, a.y + height, a.z.max(b.z) + side),
            kind: Kind::Fissure {
                a,
                dir,
                len,
                half,
                height,
                seed,
            },
            roofless: false,
            tint: None,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            brim: f64::MAX,
            system: 0,
        }
    }

    pub(crate) fn room(lo: I64Vec3, hi: I64Vec3, roofless: bool, tint: Option<Colour>) -> Self {
        Self {
            lo: lo.as_dvec3(),
            hi: hi.as_dvec3(),
            kind: Kind::Box,
            roofless,
            tint,
            lava: None,
            molten: false,
            wet: false,
            water: None,
            brim: f64::MAX,
            system: 0,
        }
    }

    /// It up and down the line through (x, z).
    pub(super) fn line(&self, x: f64, z: f64) -> Line<'_> {
        let by = x >= self.lo.x && z >= self.lo.z && x < self.hi.x && z < self.hi.z;
        let cavern = match &self.kind {
            Kind::Cavern(c) if by => Some(CavernLine::new(c, x, z, 0.0)),
            _ => None,
        };
        Line {
            hollow: self,
            x,
            z,
            by,
            cavern,
            noise: None,
        }
    }

    pub(crate) fn contains(&self, p: DVec3) -> bool {
        !p.cmplt(self.lo).any() && !p.cmpge(self.hi).any() && self.line(p.x, p.z).contains(p.y)
    }

    /// Whether `p` is open: inside, and over any magma.
    pub(super) fn opens(&self, p: DVec3) -> bool {
        self.contains(p) && (self.molten || self.lava.is_none_or(|l| p.y >= l))
    }

    /// Whether it can tint walls at all.
    pub(super) fn may_tint(&self) -> bool {
        self.tint.is_some() || (self.lava.is_some() && matches!(self.kind, Kind::Cavern(_)))
    }

    /// Whether `p` is in the shell round a tinted cavern or room (or in
    /// its lava, or the obsidian lava cools to round its shore).
    pub(super) fn tints(&self, p: DVec3) -> Option<Colour> {
        // (A cavern's box has its shell in it, others' 30 units more.)
        let round = if matches!(self.kind, Kind::Cavern(_)) {
            0.0
        } else {
            30.0
        };
        if p.cmplt(self.lo - round).any() || p.cmpge(self.hi + round).any() {
            return None;
        }
        if let (Some(l), Kind::Cavern(c)) = (self.lava, &self.kind) {
            if p.y < l && !self.molten && self.contains(p) {
                return Some(colour::MAGMA);
            }
            let shore = p.y < l + COURSE as f64 && p.y > l - 3.0 * COURSE as f64;
            if shore && c.contains(p, 50.0) {
                return Some(colour::OBSIDIAN);
            }
        }
        let tint = self.tint?;
        let Kind::Cavern(c) = &self.kind else {
            return Some(tint);
        };
        c.contains(p, 60.0).then_some(tint)
    }

    /// Whether it's a box (a mine's stairway or corridor, a vault).
    pub fn is_room(&self) -> bool {
        matches!(self.kind, Kind::Box)
    }

    /// The highest point of its axis (a cave mouth's opening), in units.
    pub fn top(&self) -> (i64, i64, i64) {
        let p = match &self.kind {
            &Kind::Tube { a, b, .. } => {
                if a.y > b.y {
                    a
                } else {
                    b
                }
            }
            Kind::Cavern(c) => c.c,
            &Kind::Fissure { a, .. } => a,
            Kind::Box => (self.lo + self.hi) / 2.0,
        };
        (p.x as i64, p.y as i64, p.z as i64)
    }

    /// The surface of the lava lake in it, if it has one.
    pub fn lava(&self) -> Option<i64> {
        self.lava.map(|l| l as i64)
    }

    /// The heights it can open in the column through (x, z), at most:
    /// none if it misses the column. (Not its tinted shell.)
    pub(super) fn column(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        if x < self.lo.x || x >= self.hi.x || z < self.lo.z || z >= self.hi.z {
            return None;
        }
        match &self.kind {
            Kind::Box => Some((self.lo.y, self.hi.y)),
            &Kind::Tube { a, b, ra, rb, .. } => {
                let r = ra.max(rb) * (1.0 + TUBE_WOBBLE);
                let (dx, dz) = (b.x - a.x, b.z - a.z);
                let flat = dx * dx + dz * dz;
                // Where along it the column comes nearest, in plan.
                let t = if flat > 0.0 {
                    (((x - a.x) * dx + (z - a.z) * dz) / flat).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (nx, nz) = (a.x + dx * t - x, a.z + dz * t - z);
                if nx * nx + nz * nz >= r * r {
                    return None;
                }
                // Within r of the column, the axis is at most this far
                // along from there.
                let span = if flat > 0.0 { r / flat.sqrt() } else { 1.0 };
                let (t0, t1) = ((t - span).max(0.0), (t + span).min(1.0));
                let (y0, y1) = (a.y + (b.y - a.y) * t0, a.y + (b.y - a.y) * t1);
                Some((y0.min(y1) - r, y0.max(y1) + r))
            }
            Kind::Cavern(c) => {
                let mut out: Option<(f64, f64)> = None;
                for &(off, r) in &c.lobes[..c.n] {
                    let (u, v) = ((x - c.c.x - off.x) / r.x, (z - c.c.z - off.z) / r.z);
                    // As far as warping reaches: √(1 + WARP_UP) < 1.25.
                    if u * u + v * v >= 1.25 * 1.25 {
                        continue;
                    }
                    let h = r.y * 1.25;
                    let y = c.c.y + off.y;
                    out = Some(out.map_or((y - h, y + h), |(a, b)| (a.min(y - h), b.max(y + h))));
                }
                out.map(|(a, b)| (a.max(c.floor - 12.0), b))
            }
            &Kind::Fissure { a, dir, half, .. } => {
                let side = (z - a.z) * dir.x - (x - a.x) * dir.z;
                (side.abs() < half + 31.0).then_some((self.lo.y, self.hi.y))
            }
        }
    }

    /// Whether it's carved right up through ground of height `surface`:
    /// a cave mouth, or a wet hollow under the sea, open to it.
    pub(super) fn carves_under(&self, surface: i64) -> bool {
        self.roofless || (self.wet && surface < SEA_LEVEL)
    }

    /// Whether it's open to the sea in structure cell (x0, z0): caves
    /// under it have no roof kept over them.
    pub(super) fn breaks_seabed(&self, wg: &WorldGen, (x0, z0): (i64, i64)) -> bool {
        (0..=2).any(|j| {
            (0..=2).any(|i| {
                let ground = wg.surface_height(x0 + i * CELL / 2, z0 + j * CELL / 2);
                ground < SEA_LEVEL && self.hi.y as i64 > ground - ROOF
            })
        })
    }

    /// How high water stands in it, if it does.
    pub(super) fn level(&self) -> Option<i64> {
        self.wet.then_some(SEA_LEVEL).or(self.water)
    }

    /// What fills it, and how high, if anything does.
    pub(super) fn filled(&self) -> Option<(i64, Fluid)> {
        let lava = self.lava.filter(|_| self.molten);
        self.level()
            .map(|l| (l, Fluid::Water))
            .or(lava.map(|l| (l as i64, Fluid::Lava)))
    }

    /// Whether it and `o` run into each other (or nearly) under `level`.
    pub(crate) fn meets(&self, o: &Hollow, level: i64) -> bool {
        const STEP: f64 = 20.0;
        let lo = self.lo.max(o.lo) - STEP;
        let hi = (self.hi.min(o.hi) + STEP).min(DVec3::new(f64::MAX, level as f64, f64::MAX));
        if lo.cmpge(hi).any() {
            return false;
        }
        let near = |h: &Hollow, p: DVec3| {
            h.contains(p)
                || [DVec3::X, DVec3::Y, DVec3::Z]
                    .iter()
                    .any(|&d| h.contains(p + d * STEP) || h.contains(p - d * STEP))
        };
        let n = ((hi - lo) / STEP).ceil();
        (0..n.y as i64).any(|j| {
            (0..n.z as i64).any(|k| {
                (0..n.x as i64).any(|i| {
                    let p = lo + DVec3::new(i as f64, j as f64, k as f64) * STEP;
                    near(self, p) && near(o, p)
                })
            })
        })
    }

    /// A point on its axis (or its middle), for asking what's over it.
    pub(super) fn top_point(&self) -> DVec3 {
        let (x, y, z) = self.top();
        DVec3::new(x as f64, y as f64, z as f64)
    }

    /// The middle of its axis.
    pub(crate) fn middle(&self) -> DVec3 {
        match &self.kind {
            &Kind::Tube { a, b, .. } => (a + b) / 2.0,
            Kind::Cavern(c) => c.c,
            _ => (self.lo + self.hi) / 2.0,
        }
    }

    /// Whether there's water or lava in it, molten or not.
    pub(crate) fn is_filled(&self) -> bool {
        self.wet || self.water.is_some() || self.lava.is_some()
    }

    /// The lowest point it can reach, in units.
    pub fn bottom(&self) -> i64 {
        self.lo.y.floor() as i64
    }

    pub(crate) fn overlaps(&self, (x0, x1): (i64, i64), (z0, z1): (i64, i64)) -> bool {
        self.hi.x > x0 as f64
            && self.lo.x < x1 as f64
            && self.hi.z > z0 as f64
            && self.lo.z < z1 as f64
    }
}
