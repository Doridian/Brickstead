//! Space, over the islands and on up to the end of the world: nothing but
//! rocks, each by itself and none large, that drift where nothing weighs
//! anything. There's one in about a quarter of the cells of a coarse grid,
//! wholly within its cell, so whoever draws a place asks only the cells
//! there. They're full of what's rare further down: ore in lodes, metal by
//! the lump, and geodes lined with crystal.

use super::*;
use crate::noise::{gradient3, hash3};
use brickstead_common::layer::{SPACE_FROM, SPACE_STOREY};

/// The rocks' cells (units): two of them to a storey.
pub const CELL: i64 = SPACE_STOREY as i64 * SIZE / 2;
/// Where the lowest are.
pub const FROM: i64 = SPACE_FROM as i64 * SIZE;
const ROCK_SALT: u64 = 0x5ace_0000_0000_0071;
/// So many cells in a hundred have one: fewer in the lowest storey.
const CHANCE: (u64, u64) = (26, 14);
/// How far (of its radius) one's surface goes in and out at most.
const ROUGH: f64 = 1.45;
/// The largest there are (units).
const GREAT: f64 = 780.0;
const _: () = assert!(GREAT * ROUGH * 2.0 < CELL as f64);

/// Up to here (units) things weigh what they do on the ground: 30 m over the
/// highest of the islands and what stands on them.
pub const WEIGHS_TO: f64 = 64_500.0;
/// And from here on up they weigh nothing: just under the lowest rocks.
pub const FLOATS_FROM: f64 = FROM as f64 - 1000.0;

/// How much things weigh at height `y`, of what they do on the ground: all of
/// it up to over the islands, then less and less, and nothing in space.
/// Whatever falls goes by this, on the server and drawn by the client.
pub fn weight(y: f64) -> f64 {
    1.0 - smooth(WEIGHS_TO, FLOATS_FROM, y)
}

/// How far under level the world's edge is seen from height `y`, as a part
/// of 1 straight down: about where the islands are too far off to be drawn.
pub fn dip(y: f64) -> f32 {
    ((y - 54_000.0) / 130_000.0).clamp(0.05, 0.5) as f32
}

/// How far height `y` is out in space, 0 to 1: there the sky's black, and
/// there's no air for haze or sound.
pub fn out(y: f64) -> f32 {
    smooth(62_500.0, FROM as f64 - 1500.0, y) as f32
}

/// What one's made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Make {
    /// Grey stone under dust, with lodes of ore.
    Stony,
    /// Metal through and through, some of it gold.
    Iron,
    /// Ice, with sapphire in it.
    Icy,
    /// A shell round a hollow lined with crystal, and a way in.
    Geode,
}

/// One rock.
#[derive(Clone, Debug)]
pub struct Rock {
    pub at: DVec3,
    /// About how far it is from its middle to its surface.
    pub r: f64,
    pub make: Make,
    seed: u64,
    /// Which way it's long, and how much.
    long: DVec3,
    stretch: f64,
    /// Where something hit it, and how wide it left it.
    craters: Vec<(DVec3, f64)>,
    crystal: Colour,
    /// Bits that keep it company.
    grit: Vec<(DVec3, f64)>,
    /// What's worth most, right in the middle of a few.
    pub heart: bool,
}

/// A way in space from `h`'s `k`th draw.
fn aim(h: u64, k: u64) -> DVec3 {
    let v = |i: u64| pick(h, k + 1000 * i, -1.0, 1.0);
    DVec3::new(v(0), v(1), v(2)).normalize_or(DVec3::Y)
}

