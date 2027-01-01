//! Roads between towns (§10): each town is joined to the nearest town
//! east of it and south of it, in the next town cell or (past an empty
//! one) the one after.
//!
//! A road runs from the middle of one town to the middle of the other in
//! an L (along x, then along z, or the other way round for a road south),
//! cut off where it's inside either town's square. Its height follows the
//! land, smoothed over several metres and never below the sea, so it cuts
//! through hills and crosses low ground and inlets on a causeway; the land
//! eases back to its own height either side. Roads are part of the
//! surface (`surface_height`), so far terrain, trees and caves see them,
//! and paved with tiles on top: asphalt with lane markings into cities and
//! between paved towns, a dirt lane between villages.
//!
//! Like towns, a road is planned from its two towns alone, so any section
//! can ask which roads reach it.

use std::sync::Arc;

use brickstead_common::cable::{Cable, CableKind};
use brickstead_common::orientation::Dir;

use super::biome;
use super::features::{Build, Piece};
use super::footing;
use super::kept::{Kept, Key, Latest};
use super::towns::{self, Kind, TOWN, Town};
use super::tunnels::{self, Tunnel};
use super::underground::Hollow;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use brickstead_common::colour;
use brickstead_common::shape::Colour;

mod cross;
mod lay;
mod network;
mod route;
mod spans;
#[cfg(test)]
mod tests;

pub(crate) use cross::*;
pub use lay::*;
pub(crate) use network::*;
use route::*;
pub use spans::*;

/// How far beyond its edge a road eases back into the land, in units.
pub(super) const BANK: i64 = 240;
/// The road's height is the land's averaged over this far either way.
const SMOOTH: i64 = 400;
/// How high a suspension bridge's towers are over its deck.
const TOWERS: i64 = 16 * COURSE;
/// Heights along a road are kept every this many units.
const STEP: i64 = 40;
/// Street lamps along a freeway, this many studs apart.
const LAMPS: i64 = 32;
/// The longest bridge, in units.
const MAX_SPAN: i64 = 4800;
/// Bridges shorter than this are beams on piers; up to `SUSPENDED`,
/// stone arches; longer, suspension bridges.
const ARCHED: i64 = 800;
const SUSPENDED: i64 = 2000;
/// A stone bridge's arches, this many studs from pier to pier.
const ARCH: i64 = 16;
/// Bridge piers, this many studs apart.
const PIERS: i64 = 12;
/// The deepest a road cuts into the land: through more there's a tunnel
/// (`tunnels`), or no road.
const MAX_CUT: i64 = 30 * COURSE;

/// The most a road climbs or drops in a `STEP`: as steep as stairs.
const STEEPEST: i64 = STEP;

/// Kinds of road, widest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// From a city to the next, or to a harbour or paved town by it: six
    /// lanes' worth, with lamps.
    Freeway,
    /// Between paved towns, and from a city to a village or the like.
    Road,
    /// To a village, a castle or a magical town: a dirt lane.
    Lane,
    /// A railway's bed (`railways`), which has tunnels as roads do but is no
    /// road.
    Rail,
}

impl Class {
    /// Width in studs.
    pub(super) fn width(self) -> i64 {
        match self {
            Class::Freeway => 12,
            Class::Road => 8,
            Class::Lane => 4,
            Class::Rail => 12,
        }
    }

    /// How many studs across its bridges are. (Kerbs would leave a lane
    /// hardly room to walk.)
    fn deck(self) -> i64 {
        self.width().max(8)
    }
}

/// A straight piece of a road's middle line, along x or z, in units.
#[derive(Clone, Copy, Debug)]
struct Leg {
    /// Along x (else z).
    along_x: bool,
    /// The fixed coordinate of the middle line.
    at: i64,
    /// The range along it (lo < hi).
    lo: i64,
    hi: i64,
    /// Distance along the whole road where `from` is, and which end that
    /// is (the road runs from lo to hi, or hi to lo).
    s0: i64,
    from: i64,
}

