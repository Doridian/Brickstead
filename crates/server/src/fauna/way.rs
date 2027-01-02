//! Getting about: the map animals go by, feeling their way round what's in
//! front of them, and, when that isn't enough, looking for a way.
//!
//! Feeling the way (`steer`) looks a stride or two ahead in up to nine
//! directions, which is a few dozen looks at the map. Looking for a way
//! (`Finder`) is one search at a time for all of them, `NODES` steps of it
//! a tick, whatever's asked for: that's the most it can cost.

use std::collections::BinaryHeap;

use brickstead_common::fauna::Traits;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::{Slab, slab};
use brickstead_common::quick;
use glam::{DVec3, I64Vec3, IVec2, IVec3};

use crate::ground::{NONE, Tile};

const STUD: f64 = 10.0;

/// One stud of the land, in world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub ground: f64,
    /// What's over it (far off, if nothing).
    pub roof: f64,
    /// The top of whatever's highest there.
    pub top: f64,
    /// The water's surface, if there's water.
    pub water: Option<f64>,
}

impl Spot {
    pub fn depth(&self) -> f64 {
        self.water.map_or(0.0, |w| w - self.ground)
    }

    /// How high one is there, on the ground, or on the water if it `swims`.
    pub fn footing(&self, swims: bool) -> f64 {
        match self.water {
            Some(w) if swims && self.depth() > 5.0 => w,
            _ => self.ground,
        }
    }
}

/// The land near players, a tile per column.
#[derive(Default)]
pub struct Map {
    pub tiles: quick::Map<Slab, Tile>,
}

/// The part of the map (x, y, z) is on.
pub fn tile_of(p: DVec3) -> Slab {
    slab(SectionPos::containing(p.floor().as_i64vec3()))
}

/// What `tile` has (x, z) units from its corner.
fn spot(tile: &Tile, x: f64, z: f64) -> Option<Spot> {
    let (x, z) = stud(x, z);
    let c = tile.cell(x, z);
    let y = |v: i16| (tile.base + v as i64) as f64;
    (c.ground != NONE).then(|| Spot {
        ground: y(c.ground),
        roof: if c.roof == NONE { f64::MAX } else { y(c.roof) },
        top: y(c.top),
        water: (c.water != NONE).then(|| y(c.water)),
    })
}

/// How far `v` is from the edge of its tile.
fn within(v: f64) -> f64 {
    v.floor().rem_euclid(SECTION_SIZE as f64)
}

/// Many looks at the map close to each other: the tile looked at last is at
/// hand, so that it needn't be found each time.
pub struct Look<'a> {
    map: &'a Map,
    /// The height they're at, which says which layer of the world it is.
    y: f64,
    last: std::cell::Cell<Option<([f64; 2], &'a Tile)>>,
}

/// Where in its tile's cells (x, z) units from its corner is.
fn stud(x: f64, z: f64) -> (usize, usize) {
    ((x / STUD) as usize, (z / STUD) as usize)
}

impl<'a> Look<'a> {
    pub fn new(map: &'a Map, y: f64) -> Self {
        let last = std::cell::Cell::new(None);
        Self { map, y, last }
    }

    pub fn at(&self, p: DVec3) -> Option<Spot> {
        let (tile, x, z) = self.tile(p)?;
        spot(tile, x, z)
    }

    /// Only how high the ground is: what's asked most, and the quicker for
    /// it.
    pub fn ground(&self, p: DVec3) -> Option<f64> {
        let (tile, x, z) = self.tile(p)?;
        let (x, z) = stud(x, z);
        let ground = tile.cell(x, z).ground;
        (ground != NONE).then(|| (tile.base + ground as i64) as f64)
    }

    /// The tile `p` is on, and how far from its corner.
    #[inline]
    fn tile(&self, p: DVec3) -> Option<(&'a Tile, f64, f64)> {
        const SIDE: f64 = SECTION_SIZE as f64;
        if let Some(([x, z], tile)) = self.last.get()
            && (0.0..SIDE).contains(&(p.x - x))
            && (0.0..SIDE).contains(&(p.z - z))
        {
            return Some((tile, p.x - x, p.z - z));
        }
        let tile = self.map.tiles.get(&tile_of(p.with_y(self.y)))?;
        let corner = |v: f64| (v / SIDE).floor() * SIDE;
        self.last.set(Some(([corner(p.x), corner(p.z)], tile)));
        Some((tile, within(p.x), within(p.z)))
    }
}

impl Map {
    pub fn at(&self, p: DVec3) -> Option<Spot> {
        spot(self.tiles.get(&tile_of(p))?, within(p.x), within(p.z))
    }

