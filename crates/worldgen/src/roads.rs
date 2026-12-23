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

use std::cell::RefCell;
use std::rc::Rc;
use superbrick_common::cable::{Cable, CableKind};
use superbrick_common::orientation::Dir;

use super::biome;
use super::features::{Build, Piece};
use super::footing;
use super::towns::{self, Kind, TOWN, Town};
use super::tunnels::{self, Tunnel};
use super::underground::Hollow;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};
use superbrick_common::colour;
use superbrick_common::quick::Map;
use superbrick_common::shape::Colour;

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
}

impl Class {
    /// Width in studs.
    pub(super) fn width(self) -> i64 {
        match self {
            Class::Freeway => 12,
            Class::Road => 8,
            Class::Lane => 4,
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

/// A town's cell, and whether it's the freeway from there.
type Key = (u64, i64, i64, bool);
type Cache = RefCell<Map<Key, Rc<Option<Road>>>>;
type Drafts = RefCell<Map<Key, Rc<Draft>>>;
type Found = Rc<Vec<Rc<Option<Road>>>>;
thread_local! {
    static ROADS: Cache = RefCell::new(Map::default());
    static ENDS: RefCell<Map<(u64, i64, i64), End>> = RefCell::new(Map::default());
    static DRAFTS: Drafts = RefCell::new(Map::default());
    /// The roads that can reach each town cell asked about lately.
    static NEAR: RefCell<Map<(u64, i64, i64), Found>> = RefCell::new(Map::default());
}

/// Towns are joined to towns at most this many town cells away.
const REACH: i64 = 3;

/// Where roads that can reach town cell (tx, tz) start: (cell, whether
/// it's the freeway from there).
fn sources(seed: u64, tx: i64, tz: i64) -> impl Iterator<Item = (i64, i64, bool)> {
    // A road runs from its first town to one up to `REACH` cells further
    // on in x, and as far either way in z, staying in the cells between.
    (tz - REACH..=tz + REACH)
        .flat_map(move |sz| (tx - REACH..=tx).map(move |sx| (sx, sz)))
        .filter(move |&(sx, sz)| towns::may_have_town(seed, sx, sz))
        .flat_map(|(sx, sz)| [false, true].map(|city| (sx, sz, city)))
}

/// Every road that can reach town cell (tx, tz).
fn roads_of_cell(seed: u64, tx: i64, tz: i64) -> Found {
    let key = (seed, tx, tz);
    if let Some(found) = NEAR.with(|n| n.borrow().get(&key).cloned()) {
        return found;
    }
    let (x0, z0) = (tx * TOWN, tz * TOWN);
    let mut found = Vec::new();
    for (sx, sz, city) in sources(seed, tx, tz) {
        let r = road(seed, sx, sz, city);
        if let Some(road) = r.as_ref() {
            let (bx0, bx1, bz0, bz1) = road.bounds();
            if bx0 < x0 + TOWN && bx1 > x0 && bz0 < z0 + TOWN && bz1 > z0 {
                found.push(r.clone());
            }
        }
    }
    found.sort_by_key(|r| r.as_ref().as_ref().map(|r| r.class));
    let found = Rc::new(found);
    NEAR.with(|n| {
        let mut n = n.borrow_mut();
        if n.len() > 64 {
            n.clear();
        }
        n.insert(key, found.clone());
    });
    found
}

/// Every road that can reach a point (x, z).
fn roads_at(seed: u64, x: i64, z: i64) -> Found {
    roads_of_cell(seed, x.div_euclid(TOWN), z.div_euclid(TOWN))
}

/// The road from the town in cell (tx, tz) to the nearest town ahead of
/// it (further on in x, or in the same column further on in z), or with
/// `city` to the nearest ahead that a freeway joins it to; if it's worth building
/// and doesn't run through another town.
fn road(seed: u64, tx: i64, tz: i64, city: bool) -> Rc<Option<Road>> {
    let key = (seed, tx, tz, city);
    if let Some(r) = ROADS.with(|c| c.borrow().get(&key).cloned()) {
        return r;
    }
    let draft = draft(seed, tx, tz, city);
    let bored = draft.road.as_ref().as_ref();
    let r = match &draft.plain {
        Some(plain) if bored.is_some_and(|r| crossed(seed, r)) => plain.clone(),
        _ => draft.road.clone(),
    };
    ROADS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 256 {
            c.clear();
        }
        c.insert(key, r.clone());
    });
    r
}

/// Whether a freeway joins these: cities to each other, and to the
/// harbours and paved towns round them (most cities are too far from the
/// next for a road of their own there).
fn by_freeway(a: Kind, b: Kind) -> bool {
    let busy = |k| matches!(k, Kind::City | Kind::Harbour | Kind::Station | Kind::Resort);
    (a == Kind::City && busy(b)) || (b == Kind::City && busy(a))
}

/// The town in cell (tx, tz), or where roads come into the city there.
type End = Rc<Option<(Town, [bool; 2])>>;

fn end(seed: u64, tx: i64, tz: i64) -> End {
    if !towns::may_have_town(seed, tx, tz) {
        return Rc::new(None);
    }
    let key = (seed, tx, tz);
    if let Some(e) = ENDS.with(|c| c.borrow().get(&key).cloned()) {
        return e;
    }
    let town = towns::town(seed, tx, tz);
    let e = Rc::new(match town.as_ref() {
        Some(t) => Some((t.clone(), [true; 2])),
        None => super::city::gate(seed, tx * TOWN, tz * TOWN, TOWN),
    });
    ENDS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 512 {
            c.clear();
        }
        c.insert(key, e.clone());
    });
    e
}

/// Whether two ends are of one city: no need of a road between.
fn one_city(seed: u64, a: (i64, i64), b: (i64, i64)) -> bool {
    (1..4).all(|k| {
        let at = |a: i64, b: i64| (a + (b - a) * k / 4) as f64;
        super::city::urban(seed, at(a.0, b.0), at(a.1, b.1)) > 0.0
    })
}

/// A road as planned from its towns alone, and if it has tunnels, what it
/// is without, should another road be in their way.
#[derive(Default)]
struct Draft {
    road: Rc<Option<Road>>,
    plain: Option<Rc<Option<Road>>>,
}

fn draft(seed: u64, tx: i64, tz: i64, city: bool) -> Rc<Draft> {
    let key = (seed, tx, tz, city);
    if let Some(d) = DRAFTS.with(|c| c.borrow().get(&key).cloned()) {
        return d;
    }
    let d = Rc::new(find_road(seed, tx, tz, city).unwrap_or_default());
    DRAFTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 1024 {
            c.clear();
        }
        c.insert(key, d.clone());
    });
    d
}