impl Rock {
    /// The one in cell `c`, if there is.
    pub fn of(seed: u64, c: I64Vec3) -> Option<Self> {
        if c.y < 0 {
            return None;
        }
        // (Not `hash3`: that's the same on both sides of the origin.)
        let h = [c.x, c.y, c.z]
            .into_iter()
            .fold(seed ^ ROCK_SALT, |h, v| mix(h ^ v as u64));
        let chance = if c.y < 2 { CHANCE.1 } else { CHANCE.0 };
        if h % 100 >= chance {
            return None;
        }
        let r = match rnd(h, 1) % 100 {
            0..52 => pick(h, 2, 90.0, 210.0),
            52..90 => pick(h, 2, 210.0, 400.0),
            _ => pick(h, 2, 480.0, GREAT),
        };
        let make = match rnd(h, 3) % 100 {
            0..52 => Make::Stony,
            52..72 => Make::Iron,
            72..84 => Make::Icy,
            _ => Make::Geode,
        };
        let room = CELL as f64 / 2.0 - r * ROUGH;
        let mid = (c.as_dvec3() + 0.5) * CELL as f64 + DVec3::Y * FROM as f64;
        let off = |k| pick(h, k, -room, room);
        let at = (mid + DVec3::new(off(4), off(5), off(6))).round();
        let craters = (0..2 + rnd(h, 7) % 5)
            .map(|k| {
                let wide = r * pick(h, 20 + k, 0.22, 0.55);
                (aim(h, 30 + k) * (r + 0.45 * wide), wide)
            })
            .collect();
        // Each clear of the rock, and in the cell.
        let grit = (0..rnd(h, 8) % 9)
            .filter_map(|k| {
                let small = pick(h, 50 + k, 14.0, 34.0) + 0.05 * r;
                let p = aim(h, 60 + k) * (r * pick(h, 70 + k, 1.5, 2.2) + 2.0 * small + 30.0);
                let far = (at + p - mid).abs().max_element() + small * ROUGH;
                (far < CELL as f64 / 2.0).then_some((p, small))
            })
            .collect();
        Some(Self {
            at,
            r,
            make,
            seed: h,
            long: aim(h, 9),
            stretch: pick(h, 10, 0.68, 1.0),
            craters,
            crystal: colour::CRYSTALS[(rnd(h, 11) % 8) as usize],
            grit,
            heart: r > 300.0 && rnd(h, 12).is_multiple_of(4),
        })
    }

    /// Those with anything between two corners.
    pub fn near(seed: u64, lo: I64Vec3, hi: I64Vec3) -> Vec<Self> {
        let cell = |p: I64Vec3| (p - I64Vec3::Y * FROM).div_euclid(I64Vec3::splat(CELL));
        let (a, b) = (cell(lo), cell(hi - 1));
        (a.y..=b.y)
            .flat_map(|y| (a.z..=b.z).map(move |z| (y, z)))
            .flat_map(|(y, z)| (a.x..=b.x).map(move |x| I64Vec3::new(x, y, z)))
            .filter_map(|c| Self::of(seed, c))
            .filter(|r| {
                let (from, to) = r.bounds();
                from.cmplt(hi.as_dvec3()).all() && to.cmpgt(lo.as_dvec3()).all()
            })
            .collect()
    }

    /// The box all of it is in.
    pub fn bounds(&self) -> (DVec3, DVec3) {
        let mut lo = DVec3::splat(-self.r * ROUGH);
        let mut hi = -lo;
        for &(p, r) in &self.grit {
            lo = lo.min(p - r * ROUGH);
            hi = hi.max(p + r * ROUGH);
        }
        (self.at + lo, self.at + hi)
    }

    /// The boxes its parts are in, to draw them by.
    pub fn parts(&self) -> impl Iterator<Item = (DVec3, DVec3)> {
        let own = std::iter::once((DVec3::ZERO, self.r));
        own.chain(self.grit.iter().copied()).map(|(p, r)| {
            let mid = self.at + p;
            (mid - r * ROUGH, mid + r * ROUGH)
        })
    }

    /// What there is of it at `p`: none if that's outside.
    pub fn colour(&self, p: DVec3) -> Option<Colour> {
        self.seen(p, 0.0)
    }

    /// What it looks like at `p` in cubes `cell` big: without the small
    /// bumps, and all that's in the outermost of them as on its surface.
    pub fn far(&self, p: DVec3, cell: f64) -> Option<Colour> {
        self.seen(p, cell)
    }

