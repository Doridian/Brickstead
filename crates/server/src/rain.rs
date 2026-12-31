//! Rain that makes water: where storms do damage (the rule `storms`), heavy
//! rain fills hollows in the land under the open sky near players, and warm, dry weather
//! dries up shallow water again. What's in them is loose water as any
//! (`flow.rs`): it runs on when somebody digs beside it.
//!
//! Each tick it rains on a stud column or a few, picked at random. What
//! falls there is followed downhill over the animals' map of the land
//! (`ground.rs`), without any water being put down on the way: running over
//! the ground it would leave a film on all of it, to be sent, drawn and
//! saved. It ends up in the first hollow that isn't full, or is gone, in the
//! sea, a river, under a roof or too far off.
//!
//! A hollow's water rises, and dries up, all at once and by at least `STEP`,
//! as often as comes to the same: players are sent it, and draw it anew,
//! only when it shows.
//!
//! On lava rain does what other water does: a crust hardens (`quench.rs`).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use brickstead_common::lattice::{SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use brickstead_common::layer::{Layer, slab};
use brickstead_common::quick::{Map, Set};
use brickstead_common::rules::Storms;
use brickstead_common::season;
use brickstead_common::section::BrickFlags;
use brickstead_common::water::{CELL, COLS, Fluid, Q};
use brickstead_worldgen::{biome, weather};
use glam::{DVec3, I64Vec3};

use crate::Server;
use crate::fauna::way::Look;
use crate::fauna::{Rng, layer_of};
use crate::flow::Solid;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;

/// How far from a player it's looked after (units).
const REACH: f64 = 1000.0;
/// Most columns looked at a tick, and most players' worth of rain in one.
const PICKS: usize = 3;
const AT_ONCE: f64 = 4.0;
/// How much falls on a column looked at in the heaviest rain, and dries up
/// in the hottest sun (steps of water over a column). With one player there
/// a hollow of 100 studs that the rain from 2000 runs into fills by a plate
/// in some three minutes, and dries up in ten or more.
const FALLS: f64 = 32.0;
const DRIES: f64 = 144.0;
/// What a hollow's water rises or falls by at least (steps): as much as is
/// drawn (`water::steady`).
const STEP: i64 = 12;
/// How deep (steps) ponds get. Deeper water that players let in stays.
const DEEP: i64 = 3 * CELL;
/// Most columns of a hollow, and of all looked at on the way there.
const WIDE: usize = 600;
const FAR: usize = 1200;
/// Land as flat as this many columns is given up on: it holds no water, and
/// most picks fall on such.
const FLAT: usize = 200;
/// Most columns of a section with ponds in.
const WET: usize = COLS * COLS / 4;

/// How far (units) over and under players rain falls on lava.
const LAVA_REACH: i64 = 400;

/// A stud column.
type Column = (i64, i64);

const BESIDE: [Column; 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn beside(c: Column) -> impl Iterator<Item = Column> {
    BESIDE.iter().map(move |d| (c.0 + d.0, c.1 + d.1))
}

/// What rain finds at a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Land {
    /// The ground, and the top of loose water on it (steps).
    Open { ground: i64, top: i64 },
    /// Water that never ends, or nothing known.
    Gone,
    /// Under a roof.
    Roofed,
}

/// A column of a hollow, its ground and the top of what's on it (steps).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    at: Column,
    ground: i64,
    top: i64,
}

/// The hollow that water put down at `from` runs into, over land as `at`
/// says: its columns, and how high it fills next. One that's full, or as
/// good as that, is run over.
fn hollow(mut from: Column, mut at: impl FnMut(Column) -> Land) -> Option<(Vec<Spot>, i64)> {
    let mut looked = 0;
    while looked < FAR {
        let mut seen: Set<Column> = Set::default();
        let mut next = BinaryHeap::new();
        let mut inside: Vec<Spot> = Vec::new();
        let mut rim = i64::MIN;
        let mut out = None;
        seen.insert(from);
        next.push(Reverse((i64::MIN, 0, from, at(from))));
        // Always on to the lowest beside what's been seen: the first that's
        // lower than the highest so far is where it runs out. (Of those as
        // high the nearest, or it'd follow a terrace and not leave it.)
        while let Some(Reverse((_, _, c, land))) = next.pop() {
            let (ground, top) = match land {
                Land::Open { ground, top } => (ground, top),
                Land::Gone => break,
                Land::Roofed => return None,
            };
            if top < rim {
                out = Some(c);
                break;
            }
            let flat = inside.len() >= FLAT && inside[0].top == rim && top == rim;
            if flat || inside.len() >= WIDE {
                break;
            }
            rim = rim.max(top);
            inside.push(Spot { at: c, ground, top });
            looked += 1;
            for n in beside(c) {
                if !seen.insert(n) {
                    continue;
                }
                let land = at(n);
                let high = match land {
                    Land::Open { top, .. } => top,
                    _ => i64::MIN,
                };
                next.push(Reverse((high, seen.len(), n, land)));
            }
        }
        let floor = inside.iter().map(|s| s.ground).min()?;
        let low = inside.iter().map(|s| s.top).min()?;
        if low + STEP <= rim.min(floor + DEEP) {
            return Some((inside, low + STEP));
        }
        from = out?;
    }
    None
}

