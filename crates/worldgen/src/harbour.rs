//! What's built out over the sea (§10): jetties and piers on piles down to
//! the sea bed, the boats moored at them, cranes, and a lighthouse on a
//! pier's end. Cities have such docks along their shores (`city`), and
//! harbour towns theirs (`towns`).
//!
//! Ships and boats aren't part of the world's bricks: they're constructs,
//! afloat and tied up (`Berth`), which the server puts out when someone comes
//! near.
//!
//! A stretch of docks is laid out by itself, its front (z = 0) along the
//! shore, in studs, then turned to face the way it should.

use glam::{I64Vec3, IVec3};

use super::features::{self, Build, FILL, Piece, light_tower};
use super::kept::Kept;
use super::lighthouses::Pier;
use super::noise::{chance, pick, rnd};
use super::structures::column_top;
use super::{COURSE, PLATE, SEA_LEVEL, STUD, WorldGen, biome, roads, towns};
use brickstead_common::cable::{self, Cable, CableKind, Mooring};
use brickstead_common::colour;
use brickstead_common::lattice::UnitBox;
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{BrickKind, Colour, ShapeRegistry};
use brickstead_common::world::Brick;

/// How high a quay stands over the sea: on a sheltered shore, and by a
/// great ocean, whose waves run higher.
const QUAY: f64 = (4 * COURSE) as f64;
const HIGH: f64 = (10 * COURSE) as f64;
/// No pile's longer than this.
const DEEPEST: i64 = 60 * COURSE;
/// A jib crane's tower.
const CRANE: i64 = 16;

/// The lowest that ground's built up to by the sea at (x, z) (units).
pub fn quay(seed: u64, x: f64, z: f64) -> f64 {
    SEA_LEVEL as f64 + QUAY + (HIGH - QUAY) * biome::vastness(seed, x, z)
}

/// An area turned about: its corner in the world and its size as it is by
/// itself (studs), and which way its front faces (0 to low z, 1 to low x,
/// 2 to high z, 3 to high x).
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: i64,
    pub z: i64,
    pub w: i64,
    pub d: i64,
    pub turn: u8,
}

impl Frame {
    /// Where the stud at (x, z) in it is in the world.
    pub fn place(&self, x: i64, z: i64) -> (i64, i64) {
        let (i, j) = match self.turn {
            0 => (x, z),
            1 => (z, self.w - 1 - x),
            2 => (self.w - 1 - x, self.d - 1 - z),
            _ => (self.d - 1 - z, x),
        };
        (self.x + i, self.z + j)
    }

    /// Where the world's stud (x, z) is in it.
    pub(crate) fn find(&self, x: i64, z: i64) -> (i64, i64) {
        let (i, j) = (x - self.x, z - self.z);
        match self.turn {
            0 => (i, j),
            1 => (self.w - 1 - j, i),
            2 => (self.w - 1 - i, self.d - 1 - j),
            _ => (j, self.d - 1 - i),
        }
    }

    /// Turn what's been built by itself to where it is in the world.
    pub fn turn(&self, b: &mut Build) {
        let o = Orientation::yaw(self.turn);
        let all = o.apply_box(UnitBox::new(
            IVec3::ZERO,
            IVec3::new((self.w * STUD) as i32, 1, (self.d * STUD) as i32),
        ));
        let to = I64Vec3::new(self.x * STUD, 0, self.z * STUD) - all.min.as_i64vec3();
        for (p, shape, orient, _) in &mut b.out {
            let size = b.s.size(*shape, *orient);
            let (y, at) = (p.y, IVec3::new(p.x as i32, 0, p.z as i32));
            let turned = o.apply_box(UnitBox::new(at, at + size));
            *p = turned.min.as_i64vec3() + to;
            p.y = y;
            *orient = orient.then(o);
        }
    }
}

/// What docks are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trade {
    /// Little boats at wooden jetties.
    Fishing,
    /// Freighters at concrete piers, with cranes.
    Freight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Rowing,
    Sailing,
    Fishing,
    Freighter,
}

impl Kind {
    /// Width, length, and how many courses of water it needs.
    fn size(self) -> (i64, i64, i64) {
        match self {
            Kind::Rowing => (4, 8, 1),
            Kind::Sailing => (6, 12, 1),
            Kind::Fishing => (6, 16, 1),
            Kind::Freighter => (12, 40, 4),
        }
    }

    /// How many courses its sides are high: ropes are tied no higher.
    fn sides(self) -> i64 {
        if self == Kind::Freighter { 5 } else { 3 }
    }

    /// Where along it (of its length) ropes are tied, bow first.
    fn tied(self) -> &'static [f64] {
        if self == Kind::Freighter {
            &[0.0, 0.3, 0.7, 1.0]
        } else {
            &[0.0, 1.0]
        }
    }

    /// Where along it fenders are.
    fn fended(self) -> &'static [f64] {
        if self == Kind::Freighter {
            &[0.15, 0.4, 0.65, 0.9]
        } else {
            &[0.25, 0.75]
        }
    }
}