pub struct Road {
    pub class: Class,
    legs: Vec<Leg>,
    /// The road's height every `STEP` along it.
    heights: Vec<i64>,
    /// The squares of the towns at its ends (x0, z0, size), which it
    /// leaves alone.
    ends: [(i64, i64, i64); 2],
    /// Where its two legs meet.
    corner: (i64, i64),
    /// Where the road is a deck over water or a valley.
    bridges: Vec<Bridge>,
    /// Where it goes through a hill.
    tunnels: Vec<Tunnel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    Beam,
    Arch,
    Suspension,
}

#[derive(Clone, Copy, Debug)]
struct Bridge {
    /// The range along the road (exclusive).
    s0: i64,
    s1: i64,
    /// The road surface's height on the deck.
    h: i64,
    style: Style,
}

/// The land's height without roads (what towns make of the natural land).
fn land(seed: u64, x: i64, z: i64) -> i64 {
    let (x, z) = (x as f64, z as f64);
    towns::flatten(seed, x, z, biome::natural_height(seed, x, z)).floor() as i64
}

/// The height up to which the land at (x, z) is ground right through: under
/// an overhang or arch, and a river's bed.
fn solid(seed: u64, x: i64, z: i64) -> i64 {
    let (xf, zf) = (x as f64, z as f64);
    let natural = biome::natural_relief(seed, xf, zf);
    let mut h = natural.height;
    if let Some((from, _)) = natural.carve {
        h = h.min(from);
    }
    let h = h.floor() as i64;
    super::rivers::shape(seed, xf, zf, h).map_or(h, |(bed, _)| bed.min(h))
}

/// A point's place by a road: how far from its paved edge (negative
/// inside), and how far along it.
struct Near {
    out: i64,
    s: i64,
    leg: Leg,
}

impl Road {
    fn half(&self) -> i64 {
        self.class.width() * STUD / 2
    }

    /// Half its width on its bridges, kerbs and all.
    fn deck_half(&self) -> i64 {
        self.class.deck() * STUD / 2
    }

    /// Half its width `s` units along it.
    fn half_at(&self, s: i64) -> i64 {
        match self.bridge(s) {
            Some(_) => self.deck_half(),
            None => self.half(),
        }
    }

    /// The bridge the road is on `s` units along it, if any.
    fn bridge(&self, s: i64) -> Option<Bridge> {
        self.bridges.iter().find(|b| s > b.s0 && s < b.s1).copied()
    }

    /// The tunnel the road is in `s` units along it, if any: the ground
    /// over that is the land's own.
    fn tunnel(&self, s: i64) -> Option<&Tunnel> {
        self.tunnels.iter().find(|t| t.contains(s))
    }

    /// The leg the road is on `s` units along it, and how far along that
    /// leg's axis.
    fn locate(&self, s: i64) -> Option<(Leg, i64)> {
        self.legs.iter().find_map(|&l| {
            let dir = if l.from == l.lo { 1 } else { -1 };
            (l.s0..=l.s0 + l.hi - l.lo)
                .contains(&s)
                .then_some((l, l.from + dir * (s - l.s0)))
        })
    }

    /// The road's height `s` units along it.
    fn height(&self, s: i64) -> i64 {
        let i = (s / STEP).clamp(0, self.heights.len() as i64 - 1) as usize;
        let j = (i + 1).min(self.heights.len() - 1);
        let f = (s - i as i64 * STEP).clamp(0, STEP);
        let h = self.heights[i] + (self.heights[j] - self.heights[i]) * f / STEP;
        (h + PLATE / 2).div_euclid(PLATE) * PLATE
    }