/// Whether any other road, as it may turn out, is in the way of `road`'s
/// tunnels.
fn crossed(seed: u64, road: &Road) -> bool {
    let cells = |(a, b): (i64, i64)| a.div_euclid(TOWN)..=(b - 1).div_euclid(TOWN);
    road.tunnels.iter().any(|t| {
        let (x, z) = t.ground(BANK + Class::Freeway.width() * STUD / 2);
        cells(z).any(|tz| {
            cells(x).any(|tx| {
                sources(seed, tx, tz).any(|(sx, sz, city)| {
                    let other = draft(seed, sx, sz, city);
                    let ways = [Some(&other.road), other.plain.as_ref()];
                    ways.into_iter()
                        .flatten()
                        .filter_map(|r| r.as_ref().as_ref())
                        // (Not itself: no two roads join the same towns.)
                        .filter(|r| r.ends != road.ends)
                        .any(|r| r.meets(t))
                })
            })
        })
    })
}

fn find_road(seed: u64, tx: i64, tz: i64, city: bool) -> Option<Draft> {
    let a = end(seed, tx, tz);
    let (a, ways_a) = a.as_ref().as_ref()?;
    let pa = middle(a);
    let mut best: Option<(i64, End)> = None;
    for dx in 0..=REACH {
        for dz in -REACH..=REACH {
            if dx == 0 && dz <= 0 {
                continue;
            }
            let b = end(seed, tx + dx, tz + dz);
            let Some((t, _)) = b.as_ref() else { continue };
            if city && !by_freeway(a.kind, t.kind) {
                continue;
            }
            let pb = middle(t);
            if (a.kind, t.kind) == (Kind::City, Kind::City) && one_city(seed, pa, pb) {
                continue;
            }
            let d = (pb.0 - pa.0).pow(2) + (pb.1 - pa.1).pow(2);
            if best.as_ref().is_none_or(|(e, _)| d < *e) {
                best = Some((d, b.clone()));
            }
        }
    }
    let (_, b) = best?;
    let (b, ways_b) = b.as_ref().as_ref().expect("a town");
    // Where a freeway goes, that does.
    if !city && by_freeway(a.kind, b.kind) {
        return None;
    }
    let way = |bored: bool| {
        let plan = |x_first| plan(seed, a, b, x_first, bored);
        // (Into a city only the way its boulevard there goes.)
        let x_first = (ways_a[0] && ways_b[1]).then(|| plan(true)).flatten();
        x_first.or_else(|| (ways_a[1] && ways_b[0]).then(|| plan(false)).flatten())
    };
    let road = way(true);
    let plain = road
        .as_ref()
        .is_some_and(|r| !r.tunnels.is_empty())
        .then(|| Rc::new(way(false)));
    Some(Draft {
        road: Rc::new(road),
        plain,
    })
}

/// Which sides of town `t` roads come in at (each at the side's middle,
/// as roads run to the town's middle): low z, high z, low x, high x.
pub(crate) fn sides_reached(seed: u64, t: &Town) -> [bool; 4] {
    let mut sides = [false; 4];
    let (mx, mz) = middle(t);
    let near = |a: i64, b: i64| (a - b).abs() <= 2 * STUD;
    for r in roads_at(seed, mx, mz).iter() {
        let Some(r) = r.as_ref() else { continue };
        if !r.ends.contains(&(t.x0, t.z0, t.size)) {
            continue;
        }
        for l in &r.legs {
            // Across the side it comes in at: its own line, `at`.
            let (lo_edge, hi_edge, across) = if l.along_x {
                (t.x0, t.x0 + t.size, (t.z0..t.z0 + t.size).contains(&l.at))
            } else {
                (t.z0, t.z0 + t.size, (t.x0..t.x0 + t.size).contains(&l.at))
            };
            if !across {
                continue;
            }
            let k = if l.along_x { 2 } else { 0 };
            if near(l.hi + STUD, lo_edge) {
                sides[k] = true;
            }
            if near(l.lo, hi_edge) {
                sides[k + 1] = true;
            }
        }
    }
    sides
}

/// The middle of a town, on the stud grid.
fn middle(t: &Town) -> (i64, i64) {
    let m = |v: i64| v.div_euclid(2 * STUD) * 2 * STUD;
    (m(t.x0 + t.size / 2), m(t.z0 + t.size / 2))
}

fn inside(t: &Town, x: i64, z: i64) -> bool {
    (t.x0..t.x0 + t.size).contains(&x) && (t.z0..t.z0 + t.size).contains(&z)
}

/// Whether any town but `a` and `b` is in x0..x1, z0..z1.
fn blocked(seed: u64, a: &Town, b: &Town, (x0, x1, z0, z1): (i64, i64, i64, i64)) -> bool {
    if super::volcano::covers(seed, (x0, x1), (z0, z1), 0) {
        return true;
    }
    for tz in (z0 - TOWN).div_euclid(TOWN)..=(z1 + TOWN).div_euclid(TOWN) {
        for tx in (x0 - TOWN).div_euclid(TOWN)..=(x1 + TOWN).div_euclid(TOWN) {
            let t = towns::town(seed, tx, tz);
            if let Some(t) = t.as_ref()
                && (t.x0, t.z0) != (a.x0, a.z0)
                && (t.x0, t.z0) != (b.x0, b.z0)
                && t.x0 < x1
                && t.x0 + t.size > x0
                && t.z0 < z1
                && t.z0 + t.size > z0
            {
                return true;
            }
        }
    }
    false
}