/// How far off a jetty's edge a boat lies: with room for the fenders.
const OFF: i64 = 2;

/// A part of a deck: its corner and size.
#[derive(Clone, Copy, Debug)]
struct Deck {
    x: i64,
    z: i64,
    w: i64,
    d: i64,
}

impl Deck {
    /// Where along it there are bollards, one at each edge.
    fn bollards(&self) -> impl Iterator<Item = i64> + use<> {
        (self.z + 5..self.z + self.d - 4).step_by(8)
    }
}

#[derive(Clone, Copy, Debug)]
struct Boat {
    x: i64,
    z: i64,
    kind: Kind,
    hash: u64,
}

/// Docks as they're laid out.
#[derive(Clone, Debug)]
pub struct Docks {
    at: Frame,
    /// The top of the decks.
    y: i64,
    trade: Trade,
    hash: u64,
    decks: Vec<Deck>,
    boats: Vec<Boat>,
    /// Cranes' corners, and whether the jib's out to high x.
    cranes: Vec<(i64, i64, bool)>,
    /// A lighthouse's corner.
    light: Option<(i64, i64)>,
}

/// A boat tied up at a jetty, or a jet in its hangar: a construct, not part
/// of the world's bricks.
#[derive(Clone, Debug)]
pub struct Berth {
    /// Which it is: the stud its corner's at, in the world.
    pub at: (i64, i64),
    /// Its bricks, where they float in a calm, or stand.
    pub bricks: Vec<Brick>,
    /// What's strung between those.
    pub cables: Vec<Cable>,
    /// Its ropes, from bollards (`a`) to studs of its own (`b`): none if it
    /// isn't tied to anything.
    pub ropes: Vec<Mooring>,
}

/// How far down (units) a boat's ropes let it go in a sheltered harbour,
/// and how much further by a great ocean, whose troughs are deeper.
const DIPS: f64 = 28.0;
const DIPS_FAR: f64 = 70.0;

/// A box of docks as seen from afar: its corners, its sides' colour and its
/// top's.
pub type Seen = (I64Vec3, I64Vec3, Colour, Colour);

impl Docks {
    /// Lay out docks in `at` with decks `y` high.
    pub fn plan(seed: u64, at: Frame, y: i64, trade: Trade, light: bool, hash: u64) -> Self {
        let mut out = Self {
            at,
            y,
            trade,
            hash,
            decks: Vec::new(),
            boats: Vec::new(),
            cranes: Vec::new(),
            light: None,
        };
        // The sea bed, before anything's built.
        let bed = |x: i64, z: i64| {
            let (x, z) = at.place(x, z);
            biome::natural_height(seed, (x * STUD) as f64, (z * STUD) as f64) as i64
        };
        // (No boats where the sea's frozen.)
        let frozen = [(0, 0), (at.w, 0), (0, at.d), (at.w, at.d)]
            .into_iter()
            .any(|(x, z)| {
                let (x, z) = at.place(x, z);
                biome::biome(seed, (x * STUD) as f64, (z * STUD) as f64).frozen()
            });
        if frozen {
            return out;
        }
        let freight = trade == Trade::Freight;
        let wide = if freight { 12 } else { 4 };
        let mut x = if freight { 2 } else { 8 };
        let mut n = 0;
        while x + wide + 2 <= at.w {
            n += 1;
            let h = rnd(hash, n);
            // As far out as the sea's neither too shallow (there may be
            // beach at first) nor too deep.
            let most = if freight {
                at.d - 4
            } else {
                (at.d - 4).min(20 + (rnd(h, 1) % 6) as i64 * 4)
            };
            let long = (0..most / 4)
                .take_while(|k| {
                    [x, x + wide - 1].into_iter().all(|x| {
                        [4 * k, 4 * k + 3].into_iter().all(|z| {
                            let b = bed(x, z);
                            b < y - 3 * PLATE && b > y - DEEPEST
                        })
                    })
                })
                .count() as i64
                * 4;
            let floats = |x: i64, z: i64, kind: Kind| {
                let (w, l, deep) = kind.size();
                x >= 0
                    && x + w <= at.w
                    && z + l <= at.d
                    && [x, x + w - 1].into_iter().all(|x| {
                        (0..=4).all(|k| bed(x, z + k * (l - 1) / 4) < SEA_LEVEL - deep * COURSE)
                    })
            };
            if long < 12 || bed(x + wide / 2, long - 2) > SEA_LEVEL - COURSE {
                x += 4;
                continue;
            }
            out.decks.push(Deck {
                x,
                z: 0,
                w: wide,
                d: long,
            });
            let mut end = long;
            if light && out.light.is_none() && long >= 20 && x >= 2 && x + 10 <= at.w {
                let head = x + wide / 2 - 4;
                let deck = Deck {
                    x: head,
                    z: long - 8,
                    w: 8,
                    d: 8,
                };
                if freight {
                    out.light = Some((head, long - 8));
                } else if [head, head + 7]
                    .into_iter()
                    .all(|x| bed(x, long - 8) < y - 3 * PLATE)
                {
                    out.decks.last_mut().expect("just put").d = long - 8;
                    out.decks.push(deck);
                    out.light = Some((head, long - 8));
                }
                end = long - 8;
            }
            if freight {
                // A ship along it, or fishing boats if there's no room, and
                // a crane to load it.
                let side = x + wide + OFF;
                let berth = |kind: Kind| {
                    let far = (at.d - kind.size().1).min(end + 4);
                    (2..=far).rev().step_by(2).find(|&z| floats(side, z, kind))
                };
                let mut there = false;
                for (k, kind) in [Kind::Freighter, Kind::Fishing].into_iter().enumerate() {
                    if let Some(z) = berth(kind)
                        && !there
                        && (k > 0 || long >= 28)
                    {
                        out.boats.push(Boat {
                            x: side,
                            z,
                            kind,
                            hash: h,
                        });
                        there = true;
                    }
                }
                if end >= 20 {
                    out.cranes.push((x + 7, end / 2 - 2, true));
                }
                x += wide + if there { 18 } else { 8 };
                continue;
            }
            // Boats either side, from the end in.
            let mut room = 0;
            for side in 0..2 {
                let mut z = end;
                for k in 0..4 {
                    let hb = rnd(h, 10 + side * 8 + k);
                    let kind = pick(
                        hb,
                        0,
                        &[Kind::Rowing, Kind::Sailing, Kind::Fishing, Kind::Fishing],
                    );
                    let (w, l, _) = kind.size();
                    z -= l + 2;
                    let bx = if side == 0 {
                        x - w - OFF
                    } else {
                        x + wide + OFF
                    };
                    if z < 1 {
                        break;
                    }
                    // (Clear of the last jetty's.)
                    let free = out.boats.iter().all(|b| {
                        let (bw, bl, _) = b.kind.size();
                        b.x + bw < bx || b.x > bx + w || b.z + bl < z || b.z > z + l
                    }) && out.decks.iter().all(|d| {
                        d.x + d.w <= bx || d.x >= bx + w || d.z + d.d <= z || d.z >= z + l
                    });
                    if free && chance(hb, 1, 75) && floats(bx, z, kind) {
                        out.boats.push(Boat {
                            x: bx,
                            z,
                            kind,
                            hash: hb,
                        });
                        room = room.max(if side == 1 { w + OFF } else { 0 });
                    }
                }
            }
            x += wide + room + 9;
        }
        out
    }