/// Who it rains on, and what's been picked.
pub(crate) struct Rain {
    rng: Rng,
    /// Players, one of those close together, and how much it rains there, 0
    /// to 1; or how much dries up, 0 to -1.
    over: Vec<(DVec3, f64)>,
    /// A section with water that's saved, to be read.
    unread: Option<SectionPos>,
}

impl Rain {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed ^ 0x4a14),
            over: Vec::new(),
            unread: None,
        }
    }
}

impl Server {
    /// Rain on the land, or dry it, round some of the players.
    pub(crate) fn rain(&mut self) {
        if self.rules.storms != Storms::Damage {
            return;
        }
        if self.ticks.is_multiple_of(60) {
            self.rain.over = self.wet_and_dry();
        }
        let n = self.rain.over.len();
        let picks = n.min(PICKS);
        let each = (n as f64 / picks.max(1) as f64).min(AT_ONCE);
        for k in 0..picks {
            let (p, rate) = self.rain.over[(self.ticks as usize * PICKS + k) % n];
            let mut off = || self.rain.rng.range(-REACH, REACH);
            let at = p + DVec3::new(off(), 0.0, off());
            let at = (
                (at.x.floor() as i64).div_euclid(STUD),
                (at.z.floor() as i64).div_euclid(STUD),
            );
            if rate > 0.0 {
                self.rain_on(at, p.y, rate * FALLS * each);
            } else {
                self.dry_up(at, p.y, -rate * DRIES * each);
            }
            if let Some(pos) = self.rain.unread.take() {
                self.is_ready(pos);
            }
        }
    }

    /// `Rain::over`, as it is now.
    fn wet_and_dry(&self) -> Vec<(DVec3, f64)> {
        let (secs, forced, year) = (self.weather_secs(), self.forced.map(|f| f.0), self.year());
        let mut taken: Set<Column> = Set::default();
        let here = self.clients.iter().filter_map(|c| c.pos);
        here.filter(|&p| layer_of(p) == Layer::Ground)
            .filter(|p| taken.insert(((p.x / REACH).round() as i64, (p.z / REACH).round() as i64)))
            .map(|p| {
                let look = weather::at(self.seed, p.x, p.z, secs, forced);
                let rate = if look.rain * look.storm > 0.3 {
                    let snow = weather::snow(self.seed, p, &year, forced);
                    look.rain * look.storm * (1.0 - snow)
                } else if look.rain < 0.05 {
                    let (warm, damp) = biome::climate(self.seed, p.x, p.z);
                    let warm = warm - season::colder(&year, warm);
                    let sun = 1.0 - 0.6 * look.cover;
                    -(0.4 + 0.8 * warm - 0.4 * damp).clamp(0.0, 1.0) as f32 * sun
                } else {
                    0.0
                };
                (p, rate as f64)
            })
            .filter(|&(_, rate)| rate != 0.0)
            .collect()
    }

    /// What's at column `c`, as `map` has it, and of water as it is.
    fn lies_at(&self, map: &Look, y: f64, c: Column, unread: &mut Option<SectionPos>) -> Land {
        let at = DVec3::new((c.0 * STUD) as f64, y, (c.1 * STUD) as f64);
        let Some(s) = map.at(at) else {
            return Land::Gone;
        };
        if s.roof < f64::MAX {
            return Land::Roofed;
        }
        let ground = (s.ground as i64 + PLATE - 1).div_euclid(PLATE) * CELL;
        let high = s.water.map_or(0, |w| w as i64 * Q);
        let spans = (self.world).fluid_spans(c.0, c.1, ground, high.max(ground + DEEP) + CELL);
        match spans[..] {
            [(from, top, false, Fluid::Water)] if from == ground => Land::Open { ground, top },
            [] => {
                // (Only what's loaded is known, and most of what isn't is as
                // it was made.)
                let pos = section_at(c, ground);
                if s.water.is_none() || self.loaded.contains(&pos) {
                    return Land::Open {
                        ground,
                        top: ground,
                    };
                }
                if matches!(self.built.get(&slab(pos)), Some(Some(_))) {
                    *unread = Some(pos);
                }
                Land::Gone
            }
            _ => Land::Gone,
        }
    }

