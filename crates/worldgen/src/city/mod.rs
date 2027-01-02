//! Cities (§10): a biome, not a feature, so they're of any size and shape.
//!
//! `region` says where they are and makes the land gentle there, `plan`
//! lays out streets and blocks, `lots` says what's built on them. Here is
//! what the generator asks: what the ground is at a place (`spot`), the
//! pieces in a section (`for_each`), and what's seen from afar (`masses`,
//! `trees`, `lamps`).

mod below;
mod lots;
mod plan;
mod region;
mod ruin;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use self::tests::hangs_together;

use std::sync::Arc;

use glam::I64Vec3;

use self::plan::{Block, District, Found, STEP, Street, Use, WALK, district_at, districts_in};
use super::features::{Build, Piece};
use super::footing;
use super::harbour::{self, Docks, Frame, Trade};
use super::kept::Kept;
use super::lighthouses::{self, Pier};
use super::noise::{chance, gradient2, hash2, pick, range, rnd};
use super::structures::{Tree, column_top};
use super::towns::{self, Town};
use super::underground::Hollow;
use super::{COURSE, PLATE, SIZE, STUD, WorldGen, roads};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

pub(crate) use self::below::{
    level as ruins_level, roof as ruins_roof, tamed as ruined_land, urban as ruins,
};
pub use self::lots::Mass;
pub(crate) use self::lots::car as parked_car;
pub(crate) use self::region::is_country;
pub use self::region::{HOME, OFF as EDGE, land, tamed, urban};
pub use self::ruin::masses as ruin_masses;
pub(crate) use self::ruin::{
    Limb, for_each as each_ruin, ground as ruined_ground, roots as ruin_roots,
};

/// Which city: one on the ground, or one of those in the depths (`below`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    pub seed: u64,
    pub below: bool,
}

impl Site {
    const fn above(seed: u64) -> Self {
        Self { seed, below: false }
    }

    /// What to keep its plans by.
    fn key(self) -> u64 {
        if self.below {
            super::noise::mix(self.seed ^ BELOW_SALT)
        } else {
            self.seed
        }
    }
}

const BELOW_SALT: u64 = 0xc171_0000_0000_0097;

/// Street lamps are this many studs apart, on alternate sides.
const LAMPS: i64 = 24;
/// Trees down the middle of a boulevard, this many studs apart.
const MEDIAN: (i64, i64) = (8, 12);
const TREES: i64 = 16;
/// Parks and greens have at most a tree to each square of this many studs.
const PLOT: i64 = 8;

/// What a city makes of a stud column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// Its ground's height, where that isn't the land's own.
    pub height: Option<i64>,
    /// A bridge's height over it.
    pub deck: Option<i64>,
    /// The level water stands at over it.
    pub water: Option<i64>,
    /// What street or path it's paved with.
    pub paved: Option<Colour>,
    /// What it's seen as from afar.
    pub colour: Colour,
    /// Nothing grows there.
    pub built: bool,
}

const TURF: Spot = Spot {
    height: None,
    deck: None,
    water: None,
    paved: None,
    colour: colour::TURF,
    built: false,
};

fn studs(v: i64) -> i64 {
    v.div_euclid(STUD)
}

fn to_plate(h: i64) -> i64 {
    (h + PLATE / 2).div_euclid(PLATE) * PLATE
}

/// What's made of the column at (x, z) (units), if it's in a city's streets
/// or blocks.
pub fn spot(seed: u64, x: i64, z: i64) -> Option<Spot> {
    let site = Site::above(seed);
    if (x.abs().max(z.abs()) as f64) < HOME.0 * 0.7 {
        return None;
    }
    let (x, z) = (studs(x), studs(z));
    let district = district_at(site, x, z)?;
    match district.find(x, z)? {
        Found::Street(s) => {
            let (t, a) = s.along(x, z);
            if !s.is_live(t) {
                return None;
            }
            let paved = marking(site, s, x, z, t, a);
            let spot = Spot {
                paved,
                colour: paved.unwrap_or(colour::TURF),
                built: paved.is_some(),
                ..TURF
            };
            Some(match s.deck(t) {
                Some(h) => Spot {
                    deck: Some(h),
                    built: true,
                    paved: paved.or(Some(colour::ASPHALT)),
                    ..spot
                },
                None => Spot {
                    height: Some(s.height(t)),
                    ..spot
                },
            })
        }
        Found::Crossing(h) => {
            let h = h?;
            let (i, j) = (x - district.at.x, z - district.at.z);
            let (wx, wz) = district.widths();
            let c = kerbed(site, x, z, (i, wx), (j, wz));
            Some(Spot {
                height: Some(h),
                paved: Some(c),
                colour: c,
                built: true,
                ..TURF
            })
        }
        Found::Block(b) => block_spot(site, b, x, z),
    }
}