    #[cfg(test)]
    pub fn trade(&self) -> Trade {
        self.trade
    }

    /// How many piers and jetties there are.
    pub fn jetties(&self) -> usize {
        self.decks.iter().filter(|d| d.z == 0).count()
    }

    /// Whether there's nothing to them.
    pub fn is_empty(&self) -> bool {
        self.decks.is_empty()
    }

    /// Whether there's a deck over the stud (x, z), and how high.
    pub fn deck(&self, x: i64, z: i64) -> Option<(i64, Colour)> {
        let (x, z) = self.at.find(x, z);
        self.decks
            .iter()
            .any(|d| (d.x..d.x + d.w).contains(&x) && (d.z..d.z + d.d).contains(&z))
            .then(|| (self.y, self.planks()))
    }

    fn planks(&self) -> Colour {
        match self.trade {
            Trade::Fishing => colour::PLANKS,
            Trade::Freight => colour::LIGHT_GREY,
        }
    }

    /// The jetties' lamps: on the side away from the sea's end.
    fn posts(&self) -> impl Iterator<Item = (i64, i64)> {
        let lit = self.light;
        self.decks
            .iter()
            .filter(move |d| d.d >= 12 && Some((d.x, d.z)) != lit)
            .map(move |d| (d.x + 1, d.z + if d.w > 8 { 3 } else { d.d - 3 }))
    }

    /// Where its lamps are, but for a lighthouse's.
    pub fn lamps(&self, mut f: impl FnMut(I64Vec3)) {
        for (x, z) in self.posts() {
            let (x, z) = self.at.place(x, z);
            let at = I64Vec3::new(x * STUD, self.y + towns::LAMP_UP, z * STUD);
            f(at + I64Vec3::new(STUD, COURSE, STUD) / 2);
        }
    }

    /// The middle of its lighthouse's lamp, and how it's turned.
    pub fn lighthouse(&self) -> Option<(I64Vec3, u8)> {
        let (x, z) = self.light?;
        // It's between two studs.
        let (a, b) = (self.at.place(x + 3, z + 3), self.at.place(x + 4, z + 4));
        let up = features::light_tower_lamp(self.hash);
        let at = I64Vec3::new(a.0.max(b.0) * STUD, self.y + up, a.1.max(b.1) * STUD);
        Some((at, self.at.turn))
    }

