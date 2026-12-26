//! A city's plan. Straight boulevards that go on for ever, some fifty
//! metres apart but no two pairs alike, cut the world into districts. Each
//! district is cut in two by a street, and each part again, until what's
//! left are blocks, big or small as suits the place: so streets meet in all
//! sorts of corners and none but the boulevards runs on for long. A block
//! is there if its middle is in the city and it's dry; a stretch of street,
//! if there's a block on either side of it.
//!
//! A district is planned from its place alone, so any section can ask. All
//! here is in studs, but heights, which are in units.
//!
//! The ruined cities of the depths are planned the same (`Site`): only where
//! they are and what the ground's like there is asked elsewhere (`below`).

use std::sync::Arc;

use super::Site;
use super::lots::{self, Lot};
use super::{below, region};
use crate::kept::Kept;
use crate::noise::{chance, hash2, range, rnd};
use crate::{COURSE, PLATE, SEA_LEVEL, STUD, biome, harbour, rivers};
use brickstead_common::threads::OnceLock;

const LINE_SALT: u64 = 0xc171_0000_0000_0094;
const SALT: u64 = 0xc171_0000_0000_0095;
/// Boulevards are about this far apart, each up to `STRAY` off its place.
/// Everything's on a grid of 4 studs, which big tiles fit.
const PITCH: i64 = 512;
const STRAY: i64 = 100;
/// Streets' heights are worked out this often, and eased over `EASE` to
/// meet the one they end at.
pub const STEP: i64 = 4;
const EASE: i64 = 20;
/// A sidewalk's width.
pub const WALK: i64 = 2;
/// The smallest block, across.
const LEAST: i64 = 24;
/// The longest gap in a street that's closed, by a bridge if there's a
/// river: in a wide street and a narrow one.
const GAPS: (i64, i64) = (160, 88);
/// Ground lower than this may have to be built up, to a quay's height.
const LOW: i64 = SEA_LEVEL + 10 * COURSE;
/// Streets higher than this have no docks by them.
pub const HIGHEST_QUAY: i64 = SEA_LEVEL + 14 * COURSE;

/// A rectangle of studs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i64,
    pub z: i64,
    pub w: i64,
    pub d: i64,
}

impl Rect {
    pub fn holds(&self, x: i64, z: i64) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.z..self.z + self.d).contains(&z)
    }

    /// Whether it's over any of x.0..x.1, z.0..z.1.
    pub fn meets(&self, x: (i64, i64), z: (i64, i64)) -> bool {
        self.x < x.1 && self.x + self.w > x.0 && self.z < z.1 && self.z + self.d > z.0
    }

    pub fn middle(&self) -> (i64, i64) {
        (self.x + self.w / 2, self.z + self.d / 2)
    }
}

/// A boulevard: the low side of it and its width.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub lo: i64,
    pub w: i64,
}

impl Line {
    pub fn middle(&self) -> i64 {
        self.lo + self.w / 2
    }
}

/// The `i`th of those that run along x (or z).
pub fn line(site: Site, along_x: bool, i: i64) -> Line {
    let h = hash2(site.seed ^ LINE_SALT, i, along_x as i64);
    Line {
        lo: i * PITCH + range(h, 0, -STRAY / 4, STRAY / 4 + 1) * 4,
        // One in three has trees down the middle.
        w: if h >> 40 & 3 == 0 { 20 } else { 16 },
    }
}