/// The docks of a block that's in the sea: along the side of it with a
/// street by it.
fn docks(seed: u64, b: &Block) -> Option<Arc<Pier>> {
    if b.used != Use::Harbour {
        return None;
    }
    harbour::KEPT.get((seed, b.at.x, b.at.z), || {
        let at = b.at;
        (0..4u8).find_map(|k| {
            let turn = (k + (b.hash >> 50) as u8 % 4) % 4;
            let (w, d) = if turn == 0 || turn == 2 {
                (at.w, at.d)
            } else {
                (at.d, at.w)
            };
            let frame = Frame {
                x: at.x,
                z: at.z,
                w,
                d,
                turn,
            };
            let street = |x: i64| {
                let (x, z) = frame.place(x, -2);
                on_street(seed, x * STUD, z * STUD)
            };
            if ![w / 6, w / 2, w * 5 / 6].into_iter().all(street) {
                return None;
            }
            let (x, z) = frame.place(w / 2, -2);
            let y = spot(seed, x * STUD, z * STUD)?.height?;
            if y > plan::HIGHEST_QUAY {
                return None;
            }
            // Ships where there's room for them, more so in some parts.
            let (x, z) = ((x * STUD) as f64, (z * STUD) as f64);
            let freight = w >= 32 && d >= 46;
            let freight = freight && (region::works(seed, x, z) || chance(b.hash, 71, 55));
            let trade = if freight {
                Trade::Freight
            } else {
                Trade::Fishing
            };
            let light = chance(b.hash, 72, 15);
            let plan = |light| Docks::plan(seed, frame, y, trade, light, b.hash);
            let pier = Pier::new(light, rnd(b.hash, 73), plan);
            (!pier.plain().is_empty()).then(|| Arc::new(pier))
        })
    })
}

fn block_spot(site: Site, b: &Block, x: i64, z: i64) -> Option<Spot> {
    match b.used {
        Use::Wild => None,
        Use::Harbour => docks(site.seed, b)?
            .docks(site.seed)
            .deck(x, z)
            .map(|(h, colour)| Spot {
                deck: Some(h),
                colour,
                built: true,
                ..TURF
            }),
        Use::Lots => {
            let lot = b.lots.iter().find(|l| l.at.holds(x, z))?;
            Some(Spot {
                height: Some(lot.y),
                colour: lot.floor(),
                built: true,
                ..TURF
            })
        }
        Use::Square(y) => Some(Spot {
            height: Some(y),
            colour: colour::LIGHT_GREY,
            built: true,
            ..TURF
        }),
        Use::Green | Use::Park(_) => {
            let ground = to_plate(plan::level(site, x, z) as i64);
            let own = Spot {
                height: Some(ground),
                ..TURF
            };
            if let Use::Park(Some((cx, cz, r, level))) = b.used {
                let off = (x - cx) * (x - cx) + (z - cz) * (z - cz);
                if off < r * r {
                    let deep = if off < (r - 3) * (r - 3) { 3 } else { 1 };
                    return Some(Spot {
                        height: Some(level - deep * COURSE),
                        water: Some(level),
                        colour: colour::WATER,
                        built: true,
                        ..TURF
                    });
                }
                // A walk round it, that holds it in.
                if off < (r + 3) * (r + 3) {
                    return Some(Spot {
                        height: Some(ground.max(level + PLATE)),
                        paved: Some(colour::TAN),
                        colour: colour::TAN,
                        built: true,
                        ..TURF
                    });
                }
            }
            if on_path(b, x, z) {
                return Some(Spot {
                    paved: Some(colour::TAN),
                    colour: colour::TAN,
                    built: true,
                    ..own
                });
            }
            Some(own)
        }
    }
}

