//! The depths: a burning land between a floor full of caves and a roof
//! full of them.
//!
//! Every stud column of it is the same few heights ([`Rock`]), from the
//! bottom up: the floor of the lower caves and their ceiling, the open
//! land, the roof's underside, the floor and ceiling of the roof's caves,
//! and the crust on top of everything. Where two of them meet, what's
//! between is gone: a cave ends, a pillar joins floor and roof, or (where
//! it's rock that's gone) the open land breaks through into the caves. So
//! near and far terrain are both drawn from one function, and nothing it
//! makes can hang in the air, as long as no hole goes all the way round a
//! piece of rock: holes are each in one piece, and keep clear of others.

use super::*;
use crate::city;
use brickstead_common::threads::OnceLock;

mod parts;
mod rock;
mod ruins;
mod shaft;
#[cfg(test)]
mod tests;

pub(crate) use parts::gaps_near;
use parts::*;
pub use parts::{way_in, ways};
pub use rock::*;

const RIFT_SALT: u64 = 0x4e11_0000_0000_0051;
const DOME_SALT: u64 = 0x4e11_0000_0000_0052;
const SHAFT_SALT: u64 = 0x4e11_0000_0000_0053;
const PIER_SALT: u64 = 0x4e11_0000_0000_0054;
const FALL_SALT: u64 = 0x4e11_0000_0000_0055;
const DRIP_SALT: u64 = 0x4e11_0000_0000_0056;
const CAVE_SALT: u64 = 0x4e11_0000_0000_0057;
const ROOF_SALT: u64 = 0x4e11_0000_0000_0058;

/// Over this there's nothing but the crust on top of it all.
pub const ROOF_TOP: f64 = LAVA_LEVEL as f64 + CRUST - 200.0;

/// The level of the sea of lava that somebody at height `y` sees: the open
/// land's, or the one in the caves under it.
pub fn lava_level(y: f64) -> i64 {
    if y < (LAVA_LEVEL - 200) as f64 {
        UNDER_LEVEL
    } else {
        LAVA_LEVEL
    }
}

/// The level of the lava that floods the lower caves.
pub const UNDER_LEVEL: i64 = LAVA_LEVEL - 1300;

/// How high over the sea of lava the roof hangs, about, and where in the
/// rock over that its caves are, and its top.
const ROOF: f64 = 1750.0;
const LOFTS: f64 = 2950.0;
const CRUST: f64 = 3660.0;

/// The least rock there is between caves and the open.
const THICK: f64 = 110.0;
/// The least room under the roof, but for where it comes down to the
/// ground.
const ROOM: f64 = 330.0;

/// What the land down there is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Burnt {
    /// Dunes of ash, burnt trees and old bones.
    Ash,
    /// Columns of basalt, stepped like a giant's stairs.
    Basalt,
    /// Red ground under huge glowing fungi.
    Crimson,
    /// Ridges of black glass.
    Obsidian,
}

/// A stud column of the depths, from the bottom up. There's rock from the
/// abyss to `deep`, from `lid` to `land`, from `roof` to `loft` and from
/// `vault` to `crust`; where one of those ends no higher than it starts
/// there's none.
#[derive(Clone, Copy, Debug)]
pub struct Rock {
    /// The floor and ceiling of the lower caves.
    pub deep: i64,
    pub lid: i64,
    /// The open land, and the roof's underside over it.
    pub land: i64,
    pub roof: i64,
    /// The floor and ceiling of the roof's caves.
    pub loft: i64,
    pub vault: i64,
    /// The top of it all: the deep's rock goes on from there.
    pub crust: i64,
    /// From where on up it's of the deep already.
    shell_from: i64,
    pub kind: Burnt,
    /// How much of its kind it is: 1 well inside, down to a half (or, of
    /// ash, less) where it runs over into another.
    pub much: f64,
    /// How much of the crimson ground there is.
    crimson: f64,
    /// The colours of the land, of the roof over it, and of the crust.
    pub top: Colour,
    pub under: Colour,
    pub shell: Colour,
    /// How far it is to where the land, or the roof, is broken through
    /// (less than nothing inside).
    edge: f64,
    /// Patches, some 85 to 300 units across: about -0.3 to 0.3.
    patch: f64,
    /// Lava that falls here, from and to where.
    fall: Option<(i64, i64)>,
    /// A ruined city's street or lot, if it's one.
    pub ruin: Option<Ruined>,
}

