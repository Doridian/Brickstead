//! Railways between bigger cities (§10): a single track of the same pieces
//! players lay (`common/src/rail.rs`), which a train can ride from end to
//! end, with a station at either.
//!
//! `network` says which cities are joined, `route` finds a way across the
//! land from the edge of one to the edge of the other, along the grid with
//! wide bends, and `profile` how high each piece of track lies: on the
//! ground, in a cutting or on a bank, on a bridge over water, valleys and
//! roads, or in a tunnel (`tunnels`, the same as roads have). If there's no
//! way that a train could ride, there's no railway. `lay` and `station` are
//! what's built.
//!
//! Railways come after the roads, which know nothing of them. They're
//! planned from the seed alone in whole numbers, so every section has the
//! same one.

use std::sync::Arc;

use brickstead_common::colour;
use brickstead_common::rail::Rail;
use brickstead_common::shape::{Colour, ShapeRegistry};
use glam::I64Vec3;

use super::features::{Build, Piece};
use super::harbour::Berth;
use super::kept::{Kept, Latest};
use super::roads::BANK;
use super::tunnels::Tunnel;
use super::underground::Hollow;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen};

mod lay;
mod network;
mod profile;
mod route;
mod station;
#[cfg(test)]
mod tests;

pub use lay::{for_each, seen};
#[cfg(test)]
pub use network::sample;
use network::{lines_in, near};
use station::Station;

/// How long a straight piece of track or a ramp is, a short one, how far a
/// wide bend's ends are from its corner each way, and how wide the bed is.
const LONG: i64 = brickstead_common::rail::LONG as i64;
const SHORT: i64 = brickstead_common::rail::SHORT as i64;
const WIDE: i64 = brickstead_common::rail::WIDE as i64;
const MID: i64 = brickstead_common::rail::MID as i64;
/// Half the width of the ballast under it: a stud more each side.
const HALF: i64 = MID + STUD;
/// What's under the track on a bridge: a layer of plates and a course of
/// bricks.
const DECK: i64 = PLATE + COURSE;
/// A bridge's deck keeps so far off the land under it.
const OFF: i64 = 2 * COURSE;

type Range = (i64, i64);

/// The way of `dir`: 0 to +x, 1 to +z, 2 to -x, 3 to -z. The next is to the
/// right of it.
fn step(dir: u8) -> (i64, i64) {
    [(1, 0), (0, 1), (-1, 0), (0, -1)][dir as usize % 4]
}

fn right(dir: u8) -> u8 {
    (dir + 1) % 4
}

fn left(dir: u8) -> u8 {
    (dir + 3) % 4
}

/// A rectangle of the land, along x and z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: Range,
    z: Range,
}

impl Rect {
    /// What's from `along.0` to `along.1` from `at` the way of `dir`, and
    /// from `across.0` to `across.1` to the right of that.
    fn of(at: (i64, i64), dir: u8, along: Range, across: Range) -> Self {
        let (u, v) = (step(dir), step(right(dir)));
        let put = |t: i64, a: i64| (at.0 + u.0 * t + v.0 * a, at.1 + u.1 * t + v.1 * a);
        let (p, q) = (put(along.0, across.0), put(along.1, across.1));
        Self {
            x: (p.0.min(q.0), p.0.max(q.0)),
            z: (p.1.min(q.1), p.1.max(q.1)),
        }
    }

    fn grown(self, by: i64) -> Self {
        Self {
            x: (self.x.0 - by, self.x.1 + by),
            z: (self.z.0 - by, self.z.1 + by),
        }
    }

    fn meets(&self, o: &Rect) -> bool {
        self.x.0 < o.x.1 && self.x.1 > o.x.0 && self.z.0 < o.z.1 && self.z.1 > o.z.0
    }

    fn with(self, o: Rect) -> Self {
        Self {
            x: (self.x.0.min(o.x.0), self.x.1.max(o.x.1)),
            z: (self.z.0.min(o.z.0), self.z.1.max(o.z.1)),
        }
    }

    /// How far (x, z) is from it, along the axis it's further along: 0 in it.
    fn out(&self, x: i64, z: i64) -> i64 {
        let dx = (self.x.0 - x).max(x + 1 - self.x.1);
        let dz = (self.z.0 - z).max(z + 1 - self.z.1);
        dx.max(dz).max(0)
    }
}

/// What a piece of track lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Ground,
    /// A bridge, with a pier under the middle of the piece or not.
    Bridge {
        pier: bool,
    },
    Tunnel,
}

/// A piece of track.
#[derive(Clone, Copy, Debug)]
struct Part {
    rail: Rail,
    /// Where the way along it begins in its own frame, and the way it goes
    /// there (its own z axis): a bend to the right, or a way down, is a piece
    /// gone along from its end.
    at: (i64, i64),
    dir: u8,
    /// Its bottom.
    y: i64,
    on: On,
}

impl Part {
    fn long(&self) -> i64 {
        match self.rail {
            Rail::Short => SHORT,
            Rail::Wide => WIDE + MID,
            _ => LONG,
        }
    }