/// Whether a park's winding paths go by (x, z).
fn on_path(b: &Block, x: i64, z: i64) -> bool {
    if !matches!(b.used, Use::Park(_)) {
        return false;
    }
    let (cx, cz) = b.at.middle();
    // How far either winds off the middle, at `t` along it.
    let wind = |k: u64, t: i64, room: i64| {
        room as f64 * 0.7 * gradient2(rnd(b.hash, k), t as f64 / 27.0, 0.37)
    };
    let off = |v: i64, mid: i64, by: f64| ((v - mid) as f64 + 0.5 - by).abs() < 1.6;
    off(z, cz, wind(60, x, b.at.d)) || off(x, cx, wind(61, z, b.at.w))
}

/// What's just off a street's side is another street's roadway, so there's
/// no sidewalk between.
fn opens(site: Site, x: i64, z: i64) -> bool {
    let Some(d) = district_at(site, x, z) else {
        return false;
    };
    match d.find(x, z) {
        Some(Found::Street(s)) => {
            let (t, a) = s.along(x, z);
            s.is_live(t) && (WALK..s.width() - WALK).contains(&a)
        }
        _ => false,
    }
}

/// A sidewalk along the sides of a crossing but where streets go on.
fn kerbed(site: Site, x: i64, z: i64, (i, wx): (i64, i64), (j, wz): (i64, i64)) -> Colour {
    let side = |i: i64, w: i64| match i {
        i if i < WALK => Some(-i - 1),
        i if i >= w - WALK => Some(w - i),
        _ => None,
    };
    match (side(i, wx), side(j, wz)) {
        (Some(_), Some(_)) => colour::LIGHT_GREY,
        (Some(by), None) if !opens(site, x + by, z) => colour::LIGHT_GREY,
        (None, Some(by)) if !opens(site, x, z + by) => colour::LIGHT_GREY,
        _ => colour::ASPHALT,
    }
}

/// What a street is paved with `t` along it and `a` across, at (x, z).
fn marking(site: Site, s: &Street, x: i64, z: i64, t: i64, a: i64) -> Option<Colour> {
    let w = s.width();
    if a < WALK || a >= w - WALK {
        let beyond = if a < WALK { -1 } else { w };
        let (ox, oz) = s.place(t, beyond);
        return Some(if opens(site, ox, oz) {
            colour::ASPHALT
        } else {
            colour::LIGHT_GREY
        });
    }
    let median = w == 20 && (MEDIAN.0..MEDIAN.1).contains(&a);
    let end = t.min(s.len() - 1 - t);
    if median && end >= 4 {
        return None;
    }
    // Stripes to walk over at the ends.
    if w >= 12 && (1..3).contains(&end) && !median {
        return Some(if a % 2 == 0 {
            colour::WHITE
        } else {
            colour::ASPHALT
        });
    }
    // (By the world, as a freeway's are.)
    let dash = if s.along_x { x } else { z }.div_euclid(4).rem_euclid(2) == 0;
    Some(match (w, a) {
        (12, 5 | 6) if dash => colour::WHITE,
        (16, 7 | 8) => colour::YELLOW,
        (16, 4 | 11) if dash => colour::WHITE,
        (20, 5 | 14) if dash => colour::WHITE,
        _ => colour::ASPHALT,
    })
}

/// Whether anything of a city's is in x.0..x.1, z.0..z.1 (units).
pub fn covers(seed: u64, x: (i64, i64), z: (i64, i64)) -> bool {
    let (x, z) = around(x, z, 2);
    districts_in(Site::above(seed), x, z).iter().any(|d| {
        d.blocks
            .iter()
            .any(|b| b.at.meets(x, z) && (b.live() || docks(seed, b).is_some()))
            || streets(d).any(|s| {
                s.at.meets(x, z) && {
                    let (from, to) = if s.along_x {
                        (x.0 - s.at.x, x.1 - s.at.x)
                    } else {
                        (z.0 - s.at.z, z.1 - s.at.z)
                    };
                    let last = s.live.len() as i64;
                    (from.div_euclid(STEP).max(0)..=(to / STEP).min(last - 1))
                        .any(|k| s.live[k as usize])
                }
            })
            || d.frame().crossing.is_some() && d.crossing().meets(x, z)
    })
}