    fn near(&self, x: i64, z: i64) -> Option<Near> {
        if self
            .ends
            .iter()
            .any(|&(x0, z0, size)| (x0..x0 + size).contains(&x) && (z0..z0 + size).contains(&z))
        {
            return None;
        }
        self.legs
            .iter()
            .filter_map(|&leg| {
                let (t, p) = if leg.along_x { (x, z) } else { (z, x) };
                // Square ends, so legs meet in a square corner.
                let dt = (leg.lo - t).max(t - leg.hi).max(0);
                let s = leg.s0 + (t.clamp(leg.lo, leg.hi) - leg.from).abs();
                let out = dt.max((p - leg.at).abs()) - self.half_at(s);
                (out < BANK).then_some(Near { out, s, leg })
            })
            .min_by_key(|n| n.out)
    }

    /// Whether it comes too near tunnel `t` of another road.
    fn meets(&self, t: &Tunnel) -> bool {
        let ends = self.legs.iter().map(|l| (l.s0, l.s0 + l.hi - l.lo));
        ends.flat_map(|(s0, s1)| (s0..=s1).step_by(STEP as usize))
            .any(|s| {
                self.locate(s).is_some_and(|(l, at)| {
                    let p = if l.along_x { (at, l.at) } else { (l.at, at) };
                    t.clashes(p, self.half(), self.height(s))
                })
            })
    }

    /// Bounds of the road with its banks: (x0, x1, z0, z1).
    fn bounds(&self) -> (i64, i64, i64, i64) {
        let r = self.deck_half() + BANK;
        let mut b = (i64::MAX, i64::MIN, i64::MAX, i64::MIN);
        for l in &self.legs {
            let (x0, x1, z0, z1) = if l.along_x {
                (l.lo, l.hi, l.at, l.at)
            } else {
                (l.at, l.at, l.lo, l.hi)
            };
            b = (
                b.0.min(x0 - r),
                b.1.max(x1 + r),
                b.2.min(z0 - r),
                b.3.max(z1 + r),
            );
        }
        b
    }
}

/// The top (units) of the highest bridge that may reach into x0..x1,
/// z0..z1, if there's one: they stand far over a valley.
pub fn top_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> Option<i64> {
    // (Its towers stand a little to the sides of the road.)
    const BESIDE: i64 = 4 * STUD;
    let mut top = None;
    for r in roads_in(
        seed,
        (x.0 - BESIDE, x.1 + BESIDE),
        (z.0 - BESIDE, z.1 + BESIDE),
    ) {
        let road = r.as_ref().as_ref().expect("only roads");
        for br in &road.bridges {
            // From end to end, by way of the road's corner if it's between.
            let (Some((a, ta)), Some((b, tb))) = (road.locate(br.s0), road.locate(br.s1 - 1))
            else {
                continue;
            };
            let at = |l: Leg, t: i64| if l.along_x { (t, l.at) } else { (l.at, t) };
            let ((ax, az), (bx, bz)) = (at(a, ta), at(b, tb));
            let out = road.deck_half() + BESIDE;
            let over =
                |a: i64, b: i64, to: (i64, i64)| a.min(b) - out < to.1 && a.max(b) + out > to.0;
            if !over(ax, bx, x) || !over(az, bz, z) {
                continue;
            }
            top = top.max(Some(match br.style {
                Style::Suspension => br.h + TOWERS + 2 * PLATE,
                _ => br.h + 2 * COURSE,
            }));
        }
    }
    top
}

/// Every road that can reach into x0..x1, z0..z1.
fn roads_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Arc<Option<Road>>> {
    let mut out: Vec<Arc<Option<Road>>> = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            for r in roads_of_cell(seed, tx, tz).iter() {
                let road = r.as_ref().as_ref().expect("only roads");
                let (x0, x1, z0, z1) = road.bounds();
                let hits = x0 < x.1 && x1 > x.0 && z0 < z.1 && z1 > z.0;
                // (Known by its ends: one forgotten and planned again is
                // the same road, but not the same in memory.)
                let same = |o: &Arc<Option<Road>>| {
                    (o.as_ref().as_ref()).is_some_and(|o| o.ends == road.ends)
                };
                if hits && !out.iter().any(same) {
                    out.push(r.clone());
                }
            }
        }
    }
    // Where roads overlap, the widest one is laid.
    out.sort_by_key(|r| r.as_ref().as_ref().map(|r| r.class));
    out
}