/// The last boulevard along x (or z) whose low side isn't past `v`.
pub fn line_at(site: Site, along_x: bool, v: i64) -> i64 {
    let i = v.div_euclid(PITCH);
    if line(site, along_x, i).lo > v {
        i - 1
    } else if line(site, along_x, i + 1).lo <= v {
        i + 1
    } else {
        i
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The city's ground at a place (units), where nothing makes it level.
pub fn level(site: Site, x: i64, z: i64) -> f64 {
    let at = |v: i64| (v * STUD) as f64;
    let seed = site.seed;
    if site.below {
        return below::level(seed, at(x), at(z));
    }
    let land = biome::land_height(seed, at(x), at(z));
    if land > LOW as f64 {
        return land;
    }
    land.max(harbour::quay(seed, at(x), at(z)))
}

fn is_urban(site: Site, x: i64, z: i64) -> bool {
    urban(site, x, z) > 0.0
}

/// Whether the land's gentle there: past a city's edge, cliffs start.
fn is_tame(site: Site, x: i64, z: i64) -> bool {
    urban(site, x, z) >= region::TAMED
}

fn urban(site: Site, x: i64, z: i64) -> f64 {
    let (x, z) = ((x * STUD) as f64, (z * STUD) as f64);
    if site.below {
        below::urban(site.seed, x, z)
    } else {
        region::urban(site.seed, x, z)
    }
}

/// How much of a centre a place (units) is that's `urban` by so much.
fn centre(site: Site, x: f64, z: f64, urban: f64) -> f64 {
    if site.below {
        below::centre(site.seed, x, z, urban)
    } else {
        region::centre(site.seed, x, z, urban)
    }
}

/// A boulevard's height at `t` along it: flat where it crosses another.
pub fn line_height(site: Site, along_x: bool, i: i64, t: i64) -> i64 {
    let mid = line(site, along_x, i).middle();
    let at = |t: i64| if along_x { (t, mid) } else { (mid, t) };
    let k = line_at(site, !along_x, t);
    let (a, b) = (line(site, !along_x, k), line(site, !along_x, k + 1));
    let mut h = level(site, at(t).0, at(t).1);
    for (off, cross) in [(t - a.lo - a.w, a), (b.lo - t, b)] {
        if off < EASE {
            let (x, z) = at(cross.middle());
            h += (level(site, x, z) - h) * (1.0 - smooth(off as f64 / EASE as f64));
        }
    }
    h.floor() as i64
}

/// A street, or a stretch of boulevard between two others.
#[derive(Debug)]
pub struct Street {
    pub along_x: bool,
    pub at: Rect,
    /// Its height every `STEP`, and whether each such stretch is there.
    heights: Vec<i64>,
    pub live: Vec<bool>,
    /// Where it's a bridge: from which stretch to which, and how high.
    pub decks: Vec<(usize, usize, i64)>,
}

impl Street {
    fn new(along_x: bool, at: Rect, height: impl Fn(i64) -> i64) -> Self {
        let len = if along_x { at.w } else { at.d };
        Self {
            along_x,
            at,
            heights: (0..=len / STEP).map(|k| height(k * STEP)).collect(),
            live: vec![false; (len / STEP) as usize],
            decks: Vec::new(),
        }
    }

    pub fn len(&self) -> i64 {
        if self.along_x { self.at.w } else { self.at.d }
    }

    pub fn width(&self) -> i64 {
        if self.along_x { self.at.d } else { self.at.w }
    }

    /// Where the place `s` along it and `a` across is.
    pub fn place(&self, s: i64, a: i64) -> (i64, i64) {
        if self.along_x {
            (self.at.x + s, self.at.z + a)
        } else {
            (self.at.x + a, self.at.z + s)
        }
    }

    /// How far along and across it (x, z) is.
    pub fn along(&self, x: i64, z: i64) -> (i64, i64) {
        if self.along_x {
            (x - self.at.x, z - self.at.z)
        } else {
            (z - self.at.z, x - self.at.x)
        }
    }

    /// Its height `s` along it, to the plate, two studs at a time.
    pub fn height(&self, s: i64) -> i64 {
        let s = s.clamp(0, self.len() - 1).div_euclid(2) * 2 + 1;
        let k = (s / STEP) as usize;
        let h = self.heights[k] + (self.heights[k + 1] - self.heights[k]) * (s % STEP) / STEP;
        (h + PLATE / 2).div_euclid(PLATE) * PLATE
    }

    pub fn is_live(&self, s: i64) -> bool {
        self.live.get((s / STEP) as usize).is_some_and(|&l| l)
    }

    /// The bridge it's on `s` along it, by its height.
    pub fn deck(&self, s: i64) -> Option<i64> {
        let k = (s / STEP) as usize;
        self.decks
            .iter()
            .find(|d| (d.0..d.1).contains(&k))
            .map(|d| d.2)
    }

    /// Close gaps in it: with a bridge, where a river makes them. (What's
    /// by a river and can't be bridged isn't there: no street's a dam.)
    fn bridge(&mut self, site: Site) {
        if site.below {
            // Nobody's left to build any: it breaks off where the ground does.
            for k in 0..self.live.len() {
                let (x, z) = self.place(k as i64 * STEP, 0);
                let (w, d) = if self.along_x {
                    (STEP, self.width())
                } else {
                    (self.width(), STEP)
                };
                self.live[k] &= below::sound(site.seed, Rect { x, z, w, d }, 0.0);
            }
            return;
        }
        let seed = site.seed;
        let river = |s: &Self, k: usize| {
            let mid = k as i64 * STEP + STEP / 2;
            let across = s.width() / 4;
            (0..=across)
                .filter_map(|i| {
                    let (x, z) = s.place(mid, i * s.width() / across);
                    rivers::at(seed, (x * STUD) as f64, (z * STUD) as f64)
                })
                .filter(|r| r.off < r.width + (3 * STUD) as f64)
                .map(|r| r.bank)
                .max()
        };
        let most = if self.width() >= 12 { GAPS.0 } else { GAPS.1 };
        let banks: Vec<Option<i64>> = (0..self.live.len()).map(|k| river(self, k)).collect();
        for (live, bank) in self.live.iter_mut().zip(&banks) {
            *live &= bank.is_none();
        }
        let mut k = 0;
        while k < self.live.len() {
            if self.live[k] {
                k += 1;
                continue;
            }
            let from = k;
            while k < self.live.len() && !self.live[k] {
                k += 1;
            }
            if from == 0 || k == self.live.len() || (k - from) as i64 * STEP > most {
                continue;
            }
            let tame = |k: usize| {
                let (x, z) = self.place(k as i64 * STEP, self.width() / 2);
                is_tame(site, x, z)
            };
            if !(from..k).all(tame) {
                continue;
            }
            let banks = &banks[from..k];
            let Some(a) = banks.iter().position(Option::is_some) else {
                self.live[from..k].fill(true);
                continue;
            };
            let b = banks.iter().rposition(Option::is_some).expect("one is");
            let bank = banks.iter().flatten().max().expect("one is");
            let (a, b) = (from + a, from + b + 1);
            // (Room for the deck and a course of air over the water.)
            let h = (bank + 2 * COURSE)
                .max(self.heights[a])
                .max(self.heights[b]);
            let h = (h + PLATE - 1).div_euclid(PLATE) * PLATE;
            // Ramps up to it, one plate every other stud at most: there must
            // be room for them.
            let ramp = |k: usize| {
                let off = (a.saturating_sub(k)).max(k.saturating_sub(b)) as i64 * STEP;
                h - off * PLATE / 2
            };
            let last = self.heights.len() - 1;
            if [0, last]
                .iter()
                .any(|&k| ramp(k) > self.heights[k] + COURSE)
            {
                continue;
            }
            for (k, v) in self.heights.iter_mut().enumerate() {
                *v = (*v).max(ramp(k));
            }
            self.live[from..k].fill(true);
            self.decks.push((a, b, h));
        }
    }
}

/// What a block is used for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Not the city's: open land, a river, the sea.
    Wild,
    /// Grass and trees where the houses get fewer.
    Green,
    /// Paths, trees and a pond (its middle, half its size and its level).
    Park(Option<(i64, i64, i64, i64)>),
    /// Paved, all on one level.
    Square(i64),
    Lots,
    /// The sea, with docks (`harbour`) if a street's by it.
    Harbour,
}

#[derive(Debug)]
pub struct Block {
    pub at: Rect,
    pub used: Use,
    pub lots: Vec<Lot>,
    pub hash: u64,
    /// The top of the highest thing built on it, in units.
    pub top: i64,
    pub low: i64,
}

impl Block {
    pub fn live(&self) -> bool {
        !matches!(self.used, Use::Wild | Use::Harbour)
    }

    /// Whether anything of the city's in it.
    pub fn built(&self) -> bool {
        self.used != Use::Wild
    }
}

#[derive(Debug)]
enum Node {
    /// Cut by a street, into what's before it and what's past it.
    Cut {
        along_x: bool,
        lo: i64,
        w: i64,
        street: usize,
        parts: [usize; 2],
    },
    Block(usize),
}

/// What's on one side of a part of a district.
#[derive(Clone, Copy)]
enum Side {
    Line(bool, i64),
    Street(usize),
}

/// Sides are kept in this order: low z, high z, low x, high x.
type Sides = [Side; 4];

#[derive(Debug)]
pub struct District {
    site: Site,
    i: i64,
    j: i64,
    /// All of it: with the boulevards on its low sides, not those on its
    /// high ones.
    pub at: Rect,
    /// Those boulevards' widths: the one along z, and the one along x.
    wx: i64,
    wz: i64,
    root: usize,
    nodes: Vec<Node>,
    pub streets: Vec<Street>,
    pub blocks: Vec<Block>,
    frame: OnceLock<Frame>,
}

/// A district's own boulevards, which its neighbours have a say in.
#[derive(Debug)]
pub struct Frame {
    /// Along z on its low x side, and along x on its low z side, less
    /// where they cross.
    pub streets: [Street; 2],
    /// Their crossing: whether it's there, and its height.
    pub crossing: Option<i64>,
}

/// What a place in a district is.
pub enum Found<'a> {
    Street(&'a Street),
    Crossing(Option<i64>),
    Block(&'a Block),
}

static DISTRICTS: Kept<Arc<District>> = Kept::new(2048);

type Last = Option<(Site, Rect, Option<Arc<District>>)>;
std::thread_local! {
    /// The last one asked about: mostly the next is the same.
    static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) };
}