    /// What of it is seen from afar over its decks.
    pub fn seen(&self, mut f: impl FnMut(Seen)) {
        let mut put = |(x, z): (i64, i64), (w, d): (i64, i64), y: (i64, i64), side, top| {
            let (a, b) = (self.at.place(x, z), self.at.place(x + w - 1, z + d - 1));
            f((
                I64Vec3::new(a.0.min(b.0) * STUD, y.0, a.1.min(b.1) * STUD),
                I64Vec3::new((a.0.max(b.0) + 1) * STUD, y.1, (a.1.max(b.1) + 1) * STUD),
                side,
                top,
            ));
        };
        let sea = SEA_LEVEL - COURSE;
        // (Only ships: the boats are too small to be missed.)
        for b in self.boats.iter().filter(|b| b.kind == Kind::Freighter) {
            let (w, l, _) = b.kind.size();
            let (dark, white) = (colour::DARK_GREY, colour::WHITE);
            put(
                (b.x, b.z),
                (w, l),
                (sea, sea + 3 * COURSE),
                b.colour(),
                dark,
            );
            for (j, stacks) in b.cargo().into_iter().enumerate() {
                let c = b.crate_colour(j, 0, stacks - 1);
                let top = sea + (1 + 2 * stacks) * COURSE;
                put((b.x + 2, b.z + 5 + 8 * j as i64), (8, 8), (sea, top), c, c);
            }
            put(
                (b.x + 1, b.z + 30),
                (10, 6),
                (sea, sea + 9 * COURSE),
                white,
                white,
            );
        }
        for &(x, z, _) in &self.cranes {
            let top = self.y + (CRANE + 4) * COURSE;
            put(
                (x, z),
                (4, 4),
                (self.y, top),
                colour::YELLOW,
                colour::YELLOW,
            );
        }
        if let Some((x, z)) = self.light {
            let top = self.y + features::light_tower_top(self.hash);
            put(
                (x + 1, z + 1),
                (6, 6),
                (self.y, top),
                colour::WHITE,
                colour::RED,
            );
        }
    }

    /// How high anything on it reaches, at most.
    pub fn top(&self) -> i64 {
        self.y + 30 * COURSE
    }

    /// Everything of it.
    pub fn build(&self, wg: &WorldGen) -> Vec<Piece> {
        let mut b = Build::new(&wg.structures);
        let under = self.y - 2 * PLATE;
        // A pile two studs across from the sea bed up to `top`.
        let pile = |b: &mut Build, x: i64, z: i64, top: i64, c: Colour| {
            // (Turned to the world later, with the rest.)
            let beds: Vec<i64> = (0..4)
                .map(|k| {
                    let (x, z) = self.at.place(x + k % 2, z + k / 2);
                    column_top(wg, x * STUD, z * STUD)
                })
                .collect();
            let bed = beds.iter().copied().max().expect("four");
            let at = (x * STUD, z * STUD);
            roads::column(b, "2x2", at.0, (bed, top), at.1, c);
            super::footing::fill_on(b, &beds, at, (2, 2), bed, c);
        };
        let freight = self.trade == Trade::Freight;
        let wood = if freight {
            colour::LIGHT_GREY
        } else {
            colour::PLANKS_DARK
        };
        for d in &self.decks {
            towns::deck(
                &mut b,
                d.x * STUD,
                under,
                d.z * STUD,
                d.w,
                d.d,
                self.planks(),
            );
            let mut z = 1;
            while z + 2 <= d.d {
                let across: &[i64] = if d.w > 4 { &[0, d.w - 2] } else { &[1] };
                for x in across {
                    pile(&mut b, d.x + x, d.z + z, under, wood);
                }
                z = if z + 10 > d.d && z + 3 < d.d {
                    d.d - 2
                } else {
                    z + 8
                };
            }
            if Some((d.x, d.z)) == self.light {
                continue;
            }
            // Bollards along the edges, and something left lying about.
            for z in d.bollards() {
                for x in [d.x, d.x + d.w - 1] {
                    let c = if freight { colour::BLACK } else { wood };
                    b.put("round_brick_1x1", x * STUD, self.y, z * STUD, 0, c);
                }
                let h = rnd(self.hash, (d.x * 512 + z) as u64);
                if !freight && chance(h, 0, 45) {
                    let (name, c) = pick(
                        h,
                        1,
                        &[
                            ("round_brick_2x2", colour::BROWN),
                            ("brick_2x2", colour::PLANKS_DARK),
                            ("round_plate_2x2", colour::DARK_GREEN),
                        ],
                    );
                    b.put(name, (d.x + 1) * STUD, self.y, z * STUD, 0, c);
                }
            }
            if d.w > 8 {
                // Containers waiting along the side with no crane.
                for z in (d.z + 8..d.z + d.d - 17).step_by(10) {
                    let h = rnd(self.hash, (d.x * 512 + z) as u64);
                    let c = pick(h, 2, CRATES);
                    if chance(h, 3, 60) {
                        for k in 0..2 {
                            let y = self.y + k * COURSE;
                            b.put("brick_4x8", (d.x + 1) * STUD, y, z * STUD, 0, c);
                        }
                    }
                }
            }
        }
        for (x, z) in self.posts() {
            towns::street_lamp(&mut b, x * STUD, self.y, z * STUD);
        }
        for &(x, z, out) in &self.cranes {
            crane(&mut b, (x, z), self.y, out);
        }
        if let Some((x, z)) = self.light {
            light_tower(&mut b, (x * STUD, self.y, z * STUD), self.hash);
        }
        // Fenders beside the boats afloat: posts that keep them from under
        // the deck, where the swell would catch them.
        for (x, z) in self.fenders() {
            let (px, pz) = self.at.place(x, z);
            let mut at = column_top(wg, px * STUD, pz * STUD);
            while at < self.y {
                let (name, up) = if (self.y - at) % COURSE == 0 {
                    ("round_brick_1x1", COURSE)
                } else {
                    ("round_plate_1x1", PLATE)
                };
                b.put(name, x * STUD, at, z * STUD, 0, colour::BROWN);
                at += up;
            }
        }
        self.at.turn(&mut b);
        b.out
    }

