//! Water moved by plumbing (`common/src/plumb.rs` for what's joined,
//! `grid/plumbed.rs` for what the pumps are told): pumps move it from the
//! line behind them to the one in front, and in a line with more than one
//! tank or mouth it finds its level. Tanks hold a number, mouths work the
//! pool they open on (`pool.rs`). All of it is moved, a step taken for each
//! given; only the sea, rivers and lakes give and take without end.

use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::slab;
use brickstead_common::orientation::Dir;
use brickstead_common::plumb::{FOOT, Fixture, Line, Opening, RATE, Says};
use brickstead_common::quick::{Map, Set};
use brickstead_common::water::{CELL, Fluid, Q};
use glam::I64Vec3;

use crate::Server;
use crate::flow::{Cell, Solid, cells};
use crate::grid::{Plumbed, Spill};

mod pool;

use pool::{End, Pool, Work};

/// How often (ticks) a line in which nothing moved is looked at again, and
/// how often what a mouth opens on is.
const IDLE: u64 = 15;
const LOOK: u64 = 10;
/// Most water (steps) that finds its level in a line in a tick.
const LEVELS_OUT: i64 = 2 * RATE;
/// What levels may differ by (steps) and stay so: less doesn't show, and
/// pools rise by twice as much.
const EVEN: i64 = 8;
/// How long (ticks) a pump has something else to say before it's said, so
/// one that's on and off by turns doesn't flicker.
const SAID: u64 = 10;
/// Most tanks and mouths looked at a tick for all pumps, and most sections
/// loaded for mouths.
const LOOKED_AT: usize = 20_000;
const LOADED: usize = 4;
/// Most water waiting in a mouth: more than any layer takes to rise at once.
const WAITING: i64 = 2 * pool::AT_ONCE;
/// How high water that has nowhere to go is stacked (plates).
const STACK: i64 = 64;

/// What a line opens on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// A wall.
    Shut,
    /// Nothing that's loaded.
    Far,
    /// Water that never ends.
    Sea,
    /// Lava or aether.
    Hot,
    /// The air or loose water, by this cell, whose surface is this high
    /// (steps); of air it's the bottom of the cell.
    Open { cell: Cell, wet: bool, top: i64 },
}

/// A place where a line opens.
struct Mouth {
    /// Water that's in it: come through it, and less than its pool rises by
    /// at once; or out of the pool, and not pumped on yet.
    held: i64,
    at: At,
    looked: Option<u64>,
    /// Its pool, as it's filled and as it's drained, and when either was
    /// last wanted.
    fill: Pool,
    drain: Pool,
    filled: Option<u64>,
    drained: Option<u64>,
}