/// The land's height at (x, z), given its height without roads: a road's
/// own on it, eased back to the land's over its banks.
pub fn adjust(seed: u64, x: i64, z: i64, land: i64) -> i64 {
    let mut best: Option<(i64, i64)> = None;
    for r in roads_at(seed, x, z).iter() {
        let road = r.as_ref().as_ref().expect("only roads");
        if let Some(n) = road.near(x, z)
            && road.tunnel(n.s).is_none()
            && best.is_none_or(|(out, _)| n.out < out)
        {
            // Under a bridge the land stays, cut away a course below the
            // deck if it reaches up to it.
            let h = match road.bridge(n.s) {
                Some(b) => land.min(b.h - 2 * PLATE - COURSE),
                None => road.height(n.s),
            };
            best = Some((n.out, h));
        }
    }
    let Some((out, h)) = best else {
        return land;
    };
    if out <= 0 {
        return h;
    }
    let k = out as f64 / BANK as f64;
    let k = k * k * (3.0 - 2.0 * k);
    (h as f64 + (land - h) as f64 * k).floor() as i64
}

/// Whether the road nearest (x, z) is on a bridge there, with the land
/// under it left to itself: what flows under it may.
pub fn bridged(seed: u64, x: i64, z: i64) -> bool {
    let all = roads_at(seed, x, z);
    (all.iter())
        .filter_map(|r| {
            let road = r.as_ref().as_ref().expect("only roads");
            let n = road.near(x, z)?;
            let over = road.tunnel(n.s).is_none();
            over.then(|| (n.out, road.bridge(n.s).is_some()))
        })
        .min_by_key(|&(out, bridge)| (out, bridge))
        .is_some_and(|(_, bridge)| bridge)
}

/// Whether a road (with a little room either side) crosses x0..x1, z0..z1.
pub fn covers(seed: u64, x: (i64, i64), z: (i64, i64)) -> bool {
    roads_in(seed, x, z).iter().any(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let room = road.deck_half() + 4 * STUD;
        let on = road.legs.iter().any(|l| {
            let (x0, x1, z0, z1) = if l.along_x {
                (l.lo, l.hi, l.at, l.at)
            } else {
                (l.at, l.at, l.lo, l.hi)
            };
            let hits = x0 - room < x.1 && x1 + room > x.0 && z0 - room < z.1 && z1 + room > z.0;
            let across = if l.along_x { x } else { z };
            hits && !(road.tunnels.iter())
                .any(|t| (t.along_x, t.at) == (l.along_x, l.at) && t.buries(across))
        });
        on || road.tunnels.iter().any(|t| t.bars(x, z))
    })
}

/// The hollows of the tunnels that reach into an area.
pub(super) fn hollows(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let mut out = Vec::new();
    for r in roads_in(seed, x, z) {
        for t in &r.as_ref().as_ref().expect("only roads").tunnels {
            t.hollows(x, z, |h| out.push(h));
        }
    }
    out
}

/// Boxes round the tunnels in an area, which caves keep out of.
pub(super) fn bored(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Hollow> {
    let mut out = Vec::new();
    for r in roads_in(seed, x, z) {
        for t in &r.as_ref().as_ref().expect("only roads").tunnels {
            out.extend(t.shells().filter(|h| h.overlaps(x, z)));
        }
    }
    out
}

/// The pieces of every road with a stud column in the area, for tests.
#[cfg(test)]
pub fn pieces_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64)) -> Vec<Piece> {
    let mut out = Vec::new();
    for_each(wg, x, z, |p| out.push(p));
    out
}