    /// The deck `boat` lies by, and the edge (its outermost stud) it's at.
    fn beside(&self, boat: &Boat) -> Option<(i64, &Deck)> {
        let (w, ..) = boat.kind.size();
        (self.decks.iter())
            .filter(|d| Some((d.x, d.z)) != self.light && d.bollards().next().is_some())
            .flat_map(|d| [(d.x, d), (d.x + d.w - 1, d)])
            .map(|(x, d)| ((boat.x - x).max(x - (boat.x + w - 1)), (x, d)))
            .filter(|&(off, _)| off > 0)
            .min_by_key(|&(off, _)| off)
            .map(|(_, at)| at)
    }

    /// Where the fenders are: some by each boat.
    fn fenders(&self) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for boat in &self.boats {
            let Some((x, d)) = self.beside(boat) else {
                continue;
            };
            let x = x + (boat.x - x).signum();
            let (_, l, _) = boat.kind.size();
            for part in boat.kind.fended() {
                let z = boat.z + ((l - 1) as f64 * part).round() as i64;
                // (Not where a rope comes down.)
                let z = z + d.bollards().any(|b| b == z) as i64;
                if z < d.z + d.d {
                    out.push((x, z));
                }
            }
        }
        out
    }

    /// The boats afloat at its jetties, tied to their bollards.
    pub fn berths(&self, wg: &WorldGen, reg: &ShapeRegistry) -> Vec<Berth> {
        (self.boats.iter())
            .filter_map(|b| self.berth(wg, reg, b))
            .collect()
    }

    fn berth(&self, wg: &WorldGen, reg: &ShapeRegistry, boat: &Boat) -> Option<Berth> {
        let mut b = Build::new(&wg.structures);
        boat.build(&mut b);
        let own = b.out.len();
        // The bollards nearest where it's tied, on the edge it's at.
        let (w, l, _) = boat.kind.size();
        let (x, d) = self.beside(boat)?;
        for part in boat.kind.tied() {
            let by = boat.z + ((l - 1) as f64 * part) as i64;
            let z = d.bollards().min_by_key(|z| (z - by).abs())?;
            let at = (x * STUD, self.y, z * STUD);
            b.put("round_brick_1x1", at.0, at.1, at.2, 0, colour::BLACK);
        }
        self.at.turn(&mut b);
        let bricks: Vec<Brick> = (b.out.iter())
            .map(|&(pos, shape, orient, colour)| Brick {
                kind: BrickKind { shape, colour },
                pos,
                orient,
                flags: Default::default(),
                state: 0,
            })
            .collect();
        let (hull, bollards) = bricks.split_at(own);
        // Down to where it floats, to the plate.
        let low = hull.iter().map(|b| b.pos.y).min()?;
        let down = low + (draught(reg, hull) / PLATE as f64).round() as i64 * PLATE - SEA_LEVEL;
        let hull: Vec<Brick> = (hull.iter())
            .map(|b| Brick {
                pos: b.pos - I64Vec3::Y * down,
                ..*b
            })
            .collect();
        // Each tied to a stud near there, low enough to be on its
        // side, not its roof, with nothing on it.
        let top = low - down + boat.kind.sides() * COURSE;
        let boxes: Vec<_> = (hull.iter())
            .filter_map(|b| Some((b, reg.get(b.kind.shape)?)))
            .flat_map(|(b, s)| s.placed_boxes(b.orient).map(|x| x.to_world(b.pos)))
            .collect();
        let studs: Vec<_> = (hull.iter())
            .filter_map(|b| cable::exits_of(reg, b, CableKind::Rope))
            .flatten()
            .filter(|&(p, d)| {
                p.y <= top
                    && d.vec() == IVec3::Y
                    && !(boxes.iter()).any(|b| b.min.cmple(p).all() && b.max.cmpgt(p).all())
            })
            .collect();
        let (x, z) = (boat.x * STUD + w * STUD / 2, boat.z * STUD + l * STUD / 2);
        let vast = biome::vastness(wg.seed, x as f64, z as f64);
        let middle = |pick: fn(I64Vec3) -> i64| {
            let all = studs.iter().map(|s| pick(s.0));
            (all.clone().min().unwrap_or(0) + all.max().unwrap_or(0)) / 2
        };
        let middle = I64Vec3::new(middle(|p| p.x), 0, middle(|p| p.z));
        let along_x = self.at.turn % 2 == 1;
        let along = |p: I64Vec3| (p - middle).dot(if along_x { I64Vec3::X } else { I64Vec3::Z });
        let sign = if self.at.turn < 2 { 1.0 } else { -1.0 };
        let ropes = (bollards.iter().zip(boat.kind.tied()))
            .filter_map(|(bollard, part)| {
                // (Bow and stern anywhere in that quarter of it.)
                let from = sign * (part - 0.5) * (l * STUD) as f64;
                let by = |p: I64Vec3| match part {
                    0.0 | 1.0 => along(p) as f64 * from.signum() >= (l * STUD / 4) as f64,
                    _ => (along(p) as f64 - from).abs() <= (2 * STUD) as f64,
                };
                let a = *cable::exits_of(reg, bollard, CableKind::Rope)?.first()?;
                let b = (studs.iter())
                    .filter(|s| by(s.0))
                    .min_by_key(|s| (s.0 - a.0).length_squared())?;
                let dips = DIPS + DIPS_FAR * vast;
                Some(Mooring {
                    rope: Cable::new(a, *b, CableKind::Rope, colour::TAN),
                    length: (a.0.as_dvec3() - b.0.as_dvec3() + dips * glam::DVec3::Y).length()
                        as f32,
                })
            })
            .collect();
        Some(Berth {
            at: self.at.place(boat.x, boat.z),
            bricks: hull,
            cables: Vec::new(),
            ropes,
        })
    }
}