impl Mouth {
    fn new(held: i64) -> Self {
        Self {
            held,
            at: At::Far,
            looked: None,
            fill: Pool::default(),
            drain: Pool::default(),
            filled: None,
            drained: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct Plumber {
    mouths: Map<Opening, Mouth>,
    pools: pool::Levels,
    /// Lines in which water ran last tick, by where their first end is.
    running: Set<I64Vec3>,
    /// What pumps are up to that isn't said yet, and since when.
    unsaid: Map<I64Vec3, (Says, u64)>,
    /// Water of tanks that are gone that's yet to go somewhere.
    spills: Vec<Spill>,
    /// Sections that mouths would like loaded.
    wants: Vec<SectionPos>,
    turn: usize,
}

/// `Opening`s as they're saved, with what waits in each.
type SavedMouth = ([i64; 3], u8, i64);

impl Plumber {
    pub fn new(mouths: Vec<SavedMouth>) -> Self {
        let opening = |(at, dir, held): SavedMouth| {
            let dir = *Dir::ALL.get(dir as usize)?;
            let at = I64Vec3::from_array(at);
            (held > 0).then(|| (Opening { at, dir }, Mouth::new(held)))
        };
        Self {
            mouths: mouths.into_iter().filter_map(opening).collect(),
            ..Default::default()
        }
    }

    pub fn saved(&self) -> Vec<SavedMouth> {
        let mut out: Vec<_> = (self.mouths.iter())
            .filter(|(_, m)| m.held > 0)
            .map(|(o, m)| (o.at.to_array(), o.dir as u8, m.held))
            .collect();
        out.sort_unstable();
        out
    }
}

/// One end of a line: what can hold water.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Holder {
    Tank(I64Vec3, Fixture),
    Mouth(Opening),
}

/// How a holder is now: how high its water stands (steps), how much of it
/// there is to take and how much room; and what's the matter if there's
/// none.
#[derive(Clone, Copy, Debug)]
struct Stand {
    holder: Holder,
    top: i64,
    has: i64,
    room: i64,
    why: Says,
}

fn holders(line: &Line) -> impl Iterator<Item = Holder> {
    let tanks = line.tanks.iter().map(|&(p, f)| Holder::Tank(p, f));
    tanks.chain(line.openings.iter().map(|&o| Holder::Mouth(o)))
}

/// How many studs `f` is across, squared.
fn area(holder: Holder) -> i64 {
    match holder {
        Holder::Tank(_, Fixture::Tank(n)) => (n as i64).pow(2),
        // (Not known: a small pool's, so as not to overshoot one.)
        _ => 16,
    }
}

impl Server {
    /// Move a tick's worth of water through all plumbing. Run before
    /// [`flow`](Self::flow), which sends what it did.
    pub(crate) fn plumb(&mut self) {
        let news = std::mem::take(&mut self.flow.news);
        self.flow.keep = false;
        let spills = self.grid.take_spills();
        self.plumber.spills.extend(spills);
        let all = self.grid.plumbed();
        if all.is_empty() && self.plumber.mouths.is_empty() && self.plumber.spills.is_empty() {
            return;
        }
        // (Taken out, as what's asked of the world goes by them. Nothing's
        // loaded till they're back.)
        let mut p = std::mem::take(&mut self.plumber);
        let mut solid = std::mem::take(&mut self.flow.solid);
        for m in p.mouths.values_mut() {
            m.fill.heed(&news, &mut p.pools);
            m.drain.heed(&news, &mut p.pools);
            if !news.is_empty() {
                m.looked = None;
            }
        }
        self.spill(&mut p, &mut solid);
        let mut left = LOOKED_AT;
        p.turn = p.turn.wrapping_add(1);
        for k in 0..all.len() {
            let one = &all[(k + p.turn) % all.len()];
            self.pump(&mut p, &mut solid, one, &mut left);
            self.level_out(&mut p, &mut solid, one, k, &mut left);
        }
        self.work_pools(&mut p, &mut solid);
        self.tidy(&mut p, &mut solid);
        self.flow.solid = solid;
        let mut wants = std::mem::take(&mut p.wants);
        self.plumber = p;
        wants.dedup();
        wants.retain(|&s| {
            let near = |c: &crate::players::Client| c.sent.contains_key(&slab(s));
            !self.loaded.contains(&s) && self.clients.iter().any(near)
        });
        for &s in wants.iter().take(LOADED) {
            if self.ahead.is_none() {
                self.load(s);
            } else if !self.take_in_air(s) {
                self.is_ready(s);
            }
        }
    }

    /// Run the pumps of `one`.
    fn pump(&mut self, p: &mut Plumber, solid: &mut Solid, one: &Plumbed, left: &mut usize) {
        let known = self.grid.is_known(one);
        for (pump, &(at, level, why)) in one.plan.pumps.iter().zip(&one.drive) {
            let says = if level == 0.0 {
                why
            } else if !known {
                Says::Far
            } else {
                let [back, front] = pump.lines;
                let against = pump.back != (level < 0.0);
                let (from, to) = if against {
                    (front, back)
                } else {
                    (back, front)
                };
                let lines = [&one.plan.lines[from], &one.plan.lines[to]];
                let ends = lines.map(|l| l.tanks.len() + l.openings.len());
                if from == to {
                    Says::Round
                } else if lines.iter().any(|l| l.too_long()) {
                    Says::TooLong
                } else if ends[0] == 0 {
                    Says::NoSource
                } else if ends[1] == 0 {
                    Says::NoSink
                } else if *left < ends[0] + ends[1] {
                    // (Its turn comes in another tick.)
                    continue;
                } else {
                    *left -= ends[0] + ends[1];
                    let rate = ((RATE as f32 * level.abs()).round() as i64).max(1);
                    self.move_on(p, solid, lines, rate)
                }
            };
            let shown = self.grid.says(at);
            if says == shown {
                p.unsaid.remove(&at);
                continue;
            }
            let since = match p.unsaid.get(&at) {
                Some(&(s, since)) if s == says => since,
                _ => self.ticks,
            };
            if says == Says::Pumping || shown == Says::Nothing || self.ticks - since >= SAID {
                p.unsaid.remove(&at);
                self.grid.say(at, says);
            } else {
                p.unsaid.insert(at, (says, since));
            }
        }
    }

    /// Move up to `rate` from the first of `lines` to the second: from what
    /// stands highest to what stands lowest.
    fn move_on(
        &mut self,
        p: &mut Plumber,
        solid: &mut Solid,
        lines: [&Line; 2],
        rate: i64,
    ) -> Says {
        let mut stands = [true, false].map(|taking| {
            let line = lines[!taking as usize];
            let all = holders(line).map(|h| self.stand_of(p, solid, h, taking));
            all.collect::<Vec<_>>()
        });
        stands[0].sort_by_key(|s| -s.top);
        stands[1].sort_by_key(|s| s.top);
        // (Lava anywhere at its ends stops it.)
        for side in &stands {
            if side.iter().any(|s| s.why == Says::Hot) {
                return Says::Hot;
            }
        }
        let mut moved = 0;
        let [from, to] = &stands;
        let (mut i, mut k) = (0, 0);
        let (mut taken, mut given) = (0, 0);
        while moved < rate && i < from.len() && k < to.len() {
            let n = (rate - moved)
                .min(from[i].has - taken)
                .min(to[k].room - given);
            if n > 0 {
                self.shift(p, from[i].holder, to[k].holder, n);
                moved += n;
                taken += n;
                given += n;
            }
            if taken >= from[i].has {
                (i, taken) = (i + 1, 0);
            } else if given >= to[k].room {
                (k, given) = (k + 1, 0);
            }
        }
        if moved > 0 {
            return Says::Pumping;
        }
        // What's in the way: rather something that will pass.
        let why = |side: &[Stand], none: Says| {
            let all = side.iter().map(|s| s.why);
            all.filter(|w| *w != Says::Nothing)
                .min_by_key(|w| match w {
                    Says::Looking => 0,
                    Says::Far => 1,
                    _ => 2,
                })
                .unwrap_or(none)
        };
        if from.iter().all(|s| s.has == 0) {
            why(from, Says::Dry)
        } else {
            why(to, Says::Full)
        }
    }

    /// Water in a line without a pump between finds its level.
    fn level_out(
        &mut self,
        p: &mut Plumber,
        solid: &mut Solid,
        one: &Plumbed,
        k: usize,
        left: &mut usize,
    ) {
        for (j, line) in one.plan.lines.iter().enumerate() {
            let n = line.tanks.len() + line.openings.len();
            if n < 2 || line.too_long() {
                continue;
            }
            let Some(first) = holders(line).next().map(|h| match h {
                Holder::Tank(at, _) => at,
                Holder::Mouth(o) => o.at,
            }) else {
                continue;
            };
            let turn = (self.ticks + (k + j) as u64).is_multiple_of(IDLE);
            if !(turn || p.running.contains(&first)) || *left < n || !self.grid.is_known(one) {
                continue;
            }
            *left -= n;
            if self.level_line(p, solid, line) {
                p.running.insert(first);
            } else {
                p.running.remove(&first);
            }
        }
    }

    /// The same for one line. Whether any moved.
    fn level_line(&mut self, p: &mut Plumber, solid: &mut Solid, line: &Line) -> bool {
        // (How high all stand first: a mouth's pool is only gone into once
        // it's to give or take.)
        let mut tops: Vec<(i64, Holder, bool, bool)> = Vec::new();
        for h in holders(line) {
            let (top, has, room) = match h {
                Holder::Tank(at, f) => {
                    let amount = self.grid.tank(at);
                    (tank_top(at, f, amount), amount > 0, amount < f.holds())
                }
                Holder::Mouth(o) => match self.look_out(p, solid, o) {
                    At::Hot => return false,
                    At::Shut | At::Far => continue,
                    At::Sea => (self.surface(o), true, true),
                    At::Open { wet, top, .. } => (top, wet, true),
                },
            };
            tops.push((top, h, has, room));
        }
        let high = tops.iter().filter(|t| t.2).max_by_key(|t| t.0).copied();
        let low = tops.iter().filter(|t| t.3).min_by_key(|t| t.0).copied();
        let (Some(high), Some(low)) = (high, low) else {
            return false;
        };
        let apart = high.0 - low.0;
        if high.1 == low.1 || apart <= EVEN {
            return false;
        }
        let from = self.stand_of(p, solid, high.1, true);
        let to = self.stand_of(p, solid, low.1, false);
        let (a, b) = (area(high.1), area(low.1));
        let n = (apart * a * b / (a + b)).clamp(1, LEVELS_OUT);
        let n = n.min(from.has).min(to.room);
        if n > 0 {
            self.shift(p, high.1, low.1, n);
        }
        // (While a pool's looked over it's on its way.)
        n > 0 || from.why == Says::Looking || to.why == Says::Looking
    }

    /// How `h` stands, to be taken from (`taking`) or given to.
    fn stand_of(&mut self, p: &mut Plumber, solid: &mut Solid, h: Holder, taking: bool) -> Stand {
        let mut out = Stand {
            holder: h,
            top: 0,
            has: 0,
            room: 0,
            why: Says::Nothing,
        };
        let o = match h {
            Holder::Tank(at, f) => {
                let amount = self.grid.tank(at);
                out.top = tank_top(at, f, amount);
                (out.has, out.room) = (amount, f.holds() - amount);
                return out;
            }
            Holder::Mouth(o) => o,
        };
        let at = self.look_out(p, solid, o);
        let ticks = self.ticks;
        let Some(m) = p.mouths.get_mut(&o) else {
            return out;
        };
        let endless = |out: &mut Stand| {
            (out.has, out.room) = (i64::MAX / 4, i64::MAX / 4);
        };
        match at {
            At::Shut => {}
            At::Far => out.why = Says::Far,
            At::Hot => out.why = Says::Hot,
            At::Sea => {
                out.top = self.surface(o);
                endless(&mut out);
            }
            At::Open { top, .. } => {
                out.top = top;
                let pool = if taking {
                    m.drained = Some(ticks);
                    &m.drain
                } else {
                    m.filled = Some(ticks);
                    &m.fill
                };
                out.has = m.held;
                out.room = WAITING - m.held;
                match pool.end() {
                    Some(End::Sea) => endless(&mut out),
                    Some(End::Hot) => out.why = Says::Hot,
                    Some(End::Far) => (out.room, out.why) = (0, Says::Far),
                    Some(End::Full) => out.room = 0,
                    Some(End::Open) => out.room = (4 * CELL - m.held).max(0),
                    Some(End::Dry) => {}
                    None => out.why = Says::Looking,
                }
            }
        }
        out
    }

    /// `n` goes from one to the other, which have it and the room.
    fn shift(&mut self, p: &mut Plumber, from: Holder, to: Holder, n: i64) {
        self.signals_unsaved = true;
        for (h, n) in [(from, -n), (to, n)] {
            match h {
                Holder::Tank(at, f) => {
                    let amount = self.grid.tank(at) + n;
                    self.grid.set_tank(at, f, amount);
                }
                Holder::Mouth(o) => {
                    let Some(m) = p.mouths.get_mut(&o) else {
                        continue;
                    };
                    let pool = if n < 0 { &m.drain } else { &m.fill };
                    // (The sea has it, or had.)
                    if m.at != At::Sea && pool.end() != Some(End::Sea) {
                        m.held += n;
                    }
                }
            }
        }
    }

    /// What `o` opens on: as last looked, if that's not long ago.
    fn look_out(&mut self, p: &mut Plumber, solid: &mut Solid, o: Opening) -> At {
        let m = p.mouths.entry(o).or_insert_with(|| Mouth::new(0));
        if m.looked.is_some_and(|t| self.ticks - t < LOOK) {
            return m.at;
        }
        m.looked = Some(self.ticks);
        m.at = At::Shut;
        for c in o.cells() {
            let section = crate::flow::section_of(c);
            if !self.loaded.contains(&section) {
                p.wants.push(section);
                m.at = At::Far;
                break;
            }
            if self.blocked(solid, c) {
                continue;
            }
            let (amount, natural, fluid) = self.held(c);
            let at = match (amount > 0, natural, fluid) {
                (true, _, Fluid::Lava | Fluid::Aether) => At::Hot,
                (true, true, _) => At::Sea,
                (wet, ..) => At::Open {
                    cell: c,
                    wet,
                    top: self.stands_to(c),
                },
            };
            // (The sea's if either of its cells is in it.)
            if m.at == At::Shut || matches!(at, At::Sea | At::Hot) {
                m.at = at;
            }
        }
        m.at
    }

    /// How high the water in cell `c` and right over it stands (steps).
    fn stands_to(&self, c: Cell) -> i64 {
        let base = c.1 * CELL;
        let spans = self
            .world
            .fluid_spans(c.0, c.2, base, base + 4 * STACK * CELL);
        let mut top = base;
        for (lo, hi, _, fluid) in spans {
            if fluid != Fluid::Water || lo - top >= CELL {
                break;
            }
            top = hi;
        }
        top
    }

    fn surface(&self, o: Opening) -> i64 {
        o.cells().first().map_or(0, |&c| self.stands_to(c))
    }

    /// Raise and lower the pools that mouths work, or look for them.
    fn work_pools(&mut self, p: &mut Plumber, solid: &mut Solid) {
        let mut order: Vec<Opening> = (p.mouths.iter())
            .filter(|(_, m)| m.filled.max(m.drained) == Some(self.ticks) || m.held >= CELL)
            .map(|(o, _)| *o)
            .collect();
        order.sort_unstable_by_key(|o| (o.at.to_array(), o.dir as u8));
        let mut work = Work::new(self.ticks);
        self.flow.keep = !order.is_empty();
        let n = order.len();
        for k in 0..n {
            let o = order[(k + p.turn) % n];
            let Some(m) = p.mouths.get_mut(&o) else {
                continue;
            };
            let At::Open { cell, .. } = m.at else {
                m.fill.forget(&mut p.pools);
                m.drain.forget(&mut p.pools);
                continue;
            };
            let ticks = self.ticks;
            let recent = |t: Option<u64>| t.is_some_and(|t| ticks - t < 2 * IDLE);
            let does = [(recent(m.filled), true), (recent(m.drained), false)];
            for (_, fill) in does.into_iter().filter(|d| d.0) {
                let side = pool::Side {
                    pool: if fill { &mut m.fill } else { &mut m.drain },
                    fill,
                    cell,
                    held: &mut m.held,
                };
                self.work_pool(side, &mut p.pools, &mut work, solid);
            }
        }
        self.signals_unsaved |= work.moved;
        p.wants.extend(work.wants);
    }

    /// Water of tanks that are gone runs out where they stood.
    fn spill(&mut self, p: &mut Plumber, solid: &mut Solid) {
        for s in std::mem::take(&mut p.spills) {
            let mut left = s.amount;
            for c in cells(s.at) {
                left = self.pour(solid, c, left);
            }
            // (Something else is there now: over it.)
            let (x, y, z) = cells(s.at).last().unwrap_or_default();
            for up in 1..=STACK {
                left = self.pour(solid, (x, y + up, z), left);
            }
            if left > 0 {
                log::warn!(
                    "{left} steps of a tank's water found no room at {}",
                    s.at.min
                );
            }
            self.signals_unsaved = true;
        }
    }

    /// Put `amount` of water into cell `c`, to run on from there. What
    /// there's no room for is left.
    fn pour(&mut self, solid: &mut Solid, c: Cell, amount: i64) -> i64 {
        if amount == 0 || self.blocked(solid, c) {
            return amount;
        }
        let (a, natural, fluid) = self.held(c);
        if natural && fluid == Fluid::Water {
            return 0;
        }
        if a > 0 && fluid != Fluid::Water {
            return amount;
        }
        let n = amount.min(CELL - a);
        if n > 0 {
            self.hold(c, a + n, Fluid::Water);
            self.flow.wake(c);
        }
        amount - n
    }

    /// What's still in mouths that are gone, or joined to something since,
    /// runs out there; and those with nothing in them are forgotten.
    fn tidy(&mut self, p: &mut Plumber, solid: &mut Solid) {
        if !self.ticks.is_multiple_of(IDLE) {
            return;
        }
        let ticks = self.ticks;
        let idle = |m: &Mouth| {
            let last = m.filled.max(m.drained).max(m.looked);
            last.is_none_or(|t| ticks - t > 4 * IDLE)
        };
        p.mouths.retain(|_, m| {
            let stays = m.held > 0 || !idle(m);
            if idle(m) {
                m.fill.forget(&mut p.pools);
                m.drain.forget(&mut p.pools);
            }
            stays
        });
        let gone: Vec<Opening> = (p.mouths.iter())
            .filter(|(o, m)| m.held > 0 && idle(m) && self.grid.is_gone(o))
            .map(|(o, _)| *o)
            .collect();
        for o in gone {
            let Some(c) = o.cells().first().copied() else {
                continue;
            };
            if !self.loaded.contains(&crate::flow::section_of(c)) {
                p.wants.push(crate::flow::section_of(c));
                continue;
            }
            let Some(m) = p.mouths.get_mut(&o) else {
                continue;
            };
            for up in 0..STACK {
                m.held = self.pour(solid, (c.0, c.1 + up, c.2), m.held);
            }
            self.signals_unsaved = true;
        }
    }
}

/// How high (steps) the water in the tank at `p` stands.
fn tank_top(p: I64Vec3, f: Fixture, amount: i64) -> i64 {
    (p.y + FOOT as i64) * Q + amount / area(Holder::Tank(p, f))
}

#[cfg(test)]
impl Plumber {
    /// How much is in mouths.
    pub fn waiting(&self) -> i64 {
        self.mouths.values().map(|m| m.held).sum()
    }
}