    fn seen(&self, p: DVec3, cell: f64) -> Option<Colour> {
        let fine = cell == 0.0;
        let p = p - self.at;
        let far = p.length();
        if far < self.r * ROUGH {
            let deep = self.deep(p, far, fine)?;
            // (A lode that comes out shows from far off all the same.)
            let deep = if deep < 0.9 * cell { 0.0 } else { deep };
            return self.inside(p, far, deep);
        }
        // Its company: lumps of the same.
        let near = |&&(q, r): &&(DVec3, f64)| p.distance_squared(q) < (r * ROUGH) * (r * ROUGH);
        let &(q, r) = self.grit.iter().find(near)?;
        let bump = gradient3(self.seed, p.x / r, p.y / r, p.z / r);
        (p.distance(q) < r * (0.85 + 0.6 * bump)).then(|| self.skin())
    }

    /// How far under its surface `p` is, from its middle, if it is.
    fn deep(&self, p: DVec3, far: f64, fine: bool) -> Option<f64> {
        let along = p.dot(self.long);
        // Squeezed across its long side.
        let across = (far * far - along * along).max(0.0).sqrt() / self.stretch;
        let round = (along * along + across * across).sqrt();
        if round > self.r * 1.42 {
            return None;
        }
        let q = p / self.r;
        let s = self.seed;
        let mut top = 1.0 + 0.42 * gradient3(s, q.x * 1.3, q.y * 1.3, q.z * 1.3);
        if fine {
            top += 0.13 * gradient3(s ^ 1, q.x * 4.1, q.y * 4.1, q.z * 4.1);
        }
        let deep = self.r * top - round;
        let dug = (self.craters.iter())
            .map(|&(c, r)| p.distance(c) - r)
            .fold(f64::MAX, f64::min);
        let deep = deep.min(dug);
        (deep > 0.0).then_some(deep)
    }

    /// What's `deep` under its surface at `p`; nothing in a geode's hollow.
    fn inside(&self, p: DVec3, far: f64, deep: f64) -> Option<Colour> {
        let s = self.seed;
        let wave = |k: u64, wide: f64| gradient3(s ^ k, p.x / wide, p.y / wide, p.z / wide);
        // (Each cell by itself.)
        let dice = || hash3(s, p.x as i64 / 20, p.y as i64 / 12, p.z as i64 / 20) % 100;
        Some(match self.make {
            // Its lodes come out here and there.
            Make::Stony if deep < 9.0 && wave(6, 120.0) < 0.36 => {
                if wave(5, 90.0) > 0.1 {
                    colour::ASH
                } else {
                    colour::CINDER
                }
            }
            Make::Stony => match wave(6, 120.0) {
                v if v > 0.22 && dice() < 45 => {
                    if wave(7, 400.0) > 0.0 {
                        colour::GOLD_ORE
                    } else {
                        colour::IRON_ORE
                    }
                }
                v if v < -0.42 => self.crystal,
                _ if wave(8, 70.0) > 0.3 => colour::ROCK,
                _ => colour::BASALT,
            },
            Make::Iron => match wave(6, 85.0).abs() {
                v if v < 0.05 => colour::GOLD,
                v if v < 0.2 => colour::METAL,
                _ if deep < 9.0 => colour::RUST_DARK,
                _ => colour::IRON_ORE,
            },
            Make::Icy => match wave(6, 110.0) {
                v if v > 0.3 => colour::CRYSTAL_SAPPHIRE,
                _ if deep < 9.0 && wave(5, 80.0) > 0.0 => colour::SNOW,
                v if v < -0.35 => colour::CINDER,
                _ => colour::ICE,
            },
            Make::Geode => {
                let shell = (0.24 * self.r).clamp(34.0, 90.0);
                let way = self.craters[0].0.normalize_or(DVec3::Y);
                let in_way = p.dot(way) > 0.0
                    && (far * far - p.dot(way).powi(2)).max(0.0).sqrt() < 26.0 + 0.1 * self.r;
                if in_way || deep > shell + 16.0 + 22.0 * wave(9, 45.0).abs() {
                    return None;
                }
                match deep {
                    d if d > shell => self.crystal,
                    d if d > shell - 9.0 => colour::CRYSTAL_CLEAR,
                    d if d < 9.0 && wave(5, 90.0) > 0.1 => colour::ASH,
                    _ if wave(6, 120.0) > 0.3 && dice() < 40 => colour::GOLD_ORE,
                    _ => colour::BASALT,
                }
            }
        })
    }