/// The district (x, z) is in, if there's anything of a city in it.
pub fn district_at(site: Site, x: i64, z: i64) -> Option<Arc<District>> {
    if let Some(d) = LAST.with(|l| {
        let l = l.borrow();
        let (s, at, d) = l.as_ref()?;
        (*s == site && at.holds(x, z)).then(|| d.clone())
    }) {
        return d;
    }
    let (i, j) = (line_at(site, false, x), line_at(site, true, z));
    let d = district(site, i, j);
    let some = d.any().then(|| d.clone());
    LAST.with(|l| *l.borrow_mut() = Some((site, d.at, some.clone())));
    some
}

/// Every district with something of a city that's over x.0..x.1, z.0..z.1.
pub fn districts_in(site: Site, x: (i64, i64), z: (i64, i64)) -> Vec<Arc<District>> {
    let mut out = Vec::new();
    for j in line_at(site, true, z.0)..=line_at(site, true, z.1 - 1) {
        for i in line_at(site, false, x.0)..=line_at(site, false, x.1 - 1) {
            let d = district(site, i, j);
            if d.any() {
                out.push(d);
            }
        }
    }
    out
}

pub fn district(site: Site, i: i64, j: i64) -> Arc<District> {
    DISTRICTS.get((site.key(), i, j), || Arc::new(District::plan(site, i, j)))
}