/// A range of units in studs, and `by` more all round.
fn around(x: (i64, i64), z: (i64, i64), by: i64) -> ((i64, i64), (i64, i64)) {
    let wide = |v: (i64, i64)| (studs(v.0) - by, studs(v.1 - 1) + 1 + by);
    (wide(x), wide(z))
}

fn streets(d: &District) -> impl Iterator<Item = &Street> {
    d.streets.iter().chain(&d.frame().streets)
}

/// Whether any city, or its outskirts, is in x.0..x.1, z.0..z.1 (units).
pub fn near(seed: u64, x: (i64, i64), z: (i64, i64)) -> bool {
    const N: i64 = 4;
    (0..=N).any(|j| {
        (0..=N).any(|i| {
            let (x, z) = (x.0 + (x.1 - x.0) * i / N, z.0 + (z.1 - z.0) * j / N);
            urban(seed, x as f64, z as f64) > region::OFF
        })
    })
}

/// What's dug under the banks in an area.
pub fn hollows(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let mut out = Vec::new();
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            for at in b.lots.iter().filter_map(|l| l.vault()) {
                let (stairs, vault) = towns::bank_digs(at.x, at.z, at.y);
                let all = stairs.into_iter().chain([vault]);
                out.extend(all.filter(|h| h.overlaps(x, z)));
            }
        }
    }
    out
}

/// The top of the highest thing a city builds in an area (units), or a
/// little over it.
pub fn top_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> Option<i64> {
    let (xs, zs) = around(x, z, 2);
    districts_in(Site::above(seed), xs, zs)
        .iter()
        .flat_map(|d| {
            let blocks = d.blocks.iter().filter(|b| b.at.meets(xs, zs));
            blocks
                .filter_map(|b| match b.used {
                    Use::Wild => None,
                    Use::Harbour => docks(seed, b).map(|d| d.docks(seed).top()),
                    _ => Some(b.top),
                })
                .max()
        })
        .max()
}

/// The skybridges in an area, in boxes: from, to (units) and the colour.
/// (Apart from `masses`, which go down to the ground.)
pub fn bridges(
    seed: u64,
    x: (i64, i64),
    z: (i64, i64),
    mut f: impl FnMut((I64Vec3, I64Vec3, Colour)),
) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            for b in lots::bridges(&b.lots) {
                b.boxes().into_iter().for_each(&mut f);
            }
        }
    }
}

/// Every building and the like in an area, as seen from afar.
pub fn masses(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Mass)) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            for l in b.lots.iter().filter(|l| l.at.meets(xs, zs)) {
                l.masses(&mut f);
            }
            if let Some(d) = docks(seed, b) {
                d.docks(seed).seen(|(min, max, wall, roof)| {
                    f(Mass {
                        min,
                        max,
                        wall,
                        roof,
                    })
                });
            }
        }
    }
}

/// The boats tied up at a city's docks in an area (units).
pub fn berths(
    wg: &WorldGen,
    reg: &brickstead_common::shape::ShapeRegistry,
    x: (i64, i64),
    z: (i64, i64),
) -> Vec<harbour::Berth> {
    let (xs, zs) = around(x, z, 0);
    let mut out = Vec::new();
    for d in districts_in(Site::above(wg.seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            if let Some(docks) = docks(wg.seed, b) {
                out.extend(docks.docks(wg.seed).berths(wg, reg));
            }
        }
    }
    out
}