    /// The tiles round `p`.
    pub fn near(&self, p: DVec3, reach: i32) -> impl Iterator<Item = &Tile> {
        let (layer, at) = tile_of(p);
        let r = -reach..=reach;
        let all = r.clone().flat_map(move |z| r.clone().map(move |x| (x, z)));
        all.filter_map(move |(x, z)| self.tiles.get(&(layer, at + IVec2::new(x, z))))
    }
}

/// What it takes for an animal to be somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Medium {
    /// On its feet: steps no higher or lower than it can, water no deeper.
    /// One that swims takes the water as it does the ground.
    Land {
        up: f64,
        down: f64,
        wade: f64,
        tall: f64,
        swims: bool,
    },
    /// On or in water at least this deep, with so much room over it.
    Water { deep: f64, tall: f64 },
}

impl Medium {
    pub fn land(t: &Traits, swims: bool) -> Self {
        Self::Land {
            up: t.up as f64,
            down: t.down as f64,
            wade: t.wade as f64,
            tall: t.tall,
            swims,
        }
    }

    pub fn holds(&self, s: &Spot) -> bool {
        match *self {
            Self::Land {
                wade, tall, swims, ..
            } => s.depth() <= wade && s.roof - s.footing(swims) >= tall,
            Self::Water { deep, tall } => {
                s.depth() >= deep && (tall == 0.0 || s.roof - s.footing(true) >= tall)
            }
        }
    }

    /// Whether its flank can be over `b`, itself being at `a`: no wall, that
    /// is. (A drop is all right.)
    fn beside(&self, a: &Spot, b: Option<Spot>) -> bool {
        match (*self, b) {
            (Self::Land { up, .. }, Some(b)) => b.ground - a.ground <= up + 6.0,
            _ => true,
        }
    }

    /// Whether it can go from `a` straight on to `b`, a stud or two on.
    pub fn goes(&self, a: &Spot, b: &Spot) -> bool {
        self.holds(b)
            && match *self {
                Self::Land {
                    up, down, swims, ..
                } => {
                    let step = b.footing(swims) - a.footing(swims);
                    step <= up && step >= -down
                }
                // Not over the edge of a fall.
                Self::Water { .. } => (b.water.unwrap_or(0.0) - a.water.unwrap_or(0.0)).abs() < 5.0,
            }
    }
}

/// The way `yaw` faces (as players: 0 along -Z).
pub fn ahead(yaw: f64) -> DVec3 {
    DVec3::new(-yaw.sin(), 0.0, -yaw.cos())
}

/// The yaw facing along `d`.
pub fn towards(d: DVec3) -> f64 {
    (-d.x).atan2(-d.z)
}