impl District {
    fn plan(site: Site, i: i64, j: i64) -> Self {
        let (x, z) = (line(site, false, i), line(site, true, j));
        let (x1, z1) = (line(site, false, i + 1), line(site, true, j + 1));
        let at = Rect {
            x: x.lo,
            z: z.lo,
            w: x1.lo - x.lo,
            d: z1.lo - z.lo,
        };
        let mut d = Self {
            site,
            i,
            j,
            at,
            wx: x.w,
            wz: z.w,
            root: 0,
            nodes: Vec::new(),
            streets: Vec::new(),
            blocks: Vec::new(),
            frame: OnceLock::new(),
        };
        // (With its neighbours' nearest blocks, which its boulevards may be
        // there for.)
        const N: i64 = 6;
        let near = (-1..=N)
            .flat_map(|b| (-1..=N).map(move |a| (a, b)))
            .any(|(a, b)| is_urban(site, at.x + at.w * a / (N - 1), at.z + at.d * b / (N - 1)));
        if !near {
            return d;
        }
        let inner = Rect {
            x: at.x + x.w,
            z: at.z + z.w,
            w: at.w - x.w,
            d: at.d - z.w,
        };
        let sides = [
            Side::Line(true, j),
            Side::Line(true, j + 1),
            Side::Line(false, i),
            Side::Line(false, i + 1),
        ];
        d.root = d.grow(inner, sides, hash2(site.seed ^ SALT, i, j));
        // Streets are there where blocks are, those cut last first: the
        // ones before them end at them.
        for k in (0..d.streets.len()).rev() {
            let live: Vec<bool> = (0..d.streets[k].live.len() as i64)
                .map(|n| {
                    let s = &d.streets[k];
                    let mid = n * STEP + STEP / 2;
                    [s.place(mid, -1), s.place(mid, s.width())]
                        .into_iter()
                        .any(|(x, z)| d.inner_live(x, z))
                })
                .collect();
            d.streets[k].live = live;
            d.streets[k].bridge(site);
        }
        d
    }

