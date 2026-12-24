//! The sky's islands: where they float, their shape and their rivers.

use super::*;

/// At most one big island in each cell this big, with smaller ones by it.
const ISLES: f64 = 3400.0;
/// How big they get.
pub(super) const ISLE_MAX: f64 = 1350.0;
/// Others drift over and under those, at most one in each cell this big.
const DRIFTERS: f64 = 4600.0;
/// At most one great island in each cell this big, and how big they get.
const GREATS: f64 = 15_000.0;
const GREAT_MAX: f64 = 4600.0;
/// The furthest a small island's middle is from the middle of its big one.
const APART: f64 = 2400.0;
/// How high the sky's islands go, and the most one's top rises over its
/// edge, in radii.
pub(super) const SKY_TALL: f64 = ((SKY_TO - SKY_FROM + 1) as i64 * SIZE) as f64;
/// How far apart islands with cities are, and how large the largest is.
const CITIES: f64 = 38_000.0;
pub(super) const CITY_MAX: f64 = 2750.0;
const RISES: f64 = 0.62;
/// How far out from its middle one's edge may be, in radii.
pub(super) const RAGGED: f64 = 1.4;
/// The furthest a feature reaches from where it stands.
pub(super) const FEATURE_REACH: i64 = 200;
/// The furthest one reaches up from it.
pub(super) const FEATURE_TALL: i64 = 420;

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
    /// A heavenly city's (`heaven`): gardens and white walls.
    City,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Island {
    pub(super) c: DVec2,
    /// The height of its edge.
    pub(super) y: f64,
    pub(super) r: f64,
    depth: f64,
    pub(super) kind: Isle,
    pub(super) seed: u64,
    /// The colour most of its crystals are.
    pub(super) gem: Colour,
    /// Where two would run into each other, the one of the higher rank
    /// isn't there.
    rank: u8,
    pub(super) great: Option<Great>,
}

/// How an island's top is shaped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relief {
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
pub(super) struct Great {
    /// The lake's level, and the rivers' where they come out.
    lake: f64,
    mouth: f64,
    pub(super) rivers: [River; 3],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct River {
    pub(super) dir: DVec2,
    /// Half its width, and half its cave's.
    wide: f64,
    cave: f64,
    seed: u64,
}

/// How wide (from its middle) a great island's shaft is, and how far (units)
/// from the edge a river still rises.
pub(super) const SHAFT: f64 = 78.0;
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
pub struct Isles(pub(super) Vec<Island>);

/// The grids islands are strewn on, strongest first.
#[derive(Clone, Copy)]
pub(super) enum Grid {
    City,
    Great,
    Main,
    Drift,
}

type Few = Arc<Vec<Island>>;
/// Each cell's islands before and after those that run into others are
/// taken out.
static DRAWN: [Kept<Few>; 4] = [const { Kept::new(20_000) }; 4];
static LEFT: [Kept<Few>; 4] = [const { Kept::new(20_000) }; 4];

impl Grid {
    pub(super) const ALL: [Grid; 4] = [Grid::City, Grid::Great, Grid::Main, Grid::Drift];

    /// How big its cells are, the most one of its islands' middles is out of
    /// its cell, and the biggest it has.
    pub(super) fn size(self) -> (f64, f64, f64) {
        match self {
            Grid::City => (CITIES, 0.0, CITY_MAX),
            Grid::Great => (GREATS, 0.0, GREAT_MAX),
            Grid::Main => (ISLES, APART, ISLE_MAX),
            Grid::Drift => (DRIFTERS, APART, ISLE_MAX),
        }
    }

    /// The islands drawn for a cell.
    fn drawn(self, seed: u64, x: i64, z: i64) -> Few {
        DRAWN[self as usize].get((seed, x, z), || {
            Arc::new(match self {
                Grid::City => Isles::city(seed, x, z).into_iter().collect(),
                Grid::Great => Isles::great(seed, x, z).into_iter().collect(),
                Grid::Main => Isles::cell(seed, x, z),
                Grid::Drift => Isles::drift(seed, x, z),
            })
        })
    }