/// `a` from -π to π.
pub fn wrapped(a: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

/// How far it gets from `from` going `yaw`, of `far` units, with `wide`
/// clear on either side of it (0: that doesn't matter).
pub(super) fn clear(look: &Look, m: &Medium, from: DVec3, yaw: f64, far: f64, wide: f64) -> f64 {
    let Some(mut was) = look.at(from) else {
        return 0.0;
    };
    let way = ahead(yaw);
    let side = DVec3::new(-way.z, 0.0, way.x) * wide;
    let mut gone = 0.0;
    while gone < far {
        // (The very next step too, or it'd be round a corner it's still
        // before.)
        let next = if gone == 0.0 { 3.0 } else { gone + STUD * 0.8 };
        let p = from + way * next;
        match look.at(p) {
            Some(s) if m.goes(&was, &s) => was = s,
            _ => return gone,
        }
        if wide > 0.0 && !(m.beside(&was, look.at(p + side)) && m.beside(&was, look.at(p - side))) {
            return gone;
        }
        gone = next;
    }
    far
}

/// Whether it can walk straight from `from` to `to`, that `wide`.
pub fn straight(look: &Look, m: &Medium, from: DVec3, to: DVec3, wide: f64) -> bool {
    let d = (to - from).with_y(0.0);
    clear(look, m, from, towards(d), d.length(), wide) >= d.length()
}

/// Ways to try, off the one wanted. The side it went last comes first, and
/// all the way: else it'd go to and fro before a wall.
const FEEL: [f64; 11] = [
    0.0, 0.45, -0.45, 0.95, 1.45, 1.9, -0.95, -1.45, -1.9, 2.5, -2.5,
];

/// The way nearest `yaw` that's clear for `far` units, or else the one it
/// gets furthest along; and which side it turned to. It's `wide` to either
/// side, if that matters. None: it's stuck.
pub fn steer(
    look: &Look,
    m: &Medium,
    from: DVec3,
    yaw: f64,
    far: f64,
    side: f64,
    wide: f64,
) -> Option<(f64, f64)> {
    let mut best = (STUD * 0.7, None);
    for turn in FEEL {
        let turn = if side < 0.0 { -turn } else { turn };
        let y = yaw + turn;
        let c = clear(look, m, from, y, far, wide);
        let s = if turn == 0.0 { side } else { turn.signum() };
        if c >= far {
            return Some((y, s));
        }
        if c > best.0 {
            best = (c, Some((y, s)));
        }
    }
    best.1
}

/// Steps a search takes, all animals' together, each tick; the most one may
/// take in all; and the most waiting.
pub const NODES: usize = 160;
const MOST_NODES: usize = 1600;
const WAITING: usize = 6;
/// A search's grid (units).
const GRID: i64 = 20;

struct Search {
    who: u16,
    medium: Medium,
    /// How much room it needs to either side.
    wide: f64,
    to: IVec3,
    from: IVec3,
    /// Best guess of the whole way's length first; then the way so far.
    open: BinaryHeap<(std::cmp::Reverse<u32>, u32, [i32; 2])>,
    /// Where each was come to from, and how far it is.
    seen: quick::Map<[i32; 2], ([i32; 2], u32)>,
    /// The nearest it's come.
    near: (u32, [i32; 2]),
    y: f64,
    steps: usize,
}

/// Looks for ways, a bit each tick.
#[derive(Default)]
pub struct Finder {
    now: Option<Search>,
    next: std::collections::VecDeque<Search>,
    /// Steps taken in the last tick.
    pub taken: usize,
}

fn middle(c: [i32; 2], y: f64) -> DVec3 {
    let at = |v: i32| (v as i64 * GRID + GRID / 2) as f64;
    DVec3::new(at(c[0]), y, at(c[1]))
}

impl Finder {
    /// Look for a way for `who` from `from` to `to`, if there's time.
    pub fn ask(&mut self, who: u16, medium: Medium, wide: f64, from: DVec3, to: DVec3) -> bool {
        let has = |s: &Search| s.who == who;
        if self.next.len() >= WAITING
            || self.now.as_ref().is_some_and(has)
            || self.next.iter().any(has)
        {
            return false;
        }
        let grid = |p: DVec3| {
            let g = p.floor().as_i64vec3().div_euclid(I64Vec3::splat(GRID));
            IVec3::new(g.x as i32, 0, g.z as i32)
        };
        let (a, b) = (grid(from), grid(to));
        let start = [a.x, a.z];
        let far = guess(start, b);
        self.next.push_back(Search {
            who,
            medium,
            // (The grid's coarse: a gap that's just wide enough mustn't be
            // missed for being a little off it. No more than a stud, or a
            // wall a stud thick would be looked past.)
            wide: if wide > 7.0 {
                (wide - 4.0).min(0.99 * STUD)
            } else {
                0.0
            },
            from: a,
            to: b,
            open: [(std::cmp::Reverse(far), 0, start)].into(),
            seen: [(start, (start, 0))].into_iter().collect(),
            near: (far, start),
            y: from.y,
            steps: 0,
        });
        true
    }

    /// Go on looking. The way found (or as near as it gets), if one's done.
    pub fn step(&mut self, map: &Map) -> Option<(u16, Vec<DVec3>)> {
        self.taken = 0;
        if self.now.is_none() {
            self.now = self.next.pop_front();
        }
        let s = self.now.as_mut()?;
        let look = Look::new(map, s.y);
        let mut done = false;
        while self.taken < NODES {
            let Some((_, far, at)) = s.open.pop() else {
                done = true;
                break;
            };
            if s.seen.get(&at).is_some_and(|v| v.1 < far) {
                continue;
            }
            self.taken += 1;
            s.steps += 1;
            if at == [s.to.x, s.to.z] || s.steps >= MOST_NODES {
                done = true;
                break;
            }
            let Some(here) = look.at(middle(at, s.y)) else {
                continue;
            };
            for (dx, dz) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let to = [at[0] + dx, at[1] + dz];
                // Half way too: a wall a stud thick is one.
                let half = (middle(at, s.y) + middle(to, s.y)) / 2.0;
                let end = middle(to, s.y);
                let ok = look.at(half).is_some_and(|h| {
                    s.medium.goes(&here, &h)
                        && look.at(end).is_some_and(|t| {
                            let room = |d: DVec3| s.medium.beside(&t, look.at(end + d * s.wide));
                            s.medium.goes(&h, &t)
                                && (s.wide == 0.0
                                    || [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z]
                                        .into_iter()
                                        .all(room))
                        })
                });
                if !ok {
                    continue;
                }
                let far = far + if dx != 0 && dz != 0 { 14 } else { 10 };
                if s.seen.get(&to).is_none_or(|v| far < v.1) {
                    s.seen.insert(to, (at, far));
                    let left = guess(to, s.to);
                    s.near = s.near.min((left, to));
                    s.open.push((std::cmp::Reverse(far + left), far, to));
                }
            }
        }
        if !done {
            return None;
        }
        let s = self.now.take()?;
        let mut way = Vec::new();
        let mut at = s.near.1;
        while at != [s.from.x, s.from.z] {
            way.push(middle(at, s.y));
            at = s.seen[&at].0;
        }
        way.reverse();
        Some((s.who, way))
    }
}