    /// Its own boulevards' widths: the one along z, and the one along x.
    pub fn widths(&self) -> (i64, i64) {
        (self.wx, self.wz)
    }

    /// Where those cross.
    pub fn crossing(&self) -> Rect {
        Rect {
            w: self.wx,
            d: self.wz,
            ..self.at
        }
    }

    /// Whether there may be anything of a city in it.
    pub fn any(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// Whether a boulevard has something to be there for at (x, z), which
    /// is in one of the parts between them.
    fn inner_live(&self, x: i64, z: i64) -> bool {
        match self.inner(x, z) {
            Some(Found::Block(b)) => b.live(),
            Some(Found::Street(s)) => s.is_live(s.along(x, z).0),
            _ => false,
        }
    }

    /// What's at (x, z), between the boulevards.
    fn inner(&self, x: i64, z: i64) -> Option<Found<'_>> {
        let mut at = self.nodes.get(self.root)?;
        loop {
            match at {
                Node::Block(b) => return Some(Found::Block(&self.blocks[*b])),
                Node::Cut {
                    along_x,
                    lo,
                    w,
                    street,
                    parts,
                } => {
                    let v = if *along_x { z } else { x };
                    if v < *lo {
                        at = &self.nodes[parts[0]];
                    } else if v >= lo + w {
                        at = &self.nodes[parts[1]];
                    } else {
                        return Some(Found::Street(&self.streets[*street]));
                    }
                }
            }
        }
    }