    /// The colour most of it is on the outside.
    pub fn skin(&self) -> Colour {
        match self.make {
            Make::Stony => colour::CINDER,
            Make::Iron => colour::RUST_DARK,
            Make::Icy => colour::ICE,
            Make::Geode => colour::BASALT,
        }
    }
}

/// The lowest and highest sections with some of a rock in them in column
/// (x, z) of `layer`; the highest is just under the layer if there's none.
pub(super) fn bounds(seed: u64, layer: Layer, x: i32, z: i32) -> (i32, i32) {
    let (first, last) = layer.span();
    let lo = SectionPos(IVec3::new(x, first, z)).origin();
    let hi = SectionPos(IVec3::new(x, last, z)).origin() + SIZE;
    let (mut from, mut to) = (last + 1, first - 1);
    for rock in Rock::near(seed, lo, hi) {
        for (a, b) in rock.parts() {
            let beside = a.x > hi.x as f64 || b.x < lo.x as f64;
            if beside || a.z > hi.z as f64 || b.z < lo.z as f64 {
                continue;
            }
            let section = |y: f64| (y / SIZE as f64).floor() as i32;
            from = from.min(section(a.y));
            to = to.max(section(b.y));
        }
    }
    if from > to {
        return (first, first - 1);
    }
    (from.max(first), to.min(last))
}

/// The section of space at `origin`.
pub(super) fn space(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let rocks = Rock::near(wg.seed, origin, origin + SIZE);
    if rocks.is_empty() {
        return Section::new();
    }
    let mut c = Canvas::new(origin);
    for rock in &rocks {
        for (a, b) in rock.parts() {
            c.draw(a, b, |p| rock.colour(p));
        }
        if rock.heart {
            hoard(&mut c, rock.at);
        }
    }
    c.build(wg, reg)
}

/// A little chamber near `mid`, wholly in one section, with a heartstone
/// between gold bars.
fn hoard(c: &mut Canvas, mid: DVec3) {
    let unit = I64Vec3::new(STUD, PLATE, STUD);
    let mid = mid.floor().as_i64vec3();
    let corner = mid.div_euclid(I64Vec3::splat(SIZE)) * SIZE;
    let within = (mid - corner).clamp(I64Vec3::splat(80), I64Vec3::splat(SIZE - 80));
    let at = corner + within.div_euclid(unit) * unit;
    let (sx, sz) = (at.x / STUD, at.z / STUD);
    for (i, j) in (-4..4).flat_map(|j| (-4..4).map(move |i| (i, j))) {
        let (x, z) = (sx + i, sz + j);
        let wall = i == -4 || i == 3 || j == -4 || j == 3;
        let (floor, top) = (at.y - 2 * PLATE, at.y + 9 * PLATE);
        c.column(x, z, floor, top + 2 * PLATE, |_| colour::OBSIDIAN);
        c.column(x, z, at.y - PLATE, at.y, |_| colour::GOLD);
        if !wall {
            c.clear(x, z, at.y, top);
        }
    }
    let mut put = |name, i: i64, j: i64, of| {
        let p = at + I64Vec3::new(i * STUD, 0, j * STUD);
        c.loose.push((name, p, of));
    };
    put("heartstone", 0, 0, colour::CRYSTAL_RUBY);
    for (i, j) in [(-2, -2), (1, -2), (-2, 1), (1, 1)] {
        put("gold_bar", i, j, colour::GOLD);
    }
}