/// A road from `a` to `b`, along x first (or z first), with tunnels
/// through hills if `bored`.
fn plan(seed: u64, a: &Town, b: &Town, x_first: bool, bored: bool) -> Option<Road> {
    let paved = |k: Kind| matches!(k, Kind::Station | Kind::Resort);
    let class = match (a.kind, b.kind) {
        (p, q) if by_freeway(p, q) => Class::Freeway,
        (Kind::City, _) | (_, Kind::City) => Class::Road,
        (p, q) if paved(p) && paved(q) => Class::Road,
        _ => Class::Lane,
    };
    let (pa, pb) = (middle(a), middle(b));
    let corner = if x_first { (pb.0, pa.1) } else { (pa.0, pb.1) };
    let mut legs = Vec::new();
    let mut s = 0;
    // Where it meets each end's ground, and how high that is; and from
    // where to where along it it's out of any city it runs into.
    let mut meets = [a, b].map(|t| (t.x0, t.z0, t.size, t.ground));
    let mut open = (0, i64::MAX);
    for (p, q) in [(pa, corner), (corner, pb)] {
        let along_x = p.1 == q.1 && p.0 != q.0;
        if p == q {
            continue;
        }
        let (from, to, at) = if along_x {
            (p.0, q.0, p.1)
        } else {
            (p.1, q.1, p.0)
        };
        let len = (to - from).abs();
        // Clip off what's inside either town, walking it in steps of a
        // stud: what's left is one stretch (the towns are at its ends).
        let dir = (to - from).signum();
        let point = |t: i64| if along_x { (t, at) } else { (at, t) };
        // In a city its boulevard takes over, up to where that ends.
        let leave = |from: i64, dir: i64| super::city::leave(seed, point(from), along_x, dir, len);
        if p == pa && a.kind == Kind::City {
            let (off, ground) = leave(from, dir)?;
            let (x, z) = point(from + dir * off);
            (meets[0], open.0) = ((x, z, 0, ground), s + off);
        }
        if q == pb && b.kind == Kind::City {
            let (off, ground) = leave(to, -dir)?;
            let (x, z) = point(to - dir * off);
            (meets[1], open.1) = ((x, z, 0, ground), s + len - off);
        }
        let outside = |t: i64| {
            let (x, z) = point(t);
            let along = s + (t - from).abs();
            !inside(a, x, z) && !inside(b, x, z) && (open.0..open.1).contains(&along)
        };
        let ts: Vec<i64> = (0..=len / STUD)
            .map(|k| from + dir * k * STUD)
            .filter(|&t| outside(t))
            .collect();
        if let (Some(&f), Some(&l)) = (ts.first(), ts.last()) {
            legs.push(Leg {
                along_x,
                at,
                lo: f.min(l),
                hi: f.max(l),
                s0: s + (f - from).abs(),
                from: f,
            });
        }
        s += len;
    }
    if legs.is_empty() {
        return None;
    }
    // No road through a city, or right by one.
    let room = Class::Freeway.width() * STUD;
    let clear = legs.iter().all(|l| {
        (l.lo..=l.hi).step_by(8 * STUD as usize).all(|t| {
            let along = l.s0 + (t - l.from).abs();
            let by_end = along < open.0 + room || along > open.1.saturating_sub(room);
            let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
            by_end || super::city::clear(seed, x, z, room)
        })
    });
    if !clear {
        return None;
    }
    // Nor into a harbour town from the sea, over its jetties.
    let over_docks = legs.iter().any(|l| {
        [l.lo, l.hi].into_iter().any(|t| {
            let (x, z) = if l.along_x { (t, l.at) } else { (l.at, t) };
            a.at_sea(x, z) || b.at_sea(x, z)
        })
    });
    if over_docks {
        return None;
    }
    let r = (Class::Freeway.width() * STUD) / 2 + BANK;
    let through = legs.iter().any(|l| {
        let b_ = if l.along_x {
            (l.lo - r, l.hi + r, l.at - r, l.at + r)
        } else {
            (l.at - r, l.at + r, l.lo - r, l.hi + r)
        };
        blocked(seed, a, b, b_)
    });
    if through {
        return None;
    }
    // Heights along the whole L, then smoothed, kept above the sea.
    let total = s;
    let at = |d: i64| -> (i64, i64) {
        let d = d.clamp(0, total);
        let first = (corner.0 - pa.0).abs() + (corner.1 - pa.1).abs();
        let (p, q, d) = if d <= first {
            (pa, corner, d)
        } else {
            (corner, pb, d - first)
        };
        (
            p.0 + (q.0 - p.0).signum() * d,
            p.1 + (q.1 - p.1).signum() * d,
        )
    };
    let raw: Vec<i64> = (0..=total / STEP + 1)
        .map(|k| {
            let (x, z) = at(k * STEP);
            land(seed, x, z)
        })
        .collect();
    let w = (SMOOTH / STEP) as usize;
    let mut heights: Vec<i64> = (0..raw.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(w), (i + w).min(raw.len() - 1));
            let avg = raw[lo..=hi].iter().sum::<i64>() / (hi - lo + 1) as i64;
            let h = avg.max(SEA_LEVEL + COURSE);
            // Meet each town at its own ground, easing away from it.
            let (x, z) = at(i as i64 * STEP);
            let (d, ground) = meets
                .iter()
                .map(|&(x0, z0, size, ground)| {
                    let dx = (x0 - x).max(x - (x0 + size)).max(0);
                    let dz = (z0 - z).max(z - (z0 + size)).max(0);
                    (dx.max(dz), ground)
                })
                .min()
                .expect("two towns");
            let k = (d as f64 / SMOOTH as f64).min(1.0);
            let k = k * k * (3.0 - 2.0 * k);
            (ground as f64 + (h - ground) as f64 * k).floor() as i64
        })
        .collect();
    let turn = (corner.0 - pa.0).abs() + (corner.1 - pa.1).abs();
    let in_town = |k: usize| {
        let (x, z) = at(k as i64 * STEP);
        inside(a, x, z) || inside(b, x, z)
    };
    // Where it crosses a river, how high its banks are.
    let rivers: Vec<Option<i64>> = (0..raw.len())
        .map(|i| {
            let (x, z) = at(i as i64 * STEP);
            let away = (open.0..open.1).contains(&(i as i64 * STEP));
            if !away || towns::at(seed, x, z, true).is_some_and(|t| t.is_some()) {
                return None;
            }
            super::rivers::at(seed, x as f64, z as f64)
                .filter(|r| r.off < r.width + STEP as f64)
                .map(|r| r.bank)
        })
        .collect();
    let mut bores = Vec::new();
    // Where tunnels can be: clear of the towns and their edges, and of the
    // corner.
    let mut free: Vec<bool> = (0..raw.len())
        .map(|k| {
            let s = k as i64 * STEP;
            let (x, z) = at(s);
            let apart = |t: &Town| {
                let dx = (t.x0 - x).max(x - (t.x0 + t.size));
                let dz = (t.z0 - z).max(z - (t.z0 + t.size));
                dx.max(dz) > towns::FALL.max(SMOOTH) + STEP
            };
            let round = class.width() * STUD / 2 + BANK + 2 * STEP;
            let out = round + STEP;
            // (Nor by a city, whose streets lie as they do.)
            bored
                && (s - turn).abs() > round
                && apart(a)
                && apart(b)
                && !super::city::covers(seed, (x - out, x + out), (z - out, z + out))
        })
        .collect();
    let deep = |k: usize, h: i64| {
        let s = k as i64 * STEP;
        // (A sinkhole's cavern reaches this far.)
        const FAR: i64 = 800;
        let (x, z) = at(s);
        if k.is_multiple_of(4)
            && !super::rivers::sinks(seed, (x - FAR, x + FAR), (z - FAR, z + FAR)).is_empty()
        {
            return false;
        }
        let out = class.width() * STUD / 2 + 4 * STUD;
        [s, s + STEP / 2].into_iter().all(|s| {
            let (x, z) = at(s);
            let along_x = (s < turn) == x_first;
            [-out, -out / 2, 0, out / 2, out].into_iter().all(|p| {
                let (x, z) = if along_x { (x, z + p) } else { (x + p, z) };
                // (On a hillside a corner of it may show.)
                let shows = if p.abs() == out { 2 * COURSE } else { 0 };
                solid(seed, x, z) >= h - shows
            })
        })
    };
    let own = heights.clone();
    let bridges = loop {
        heights.clone_from(&own);
        if free.contains(&true) {
            bores = tunnels::bore(&raw, &mut heights, STEP, class, &free, deep);
        }
        let inside_hill = |k: usize| bores.iter().any(|b: &tunnels::Bore| b.covers(k));
        if (0..raw.len()).any(|k| raw[k] - heights[k] > MAX_CUT && !inside_hill(k)) {
            return None;
        }
        let level = heights.clone();
        // (A river over a tunnel runs on as it is.)
        let crossed: Vec<Option<i64>> = (0..raw.len())
            .map(|k| rivers[k].filter(|_| !inside_hill(k)))
            .collect();
        let bridges = bridges(&raw, &crossed, &mut heights, turn, in_town)?;
        // No tunnel where a bridge's way up would be.
        let mut spoilt = false;
        for k in 0..raw.len() {
            if inside_hill(k) && heights[k] != level[k] {
                free[k] = false;
                spoilt = true;
            }
        }
        if !spoilt {
            break bridges;
        }
    };
    // Up a cliff, or from one bridge to another far above it: no road goes
    // there.
    let on = |k: usize| {
        let s = k as i64 * STEP;
        legs.iter()
            .any(|l| (l.s0..=l.s0 + l.hi - l.lo).contains(&s))
    };
    if (1..heights.len())
        .any(|k| (on(k) || on(k - 1)) && (heights[k] - heights[k - 1]).abs() > STEEPEST)
    {
        return None;
    }
    let mut road = Road {
        class,
        legs,
        heights,
        ends: [(a.x0, a.z0, a.size), (b.x0, b.z0, b.size)],
        corner,
        bridges,
        tunnels: Vec::new(),
    };
    for b in &bores {
        let ends = [b.first, b.last].map(|k| road.locate(k as i64 * STEP));
        let [Some((l, t0)), Some((_, t1))] = ends else {
            continue;
        };
        let tunnel = Tunnel::new(
            class,
            (l.along_x, l.at),
            (t0.min(t1), t0.max(t1)),
            |t| l.s0 + (t - l.from).abs(),
            |s| road.height(s),
        );
        road.tunnels.extend(tunnel);
    }
    Some(road)
}