/// What's on the land in a ruined city.
#[derive(Clone, Copy, Debug)]
pub struct Ruined {
    /// What a street's still tiled with there.
    tile: Option<Colour>,
    /// Up to where rubble lies.
    heap: i64,
}

/// Rock of a column, from the bottom up: from and to, and what colour it
/// is on top, underneath and down its sides.
#[derive(Clone, Copy, Debug)]
pub struct Slab {
    pub lo: i64,
    pub hi: i64,
    pub top: Colour,
    pub under: Colour,
    pub side: Colour,
}

impl Rock {
    /// Whether there's a sea of lava here.
    pub fn sea(&self) -> bool {
        self.land < LAVA_LEVEL && self.lid < self.land
    }

    /// Whether a ruined city's street or a house is there, or was.
    fn paved(&self) -> bool {
        self.ruin.is_some() && self.top != colour::ASH
    }

    /// Whether the lower caves are flooded here.
    pub fn flooded(&self) -> bool {
        self.deep < UNDER_LEVEL && self.deep < self.lid
    }

    /// The rock in it, with lava's surface as that of rock.
    fn slabs(&self) -> impl Iterator<Item = Slab> {
        let rock = self.rock(LAVA_LEVEL);
        let lower = |top| if top == self.top { colour::BASALT } else { top };
        let one = |lo: i64, hi: i64, top, under| Slab {
            lo,
            hi,
            top,
            under,
            side: rock,
        };
        let deep = if self.flooded() {
            one(ABYSS, UNDER_LEVEL.min(self.lid), colour::LAVA, rock)
        } else {
            one(ABYSS, self.deep, self.floor(), rock)
        };
        let land = if self.sea() {
            one(self.lid, LAVA_LEVEL, colour::LAVA, rock)
        } else {
            one(self.lid, self.land, self.top, rock)
        };
        let all = [
            deep,
            land,
            one(self.roof, self.loft, colour::CINDER, self.under),
            one(self.vault, self.crust, self.shell, lower(self.under)),
        ];
        // (What's up in a way in is too dark to see.)
        let up = (self.roof == self.crust).then(|| {
            one(
                self.crust,
                self.crust + COURSE,
                self.shell,
                colour::DEEP_ROCK_HOT,
            )
        });
        let all = all.into_iter().chain(up);
        // Those that meet are one.
        let mut out: Vec<Slab> = Vec::with_capacity(4);
        for s in all.filter(|s| s.lo < s.hi) {
            match out.last_mut() {
                Some(l) if l.hi >= s.lo => {
                    l.hi = s.hi;
                    l.top = s.top;
                }
                _ => out.push(s),
            }
        }
        out.into_iter()
    }

    /// What colour its rock is `y` high: in beds, a little askew.
    fn rock(&self, y: i64) -> Colour {
        let bed = (y - ABYSS + (self.patch * 130.0) as i64).div_euclid(120);
        match (self.kind, rnd(0x51ab, bed as u64) % 8) {
            (Burnt::Obsidian, 0..=4) => colour::OBSIDIAN,
            (Burnt::Crimson, 0..=2) => colour::SCORCHED,
            (_, 0 | 1) => colour::CINDER,
            (_, 7) => colour::LAVA_CRUST,
            _ => colour::BASALT,
        }
    }

    /// The colour of the lower caves' floor.
    fn floor(&self) -> Colour {
        let over = (self.deep - UNDER_LEVEL) as f64 + 40.0 * self.patch;
        if over < 13.0 {
            colour::MAGMA
        } else if over < 55.0 {
            colour::LAVA_CRUST
        } else if self.patch > 0.06 {
            colour::OBSIDIAN
        } else {
            colour::BASALT
        }
    }
}