    /// What's at (x, z), if that's between its boulevards.
    pub fn find_near(&self, x: i64, z: i64) -> Option<Found<'_>> {
        let within = x >= self.at.x + self.wx && z >= self.at.z + self.wz && self.at.holds(x, z);
        within.then(|| self.inner(x, z)).flatten()
    }

    /// What's at (x, z), which is in the district.
    pub fn find(&self, x: i64, z: i64) -> Option<Found<'_>> {
        let (a, b) = (x - self.at.x < self.wx, z - self.at.z < self.wz);
        match (a, b) {
            (true, true) => Some(Found::Crossing(self.frame().crossing)),
            (true, false) => Some(Found::Street(&self.frame().streets[0])),
            (false, true) => Some(Found::Street(&self.frame().streets[1])),
            (false, false) => self.inner(x, z),
        }
    }

    pub fn frame(&self) -> &Frame {
        self.frame.get_or_init(|| {
            let (site, i, j) = (self.site, self.i, self.j);
            let west = district(site, i - 1, j);
            let north = district(site, i, j - 1);
            let over = district(site, i - 1, j - 1);
            let live = |x: i64, z: i64| {
                let d = match (x < self.at.x, z < self.at.z) {
                    (true, true) => &*over,
                    (true, false) => &*west,
                    (false, true) => &*north,
                    _ => self,
                };
                d.inner_live(x, z)
            };
            let own = |along_x: bool| {
                let at = if along_x {
                    Rect {
                        x: self.at.x + self.wx,
                        w: self.at.w - self.wx,
                        d: self.wz,
                        ..self.at
                    }
                } else {
                    Rect {
                        z: self.at.z + self.wz,
                        d: self.at.d - self.wz,
                        w: self.wx,
                        ..self.at
                    }
                };
                let (k, t0) = if along_x { (j, at.x) } else { (i, at.z) };
                let mut s = Street::new(along_x, at, |s| line_height(site, along_x, k, t0 + s));
                for n in 0..s.live.len() {
                    let mid = n as i64 * STEP + STEP / 2;
                    let sides = [s.place(mid, -1), s.place(mid, s.width())];
                    s.live[n] = sides.into_iter().any(|(x, z)| live(x, z));
                }
                s.bridge(site);
                s
            };
            let streets = [own(false), own(true)];
            let (x0, z0) = (self.at.x, self.at.z);
            let (x1, z1) = (x0 + self.wx, z0 + self.wz);
            let there = [(x0 - 1, z0 - 1), (x1, z0 - 1), (x0 - 1, z1), (x1, z1)]
                .into_iter()
                .any(|(x, z)| live(x, z))
                && !by_river(site, self.crossing());
            let mid = line(site, true, j).middle();
            let h = level(site, line(site, false, i).middle(), mid);
            let h = (h.floor() as i64 + PLATE / 2).div_euclid(PLATE) * PLATE;
            Frame {
                streets,
                crossing: there.then_some(h),
            }
        })
    }

    fn height_at(&self, side: Side, t: i64) -> i64 {
        match side {
            Side::Line(along_x, i) => line_height(self.site, along_x, i, t),
            Side::Street(k) => {
                let s = &self.streets[k];
                s.height(t - if s.along_x { s.at.x } else { s.at.z })
            }
        }
    }

    /// Plan what's in `at`: a block, or a street through it and what's
    /// either side.
    fn grow(&mut self, at: Rect, sides: Sides, h: u64) -> usize {
        let site = self.site;
        let (cx, cz) = at.middle();
        let u = urban(site, cx, cz);
        let big = at.w.max(at.d);
        let whole = at.w.min(at.d);
        let core = centre(site, (cx * STUD) as f64, (cz * STUD) as f64, u);
        // Out of the city altogether?
        let ends = |v: i64, n: i64| [v, v + n / 2, v + n];
        let some = (ends(at.x, at.w).into_iter())
            .any(|x| ends(at.z, at.d).into_iter().any(|z| is_urban(site, x, z)));
        // Now and then a big piece stays whole, for a park.
        let park = u > 0.02 && whole >= 56 && big <= 130 && chance(h, 1, 9);
        let target = if u < 0.07 {
            range(h, 2, 52, 76)
        } else if core > 0.4 {
            range(h, 2, 40, 60)
        } else {
            range(h, 2, 44, 72)
        };
        let w = if big > 230 || (big > 120 && u > 0.07 && chance(h, 3, 60)) {
            12
        } else {
            8
        };
        // By a river it's cut up small, so little of it goes to waste.
        let target = if big > 40 && some && by_river(site, at) {
            40
        } else {
            target
        };
        let room = big - w;
        if !some || park || big <= target || room < 2 * LEAST {
            let b = self.block(at, sides, u, core, park, h);
            self.blocks.push(b);
            self.nodes.push(Node::Block(self.blocks.len() - 1));
            return self.nodes.len() - 1;
        }
        let first = (room * range(h, 4, 34, 67) / 100).div_euclid(4) * 4;
        let first = first.clamp(LEAST, (room - LEAST).div_euclid(4) * 4);
        // Across the longer way, mostly.
        let along_x = at.d > at.w;
        let lo = first + if along_x { at.z } else { at.x };
        let strip = if along_x {
            Rect { z: lo, d: w, ..at }
        } else {
            Rect { x: lo, w, ..at }
        };
        let (mid, ends) = if along_x {
            (lo + w / 2, [sides[2], sides[3]])
        } else {
            (lo + w / 2, [sides[0], sides[1]])
        };
        let to = ends.map(|s| self.height_at(s, mid) as f64);
        let len = if along_x { at.w } else { at.d };
        let ease = EASE.min(len / 2) as f64;
        let ground = |s: i64| {
            if along_x {
                level(site, at.x + s, mid)
            } else {
                level(site, mid, at.z + s)
            }
        };
        let off = [to[0] - ground(0), to[1] - ground(len)];
        self.streets.push(Street::new(along_x, strip, |s| {
            let near = |s: i64| 1.0 - smooth(s as f64 / ease);
            (ground(s) + off[0] * near(s) + off[1] * near(len - s)).floor() as i64
        }));
        let street = self.streets.len() - 1;
        let (mut a, mut b) = (at, at);
        let (mut sa, mut sb) = (sides, sides);
        if along_x {
            a.d = lo - at.z;
            b.z = lo + w;
            b.d = at.z + at.d - b.z;
            sa[1] = Side::Street(street);
            sb[0] = Side::Street(street);
        } else {
            a.w = lo - at.x;
            b.x = lo + w;
            b.w = at.x + at.w - b.x;
            sa[3] = Side::Street(street);
            sb[2] = Side::Street(street);
        }
        let parts = [self.grow(a, sa, rnd(h, 5)), self.grow(b, sb, rnd(h, 6))];
        self.nodes.push(Node::Cut {
            along_x,
            lo,
            w,
            street,
            parts,
        });
        self.nodes.len() - 1
    }

    fn block(&self, at: Rect, sides: Sides, u: f64, core: f64, park: bool, h: u64) -> Block {
        let site = self.site;
        let (cx, cz) = at.middle();
        let mut out = Block {
            at,
            used: Use::Wild,
            lots: Vec::new(),
            hash: h,
            top: i64::MIN,
            low: i64::MAX,
        };
        let (x1, z1) = (at.x + at.w, at.z + at.d);
        // (A street's width out, as they're by its streets too.)
        let gentle = [at.x - 20, cx, x1 + 20].into_iter().all(|x| {
            [at.z - 20, cz, z1 + 20]
                .into_iter()
                .all(|z| is_tame(site, x, z))
        });
        if u <= 0.0 || !gentle {
            return out;
        }
        if !dry(site, at) {
            if site.below {
                return out;
            }
            let bed = biome::land_height(site.seed, (cx * STUD) as f64, (cz * STUD) as f64) as i64;
            if bed < SEA_LEVEL - 2 * COURSE && !by_river(site, at) {
                out.used = Use::Harbour;
                (out.low, out.top) = (i64::MIN, SEA_LEVEL + 50 * COURSE);
            }
            return out;
        }
        // Heights at its corners and middle.
        let mut tops = [(at.x, at.z), (x1, at.z), (at.x, z1), (x1, z1), at.middle()]
            .map(|(x, z)| level(site, x, z) as i64);
        tops.sort_unstable();
        out.low = tops[0] - 4 * COURSE;
        out.top = tops[4] + 4 * COURSE;
        let level_enough = tops[4] - tops[0] <= 2 * COURSE;
        let coast = shore(site, at);
        let fields = u < 0.05 && chance(h, 10, ((0.05 - u) * 1400.0) as u64);
        if park || fields {
            let pond = (park && at.w.min(at.d) >= 64 && !site.below && chance(h, 11, 70))
                .then(|| pond(site, at, h))
                .flatten();
            out.used = if park { Use::Park(pond) } else { Use::Green };
            out.top += 12 * COURSE;
            return out;
        }
        if u > 0.05 && level_enough && at.w.max(at.d) <= 52 && chance(h, 12, 8) {
            out.used = Use::Square(round_course(tops[2]));
            out.top += 24 * COURSE;
            return out;
        }
        if u > 0.05 && at.w.max(at.d) <= 44 && chance(h, 13, 5) {
            out.used = Use::Park(None);
            out.top += 12 * COURSE;
            return out;
        }
        out.used = Use::Lots;
        let front = |k: usize, t: i64| round_course(self.height_at(sides[k], t));
        out.lots = lots::divide(site, at, u, core, coast, h, front);
        for l in &out.lots {
            out.top = out.top.max(l.top());
            out.low = out.low.min(l.y);
        }
        out
    }
}