/// Bridges along a road with the land's heights `raw`, the levels of the
/// `rivers` it crosses and its own
/// `heights` (every `STEP`), which are raised to each deck and ramp up to
/// it; `turn` is how far along the road turns its corner, and `in_town`
/// says which samples are in a town. None if the road would need too long
/// a bridge, one over too deep water, or more bridge than road.
fn bridges(
    raw: &[i64],
    rivers: &[Option<i64>],
    heights: &mut [i64],
    turn: i64,
    in_town: impl Fn(usize) -> bool,
) -> Option<Vec<Bridge>> {
    let n = raw.len();
    // Water, or ground well below the road.
    let low: Vec<bool> = (0..n)
        .map(|i| {
            let deep = raw[i] < SEA_LEVEL || raw[i] < heights[i] - 5 * COURSE;
            !in_town(i) && (deep || rivers[i].is_some())
        })
        .collect();
    let mut spans = Vec::new();
    let mut i = 0;
    let mut total = 0;
    while i < n {
        if !low[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && low[j + 1] {
            j += 1;
        }
        let len = (j - i + 1) as i64 * STEP;
        let deepest = raw[i..=j].iter().min().copied().unwrap_or(0);
        if len > MAX_SPAN || deepest < SEA_LEVEL - 24 * COURSE {
            return None;
        }
        total += len;
        // From the dry samples either side.
        let (a, b) = (i.saturating_sub(1), (j + 1).min(n - 1));
        let river = rivers[i..=j].iter().flatten().max();
        let h = heights[a]
            .max(heights[b])
            .max(river.map_or(SEA_LEVEL, |&r| r + COURSE) + 3 * COURSE);
        let h = (h + PLATE - 1).div_euclid(PLATE) * PLATE;
        spans.push((a, b, h));
        i = j + 1;
    }
    if total * 2 > n as i64 * STEP {
        return None;
    }
    // Ramps up to each deck, 1 in 3, then the decks themselves.
    for &(a, b, h) in &spans {
        for d in 1..=(3 * 16 * COURSE / STEP) as usize {
            let rise = h - d as i64 * STEP / 3;
            for k in [a.checked_sub(d), Some(b + d).filter(|&k| k < n)]
                .into_iter()
                .flatten()
            {
                if !in_town(k) {
                    heights[k] = heights[k].max(rise);
                }
            }
        }
    }
    for &(a, b, h) in &spans {
        heights[a..=b].iter_mut().for_each(|v| *v = h);
    }
    Some(
        spans
            .into_iter()
            .map(|(a, b, h)| {
                let (s0, s1) = (a as i64 * STEP, b as i64 * STEP);
                let len = s1 - s0;
                // A suspension bridge's towers need it to run straight.
                let straight = turn <= s0 || turn >= s1;
                let style = if len < ARCHED {
                    Style::Beam
                } else if len < SUSPENDED || !straight {
                    Style::Arch
                } else {
                    Style::Suspension
                };
                Bridge { s0, s1, h, style }
            })
            .collect(),
    )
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
fn roads_in(seed: u64, x: (i64, i64), z: (i64, i64)) -> Vec<Rc<Option<Road>>> {
    let mut out: Vec<Rc<Option<Road>>> = Vec::new();
    for tz in z.0.div_euclid(TOWN)..=(z.1 - 1).div_euclid(TOWN) {
        for tx in x.0.div_euclid(TOWN)..=(x.1 - 1).div_euclid(TOWN) {
            for r in roads_of_cell(seed, tx, tz).iter() {
                let road = r.as_ref().as_ref().expect("only roads");
                let (x0, x1, z0, z1) = road.bounds();
                let hits = x0 < x.1 && x1 > x.0 && z0 < z.1 && z1 > z.0;
                if hits && !out.iter().any(|o| Rc::ptr_eq(o, r)) {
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

/// What paves stud column (x, z) (its corner), if a road does: the colour
/// of its tile.
pub fn paving(seed: u64, x: i64, z: i64) -> Option<Colour> {
    let (cx, cz) = (x + STUD / 2, z + STUD / 2);
    roads_at(seed, cx, cz).iter().find_map(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let n = road.near(cx, cz)?;
        (n.out < 0 && road.tunnel(n.s).is_none()).then(|| marking(road, n.leg, cx, cz))
    })
}

/// The colour of the road surface at (x, z), inside a road on `leg`.
fn marking(road: &Road, leg: Leg, x: i64, z: i64) -> Colour {
    let (t, p) = if leg.along_x { (x, z) } else { (z, x) };
    // Stud across the road, from its low side.
    let across = (p - (leg.at - road.half())).div_euclid(STUD);
    let dash = t.div_euclid(4 * STUD).rem_euclid(2) == 0;
    // Not where the legs meet: the lines run on into the town it meets,
    // making a T with the street there.
    let c = if leg.along_x {
        road.corner.0
    } else {
        road.corner.1
    };
    let inner = (t - c).abs() > road.half();
    match road.class {
        Class::Lane => colour::DARK_TAN,
        Class::Road if inner && dash && (across == 3 || across == 4) => colour::WHITE,
        Class::Freeway if inner && (across == 5 || across == 6) => colour::YELLOW,
        Class::Freeway if inner && dash && (across == 2 || across == 9) => colour::WHITE,
        _ => colour::ASPHALT,
    }
}

/// What a road makes of a stud column.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cell {
    /// A tile on the ground at this height.
    Paved(i64, Colour),
    /// A bridge deck: plates under the road surface, a tile (or a kerb
    /// at its edges) on it.
    Deck {
        /// The road surface's height.
        h: i64,
        colour: Colour,
        edge: bool,
        style: Style,
        /// The column's corner along the road's axis.
        t: i64,
    },
}

impl Cell {
    /// Of a beam bridge.
    pub(super) fn beam(h: i64, colour: Colour, edge: bool, along: i64) -> Self {
        Cell::Deck {
            h,
            colour,
            edge,
            style: Style::Beam,
            t: along * STUD,
        }
    }
}

/// What the first of `found` roads over stud column (x, z) (its corner)
/// makes of it. (Tunnels lay their own.)
fn cell(wg: &WorldGen, found: &[Rc<Option<Road>>], x: i64, z: i64) -> Option<Cell> {
    let (mx, mz) = (x + STUD / 2, z + STUD / 2);
    // (In a city, its streets are what's laid.)
    if super::city::spot(wg.seed, mx, mz).is_some() {
        return None;
    }
    found.iter().find_map(|r| {
        let road = r.as_ref().as_ref().expect("only roads");
        let n = road
            .near(mx, mz)
            .filter(|n| n.out < 0 && road.tunnel(n.s).is_none())?;
        let colour = marking(road, n.leg, mx, mz);
        Some(match road.bridge(n.s) {
            Some(b) => {
                let (t, p) = if n.leg.along_x { (x, mz) } else { (z, mx) };
                let across = (p - (n.leg.at - road.deck_half())).div_euclid(STUD);
                Cell::Deck {
                    h: b.h,
                    colour,
                    edge: across == 0 || across == road.class.deck() - 1,
                    style: b.style,
                    t,
                }
            }
            None => Cell::Paved(super::structures::column_top(wg, x, z), colour),
        })
    })
}

/// Lay tiles, kerbs and decks over the stud columns in x0..x1, z0..z1 that
/// `cell` (of a column's corner) says are paved: a street's as a road's.
pub(super) fn pave(
    wg: &WorldGen,
    b: &mut Build,
    x: (i64, i64),
    z: (i64, i64),
    cell: &dyn Fn(i64, i64) -> Option<Cell>,
) {
    const B: i64 = 4 * STUD;
    // Blocks of 4 × 4 studs whose corner is in the area, at an offset of
    // `off` studs.
    let blocks = |off: i64| {
        let o = off * STUD;
        let (bx0, bz0) = (
            (x.0 - o).div_euclid(B) * B + o,
            (z.0 - o).div_euclid(B) * B + o,
        );
        (0..)
            .map(move |k| bz0 + k * B)
            .take_while(move |&bz| bz < z.1)
            .flat_map(move |bz| {
                (0..)
                    .map(move |k| bx0 + k * B)
                    .take_while(move |&bx| bx < x.1)
                    .map(move |bx| (bx, bz))
            })
            .filter(move |&(bx, bz)| bx >= x.0 && bz >= z.0)
    };
    // Each block's cells, then covered a kind at a time.
    let lay = |b: &mut Build,
               bx: i64,
               bz: i64,
               cells: &[Option<Cell>; 16],
               what: &dyn Fn(Cell) -> Option<(i64, &'static str, Colour)>| {
        let mut kinds: Vec<(i64, &'static str, Colour)> =
            cells.iter().flatten().filter_map(|&c| what(c)).collect();
        kinds.sort_by_key(|&(h, k, c)| (h, k, c.0));
        kinds.dedup();
        for (h, kind, c) in kinds {
            let mut mask: Vec<bool> = cells
                .iter()
                .map(|&k| k.and_then(what) == Some((h, kind, c)))
                .collect();
            let sizes = if kind == "brick" { KERB } else { TILES };
            b.cover(bx, h, bz, 4, 4, &mut mask, kind, sizes, c);
        }
    };
    let cells_of = |bx: i64, bz: i64| -> [Option<Cell>; 16] {
        std::array::from_fn(|k| cell(bx + (k as i64 % 4) * STUD, bz + (k as i64 / 4) * STUD))
    };
    // Tiles, kerbs and the deck's lower plates.
    for (bx, bz) in blocks(0) {
        let cells = cells_of(bx, bz);
        if cells.iter().all(Option::is_none) {
            continue;
        }
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Paved(h, c) => Some((h, "tile", c)),
            Cell::Deck {
                h,
                edge: true,
                style,
                ..
            } => Some((h, "brick", stone(style))),
            Cell::Deck { h, colour, .. } => Some((h, "tile", colour)),
        });
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Deck { h, style, .. } => Some((h - 2 * PLATE, "plate", stone(style))),
            Cell::Paved(..) => None,
        });
        // A stone bridge's sides hang down to arches between its piers.
        for (k, c) in cells.iter().enumerate() {
            let Some(Cell::Deck {
                h,
                edge: true,
                style: Style::Arch,
                t,
                ..
            }) = *c
            else {
                continue;
            };
            let (cx, cz) = (bx + (k as i64 % 4) * STUD, bz + (k as i64 / 4) * STUD);
            let u = 2 * t.div_euclid(STUD).rem_euclid(ARCH) + 1 - ARCH;
            let depth = 2 * COURSE * u * u / ((ARCH - 1) * (ARCH - 1));
            let top = h - 2 * PLATE;
            let ground = super::structures::column_top(wg, cx, cz);
            let bottom = (top - depth.div_euclid(PLATE) * PLATE).max(ground);
            column(b, "1x1", cx, (bottom, top), cz, stone(Style::Arch));
        }
    }
    // The deck's upper plates, staggered so each holds those beside it.
    for (bx, bz) in blocks(2) {
        let cells = cells_of(bx, bz);
        lay(b, bx, bz, &cells, &|c| match c {
            Cell::Deck { h, .. } => Some((h - PLATE, "plate", colour::DARK_GREY)),
            Cell::Paved(..) => None,
        });
    }
}

/// Every piece of road (tiles, bridges, and lamps along freeways) placed
/// at a stud column in x0..x1, z0..z1, which must be on the stud grid.
/// Pieces are laid out on a grid fixed in the world, so asking about any
/// area gives the same pieces (some reaching a little beyond it).
pub fn for_each(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Piece)) {
    let seed = wg.seed;
    // Pieces up to 4 studs from their corner, which may be outside.
    // (And piers a stud before it matter to those in it.)
    let found = roads_in(
        seed,
        (x.0 - STUD, x.1 + 4 * STUD),
        (z.0 - STUD, z.1 + 4 * STUD),
    );
    if found.is_empty() {
        return;
    }
    let mut b = Build::new(&wg.structures);
    pave(wg, &mut b, x, z, &|x, z| cell(wg, &found, x, z));
    // Piers: 2 × 2 columns from the ground up to the deck, in from its
    // edges, every so often and at each end. Where roads share a deck or
    // a road turns, some would run into each other: of those the one with
    // the lowest corner stands.
    let mut piers = std::collections::BTreeMap::new();
    for r in &found {
        let road = r.as_ref().as_ref().expect("only roads");
        if road.bridges.is_empty() {
            continue;
        }
        let w = road.class.deck();
        for l in &road.legs {
            for across in [1, w - 3] {
                let p = l.at - road.deck_half() + across * STUD;
                let t0 = l.lo.div_euclid(2 * STUD) * 2 * STUD;
                for t in (t0..=l.hi).step_by(2 * STUD as usize) {
                    let (px, pz) = if l.along_x { (t, p) } else { (p, t) };
                    if !(x.0 - STUD..=x.1).contains(&px) || !(z.0 - STUD..=z.1).contains(&pz) {
                        continue;
                    }
                    let deck = |t: i64| {
                        let (cx, cz) = if l.along_x { (t, p) } else { (p, t) };
                        match cell(wg, &found, cx, cz) {
                            Some(Cell::Deck { h, style, .. }) => Some((h, style)),
                            _ => None,
                        }
                    };
                    let Some((h, style)) = deck(t).filter(|_| deck(t + STUD).is_some()) else {
                        continue;
                    };
                    let end = deck(t - STUD).is_none() || deck(t + 2 * STUD).is_none();
                    let every = if style == Style::Arch { ARCH } else { PIERS };
                    if !end && t.div_euclid(2 * STUD).rem_euclid(every / 2) != 0 {
                        continue;
                    }
                    piers.entry((px, pz)).or_insert((h, style));
                }
            }
        }
        for br in &road.bridges {
            if br.style == Style::Suspension {
                suspension(wg, &mut b, road, br, x, z);
            }
        }
    }
    for (&(px, pz), &(h, style)) in &piers {
        let inside = (x.0..x.1).contains(&px) && (z.0..z.1).contains(&pz);
        let met = [(-1, -1), (-1, 0), (-1, 1), (0, -1)]
            .iter()
            .any(|(i, j)| piers.contains_key(&(px + i * STUD, pz + j * STUD)));
        if !inside || met {
            continue;
        }
        let ground = (0..4)
            .map(|k| super::structures::column_top(wg, px + (k % 2) * STUD, pz + (k / 2) * STUD))
            .max()
            .expect("four columns");
        column(&mut b, "2x2", px, (ground, h - 2 * PLATE), pz, stone(style));
        footing::fill(wg, &mut b, (px, pz), (2, 2), ground, stone(style));
    }
    lamps(wg, &found, x, z, |x, y, z| {
        towns::street_lamp(&mut b, x, y, z)
    });
    for r in &found {
        let road = r.as_ref().as_ref().expect("only roads");
        for t in &road.tunnels {
            if let Some((leg, _)) = road.locate(t.s0) {
                t.build(wg, &mut b, x, z, |x, z| marking(road, leg, x, z));
            }
        }
    }
    for p in b.out {
        emit(p);
    }
}

/// Where lamps stand (at the foot) along the roads `found` in an area:
/// beside freeways, not on bridges.
fn lamps(
    wg: &WorldGen,
    found: &[Rc<Option<Road>>],
    x: (i64, i64),
    z: (i64, i64),
    mut emit: impl FnMut(i64, i64, i64),
) {
    for r in found {
        let road = r.as_ref().as_ref().expect("only roads");
        if road.class != Class::Freeway {
            continue;
        }
        for l in &road.legs {
            let first = (l.lo + road.half()).div_euclid(LAMPS * STUD) + 1;
            let last = (l.hi - road.half()).div_euclid(LAMPS * STUD);
            for k in first..=last {
                let t = k * LAMPS * STUD;
                let s = l.s0 + (t - l.from).abs();
                // (Nor in a tunnel's way, or its front's.)
                let front = |t: &Tunnel| {
                    let room = t.porch() + 4 * STUD;
                    s > t.s0 - room && s < t.s1 + room
                };
                if road.bridge(s).is_some() || road.tunnels.iter().any(front) {
                    continue;
                }
                for side in [-1, 1] {
                    let p = l.at + side * (road.half() + STUD) - (side < 0) as i64 * STUD;
                    let (lx, lz) = if l.along_x { (t, p) } else { (p, t) };
                    // Not on the road itself (where another leg passes).
                    let inside = (x.0..x.1).contains(&lx) && (z.0..z.1).contains(&lz);
                    let free = paving(wg.seed, lx, lz).is_none()
                        && super::city::clear(wg.seed, lx, lz, 2 * STUD);
                    if inside && free {
                        emit(lx, super::structures::column_top(wg, lx, lz), lz);
                    }
                }
            }
        }
    }
}

/// The lamps along the roads in an area: where each one's light is.
pub fn lights_in(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(glam::I64Vec3)) {
    let found = roads_in(wg.seed, x, z);
    lamps(wg, &found, x, z, |x, y, z| {
        let up = towns::LAMP_UP + COURSE / 2;
        emit(glam::I64Vec3::new(x + STUD / 2, y + up, z + STUD / 2));
    });
    // Those on tunnels' fronts, but none inside.
    for r in &found {
        for t in &r.as_ref().as_ref().expect("only roads").tunnels {
            t.lights(|p| {
                if (x.0..x.1).contains(&p.x) && (z.0..z.1).contains(&p.z) {
                    emit(p);
                }
            });
        }
    }
}

/// What a bridge's piers, kerbs and lower deck are made of.
fn stone(style: Style) -> Colour {
    match style {
        Style::Beam | Style::Suspension => colour::LIGHT_GREY,
        Style::Arch => colour::TAN,
    }
}

/// A column of `size` bricks (and plates to make up the height) at (x, z)
/// from y0 up to y1.
pub(super) fn column(b: &mut Build, size: &str, x: i64, (y0, y1): (i64, i64), z: i64, c: Colour) {
    let mut y = y0;
    while y < y1 && (y1 - y) % COURSE != 0 {
        b.put(&format!("plate_{size}"), x, y, z, 0, c);
        y += PLATE;
    }
    while y + COURSE <= y1 {
        b.put(&format!("brick_{size}"), x, y, z, 0, c);
        y += COURSE;
    }
}

/// A suspension bridge's towers either side of the deck a sixth of the
/// way in from each end, a beam across their tops, and hangers rising from
/// the kerbs to the cable (a red cap on each), which sags between the
/// towers and falls from them to the deck's ends: the pieces of it with
/// their corner in x0..x1, z0..z1.
fn suspension(
    wg: &WorldGen,
    b: &mut Build,
    road: &Road,
    br: &Bridge,
    x: (i64, i64),
    z: (i64, i64),
) {
    let Some(sus) = Suspension::new(road, br) else {
        return;
    };
    let w = road.class.deck();
    let place = |t: i64, across: i64| sus.place(t, across);
    let inside = |(px, pz): (i64, i64)| (x.0..x.1).contains(&px) && (z.0..z.1).contains(&pz);
    let top = sus.top;
    let half = (w + 4) / 2;
    for t in sus.towers {
        for across in [-2, w] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                let ground = (0..4)
                    .map(|k| {
                        super::structures::column_top(wg, px + (k % 2) * STUD, pz + (k / 2) * STUD)
                    })
                    .max()
                    .expect("four columns");
                column(b, "2x2", px, (ground, top), pz, colour::RED);
                footing::fill(wg, b, (px, pz), (2, 2), ground, colour::RED);
            }
        }
        // The beam across, in two halves, each on its tower.
        for across in [-2, -2 + half] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                let yaw = if sus.along_x { 0 } else { 1 };
                b.put(&format!("plate_2x{half}"), px, top, pz, yaw, colour::RED);
            }
        }
    }
    for &(t, y) in &sus.hangers {
        for across in [0, w - 1] {
            let (px, pz) = place(t, across);
            if inside((px, pz)) {
                column(b, "1x1", px, (br.h + COURSE, y), pz, colour::DARK_GREY);
                b.put("round_plate_1x1", px, y, pz, 0, colour::RED);
            }
        }
    }
}