/// The lights of a city in an area, and how strong.
pub fn lamps(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(I64Vec3, f32)) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(seed), xs, zs) {
        for s in streets(&d).filter(|s| s.at.meets(xs, zs)) {
            each_lamp(Site::above(seed), s, |lx, lz, y| {
                let at = I64Vec3::new(lx * STUD, y + towns::LAMP_UP, lz * STUD);
                if (x.0..x.1).contains(&at.x) && (z.0..z.1).contains(&at.z) {
                    f(at + I64Vec3::new(STUD, COURSE, STUD) / 2, 1.0);
                }
            });
        }
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            if let Some(d) = docks(seed, b) {
                d.docks(seed).lamps(|at| {
                    if (x.0..x.1).contains(&at.x) && (z.0..z.1).contains(&at.z) {
                        f(at, 1.0);
                    }
                });
            }
        }
    }
}

/// The docks in an area (units).
pub(super) fn each_pier(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(&Pier)) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(seed), xs, zs) {
        let blocks = d.blocks.iter().filter(|b| b.at.meets(xs, zs));
        blocks.filter_map(|b| docks(seed, b)).for_each(|p| f(&p));
    }
}

/// Where docks in an area may have a lighthouse.
pub(super) fn light_sites(
    seed: u64,
    x: (i64, i64),
    z: (i64, i64),
    f: &mut impl FnMut(lighthouses::Site),
) {
    each_pier(seed, x, z, |p| p.site().into_iter().for_each(&mut *f));
}

fn each_lamp(site: Site, s: &Street, mut f: impl FnMut(i64, i64, i64)) {
    let w = s.width();
    for k in 0..s.len() / LAMPS {
        let t = LAMPS / 2 + k * LAMPS;
        let a = if k % 2 == 0 { WALK - 1 } else { w - WALK };
        let beyond = if k % 2 == 0 { -1 } else { w };
        let mouth = (-3..=3).any(|i| {
            let (x, z) = s.place(t + i, beyond);
            opens(site, x, z)
        });
        if s.is_live(t) && s.deck(t).is_none() && t + 3 < s.len() && !mouth {
            let (x, z) = s.place(t, a);
            f(x, z, s.height(t));
        }
    }
}

/// The trees of a city in an area, for drawing far away.
pub fn trees(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(Tree)) {
    let (xs, zs) = around(x, z, 0);
    for d in districts_in(Site::above(wg.seed), xs, zs) {
        for b in d.blocks.iter().filter(|b| b.at.meets(xs, zs)) {
            each_tree(wg, b, |t| {
                if (x.0..x.1).contains(&t.x) && (z.0..z.1).contains(&t.z) {
                    f(t);
                }
            });
        }
    }
}

/// The same trees' bricks.
pub fn tree_pieces(wg: &WorldGen, x: (i64, i64), z: (i64, i64), out: &mut Vec<Piece>) {
    let mut b = Build::new(&wg.structures);
    trees(wg, x, z, |t| plant(wg, &mut b, &t));
    out.append(&mut b.out);
}

/// The trees of a park or a green.
fn each_tree(wg: &WorldGen, b: &Block, mut f: impl FnMut(Tree)) {
    let often = match b.used {
        Use::Park(_) => 45,
        Use::Green => 30,
        _ => return,
    };
    for j in 0..b.at.d / PLOT {
        for i in 0..b.at.w / PLOT {
            let h = rnd(b.hash, (1000 + j * 64 + i) as u64);
            if !chance(h, 0, often) {
                continue;
            }
            let big = chance(h, 1, 40);
            let wide = if big { 6 } else { 4 };
            let x = b.at.x + i * PLOT + range(h, 2, 0, PLOT - wide + 1);
            let z = b.at.z + j * PLOT + range(h, 3, 0, PLOT - wide + 1);
            // Its trunk, two studs across, under the middle of its crown,
            // clear of paths and water.
            let (tx, tz) = (x + wide / 2 - 1, z + wide / 2 - 1);
            let free = (-1..=2).all(|j| {
                (-1..=2).all(|i| {
                    block_spot(Site::above(wg.seed), b, tx + i, tz + j).is_some_and(|s| !s.built)
                })
            });
            if !free {
                continue;
            }
            let top = |i: i64, j: i64| column_top(wg, (tx + i) * STUD, (tz + j) * STUD);
            let tops = || (0..4).map(|k| top(k % 2, k / 2));
            let ground = tops().max().expect("four");
            // Not on the brink of a drop.
            if tops().any(|t| t < ground - footing::DROP) {
                continue;
            }
            let leaves = pick(h, 5, &[colour::LEAF, colour::LEAF_DARK, colour::LEAF_LIGHT]);
            f(Tree {
                x: tx * STUD,
                z: tz * STUD,
                ground,
                trunk: if big { range(h, 4, 4, 7) } else { 3 } * COURSE,
                width: 2 * STUD,
                canopy: wide * STUD,
                crown: if big { 3 } else { 2 } * COURSE,
                leaves,
                over: leaves,
                bark: colour::BARK,
            });
        }
    }
}