pub fn round_course(h: i64) -> i64 {
    (h + COURSE / 2).div_euclid(COURSE) * COURSE
}

/// Whether there's land enough under `at` to build on, and no river.
fn dry(site: Site, at: Rect) -> bool {
    if site.below {
        return below::sound(site.seed, at, 120.0);
    }
    let land = |x: i64, z: i64| {
        biome::land_height(site.seed, (x * STUD) as f64, (z * STUD) as f64) - SEA_LEVEL as f64
    };
    let (cx, cz) = at.middle();
    let (x1, z1) = (at.x + at.w, at.z + at.d);
    let deep = -(10 * COURSE) as f64;
    if land(cx, cz) < 0.0
        || [(at.x, at.z), (x1, at.z), (at.x, z1), (x1, z1)]
            .into_iter()
            .any(|(x, z)| land(x, z) < deep)
    {
        return false;
    }
    !by_river(site, at)
}

fn by_river(site: Site, at: Rect) -> bool {
    const EVERY: i64 = 8;
    if site.below {
        return false;
    }
    (0..=at.d / EVERY).any(|j| {
        (0..=at.w / EVERY).any(|i| {
            let (x, z) = ((at.x + i * EVERY) * STUD, (at.z + j * EVERY) * STUD);
            rivers::at(site.seed, x as f64, z as f64).is_some_and(|r| r.off < r.width + 50.0)
        })
    })
}