/// Everything that stands on the ground of the depths within a box (or
/// reaches in).
pub fn hell_features(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Feature)) {
    const GRID: i64 = 150;
    let reach = FEATURE_REACH;
    let wide = |v: (i64, i64)| (v.0 - reach - GRID, v.1 + reach + GRID);
    let near = Near::new(seed, wide(x), wide(z));
    let huts = rooms::entries(seed, wide(x), wide(z));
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
            let rock = rock_at(seed, px, pz, 0, &near);
            // In the caves under it and over it, where there's room.
            for (k, floor, ceiling) in [(1, rock.deep, rock.lid), (2, rock.loft, rock.vault)] {
                let g = rnd(h, 60 + k);
                if roll >= 14 + 6 * k
                    || ceiling - floor < 200
                    || k == 1 && floor < UNDER_LEVEL + 2 * COURSE
                    || rock.edge < 130.0
                {
                    continue;
                }
                let most = (ceiling - floor) as f64 - 90.0;
                let (what, tall, wide, colour) = match g % 8 {
                    0 | 1 => (What::Needle, 230.0, 30.0, colour::OBSIDIAN),
                    2 => (What::Needle, 160.0, 34.0, colour::BASALT),
                    3 => (What::Fungus, 90.0, 44.0, colour::ORANGE),
                    4 => (What::Fungus, 70.0, 36.0, colour::MAGENTA),
                    // (Still hot: they light the caves up.)
                    5 | 6 => (What::Needle, 110.0, 26.0, colour::MAGMA),
                    _ => (What::Crystal, 190.0, 38.0, colour::CRYSTAL_RUBY),
                };
                let size = pick(g, 1, 0.5, 1.2);
                if tall * size > most {
                    continue;
                }
                f(Feature {
                    what,
                    at: DVec3::new(px as f64, plates(floor as f64) as f64, pz as f64),
                    tall: tall * size,
                    wide: wide * size,
                    colour,
                    seed: g,
                });
            }
            let ground = rock.land;
            // (Nor on the way into the backrooms.)
            let hidden = huts.iter().any(|w| w.is_by(px, pz));
            if ground < LAVA_LEVEL + 4 * COURSE || rock.edge < 130.0 || rock.paved() || hidden {
                continue;
            }
            let foot = (ground + PLATE / 2).div_euclid(PLATE) * PLATE;
            let at = DVec3::new(px as f64, foot as f64, pz as f64);
            let room = (rock.roof - ground) as f64;
            // Fewer and smaller towards where another kind starts.
            let inside = smooth(0.45, 0.95, rock.much);
            let size = 0.6 + 0.4 * inside;
            let few = |percent: f64| (roll as f64) < percent * (0.25 + 0.75 * inside);
            let mut one = |what, tall: f64, wide: f64, colour| {
                // (Only where there's room for it.)
                if tall * size + 80.0 < room {
                    f(Feature {
                        what,
                        at,
                        tall: tall * size,
                        wide: wide * size,
                        colour,
                        seed: h,
                    })
                }
            };
            let fungus = |wide: f64| {
                let c = match (h >> 24) % 10 {
                    0..=2 => colour::RED,
                    3..=5 => colour::ORANGE,
                    6..=8 => colour::MAGENTA,
                    _ => colour::PURPLE,
                };
                (What::Fungus, wide * 1.1 + pick(h, 10, 50.0, 190.0), wide, c)
            };
            let rib = (
                What::Rib,
                pick(h, 9, 90.0, 150.0),
                pick(h, 10, 60.0, 90.0),
                colour::CREAM,
            );
            let (what, tall, wide, colour) = match rock.kind {
                Burnt::Crimson if few(24.0) => fungus(pick(h, 9, 45.0, 130.0)),
                // The first small ones, before it's crimson all over.
                Burnt::Ash if rock.crimson > 0.2 && roll < 7 => fungus(pick(h, 9, 36.0, 60.0)),
                Burnt::Ash if few(13.0) => (
                    What::Snag,
                    pick(h, 9, 90.0, 210.0),
                    pick(h, 10, 40.0, 80.0),
                    colour::BLACK,
                ),
                Burnt::Ash if roll == 13 => rib,
                Burnt::Basalt if roll == 0 => rib,
                _ => continue,
            };
            one(what, tall, wide, colour);
        }
    }
}