fn plant(wg: &WorldGen, b: &mut Build, t: &Tree) {
    footing::fill(wg, b, (t.x, t.z), (2, 2), t.ground, colour::BARK);
    let wide = t.canopy / STUD;
    for k in 0..t.trunk / COURSE {
        b.put(
            "trunk_2x2",
            t.x,
            t.ground + k * COURSE,
            t.z,
            0,
            colour::BARK,
        );
    }
    let mut y = t.ground + t.trunk;
    let mut w = wide;
    while w >= 2 {
        let out = (w - 2) / 2 * STUD;
        b.put(
            &format!("brick_{w}x{w}"),
            t.x - out,
            y,
            t.z - out,
            0,
            t.leaves,
        );
        (w, y) = (w - 2, y + COURSE);
    }
}

/// What's laid out block by block and by columns of sections, once each.
static BLOCKS: Kept<Arc<Vec<Piece>>> = Kept::new(192);
static PAVING: Kept<Arc<Vec<Piece>>> = Kept::new(256);

/// Every piece of a city overlapping the region (units).
pub fn for_each(
    wg: &WorldGen,
    x: (i64, i64),
    y: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(Piece),
) {
    let seed = wg.seed;
    let (xs, zs) = around(x, z, 0);
    let districts = districts_in(Site::above(seed), xs, zs);
    if districts.is_empty() {
        return;
    }
    let mut some = |pieces: &[Piece]| {
        for &(p, shape, o, c) in pieces {
            // (Sizes only where it's near.)
            let (dx, dy, dz) = (p.x - x.1, p.y - y.1, p.z - z.1);
            if dx >= 0 || dy >= 0 || dz >= 0 {
                continue;
            }
            let max = p + wg.structures.size(shape, o).as_i64vec3();
            if max.x > x.0 && max.y > y.0 && max.z > z.0 {
                emit((p, shape, o, c));
            }
        }
    };
    for cz in z.0.div_euclid(SIZE)..=(z.1 - 1).div_euclid(SIZE) {
        for cx in x.0.div_euclid(SIZE)..=(x.1 - 1).div_euclid(SIZE) {
            some(&PAVING.get((seed, cx, cz), || Arc::new(paving(wg, cx, cz))));
        }
    }
    for d in &districts {
        for b in d.blocks.iter().filter(|b| b.built() && b.at.meets(xs, zs)) {
            if b.low < y.1 && b.top > y.0 {
                some(&BLOCKS.get((seed, b.at.x, b.at.z), || Arc::new(build(wg, b))));
            }
        }
    }
}