/// Where a suspension bridge's parts stand. `t` runs along the road (x or
/// z), and `across` counts studs from the deck's low side.
struct Suspension {
    along_x: bool,
    low_side: i64,
    towers: [i64; 2],
    /// The towers' tops, under the beam across them.
    top: i64,
    /// Where each hanger is, and how high it reaches (under its cap).
    hangers: Vec<(i64, i64)>,
}

impl Suspension {
    fn new(road: &Road, br: &Bridge) -> Option<Self> {
        let len = br.s1 - br.s0;
        let snap = |s: i64| s.div_euclid(2 * STUD) * 2 * STUD;
        let (leg, ta) = road.locate(snap(br.s0 + len / 6))?;
        let (_, tb) = road.locate(snap(br.s1 - len / 6))?;
        let (ta, tb) = (snap(ta.min(tb)), snap(ta.max(tb)));
        let top = br.h + TOWERS;
        let mut out = Self {
            along_x: leg.along_x,
            low_side: leg.at - road.deck_half(),
            towers: [ta, tb],
            top,
            hangers: Vec::new(),
        };
        // Hangers every 4 studs, from the kerb up to the cable.
        let ends = |s: i64| road.locate(s).map(|(_, t)| snap(t));
        let (Some(e0), Some(e1)) = (ends(br.s0 + STEP), ends(br.s1 - STEP)) else {
            return Some(out);
        };
        let (e0, e1) = (e0.min(e1), e0.max(e1));
        let (low, high) = (br.h + 2 * COURSE, top - COURSE);
        let mut t = e0.div_euclid(4 * STUD) * 4 * STUD + 4 * STUD;
        while t < e1 - 2 * STUD {
            // How far up the cable is, 0 at its lowest and 1 at a tower.
            let up = if t <= ta {
                (t - e0) as f64 / (ta - e0).max(1) as f64
            } else if t >= tb {
                (e1 - t) as f64 / (e1 - tb).max(1) as f64
            } else {
                ((2 * t - ta - tb) as f64 / (tb - ta) as f64).abs()
            };
            let y = low + (((high - low) as f64 * up * up) as i64).div_euclid(PLATE) * PLATE;
            let tower = (t - ta).abs() < 3 * STUD || (t - tb).abs() < 3 * STUD;
            if !tower {
                out.hangers.push((t, y));
            }
            t += 4 * STUD;
        }
        Some(out)
    }