    /// The bed's own rectangle.
    fn bed(&self) -> Rect {
        let across = match self.rail {
            // (Bends go to the left.)
            Rail::Wide => (-WIDE, MID),
            _ => (-MID, MID),
        };
        Rect::of(self.at, self.dir, (0, self.long()), across)
    }

    /// All the ground it takes.
    fn ground(&self) -> Rect {
        match self.rail {
            Rail::Wide => Rect::of(self.at, self.dir, (0, WIDE + HALF), (-WIDE, HALF)),
            _ => Rect::of(self.at, self.dir, (0, self.long()), (-HALF, HALF)),
        }
    }

    /// How far up the foot of its bed is over its bottom, `k` studs along it:
    /// as the piece itself has it, which is in steps of a plate.
    fn foot(&self, k: i64) -> i64 {
        let up = match self.rail {
            Rail::Foot => (3 * k * k + 16).div_euclid(32),
            Rail::Ramp => 3 * k,
            Rail::Head => (96 * k - 3 * k * k + 16).div_euclid(32),
            _ => 0,
        };
        up.max(0).div_euclid(PLATE) * PLATE
    }

    /// How many studs along it (x, z) is.
    fn along(&self, x: i64, z: i64) -> i64 {
        let u = step(self.dir);
        let t = (x - self.at.0) * u.0 + (z - self.at.1) * u.1;
        // (Going down an axis, a stud's high side is its first.)
        let t = if u.0 + u.1 < 0 { t - 1 } else { t };
        t.clamp(0, self.long() - 1).div_euclid(STUD)
    }

    /// Whether the ballast is at (x, z), in a stud whose corner is a
    /// multiple of studs from its own. On a bend's bridge it's only where the
    /// track holds it.
    fn paved(&self, x: i64, z: i64) -> bool {
        if self.ground().out(x, z) > 0 {
            return false;
        }
        if self.rail != Rail::Wide {
            return true;
        }
        // From the middle of its turn to the middle of the stud there.
        let c = Rect::of(self.at, self.dir, (0, 0), (-WIDE, -WIDE));
        let mid = |v: i64, c: i64| (v - c).div_euclid(STUD) * STUD + STUD / 2;
        let (dx, dz) = (mid(x, c.x.0), mid(z, c.z.0));
        let r2 = dx * dx + dz * dz;
        let half = if self.on == On::Ground { HALF } else { MID };
        ((WIDE - half).pow(2)..=(WIDE + half).pow(2)).contains(&r2)
    }

    /// How high the land is at (x, z) in its ground, or by it.
    fn land(&self, x: i64, z: i64) -> i64 {
        self.y + self.foot(self.along(x, z)) - PLATE
    }

    /// The top of anything built of it.
    fn top(&self) -> i64 {
        self.y + 5 * COURSE
    }
}

/// A railway from one city to another.
pub struct Line {
    parts: Vec<Part>,
    tunnels: Vec<Tunnel>,
    stations: [Station; 2],
    bounds: Rect,
}

impl Line {
    /// The tunnel (x, z) is over or in, if any.
    fn tunnel(&self, x: i64, z: i64) -> Option<&Tunnel> {
        self.tunnels.iter().find(|t| {
            let (t0, p) = if t.along_x { (x, z) } else { (z, x) };
            (t.t0..t.t1).contains(&t0) && (t.at - HALF..t.at + HALF).contains(&p)
        })
    }
}

/// What a railway does to the land somewhere.
#[derive(Clone, Copy, Debug)]
enum Bed {
    Track(Part),
    /// A station's ground.
    Level(Rect, i64),
    /// Over a tunnel, which goes along x or not, the land is its own.
    Under(Rect, bool),
}

impl Bed {
    fn rect(&self) -> Rect {
        match self {
            Bed::Track(p) => p.ground(),
            Bed::Level(r, _) | Bed::Under(r, _) => *r,
        }
    }

    /// How far off it (x, z) is. Over a tunnel that's from one end of it to
    /// the other: before those the land is the track's that leads in.
    fn out(&self, x: i64, z: i64) -> i64 {
        let past = match self {
            Bed::Under(r, true) => !(r.x.0..r.x.1).contains(&x),
            Bed::Under(r, false) => !(r.z.0..r.z.1).contains(&z),
            _ => false,
        };
        if past { BANK } else { self.rect().out(x, z) }
    }
}

/// The bed nearest (x, z), and how far off it is, if its banks reach there.
fn nearest(seed: u64, x: i64, z: i64) -> Option<(i64, Bed)> {
    let beds = near(seed, x, z);
    if beds.is_empty() {
        return None;
    }
    (beds.iter())
        .map(|b| (b.out(x, z), *b))
        .filter(|b| b.0 < BANK)
        .min_by_key(|b| b.0)
}