/// What stands on a block.
fn build(wg: &WorldGen, b: &Block) -> Vec<Piece> {
    match b.used {
        Use::Wild => Vec::new(),
        Use::Harbour => docks(wg.seed, b).map_or(Vec::new(), |d| d.docks(wg.seed).build(wg)),
        Use::Lots => {
            let bridges = lots::bridges(&b.lots);
            let mut out = Build::new(&wg.structures);
            bridges.iter().for_each(|b| b.build(&mut out));
            for lot in b.lots.iter().enumerate() {
                out.out.append(&mut lots::build(wg, lot, &bridges));
            }
            out.out
        }
        Use::Square(y) => lots::square(wg, b.at, y, b.hash),
        Use::Green | Use::Park(_) => {
            let mut out = Build::new(&wg.structures);
            let mut crowns: Vec<(i64, i64)> = Vec::new();
            each_tree(wg, b, |t| {
                plant(wg, &mut out, &t);
                crowns.push((studs(t.x), studs(t.z)));
            });
            // Beds of flowers in a park.
            for k in 0..b.at.w * b.at.d / 60 {
                let h = rnd(b.hash, (9000 + k) as u64);
                let (x, z) = (
                    b.at.x + range(h, 0, 0, b.at.w),
                    b.at.z + range(h, 1, 0, b.at.d),
                );
                let clear = !crowns
                    .iter()
                    .any(|t| (t.0 - 1..t.0 + 3).contains(&x) && (t.1 - 1..t.1 + 3).contains(&z));
                let first = out
                    .out
                    .iter()
                    .all(|p| (p.0.x, p.0.z) != (x * STUD, z * STUD));
                if clear
                    && first
                    && block_spot(Site::above(wg.seed), b, x, z).is_some_and(|s| !s.built)
                {
                    let bed = hash2(b.hash, x.div_euclid(12), z.div_euclid(12));
                    let c = pick(
                        bed,
                        0,
                        &[colour::RED, colour::YELLOW, colour::WHITE, colour::PINK],
                    );
                    let y = column_top(wg, x * STUD, z * STUD);
                    out.put("flower", x * STUD, y, z * STUD, 0, c);
                }
            }
            out.out
        }
    }
}

/// The streets of a column of sections: tiles, bridges, lamps and trees down
/// the middle.
fn paving(wg: &WorldGen, cx: i64, cz: i64) -> Vec<Piece> {
    let seed = wg.seed;
    let (x, z) = ((cx * SIZE, (cx + 1) * SIZE), (cz * SIZE, (cz + 1) * SIZE));
    let (xs, zs) = around(x, z, 12);
    let mut b = Build::new(&wg.structures);
    // Where something stands on the street in place of tiles.
    let mut taken: Vec<plan::Rect> = Vec::new();
    for d in districts_in(Site::above(seed), xs, zs) {
        for s in streets(&d).filter(|s| s.at.meets(xs, zs)) {
            each_lamp(Site::above(seed), s, |x, z, y| {
                taken.push(plan::Rect { x, z, w: 1, d: 1 });
                towns::street_lamp(&mut b, x * STUD, y, z * STUD);
            });
            if s.width() == 20 {
                for t in (8..s.len() - 8).step_by(TREES as usize) {
                    let level = (0..4).map(|i| s.height(t + i)).max().expect("four");
                    if !s.is_live(t) || !s.is_live(t + 3) || s.deck(t).or(s.deck(t + 3)).is_some() {
                        continue;
                    }
                    let (x, z) = s.place(t, MEDIAN.0);
                    let trunk = ((x + 1) * STUD, (z + 1) * STUD);
                    footing::fill(wg, &mut b, trunk, (2, 2), level, colour::BARK);
                    towns::park_tree(&mut b, x * STUD, level, z * STUD, colour::LEAF);
                }
            }
            piers(wg, &mut b, s);
        }
    }
    taken.retain(|r| r.meets(xs, zs));
    roads::pave(wg, &mut b, x, z, &|x, z| {
        let (sx, sz) = (studs(x), studs(z));
        let spot = spot(seed, x, z)?;
        if taken.iter().any(|r| r.holds(sx, sz)) {
            return None;
        }
        let colour = spot.paved?;
        if let Some(h) = spot.deck {
            let d = district_at(Site::above(seed), sx, sz)?;
            let Some(Found::Street(s)) = d.find(sx, sz) else {
                return None;
            };
            let (t, a) = s.along(sx, sz);
            return Some(roads::Cell::beam(
                h,
                colour,
                a == 0 || a == s.width() - 1,
                t,
            ));
        }
        Some(roads::Cell::Paved(to_plate(spot.height?), colour))
    });
    // (Each piece in the column its corner's in.)
    b.out
        .retain(|(p, ..)| (x.0..x.1).contains(&p.x) && (z.0..z.1).contains(&p.z));
    b.out
}