/// How deep (units) `bricks` sit in the water, upright: half their volume
/// is under it at rest (`FLOAT_DEPTH` in the server's physics).
fn draught(reg: &ShapeRegistry, bricks: &[Brick]) -> f64 {
    let boxes: Vec<_> = (bricks.iter())
        .filter_map(|b| Some((b, reg.get(b.kind.shape)?)))
        .flat_map(|(b, s)| s.placed_boxes(b.orient).map(|x| x.to_world(b.pos)))
        .collect();
    let under = |y: i64| -> i64 {
        (boxes.iter())
            .map(|b| {
                let size = b.max - b.min;
                size.x * size.z * (y - b.min.y).clamp(0, size.y)
            })
            .sum()
    };
    let low = boxes.iter().map(|b| b.min.y).min().unwrap_or(0);
    let all = under(i64::MAX / 2);
    let mut y = low;
    while 2 * under(y) < all {
        y += 1;
    }
    (y - low) as f64
}

const CRATES: &[Colour] = &[
    colour::RED,
    colour::BLUE,
    colour::ORANGE,
    colour::TEAL,
    colour::YELLOW,
    colour::DARK_GREEN,
];

/// A harbour crane: a tower four studs across, a cabin, and a jib out over
/// the ship with a weight behind.
fn crane(b: &mut Build, (x, z): (i64, i64), y: i64, out: bool) {
    let c = colour::YELLOW;
    let mut put = |name: &str, i: i64, up: i64, j: i64, yaw: u8, c: Colour| {
        b.put(name, (x + i) * STUD, y + up, (z + j) * STUD, yaw, c);
    };
    for k in 0..CRANE {
        // (Every other course turned, so they hold together.)
        for j in 0..2 {
            let band = if k % 4 == 3 { colour::DARK_GREY } else { c };
            if k % 2 == 0 {
                put("brick_2x4", 2 * j, k * COURSE, 0, 0, band);
            } else {
                put("brick_2x4", 0, k * COURSE, 2 * j, 1, band);
            }
        }
    }
    let up = CRANE * COURSE;
    put("brick_4x4", 0, up, 0, 0, colour::BLUE_GLASS);
    // Which way along x it goes.
    let at = |i: i64, long: i64| if out { i } else { 4 - i - long };
    let jib = up + COURSE;
    put("brick_2x8", at(-4, 8), jib, 1, 1, c);
    put("brick_2x8", at(4, 8), jib, 1, 1, c);
    put("brick_2x8", at(0, 8), jib + COURSE, 1, 1, c);
    put("brick_2x4", at(8, 4), jib + COURSE, 1, 1, c);
    put("brick_2x4", at(-4, 4), jib + COURSE, 1, 1, colour::BLACK);
    for k in 1..6 {
        let name = if k < 5 {
            "round_brick_1x1"
        } else {
            "brick_1x1"
        };
        put(name, at(10, 1), jib - k * COURSE, 1, 0, colour::BLACK);
    }
}