/// The roads near spawn, as (class, a point on each where it's on the
/// ground, not on a bridge or in a tunnel), for tests.
#[cfg(test)]
pub fn sample(seed: u64, r: i64) -> Vec<(Class, glam::I64Vec3)> {
    let mut out = Vec::new();
    for tz in -r..=r {
        for tx in -r..=r {
            for city in [false, true] {
                if let Some(road) = road(seed, tx, tz, city).as_ref() {
                    // (The first such from the middle of its first leg.)
                    let l = road.legs[0];
                    let mid = (l.lo + l.hi) / 2;
                    let on = (0..(l.hi - l.lo) / 2 / STEP)
                        .flat_map(|k| [mid + k * STEP, mid - k * STEP])
                        .map(|t| (t, l.s0 + (t - l.from).abs()))
                        .find(|&(_, s)| road.bridge(s).is_none() && road.tunnel(s).is_none());
                    let Some((t, s)) = on else { continue };
                    let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
                    out.push((road.class, glam::I64Vec3::new(x, road.height(s), z)));
                }
            }
        }
    }
    out
}

/// Where roads near spawn run into cities: the ends of their legs, by a
/// street, and how high the road is there, for tests.
#[cfg(test)]
pub fn city_ends(seed: u64, r: i64) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    for k in 0..(2 * r + 1) * (2 * r + 1) * 2 {
        let (tx, tz) = (k / 2 % (2 * r + 1) - r, k / 2 / (2 * r + 1) - r);
        let road = road(seed, tx, tz, k % 2 == 1);
        let Some(road) = road.as_ref() else { continue };
        for l in &road.legs {
            for t in [l.lo, l.hi] {
                let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
                if !super::city::clear(seed, x, z, 2 * STUD) {
                    out.push((x, road.height(l.s0 + (t - l.from).abs()), z));
                }
            }
        }
    }
    out
}

/// The middle of each bridge near spawn, at its deck's height, for tests.
#[cfg(test)]
pub fn bridge_sample(seed: u64, r: i64) -> Vec<(String, glam::I64Vec3)> {
    let mut out = Vec::new();
    for tz in -r..=r {
        for tx in -r..=r {
            for city in [false, true] {
                let r = road(seed, tx, tz, city);
                let Some(road) = r.as_ref() else {
                    continue;
                };
                for br in &road.bridges {
                    let (s, h) = ((br.s0 + br.s1) / 2, br.h);
                    for l in &road.legs {
                        if (l.s0..=l.s0 + l.hi - l.lo).contains(&(s)) {
                            let dir = if l.from == l.lo { 1 } else { -1 };
                            let t = l.from + dir * (s - l.s0);
                            let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
                            let what = format!("{:?} {:?} {}", road.class, br.style, br.s1 - br.s0);
                            out.push((what, glam::I64Vec3::new(x, h, z)));
                        }
                    }
                }
            }
        }
    }
    out
}

/// The road's height at stud column (x, z), if a bridge's deck is there,
/// for tests.
#[cfg(test)]
pub(crate) fn deck(wg: &WorldGen, x: i64, z: i64) -> Option<i64> {
    match cell(wg, &roads_at(wg.seed, x, z), x, z) {
        Some(Cell::Deck { h, .. }) => Some(h),
        _ => None,
    }
}

/// The tunnels near spawn, for tests.
#[cfg(test)]
pub(super) fn tunnel_sample(seed: u64, r: i64) -> Vec<Tunnel> {
    let mut out = Vec::new();
    for (tx, tz) in (-r..=r).flat_map(|tz| (-r..=r).map(move |tx| (tx, tz))) {
        for city in [false, true] {
            if let Some(road) = road(seed, tx, tz, city).as_ref() {
                out.extend(road.tunnels.iter().cloned());
            }
        }
    }
    out
}