    /// Those of them that are there: that keep clear of all stronger ones.
    /// (Of all drawn, whether they're there or not: so it doesn't go on
    /// from cell to cell.)
    pub(super) fn left(self, seed: u64, x: i64, z: i64) -> Few {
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
    pub(super) fn all(seed: u64, (lo, hi): (DVec2, DVec2), reach: f64, sizes: f64) -> Vec<Island> {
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

    /// The island with a heavenly city of a cell, if there's one.
    fn city(seed: u64, cx: i64, cz: i64) -> Option<Island> {
        let h = mix(hash2(seed ^ CITY_SALT, cx, cz).wrapping_add(cx as u64));
        if h % 10 > 6 {
            return None;
        }
        let c = (DVec2::new(cx as f64, cz as f64)
            + DVec2::new(pick(h, 2, 0.3, 0.7), pick(h, 3, 0.3, 0.7)))
            * CITIES;
        Some(Island {
            // (On a whole stud.)
            c: (c / STUD as f64).round() * STUD as f64,
            y: (SKY_FROM as i64 * SIZE) as f64 + pick(h, 5, 3700.0, 6200.0),
            r: pick(h, 1, 2350.0, CITY_MAX),
            depth: pick(h, 6, 1500.0, 1900.0),
            kind: Isle::City,
            seed: rnd(h, 7),
            gem: gem(seed, c, h),
            rank: 0,
            great: None,
        })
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
            rank: 1,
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
        let main = Self::one(seed, h, c, (r, r * pick(h, 6, 0.55, 1.25)), up, 2);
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
        let main = Self::one(seed, h, c, (r, deep), pick(h, 5, 0.0, 1.0), 3);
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

/// What the island whose ground is nearest to `at`, over or under it, is like.
pub fn isle_at(seed: u64, at: DVec3) -> Option<Isle> {
    let (x, z) = (at.x.floor() as i64, at.z.floor() as i64);
    let isles = Isles::near(seed, (x, x + 1), (z, z + 1));
    let sheets = isles.at(x, z);
    let near = sheets.iter().min_by_key(|s| (s.top - at.y as i64).abs())?;
    Some(isles.0[near.of].kind)
}

/// The islands with their middles within `reach` of (x, z), nearest first:
/// what each is like, somewhere to stand half way out from its middle, and
/// how large (its radius) it is.
pub fn isles_round(seed: u64, (x, z): (f64, f64), reach: f64) -> Vec<(Isle, DVec3, f64)> {
    let p = DVec2::new(x, z);
    let mut all = Grid::all(seed, (p, p), reach, 0.0);
    all.sort_by(|a, b| {
        let far = |i: &Island| i.c.distance_squared(p);
        far(a).total_cmp(&far(b)).then(a.seed.cmp(&b.seed))
    });
    let stand = |i: &Island| {
        let p = i.c + way(i.seed, 77) * 0.5 * i.r;
        let mut top = None;
        i.sheets(p, |_, y, _| top = Some(y));
        Some((i.kind, DVec3::new(p.x, top? as f64, p.y), i.r))
    };
    all.iter().filter_map(stand).collect()
}

/// The cells `size` big with their middles within reach of a box.
pub(super) fn cells(lo: DVec2, hi: DVec2, reach: f64, size: f64, mut f: impl FnMut(i64, i64)) {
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
    pub(super) fn ground(self) -> (Colour, Colour, Colour) {
        match self {
            Isle::Meadow => (colour::TURF, colour::SOIL, colour::ROCK_LIGHT),
            Isle::Crystal => (colour::LAVENDER, colour::PURPLE, colour::DARK_BLUE),
            Isle::Ruins => (colour::CREAM, colour::SANDSTONE, colour::TAN),
            Isle::Autumn => (colour::DARK_TAN, colour::REDDISH_BROWN, colour::ROCK),
            Isle::City => (colour::TURF, colour::SANDSTONE, colour::ROCK_LIGHT),
        }
    }
}

/// The colour of crystal an island at `c` has: mostly what others round
/// there do.
pub(super) fn gem(seed: u64, c: DVec2, h: u64) -> Colour {
    let at = (c / 8000.0).floor();
    let here = hash2(seed ^ DRIFT_SALT ^ 1, at.x as i64, at.y as i64);
    let own = rnd(h, 90);
    let from = if own % 100 < 55 { here } else { own };
    colour::CRYSTALS[(rnd(from, 91) % colour::CRYSTALS.len() as u64) as usize]
}

/// The colour that goes with a crystal's, for the few others among them.
pub(super) fn companion(c: Colour) -> Colour {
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
    pub(super) fn span(&self) -> (i64, i64) {
        let r = self.r.min(ISLE_MAX);
        let low = self.y - 1.7 * self.depth - 0.25 * r;
        if self.kind == Isle::City {
            return (low as i64, self.y as i64 + heaven::TALL);
        }
        (low as i64, (self.y + RISES * r) as i64 + 460)
    }

    /// Whether `other` can't be there because of this one.
    pub(super) fn ousts(&self, other: &Island) -> bool {
        if (self.rank, self.seed) >= (other.rank, other.seed) {
            return false;
        }
        let near = CLEAR * (self.r + other.r);
        // About where its rock is, and the trees on it.
        let rock = |i: &Island| {
            let r = i.r.min(ISLE_MAX);
            let tall = if i.kind == Isle::City {
                heaven::TALL as f64
            } else {
                0.4 * r
            };
            (i.y - 1.35 * i.depth - 0.1 * r, i.y + tall)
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
    pub(super) fn crystal(&self, h: u64) -> Colour {
        let k = rnd(h, 24) % 100;
        let second = companion(self.gem);
        if rnd(self.seed, 12).is_multiple_of(7) {
            let third = colour::CRYSTALS[(rnd(self.seed, 13) % 8) as usize];
            return [self.gem, second, third][(k % 3) as usize];
        }
        if k < 86 { self.gem } else { second }
    }

    pub(super) fn relief(&self) -> Relief {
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
            Isle::City => Rolling,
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
            Isle::City => [(300.0, 0.05), (110.0, 0.02)],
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
    pub(super) fn out(&self, p: DVec2) -> f64 {
        let v = p - self.c;
        let far = v.length() / self.r;
        if far >= RAGGED {
            return far;
        }
        let q = v / self.r * 1.8;
        // (Round a city its edge keeps well clear.)
        let wild = if self.kind == Isle::City { 0.07 } else { 0.34 };
        let ragged = 1.0
            + wild * gradient2(self.seed, q.x, q.y)
            + 0.12
                * (ISLE_MAX / self.r).min(1.0)
                * gradient2(self.seed ^ 1, v.x / 110.0, v.y / 110.0);
        far / ragged.clamp(0.6, RAGGED)
    }

    /// The upside-down lake under it: its radius and level, if it has one.
    pub(super) fn lake(&self) -> Option<(f64, f64)> {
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
    pub(super) fn aether(&self, p: DVec2) -> Option<(i64, i64, bool)> {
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
    pub(super) fn sheets(&self, p: DVec2, mut f: impl FnMut(i64, i64, bool)) {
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
    pub(super) fn body(&self, p: DVec2) -> Option<(i64, i64)> {
        let d = self.out(p);
        if d >= 1.0 {
            return None;
        }
        let body = 1.0 - d * d;
        let r = self.r.min(ISLE_MAX);
        let mut top = self.y + self.rise(p, body);
        let city = self.kind == Isle::City;
        if city {
            // Level under the city, and rising a little from its edge on.
            let r = heaven::radius(self.r);
            let y = plates(self.y) as f64;
            let far = p.distance(self.c);
            top = match heaven::ground(p - self.c, r) {
                Some(up) => y + up as f64,
                None => y + (top - self.y) * 0.6 * smooth(r, r + 160.0, far),
            };
        }
        let wave = if self.great.is_some() { 640.0 } else { 210.0 };
        let rough = 0.85 + 0.45 * gradient2(self.seed ^ 3, p.x / wave, p.y / wave);
        let spikes = 1.0 - 3.0 * gradient2(self.seed ^ 4, p.x / 62.0, p.y / 62.0).abs();
        let mut bottom = self.y
            - 14.0
            - self.depth * (0.55 * (1.0 - d) + 0.45 * body) * rough
            - spikes.max(0.0) * 0.16 * r * body;
        if city {
            // (Deep enough for the beds of its water.)
            bottom -= 60.0;
        }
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
pub(super) fn footing(tops: impl IntoIterator<Item = i64>, y: i64) -> Option<i64> {
    tops.into_iter()
        .map(|t| (t + PLATE / 2).div_euclid(PLATE) * PLATE)
        .filter(|t| (y - DROP..y + DROP).contains(t))
        .max()
}

/// The middle of the heavenly city nearest to (x, z).
pub fn nearest_city(seed: u64, x: f64, z: f64) -> Option<(f64, f64)> {
    let p = DVec2::new(x, z);
    let mut near: Option<DVec2> = None;
    cells(p, p, 3.0 * CITIES, CITIES, |x, z| {
        // (Nothing's in the way of one, and they never meet.)
        let c = Isles::city(seed, x, z).map(|i| i.c);
        let nearer = |c: &DVec2| near.is_none_or(|n| c.distance(p) < n.distance(p));
        near = c.filter(nearer).or(near);
    });
    near.map(|c| (c.x, c.y))
}