    /// `amount` of rain (steps over a column) falls on column `c`, for
    /// someone at height `y`.
    pub(crate) fn rain_on(&mut self, c: Column, y: f64, amount: f64) {
        if self.rain_on_lava(c, y, amount) {
            return;
        }
        let mut unread = None;
        let map = Look::new(&self.fauna.map, y);
        let found = hollow(c, |c| self.lies_at(&map, y, c, &mut unread));
        self.rain.unread = unread;
        let Some((mut spots, level)) = found else {
            return;
        };
        spots.retain(|s| s.top < level);
        let takes: i64 = spots.iter().map(|s| level - s.top).sum();
        if !self.rain.rng.chance(amount / takes as f64) || !self.has_loaded(&spots, level) {
            return;
        }
        let mut solid = std::mem::take(&mut self.flow.solid);
        let holds = self.holds(&mut solid, &mut spots, level);
        self.flow.solid = solid;
        if !holds || !self.on_land(&spots) || !self.has_room(&spots) {
            return;
        }
        for s in spots {
            self.set_level(s, level);
            // (Where there was none it may yet run on.)
            let y = (level - 1).div_euclid(CELL);
            if s.top <= y * CELL {
                self.flow.wake((s.at.0, y, s.at.1));
            }
        }
    }

    /// Whether column `c` has lava under the open sky. It hardens (`quench.rs`)
    /// about as soon as as much rain has fallen on it as hollows rise by.
    fn rain_on_lava(&mut self, c: Column, y: f64, amount: f64) -> bool {
        let at = DVec3::new((c.0 * STUD) as f64, y, (c.1 * STUD) as f64);
        // (Lava in the open is nobody's ground. Where the map has some, any
        // there is lies in a cave.)
        if self.fauna.map.at(at).is_some() {
            return false;
        }
        let y = y as i64;
        let (lo, hi) = (y - LAVA_REACH, y + LAVA_REACH);
        let spans = self.world.fluid_spans(c.0, c.1, lo * Q, hi * Q);
        let Some(&(_, top, _, Fluid::Lava)) = spans.last() else {
            return false;
        };
        let over = |y: i64| I64Vec3::new(c.0 * STUD, y, c.1 * STUD);
        let sky = WorldBox {
            min: over((top + Q - 1).div_euclid(Q)),
            max: over(hi + LAVA_REACH) + I64Vec3::new(STUD, 0, STUD),
        };
        let mut roofed = false;
        (self.world).query(&self.reg, sky, |_, _| roofed = true);
        if !roofed && self.rain.rng.chance(amount / STEP as f64) {
            self.rain_in((c.0, (top - 1).div_euclid(CELL), c.1));
        }
        !roofed
    }

    /// Have the water of `s` reach up to `level`.
    fn set_level(&mut self, s: Spot, level: i64) {
        let spans = [(s.ground, level, false, Fluid::Water)];
        let spans = if level > s.ground { &spans[..] } else { &[] };
        let (x, z) = s.at;
        let changed = (self.world).set_fluid(x, z, s.ground, level.max(s.top), spans);
        self.water_changed(x, z, changed);
    }

    /// Whether all round `spots` was loaded; if not it's going to be.
    fn has_loaded(&mut self, spots: &[Spot], level: i64) -> bool {
        let Some(first) = spots.first() else {
            return false;
        };
        let at = |s: &Spot, y: i64| I64Vec3::new(s.at.0 * STUD, y.div_euclid(Q), s.at.1 * STUD);
        let mut b = WorldBox {
            min: at(first, first.ground),
            max: at(first, level),
        };
        for s in spots {
            b.min = b.min.min(at(s, s.ground));
            b.max = b.max.max(at(s, level));
        }
        b.min -= I64Vec3::new(STUD, PLATE, STUD);
        b.max += I64Vec3::new(2 * STUD, PLATE, 2 * STUD);
        let before = self.loaded.len();
        if self.ahead.is_some() {
            self.make_ahead(b) && self.loaded.len() == before
        } else {
            self.load_around(b);
            self.loaded.len() == before
        }
    }