    /// The corner of the stud column at `t`, `across`.
    fn place(&self, t: i64, across: i64) -> (i64, i64) {
        let p = self.low_side + across * STUD;
        if self.along_x { (t, p) } else { (p, t) }
    }
}

/// The ropes of every suspension bridge that start in the area: along each
/// side of the deck, from cap to cap of the hangers and over the towers.
pub fn ropes(seed: u64, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Cable)) {
    for r in roads_in(seed, x, z) {
        let road = r.as_ref().as_ref().expect("only roads");
        for br in &road.bridges {
            if br.style != Style::Suspension {
                continue;
            }
            let Some(sus) = Suspension::new(road, br) else {
                continue;
            };
            // The studs it's tied to: the caps', and the beams' at the
            // towers.
            let mut ties = sus.hangers.clone();
            ties.extend(sus.towers.map(|t| (t, sus.top)));
            ties.sort_unstable();
            for across in [0, road.class.deck() - 1] {
                let stud = |&(t, y): &(i64, i64)| {
                    let (px, pz) = sus.place(t, across);
                    let at = glam::I64Vec3::new(px + STUD / 2, y + PLATE, pz + STUD / 2);
                    (at, Dir::PosY)
                };
                for w in ties.windows(2) {
                    let c = Cable::new(stud(&w[0]), stud(&w[1]), CableKind::Rope, colour::TAN);
                    let a = c.a();
                    if c.valid() && (x.0..x.1).contains(&a.x) && (z.0..z.1).contains(&a.z) {
                        emit(c);
                    }
                }
            }
        }
    }
}