pub(super) fn hell(wg: &WorldGen, reg: &ShapeRegistry, origin: I64Vec3) -> Section {
    let columns = Columns::at(wg.seed, origin);
    let Columns {
        rocks,
        features,
        limbs,
    } = columns.get().expect("worked out");
    let (lo, hi) = (origin.y, origin.y + SIZE);
    let nothing = |r: &Rock| {
        let open = |a: i64, b: i64| a <= lo && b >= hi;
        !r.sea() && r.fall.is_none() && open(r.land, r.roof) || r.crust <= lo
    };
    let near =
        |f: &&Feature| f.at.y - 100.0 < hi as f64 && f.at.y + FEATURE_TALL as f64 > lo as f64;
    let limbs: Vec<city::Limb> = (limbs.iter())
        .filter(|l| {
            let (from, to) = l.bounds();
            from.y < hi as f64 && to.y > lo as f64
        })
        .copied()
        .collect();
    let mut pieces = Vec::new();
    if rocks.iter().any(|r| r.ruin.is_some()) {
        let of = |v: i64| (v, v + SIZE);
        let ranges = [of(origin.x), (lo, hi), of(origin.z)];
        city::each_ruin(wg, reg, ranges, |piece| pieces.push(piece));
    }
    let bare = pieces.is_empty() && limbs.is_empty();
    let shelves = shaft::Shelves::near(wg.seed, origin);
    let of = |v: i64| (v, v + SIZE);
    let entries: Vec<_> = (rooms::entries(wg.seed, of(origin.x), of(origin.z)).into_iter())
        .filter(|w| w.is_within(lo, hi))
        .collect();
    let bare = bare && shelves.is_empty() && entries.is_empty();
    if bare && rocks.iter().all(nothing) && !features.iter().any(|f| near(&f)) {
        return Section::new();
    }
    let mut c = Canvas::new(origin);
    for (k, r) in rocks.iter().enumerate() {
        let (i, j) = (k as i64 % N, k as i64 / N);
        let (sx, sz) = (origin.x / STUD + i, origin.z / STUD + j);
        let mut fill = |from: i64, to: i64, thick: i64, top: Colour, under: Colour| {
            if from < to && from < hi && to > lo {
                let last = std::cell::Cell::new((i64::MIN, colour::BLACK));
                c.column(sx, sz, from, to, |y| {
                    if to - y <= thick {
                        top
                    } else if y < from + COURSE {
                        under
                    } else {
                        // (In whole courses, for whole bricks.)
                        let course = (y - lo) / COURSE;
                        if last.get().0 != course {
                            last.set((course, r.rock(lo + course * COURSE)));
                        }
                        last.get().1
                    }
                });
            }
        };
        let thick = match (r.kind, r.top) {
            (Burnt::Basalt, _) => PLATE,
            (_, colour::MAGMA) => COURSE,
            _ => 2 * COURSE,
        };
        fill(ABYSS, r.deep, COURSE, r.floor(), colour::BLACK);
        fill(r.lid, r.land, thick, r.top, r.rock(r.lid));
        fill(r.roof, r.loft, COURSE, colour::CINDER, r.under);
        // Hell's own rock, then the deep's.
        let own = r.shell_from.clamp(r.vault, r.crust);
        let own = own.div_euclid(COURSE) * COURSE;
        fill(r.vault, own.max(r.vault), COURSE, r.shell, r.rock(r.vault));
        let from = own.max(r.vault);
        if from < r.crust && from < hi && r.crust > lo {
            let last = std::cell::Cell::new((i64::MIN, colour::BLACK));
            c.column(sx, sz, from, r.crust, |y| {
                let course = (y - lo) / COURSE;
                if last.get().0 != course {
                    // (As one brick of it would be.)
                    let slot = |s: i64| s.div_euclid(4) * 4 * STUD;
                    let at = I64Vec3::new(slot(sx), lo + course * COURSE, slot(sz));
                    last.set((course, super::deep::plain(wg.seed, at.as_dvec3())));
                }
                last.get().1
            });
        }
        if r.edge < 0.0 && r.roof == r.crust {
            let at = I64Vec3::new(sx * STUD, 0, sz * STUD);
            for (from, to) in shelves.over(at.as_dvec3().xz()) {
                if from < hi && to > lo {
                    c.column(sx, sz, from, to, |y| {
                        let slot = |s: i64| s.div_euclid(4) * 4 * STUD;
                        let at = I64Vec3::new(slot(sx), y.div_euclid(COURSE) * COURSE, slot(sz));
                        super::deep::glowing(wg.seed, at.as_dvec3())
                    });
                }
            }
        }
        if r.flooded() {
            c.pour(sx, sz, r.deep, UNDER_LEVEL.min(r.lid), Fluid::Lava);
        }
        if r.sea() {
            c.pour(sx, sz, r.land, LAVA_LEVEL, Fluid::Lava);
        }
        // What grows down from the red roof, some of it with a glowing tip.
        let wild = smooth(0.5, 0.9, r.crimson) * smooth(0.0, 0.16, r.patch);
        let h = hash2(wg.seed ^ DRIP_SALT, sx, sz);
        if (h & 0xffff) as f64 <= wild * 1100.0 && r.roof < r.loft && r.fall.is_none() {
            let long = pick(h, 1, 0.1, 1.0) * (r.roof - r.land - 120).min(360) as f64;
            let tip = r.roof - long as i64;
            c.column(sx, sz, tip, r.roof, |y| {
                if h >> 20 & 1 == 0 && y < tip + COURSE {
                    colour::MAGMA
                } else {
                    colour::DARK_RED
                }
            });
        }
        if let Some((from, to)) = r.fall {
            c.pour(sx, sz, from, to, Fluid::Lava);
        }
    }
    let built = ruins::draw(wg, &mut c, rocks, pieces, &limbs);
    for f in features.iter().filter(near) {
        c.stand(f, |x, z| {
            let k = (z - origin.z).div_euclid(STUD) * N + (x - origin.x).div_euclid(STUD);
            let r = &rocks[k as usize];
            [r.deep, r.land, r.loft]
        });
    }
    for w in &entries {
        rooms::hut(w, &mut c);
    }
    let mut out = c.build(wg, reg);
    for piece in built {
        out.insert(reg, piece);
    }
    out
}