/// The land's height at (x, z), given its height with roads: a railway's own
/// on it, eased back to the land's over its banks.
pub fn adjust(seed: u64, x: i64, z: i64, land: i64) -> i64 {
    let Some((out, bed)) = nearest(seed, x, z) else {
        return land;
    };
    let h = match bed {
        Bed::Under(..) => return land,
        Bed::Level(_, h) => h,
        // Under a bridge the land stays, cut away if it comes up to it.
        Bed::Track(p) if p.on != On::Ground && p.on != On::Tunnel => {
            land.min(p.land(x, z) - DECK - OFF)
        }
        Bed::Track(p) => p.land(x, z),
    };
    if out <= 0 {
        return h;
    }
    let k = out as f64 / BANK as f64;
    let k = k * k * (3.0 - 2.0 * k);
    (h as f64 + (land - h) as f64 * k).floor() as i64
}

/// Whether a railway's own ground is at (x, z) or right by it, which no river
/// runs through. (Under its bridges they may.)
pub fn dams(seed: u64, x: i64, z: i64) -> bool {
    nearest(seed, x, z).is_some_and(|(out, bed)| {
        let bridge = matches!(bed, Bed::Track(p) if matches!(p.on, On::Bridge { .. }));
        out < 4 * STUD && !bridge && !matches!(bed, Bed::Under(..))
    })
}

/// What a railway covers the ground of the stud column with its corner at
/// (x, z) with: its colour. (Under its bridges that's the land's own.)
pub fn paving(seed: u64, x: i64, z: i64) -> Option<Colour> {
    let (x, z) = (x + STUD / 2, z + STUD / 2);
    let (out, bed) = nearest(seed, x, z)?;
    match bed {
        Bed::Track(p) if out == 0 && !matches!(p.on, On::Bridge { .. }) && p.paved(x, z) => {
            Some(BALLAST)
        }
        _ => None,
    }
}

/// What the track lies in.
const BALLAST: Colour = colour::DARK_GREY;

/// Whether a railway (with a little room either side) crosses an area.
pub fn covers(seed: u64, x: Range, z: Range) -> bool {
    let area = Rect { x, z }.grown(4 * STUD);
    lines_in(seed, area).iter().any(|l| {
        let line = l.as_ref().as_ref().expect("only lines");
        line.stations.iter().any(|s| s.ground().meets(&area))
            || line.tunnels.iter().any(|t| t.bars(x, z))
            || line.parts.iter().any(|p| {
                let along = if step(p.dir).0 != 0 { area.x } else { area.z };
                p.ground().meets(&area)
                    && !(p.on == On::Tunnel && line.tunnels.iter().any(|t| t.buries(along)))
            })
    })
}

/// The top (units) of the highest thing a railway builds in an area, if it
/// may stand far over the land.
pub fn top_in(seed: u64, x: Range, z: Range) -> Option<i64> {
    let area = Rect { x, z };
    let mut top = None;
    for l in lines_in(seed, area) {
        let line = l.as_ref().as_ref().expect("only lines");
        let track = (line.parts.iter())
            .filter(|p| p.on != On::Tunnel && p.ground().meets(&area))
            .map(Part::top);
        let built = (line.stations.iter())
            .filter(|s| s.ground().meets(&area))
            .map(Station::top);
        top = top.max(track.chain(built).max());
    }
    top
}

/// The hollows of the tunnels that reach into an area.
pub(super) fn hollows(seed: u64, x: Range, z: Range) -> Vec<Hollow> {
    let mut out = Vec::new();
    for l in lines_in(seed, Rect { x, z }) {
        for t in &l.as_ref().as_ref().expect("only lines").tunnels {
            t.hollows(x, z, |h| out.push(h));
        }
    }
    out
}

/// Boxes round the tunnels in an area, which caves keep out of.
pub(super) fn bored(seed: u64, x: Range, z: Range) -> Vec<Hollow> {
    let mut out = Vec::new();
    for l in lines_in(seed, Rect { x, z }) {
        for t in &l.as_ref().as_ref().expect("only lines").tunnels {
            out.extend(t.shells().filter(|h| h.overlaps(x, z)));
        }
    }
    out
}

/// The lamps in an area: at stations, and on the fronts of tunnels.
pub fn lights_in(seed: u64, x: Range, z: Range, mut f: impl FnMut(I64Vec3)) {
    let mut lamp = |at: I64Vec3| {
        if (x.0..x.1).contains(&at.x) && (z.0..z.1).contains(&at.z) {
            f(at);
        }
    };
    for l in lines_in(seed, Rect { x, z }) {
        let line = l.as_ref().as_ref().expect("only lines");
        line.stations.iter().for_each(|s| s.lights(&mut lamp));
        line.tunnels.iter().for_each(|t| t.lights(&mut lamp));
    }
}

/// The minecarts waiting at stations in an area.
pub fn berths(seed: u64, reg: &ShapeRegistry, x: Range, z: Range) -> Vec<Berth> {
    let lines = lines_in(seed, Rect { x, z });
    (lines.iter())
        .flat_map(|l| &l.as_ref().as_ref().expect("only lines").stations)
        .filter(|s| s.ground().meets(&Rect { x, z }))
        .filter_map(|s| s.cart(reg))
        .collect()
}