/// Kerb bricks along a deck's edge.
const KERB: &[(i64, i64)] = &[(1, 4), (4, 1), (1, 2), (2, 1), (1, 1)];
pub(super) const TILES: &[(i64, i64)] = &[(4, 4), (2, 4), (4, 2), (2, 2), (1, 2), (2, 1), (1, 1)];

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
pub(super) fn deck(wg: &WorldGen, x: i64, z: i64) -> Option<i64> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Dev aid (`--ignored --nocapture`): how many roads and tunnels there
    /// are, and cameras by each.
    #[test]
    #[ignore]
    fn tunnel_cameras() {
        let seed = std::env::var("SEED").map_or(54, |s| s.parse().unwrap());
        let r = 14;
        let (mut roads, mut plain, mut bored, mut kept, mut cut) = (0, 0, 0, 0, 0);
        for (tx, tz) in (-r..=r).flat_map(|tz| (-r..=r).map(move |tx| (tx, tz))) {
            for city in [false, true] {
                let d = draft(seed, tx, tz, city);
                let has = d.road.as_ref().as_ref().map_or(0, |r| r.tunnels.len());
                bored += has;
                let it = road(seed, tx, tz, city);
                let old = d.plain.as_ref().unwrap_or(&d.road);
                plain += old.is_some() as usize;
                let Some(road) = it.as_ref() else { continue };
                roads += 1;
                kept += road.tunnels.len();
                cut += (has > 0 && road.tunnels.is_empty()) as usize;
                for t in &road.tunnels {
                    let mid = (t.t0 + t.t1) / 2;
                    let (x, z) = if t.along_x { (mid, t.at) } else { (t.at, mid) };
                    let over = solid(seed, x, z) - t.floors[t.floors.len() / 2];
                    let s = |d: i64, up: i64, yaw: i64| {
                        let (x, z) = if t.along_x { (d, t.at) } else { (t.at, d) };
                        format!("@{x},{},{z},{yaw},-8", t.floors[0] + up)
                    };
                    let yaw = if t.along_x { 270 } else { 180 };
                    println!(
                        "{:?} {} long, {over} deep, {} to {}: {} {}",
                        road.class,
                        t.t1 - t.t0,
                        t.floors[0],
                        t.floors.last().unwrap(),
                        s(t.t0 - 350, 90, yaw),
                        s(t.t0 + 200, 60, yaw),
                    );
                }
            }
        }
        println!("{roads} roads ({plain} without), {kept} tunnels of {bored}, {cut} roads crossed");
    }

    /// No road jumps up a cliff or between bridges at different heights,
    /// and there are still plenty of roads.
    /// All of a bridge is within what's streamed of its columns, and the
    /// sections up there have it, however far over the land it stands.
    #[test]
    fn bridges_are_within_their_columns() {
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        let wg = WorldGen::new(55, &reg);
        let mut n = 0;
        for (what, p) in bridge_sample(55, 6) {
            let col = |v: i64| v.div_euclid(super::super::SIZE);
            for (cx, cz) in [-1, 0, 1]
                .into_iter()
                .flat_map(|j| [-1, 0, 1].map(|i| (col(p.x) + i, col(p.z) + j)))
            {
                let size = super::super::SIZE;
                let (x, z) = ((cx * size, (cx + 1) * size), (cz * size, (cz + 1) * size));
                let top = pieces_in(&wg, x, z).iter().map(|b| b.0.y).max();
                let Some(top) = top else { continue };
                n += 1;
                let hi = wg.column_bounds(cx as i32, cz as i32).1 as i64;
                assert!(col(top) <= hi, "{what} at {p}: {top} over {hi}");
                // What `generate` goes by to leave a section empty.
                let steps = |(a, b): (i64, i64)| (a..=b).step_by(40);
                let land = steps(z)
                    .flat_map(|z| steps(x).map(move |x| (x, z)))
                    .map(|(x, z)| wg.surface_height(x, z))
                    .max()
                    .unwrap();
                let over = (land + crate::structures::MAX_HEIGHT)
                    .max(top_in(55, x, z).unwrap_or(i64::MIN));
                assert!(top < over, "{what}: {top}, {over}");
            }
        }
        assert!(n > 20, "{n}");
    }

    #[test]
    fn roads_climb_gently() {
        for seed in [1, 4, 55] {
            let mut roads = 0;
            for (tx, tz) in (-14..14).flat_map(|tz| (-14..14).map(move |tx| (tx, tz))) {
                for city in [false, true] {
                    let r = road(seed, tx, tz, city);
                    let Some(r) = r.as_ref() else { continue };
                    roads += 1;
                    for l in &r.legs {
                        for s in (l.s0..l.s0 + l.hi - l.lo).step_by(STEP as usize) {
                            let climb = (r.height(s + STEP) - r.height(s)).abs();
                            assert!(climb <= STEEPEST + PLATE, "{climb} at {s} of {l:?}");
                        }
                    }
                }
            }
            eprintln!("seed {seed}: {roads} roads");
            assert!(roads > 40, "{roads} roads");
        }
    }
}