impl Boat {
    fn colour(&self) -> Colour {
        let list: &[Colour] = match self.kind {
            Kind::Freighter => &[colour::DARK_RED, colour::DARK_BLUE, colour::BLACK],
            _ => &[
                colour::RED,
                colour::BLUE,
                colour::DARK_GREEN,
                colour::WHITE,
                colour::TEAL,
                colour::BROWN,
            ],
        };
        pick(self.hash, 2, list)
    }

    /// How many containers high each row of a freighter's cargo is, the bow's
    /// first. (High there, for the bridge at its stern to weigh against, and
    /// never so high that it tips.)
    fn cargo(&self) -> [i64; 3] {
        pick(self.hash, 5, &[[2, 1, 1], [2, 2, 1], [2, 1, 2]])
    }

    fn crate_colour(&self, row: usize, side: i64, up: i64) -> Colour {
        let h = rnd(self.hash, (20 + row as i64 * 2 + side) as u64);
        pick(h, 1 + up as u64, CRATES)
    }

    fn build(&self, b: &mut Build) {
        if self.kind == Kind::Freighter {
            return self.freighter(b);
        }
        let (_, _, deep) = self.kind.size();
        let y = SEA_LEVEL - deep * COURSE;
        let c = self.colour();
        let put = |b: &mut Build, (x, k, z): (i64, i64, i64), size: (i64, i64), plate, c| {
            let (x, z) = ((self.x + x) * STUD, (self.z + z) * STUD);
            b.fill((x, y + k * COURSE, z), (size.0, size.1), plate, c);
        };
        let floor = |b: &mut Build, at, size| put(b, at, size, true, colour::PLANKS_DARK);
        let mut fill = |at, size, c: Colour| put(&mut *b, at, size, false, c);
        match self.kind {
            // (Each floats with half of its bricks' volume under water, so
            // it's broad and heavy low down, and its floor's a plate up:
            // the sea is drawn through whatever's below its surface.)
            Kind::Rowing => {
                fill((0, 0, 1), (4, 6), c);
                // Bow and stern, held by the sides over them.
                fill((1, 0, 0), (2, 1), c);
                fill((1, 0, 7), (2, 1), c);
                fill((1, 1, 0), (2, 2), c);
                fill((1, 1, 6), (2, 2), c);
                fill((0, 1, 1), (1, 6), c);
                fill((3, 1, 1), (1, 6), c);
                fill((1, 1, 4), (2, 1), colour::PLANKS);
                floor(b, (1, 1, 2), (2, 2));
                floor(b, (1, 1, 5), (2, 1));
            }
            Kind::Sailing => {
                // (Its seams are under the sides' long bricks, not theirs.)
                fill((0, 0, 2), (6, 3), c);
                fill((0, 0, 5), (6, 6), c);
                fill((1, 0, 0), (4, 2), c);
                fill((1, 0, 11), (4, 1), c);
                let wood = colour::PLANKS;
                fill((2, 1, 0), (2, 1), wood);
                fill((1, 1, 1), (4, 2), wood);
                fill((1, 1, 10), (4, 2), wood);
                fill((0, 1, 2), (1, 9), wood);
                fill((5, 1, 2), (1, 9), wood);
                // The mast and the sail behind it, narrower the higher.
                let sail = pick(self.hash, 4, &[colour::WHITE, colour::CREAM, colour::RED]);
                fill((2, 1, 3), (1, 7), colour::PLANKS_DARK);
                for k in 2..8 {
                    fill((2, k, 3), (1, 1 + (8 - k)), sail);
                }
                floor(b, (1, 1, 3), (1, 7));
                floor(b, (3, 1, 3), (2, 7));
            }
            Kind::Fishing => {
                fill((1, 0, 1), (4, 1), colour::DARK_RED);
                fill((0, 0, 2), (6, 13), colour::DARK_RED);
                fill((0, 1, 2), (6, 14), c);
                fill((2, 1, 0), (2, 2), c);
                // The sides, the bow's on both of it and the hull.
                fill((2, 2, 1), (2, 2), colour::WHITE);
                fill((0, 2, 2), (2, 1), colour::WHITE);
                fill((4, 2, 2), (2, 1), colour::WHITE);
                fill((0, 2, 3), (1, 13), colour::WHITE);
                fill((5, 2, 3), (1, 13), colour::WHITE);
                fill((1, 2, 15), (4, 1), colour::WHITE);
                // The wheelhouse, and the mast before it.
                for (k, c) in [colour::WHITE, colour::GLASS, colour::WHITE]
                    .into_iter()
                    .enumerate()
                {
                    let k = 2 + k as i64;
                    fill((1, k, 8), (4, 1), c);
                    fill((1, k, 11), (4, 1), c);
                    fill((1, k, 9), (1, 2), c);
                    fill((4, k, 9), (1, 2), c);
                }
                let (x, z) = (self.x * STUD, self.z * STUD);
                let roof = (x + STUD, y + 5 * COURSE, z + 8 * STUD);
                b.fill((roof.0, roof.1, roof.2), (4, 4), true, colour::DARK_BLUE);
                for k in 2..6 {
                    let at = (x + 2 * STUD, y + k * COURSE, z + 5 * STUD);
                    b.put("round_brick_2x2", at.0, at.1, at.2, 0, colour::PLANKS);
                }
                let at = (x + 2 * STUD, y + 6 * COURSE, z + 5 * STUD);
                b.put("cone_2x2", at.0, at.1, at.2, 0, colour::RED);
                floor(b, (1, 2, 3), (4, 2));
                floor(b, (1, 2, 5), (1, 2));
                floor(b, (4, 2, 5), (1, 2));
                floor(b, (1, 2, 7), (4, 1));
                floor(b, (2, 2, 9), (2, 2));
                floor(b, (1, 2, 12), (4, 3));
            }
            Kind::Freighter => unreachable!("built by itself"),
        }
    }