/// The far terrain of the depths: the rock at each of `n` by `n` points
/// `cell` apart from (x, z) on.
pub fn hell_far(seed: u64, (x, z): (i64, i64), n: i64, cell: i64) -> Vec<Vec<Slab>> {
    let near = Near::new(seed, (x, x + n * cell), (z, z + n * cell));
    (0..n * n)
        .map(|k| {
            rock_at(seed, x + k % n * cell, z + k / n * cell, cell, &near)
                .slabs()
                .collect()
        })
        .collect()
}

/// The iron that grows in ruined cities in a box, where it's thicker than
/// `least`, from far off: boxes, and their colours.
pub fn iron_far(
    seed: u64,
    x: (i64, i64),
    z: (i64, i64),
    least: f64,
    mut f: impl FnMut(DVec3, DVec3, Colour),
) {
    city::ruin_roots(seed, x, z, |l| {
        let r = l.thick.0.max(l.thick.1);
        if r >= least {
            // (Thinner than its corners, or it'd look twice as thick.)
            let r = r * 0.6;
            f(
                l.from.min(l.to) - r,
                l.from.max(l.to) + r,
                colour::RUST_DARK,
            );
        }
    });
}

/// The lava falling in a box, from far off: from and to.
pub fn falls_far(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(DVec3, DVec3)) {
    let near = Near::new(seed, x, z);
    for g in &near.falls {
        let r = rock_at(seed, g.at.x as i64, g.at.y as i64, 0, &near);
        let Some((lo, hi)) = r.fall else {
            continue;
        };
        let half = (g.along.abs() * g.wide + g.along.perp().abs() * g.thin) * 0.85;
        f(
            DVec3::new(g.at.x - half.x, lo as f64, g.at.y - half.y),
            DVec3::new(g.at.x + half.x, hi as f64, g.at.y + half.y),
        );
    }
}