/// What holds up a street's bridges: columns two studs across, in from the
/// sides, at the ends and every so often between.
fn piers(wg: &WorldGen, b: &mut Build, s: &Street) {
    for &(from, to, h) in &s.decks {
        let (from, to) = (from as i64 * STEP, to as i64 * STEP);
        let mut at: Vec<i64> = (from..to - 1).step_by(12).collect();
        if at.last().is_some_and(|&l| l < to - 4) {
            at.push(to - 2);
        }
        for t in at {
            for a in [1, s.width() - 3] {
                let (x, z) = s.place(t, a);
                let (x, z) = (x * STUD, z * STUD);
                let ground = (0..4)
                    .map(|k| column_top(wg, x + k % 2 * STUD, z + k / 2 * STUD))
                    .max()
                    .expect("four");
                roads::column(b, "2x2", x, (ground, h - 2 * PLATE), z, colour::LIGHT_GREY);
                footing::fill(wg, b, (x, z), (2, 2), ground, colour::LIGHT_GREY);
            }
        }
    }
}

/// Whether a city's street is at (x, z) (units).
pub fn on_street(seed: u64, x: i64, z: i64) -> bool {
    let (x, z) = (studs(x), studs(z));
    let Some(d) = district_at(Site::above(seed), x, z) else {
        return false;
    };
    match d.find(x, z) {
        Some(Found::Street(s)) => s.is_live(s.along(x, z).0),
        Some(Found::Crossing(h)) => h.is_some(),
        _ => false,
    }
}

/// Where roads may come into the city in the area `size` units wide at
/// (x0, z0): a place on a boulevard there, if the city's there, and which
/// ways the boulevards there run (along x, along z).
pub fn gate(seed: u64, x0: i64, z0: i64, size: i64) -> Option<(Town, [bool; 2])> {
    let mid = |v: i64| (v + size / 2) as f64;
    if urban(seed, mid(x0), mid(z0)) <= 0.0 {
        return None;
    }
    // The boulevards' middles nearest the middle of the area, in it.
    let near = |along_x: bool, lo: i64| {
        let m = studs(lo + size / 2);
        let i = plan::line_at(Site::above(seed), along_x, m);
        [i, i + 1]
            .map(|i| plan::line(Site::above(seed), along_x, i).middle())
            .into_iter()
            .filter(|&v| (studs(lo) + 16..studs(lo + size) - 16).contains(&v))
            .min_by_key(|v| (v - m).abs())
    };
    let (x, z) = (near(false, x0), near(true, z0));
    if x.is_none() && z.is_none() {
        return None;
    }
    let (gx, gz) = (
        x.unwrap_or(studs(x0 + size / 2) / 2 * 2) * STUD,
        z.unwrap_or(studs(z0 + size / 2) / 2 * 2) * STUD,
    );
    on_street(seed, gx, gz).then(|| {
        let ground = plan::level(Site::above(seed), studs(gx), studs(gz)) as i64;
        (Town::gate(gx, gz, ground), [z.is_some(), x.is_some()])
    })
}

/// How far from a gate at `from` its boulevard goes on along x (or z), the
/// way of `dir`, and how high it is where it ends; if it does within `len`.
pub fn leave(seed: u64, from: (i64, i64), along_x: bool, dir: i64, len: i64) -> Option<(i64, i64)> {
    let at = |off: i64| {
        let by = dir * off;
        if along_x {
            (from.0 + by, from.1)
        } else {
            (from.0, from.1 + by)
        }
    };
    let on = |off: i64| on_street(seed, at(off).0, at(off).1);
    // (Going down, the stud under a line's is the last of it.)
    let mut off = 0;
    while on(off) {
        off += STUD;
        if off > len {
            return None;
        }
    }
    let (x, z) = at(off - STUD);
    let last = spot(seed, x, z)?;
    Some((off, last.deck.or(last.height)?))
}

/// Whether (x, z) and `out` units round it are clear of any city's streets
/// and blocks.
pub fn clear(seed: u64, x: i64, z: i64, out: i64) -> bool {
    [(-1, -1), (1, -1), (-1, 1), (1, 1), (0, 0)]
        .iter()
        .all(|(i, j)| spot(seed, x + i * out, z + j * out).is_none())
}