    /// A cargo ship. It floats with half of its bricks' volume under water:
    /// what's under is solid, and what's over it is an open hold with thin
    /// sides, containers in it, and the bridge.
    fn freighter(&self, b: &mut Build) {
        let (w, l, deep) = self.kind.size();
        let y = SEA_LEVEL - deep * COURSE;
        let c = self.colour();
        // Its outline, `inset` studs in: narrower towards the bow.
        let hull = |inset: i64| -> Vec<bool> {
            let within = |x: i64, z: i64| {
                let narrow = (4 - 2 * z).max(0);
                (narrow..w - narrow).contains(&x) && (0..l - 1).contains(&z)
            };
            (0..w * l)
                .map(|i| {
                    let (x, z) = (i % w, i / w);
                    [(0, 0), (inset, 0), (-inset, 0), (0, inset), (0, -inset)]
                        .iter()
                        .all(|(i, j)| within(x + i, z + j))
                })
                .collect()
        };
        // A course of the cells `open`, those before `cut` by themselves, so
        // that its seams aren't over those below.
        let mut lay = |up: i64, open: &[bool], cut: i64, kind: &str, c: Colour| {
            for before in [true, false] {
                let mut open: Vec<bool> = (open.iter().enumerate())
                    .map(|(i, open)| *open && (i as i64 / w < cut) == before)
                    .collect();
                let at = (self.x * STUD, y + up, self.z * STUD);
                b.cover(at, (w, l), &mut open, (kind, FILL), c);
            }
        };
        let (whole, inside) = (hull(0), hull(1));
        let sides: Vec<bool> = (whole.iter().zip(&inside)).map(|(a, b)| *a && !b).collect();
        lay(0, &inside, 0, "brick", colour::DARK_RED);
        lay(COURSE, &whole, 5, "brick", colour::DARK_RED);
        lay(2 * COURSE, &whole, 3, "brick", c);
        lay(3 * COURSE, &sides, 5, "brick", c);
        // (The bow's end is held by what's over it.)
        let rail: Vec<bool> = (sides.iter().enumerate())
            .map(|(i, side)| *side && i as i64 / w > 1)
            .collect();
        lay(4 * COURSE, &rail, 3, "brick", c);
        // The hold's floor, a plate up: the sea is drawn through whatever's
        // below its surface.
        lay(3 * COURSE, &inside, 0, "plate", colour::DARK_GREY);
        let bow = ((self.x + 2) * STUD, y + 4 * COURSE, self.z * STUD);
        b.fill(bow, (8, 2), false, c);
        let floor = y + 3 * COURSE + PLATE;
        let at =
            |x: i64, k: i64, z: i64| ((self.x + x) * STUD, floor + k * COURSE, (self.z + z) * STUD);
        for (row, stacks) in self.cargo().into_iter().enumerate() {
            for side in 0..2 {
                for k in 0..2 * stacks {
                    let c = self.crate_colour(row, side, k / 2);
                    b.fill(at(2 + 4 * side, k, 5 + 8 * row as i64), (4, 8), false, c);
                }
            }
        }
        for k in 0..7 {
            let c = if k == 5 {
                colour::BLUE_GLASS
            } else {
                colour::WHITE
            };
            b.ring(at(1, k, 30), (10, 6), 1, 0, c);
        }
        b.fill(at(1, 7, 30), (10, 6), false, colour::WHITE);
        for k in 8..11 {
            let c = if k == 9 { colour::WHITE } else { c };
            let (x, y, z) = at(5, k, 32);
            b.put("round_brick_2x2", x, y, z, 0, c);
        }
    }
}

/// Docks as they're laid out, once each: by their corner.
pub(super) static KEPT: Kept<Option<std::sync::Arc<Pier>>> = Kept::new(512);

#[cfg(test)]
mod tests;