    /// Whether bricks hold water in `spots` up to `level`: the map only
    /// knows how high the land is, and there may be a fence round it. (What
    /// a slope is in is taken out.)
    fn holds(&self, solid: &mut Solid, spots: &mut Vec<Spot>, level: i64) -> bool {
        let last = (level - 1).div_euclid(CELL);
        spots.retain(|s| {
            let (x, z) = s.at;
            s.top > s.ground || !self.blocked(solid, (x, s.ground.div_euclid(CELL), z))
        });
        let inside: Map<Column, i64> = spots.iter().map(|s| (s.at, s.ground)).collect();
        !spots.is_empty()
            && spots.iter().all(|s| {
                let (x, z) = s.at;
                let first = s.ground.div_euclid(CELL);
                // (Where there's water already only what's over it is new.)
                let new = s.top.div_euclid(CELL).max(first);
                (new > first || self.blocked(solid, (x, first - 1, z)))
                    && (new..=last).all(|y| {
                        (y == first || !self.blocked(solid, (x, y, z)))
                            && beside(s.at).all(|n| {
                                inside.get(&n).is_some_and(|&g| g <= y * CELL)
                                    || self.held((n.0, y, n.1)).0 > 0
                                    || self.blocked(solid, (n.0, y, n.1))
                            })
                    })
            })
    }

    /// Whether `spots` lie on the land itself, all of them. On floors, roofs
    /// and streets rain leaves no puddles, and the pools people build stay.
    fn on_land(&self, spots: &[Spot]) -> bool {
        spots.iter().all(|s| {
            let min = I64Vec3::new(s.at.0 * STUD, s.ground.div_euclid(Q) - 1, s.at.1 * STUD);
            let under = WorldBox {
                min,
                max: min + I64Vec3::new(STUD, 1, STUD),
            };
            let (mut land, mut built) = (false, false);
            self.world.query(&self.reg, under, |_, b| {
                let natural = b.flags.contains(BrickFlags::NATURAL);
                land |= natural;
                built |= !natural;
            });
            land && !built
        })
    }

    /// Whether there may be water in as many more columns as `spots` has.
    fn has_room(&self, spots: &[Spot]) -> bool {
        let mut new: Map<SectionPos, usize> = Map::default();
        for s in spots.iter().filter(|s| s.top == s.ground) {
            *new.entry(section_at(s.at, s.ground)).or_default() += 1;
        }
        new.into_iter().all(|(pos, n)| {
            let water = self.world.section(pos).map(|s| s.water());
            let loose = water.map_or(0, |w| {
                w.columns()
                    .filter(|c| c.2.iter().any(|s| !s.natural))
                    .count()
            });
            loose + n <= WET
        })
    }

    /// `amount` of water (steps over a column) dries up where column `c` is,
    /// if it's shallow and stands in the open: from all of it alike, so what
    /// is level stays so.
    fn dry_up(&mut self, c: Column, y: f64, amount: f64) {
        let mut unread = None;
        let map = Look::new(&self.fauna.map, y);
        let mut seen: Set<Column> = Set::default();
        let mut next = vec![c];
        let mut spots: Vec<Spot> = Vec::new();
        let mut all = true;
        seen.insert(c);
        while let Some(at) = next.pop() {
            match self.lies_at(&map, y, at, &mut unread) {
                Land::Open { ground, top } if top > ground => {
                    if top - ground > DEEP {
                        return;
                    }
                    if spots.len() >= WIDE {
                        all = false;
                        break;
                    }
                    spots.push(Spot { at, ground, top });
                    next.extend(beside(at).filter(|&n| seen.insert(n)));
                }
                Land::Open { .. } => {}
                Land::Roofed => all = false,
                // (The sea or a river makes good what's lost beside it.)
                Land::Gone => {
                    self.rain.unread = unread;
                    return;
                }
            }
        }
        let n = spots.len() as f64;
        let fall = STEP * (amount / (STEP as f64 * n.max(1.0))).ceil().max(1.0) as i64;
        if spots.is_empty() || !self.rain.rng.chance(amount / (fall as f64 * n)) {
            return;
        }
        if !self.on_land(&spots) {
            return;
        }
        for s in spots {
            let left = s.top - fall;
            // (No film's left.)
            let level = if left - s.ground < STEP {
                s.ground
            } else {
                left
            };
            self.set_level(s, level);
            if !all && level > s.ground {
                let y = (level - 1).div_euclid(CELL);
                self.flow.wake((s.at.0, y, s.at.1));
            }
        }
    }
}

/// The section that height `y` (steps) of column `c` is in.
fn section_at(c: Column, y: i64) -> SectionPos {
    SectionPos::containing(I64Vec3::new(c.0 * STUD, y.div_euclid(Q), c.1 * STUD))
}

#[cfg(test)]
mod tests;