/// At least how far it still is, in tenths of a grid step.
fn guess(a: [i32; 2], b: IVec3) -> u32 {
    let (dx, dz) = ((a[0] - b.x).unsigned_abs(), (a[1] - b.z).unsigned_abs());
    10 * dx.max(dz) + 4 * dx.min(dz)
}

#[cfg(test)]
pub mod tests {
    use brickstead_common::layer::Layer;

    use super::*;

    /// Land made to measure, 13 × 13 columns of it: the ground and water at
    /// each (x, z).
    pub fn land(at: impl Fn(i64, i64) -> (i64, Option<i64>)) -> Map {
        let mut map = Map::default();
        for z in -6..=6 {
            for x in -6..=6 {
                let c = IVec2::new(x, z);
                map.tiles.insert((Layer::Ground, c), Tile::made(c, &at));
            }
        }
        map
    }

    const FOOT: Medium = Medium::Land {
        up: 13.0,
        down: 24.0,
        wade: 4.0,
        tall: 14.0,
        swims: false,
    };

    #[test]
    fn they_feel_their_way_round_a_wall_but_not_through() {
        let wall = |x: i64, z: i64| ((-100..-80).contains(&z) && x.abs() < 60) as i64 * 60;
        let map = land(|x, z| (wall(x, z), None));
        let mut at = DVec3::new(5.0, 0.0, 0.0);
        let goal = DVec3::new(0.0, 0.0, -300.0);
        let mut side = 1.0;
        for _ in 0..400 {
            if let Some((yaw, s)) = steer(
                &Look::new(&map, 0.0),
                &FOOT,
                at,
                towards(goal - at),
                30.0,
                side,
                0.0,
            ) {
                side = s;
                // (As in `Animal::walk`, a step only if it can be taken.)
                let to = at + ahead(yaw) * 3.0;
                if map.at(to).unwrap().ground == 0.0 {
                    at = to;
                }
            }
            if at.distance(goal) < 20.0 {
                return;
            }
        }
        panic!("got to {at}");
    }

    /// Out of a dead end by looking for a way, no more of it a tick than
    /// allowed.
    #[test]
    fn a_way_is_found_within_the_budget() {
        // A pen with its only opening behind.
        let pen = |x: i64, z: i64| {
            let on = x.abs().max(z.abs());
            ((200..220).contains(&on) && !(z > 0 && x.abs() < 40)) as i64 * 60
        };
        let map = land(|x, z| (pen(x, z), None));
        let mut find = Finder::default();
        let goal = DVec3::new(0.0, 0.0, -400.0);
        // Everyone asks at once.
        let asked = (0..20)
            .filter(|&i| find.ask(i, FOOT, 0.0, DVec3::ZERO, goal))
            .count();
        assert_eq!(asked, WAITING);
        assert!(!find.ask(1, FOOT, 0.0, DVec3::ZERO, goal), "asked already");
        let (mut found, mut ticks) = (0, 0);
        while found < asked {
            let done = find.step(&map);
            assert!(find.taken <= NODES);
            ticks += 1;
            assert!(ticks < 200);
            if let Some((_, way)) = done {
                found += 1;
                assert!(way.last().unwrap().distance(goal) < 30.0);
                assert!(way.iter().all(|&p| map.at(p).unwrap().ground == 0.0));
            }
        }
        assert!(ticks > asked, "each over several ticks");
    }

    #[test]
    fn swimmers_stay_in_the_water() {
        let map = land(|x, z| {
            if x * x + z * z < 200 * 200 {
                (-40, Some(0))
            } else {
                (4, None)
            }
        });
        let m = Medium::Water {
            deep: 8.0,
            tall: 0.0,
        };
        let mut at = DVec3::ZERO;
        for i in 0..300 {
            let (yaw, _) = steer(
                &Look::new(&map, 0.0),
                &m,
                at,
                i as f64 * 0.1,
                20.0,
                1.0,
                0.0,
            )
            .unwrap();
            at += ahead(yaw) * 4.0;
            assert!(map.at(at).unwrap().water.is_some());
        }
    }
}