/// Whether the sea (or a lake) is right by `at`.
fn shore(site: Site, at: Rect) -> bool {
    const OUT: i64 = 28;
    if site.below {
        return false;
    }
    let (cx, cz) = at.middle();
    [
        (at.x - OUT, cz),
        (at.x + at.w + OUT, cz),
        (cx, at.z - OUT),
        (cx, at.z + at.d + OUT),
    ]
    .into_iter()
    .any(|(x, z)| {
        biome::land_height(site.seed, (x * STUD) as f64, (z * STUD) as f64) < SEA_LEVEL as f64
    })
}

/// A park's pond, where the ground's near enough level: its middle, half
/// its size, and its water's level.
fn pond(site: Site, at: Rect, h: u64) -> Option<(i64, i64, i64, i64)> {
    let r = (at.w.min(at.d) / 5).min(range(h, 20, 9, 17));
    let (cx, cz) = at.middle();
    let (cx, cz) = (cx + range(h, 21, -6, 7), cz + range(h, 22, -6, 7));
    let round = [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)];
    let tops = round.map(|(i, j)| level(site, cx + i * r, cz + j * r) as i64);
    let (lo, hi) = (tops.iter().min()?, tops.iter().max()?);
    (hi - lo <= 3 * COURSE).then(|| (cx, cz, r, lo.div_euclid(PLATE) * PLATE - PLATE))
}
