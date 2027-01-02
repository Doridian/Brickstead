//! Water that runs (`water.rs` in common for how it's kept). Water lives
//! in cells a stud across and a plate high, each holding up to a plate of
//! it (`CELL` steps of a sixteenth of a unit) at its bottom. Each tick
//! the cells that may move are worked through a few times (`ROUNDS`), all of
//! them as often, so a great river runs as fast as a brook does. Only with
//! more of them than a tick has time for (`BUDGET`) do they take turns:
//!
//! - Loose water that lands on natural water joins it, so natural water
//!   is a sink as well as a source; natural water doesn't spill over
//!   natural water lower down (a river's falls stay put when stirred).
//! - Water falls into the cell under it, half of what it holds a round
//!   (as far as that has room), so a stream pouring down holds steady.
//! - What rests on something (a brick or a full cell) and has no speed
//!   to speak of spreads to the cells beside it that hold less: a fifth of
//!   the difference to each (at least a step where it's two or more
//!   higher), so a pool levels
//!   out to within a step a column, a spill runs on until it's a film,
//!   and water running on for ever (out of a river) settles into a
//!   steady stream. Loose water that would spread onto natural water
//!   lower down goes straight into it.
//! - Water that runs has speed, which it keeps (`flow/running.rs`): it
//!   gathers that down slopes and loses it to its bed, and runs on by it. The
//!   faster it is the less it spreads to the sides, and walls turn it, so
//!   it goes round and round in a funnel. Falling it keeps it too.
//! - Natural water (seas, lakes) never runs dry: what leaves it is made
//!   good, as in a sandbox game's infinite sea. So a hole dug beside the
//!   sea floods up to the sea's level, but the sea stays put. Nor does it run
//!   out over more of it a little lower down (`water::LEAP`): a brook comes down
//!   its steps as the land made it, whoever stirs it.
//!
//! Springs and drains (`power::Tap`) work the cell on top of them each
//! tick they run (`Grid::taps` keeps those, so nothing else is looked
//! at): a spring tops it up with loose water, which then runs as any
//! does, and a drain empties it (the water's gone) and wakes the cells
//! round it to run in. Neither touches natural water: a spring under the
//! sea has nothing to do, and a drain can't empty it.
//!
//! The other fluids (`water::Fluid`) fall by the same rules. Lava is thick
//! and creeps (`flow/creeping.rs`), a round now and then (`LAVA_PACE`). Aether is upside down: it rises, rests
//! against what's over it, held at its cell's top, and pools under
//! ceilings; rising with nothing over it, it's gone after `water::RISE`.
//! One fluid doesn't go into a cell with another in it: where they touch,
//! one hardens (`quench.rs`).
//!
//! A cell that moves water wakes the cells round it; one that doesn't
//! sleeps. Water at rest never climbs (no pressure), so a dry room under the sea
//! stays dry until it's breached. Each tick's changes go out to players
//! a section at a time (`ServerMsg::Water`).

mod cells;
mod creeping;
mod running;

use std::collections::{BTreeSet, VecDeque};

use brickstead_common::lattice::{
    SECTION_SIZE, SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox,
};
use brickstead_common::power::Tap;
use brickstead_common::protocol::{ServerMsg, WaterColumn};
use brickstead_common::quick::{Map, Set};
use brickstead_common::section::BrickFlags;
use brickstead_common::water::{CELL, COLS, Fluid, Q, RISE};
use brickstead_common::world::Brick;
use glam::{DVec3, I64Vec3, IVec3};

use crate::Server;
use crate::physics::{Change, soft, world_boxes};
use crate::quench::Meets;

use cells::{Cells, Held, Land};

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;
/// Most cells worked through a tick, counting each as often as it is.
const BUDGET: usize = 12_288;
/// How often each is, at most: with this many plates a tick water falls at
/// some five metres a second.
const ROUNDS: usize = 4;
/// Players are told what changed every so many ticks: they draw it moving
/// on from one to the next.
const TELL: u32 = 2;
/// How much of the difference (of 256) goes to a cell beside.
const SPREADS: i64 = 51;
/// Water no deeper than this (steps) that has come to rest and that nothing
/// feeds dries up after so many ticks, and from there on down. Running off
/// anything leaves a film, as what's less than two steps higher doesn't run: a
/// slide or a stair would look wet for ever.
const DRIES: i64 = 11;
const DRYING: u32 = 60;
/// How near (units) somebody has to be to any of where they run for the land's
/// own springs to run. The slides within that take 3.2 ms of a tick in the mean
/// of nine places in the pools, 3.6 at the busiest
/// (`what_slides_in_the_pools_cost`).
const WITHIN: f64 = 1600.0;
/// Every so many ticks a section that a spring near somebody runs in is
/// loaded, for it to run by the time one gets there.
const LOOKS: u32 = 3;
/// Most cells waiting: a breach into a huge dry space floods it bit by bit.
const MAX_WAITING: usize = 200_000;
/// Cells said to run in one message; the rest of a section's with the next.
/// (All 655,360 would be 2 MB, and a message may have one.)
const MOST_RUNS: usize = 200_000;

/// In this many ticks lava moves on twice, a round in the last of them and one
/// halfway there. Players are told of it, and it hardens, once in so many.
const LAVA_PACE: u32 = 5;

/// A cell: stud column x, plate layer, stud column z.
pub(crate) type Cell = (i64, i64, i64);

/// Whether each cell looked at has something in the way of water, by the
/// section it's in.
pub(crate) type Solid = Map<SectionPos, Map<Cell, bool>>;

/// Most of them remembered.
const MOST_SOLID: usize = 1 << 19;

/// Cells waiting to be worked through, and the columns changed this tick
/// (per section, section-local), to send.
#[derive(Default)]
pub struct Flow {
    queue: VecDeque<Cell>,
    /// Those others woke since the last tick.
    woken: Set<Cell>,
    cells: Cells,
    /// Thin water at rest, and when each is looked at to see if it dries.
    films: VecDeque<(u32, Cell)>,
    filmed: Set<Cell>,
    /// Beside and under what has dried up: that may be next.
    drier: Vec<Cell>,
    /// Sections whose bricks others changed since the last tick.
    doubtful: Set<SectionPos>,
    /// Columns whose water others changed since the last tick.
    stale: Vec<(SectionPos, (usize, usize))>,
    /// Those of them with lava in, till it's run again; and ticks so far.
    slow: Vec<Cell>,
    tick: u32,
    /// Where two fluids touch (`quench.rs`).
    pub(crate) meets: Meets,
    /// Kept from tick to tick: looking takes most of the time.
    pub(crate) solid: Solid,
    /// Where what the springs give runs, as the land has it, and that's all of
    /// it: those of slides go on for a few sections.
    courses: Map<Cell, Vec<DVec3>>,
    /// Whether to keep it though nothing's running: a pool's being worked.
    pub(crate) keep: bool,
    changed: Map<SectionPos, BTreeSet<(usize, usize)>>,
    /// The same for lava, till players are told.
    later: Map<SectionPos, BTreeSet<(usize, usize)>>,
    /// Sections whose bricks changed since pools were last looked at
    /// (`plumbing.rs`).
    pub(crate) news: Vec<SectionPos>,
    /// Sections' water sent so far (to see when it's still).
    #[cfg(test)]
    pub sent: u64,
}

impl Flow {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
            && self.woken.is_empty()
            && self.slow.is_empty()
            && self.meets.is_empty()
            && self.changed.is_empty()
            && self.later.is_empty()
    }

    /// Section `pos` was loaded or unloaded.
    pub fn came_or_went(&mut self, pos: SectionPos) {
        self.cells.forget(pos);
        self.bricks_changed(pos);
    }

    /// The bricks of section `pos` changed.
    pub fn bricks_changed(&mut self, pos: SectionPos) {
        if self.news.last() != Some(&pos) {
            self.news.push(pos);
        }
        // They may reach into those after it.
        for k in 0..8 {
            let on = IVec3::new(k & 1, k >> 1 & 1, k >> 2);
            self.solid.remove(&SectionPos(pos.0 + on));
            self.doubtful.insert(SectionPos(pos.0 + on));
        }
    }

    /// Whether so much is about to run that it takes a good part of a tick.
    pub fn is_busy(&self) -> bool {
        self.queue.len() * ROUNDS > BUDGET / 2
    }

    /// Whether it's lava's turn in the next tick it runs.
    pub(crate) fn lava_next(&self) -> bool {
        self.tick.wrapping_add(1).is_multiple_of(LAVA_PACE)
    }

    pub(crate) fn wake(&mut self, c: Cell) {
        if self.queue.len() + self.woken.len() < MAX_WAITING {
            self.woken.insert(c);
        }
    }
}

pub(crate) fn section_of(c: Cell) -> SectionPos {
    SectionPos::containing(I64Vec3::new(c.0 * STUD, c.1 * PLATE, c.2 * STUD))
}

pub(crate) fn cell_box(c: Cell) -> WorldBox {
    let min = I64Vec3::new(c.0 * STUD, c.1 * PLATE, c.2 * STUD);
    WorldBox {
        min,
        max: min + I64Vec3::new(STUD, PLATE, STUD),
    }
}

/// The cells a box meets.
pub(crate) fn cells(b: WorldBox) -> impl Iterator<Item = Cell> {
    let (x0, x1) = (b.min.x.div_euclid(STUD), (b.max.x - 1).div_euclid(STUD));
    let (y0, y1) = (b.min.y.div_euclid(PLATE), (b.max.y - 1).div_euclid(PLATE));
    let (z0, z1) = (b.min.z.div_euclid(STUD), (b.max.z - 1).div_euclid(STUD));
    (y0..=y1).flat_map(move |y| (z0..=z1).flat_map(move |z| (x0..=x1).map(move |x| (x, y, z))))
}

pub(crate) const BESIDE: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

impl Server {
    /// `b` left the world (or will have by the time the cells are worked
    /// through): water may run into where it was.
    pub(crate) fn flow_into(&mut self, b: &Brick) {
        for bx in self.boxes_of(b) {
            self.stir(bx);
        }
    }

    /// Wake the cells of section `pos` holding loose water: it was saved
    /// as it was, maybe still running (where water was running isn't
    /// saved), so it runs on from there; what's settled sleeps again.
    pub(crate) fn wake_loose(&mut self, pos: SectionPos) {
        let o = pos.origin();
        let (x0, z0) = (o.x.div_euclid(STUD), o.z.div_euclid(STUD));
        let (lo, hi) = (o.y * Q, (o.y + SECTION_SIZE as i64) * Q);
        for z in z0..z0 + COLS as i64 {
            for x in x0..x0 + COLS as i64 {
                for (a, b, natural, _) in self.world.fluid_spans(x, z, lo, hi) {
                    if natural {
                        continue;
                    }
                    for y in a.div_euclid(CELL)..=(b - 1).div_euclid(CELL) {
                        self.flow.wake((x, y, z));
                    }
                }
            }
        }
    }

    /// Have the thin water in section `pos`, just loaded, looked at to see if
    /// it dries: it was let go of before it had.
    pub(crate) fn find_films(&mut self, pos: SectionPos) {
        let Some(section) = self.world.section(pos) else {
            return;
        };
        let o = pos.origin();
        for (x, z) in (0..COLS).flat_map(|z| (0..COLS).map(move |x| (x, z))) {
            let spans = section.water().column(x, z);
            for s in spans.iter().filter(|s| !s.natural) {
                if (s.hi - s.lo) as i64 > DRIES || self.flow.films.len() >= MAX_WAITING {
                    continue;
                }
                let c = (
                    o.x.div_euclid(STUD) + x as i64,
                    o.y.div_euclid(PLATE) + s.lo as i64 / CELL,
                    o.z.div_euclid(STUD) + z as i64,
                );
                if self.flow.filmed.insert(c) {
                    self.flow.films.push_back((self.flow.tick, c));
                }
            }
        }
    }

    /// Wake the loose water of the sections round `pos`, just loaded, where
    /// it touches it: it stopped there, as it would at a wall.
    pub(crate) fn wake_beside(&mut self, pos: SectionPos) {
        let layers = SECTION_SIZE as i64 / PLATE;
        let ways = [IVec3::X, IVec3::Y, IVec3::Z];
        for way in ways.into_iter().flat_map(|w| [w, -w]) {
            let beside = SectionPos(pos.0 + way);
            let Some(section) = self.world.section(beside) else {
                continue;
            };
            let o = beside.origin();
            let (x0, y0, z0) = (
                o.x.div_euclid(STUD),
                o.y.div_euclid(PLATE),
                o.z.div_euclid(STUD),
            );
            // Its side towards `pos`.
            let side = |way: i32, n: usize| match way {
                1 => 0..1,
                -1 => n - 1..n,
                _ => 0..n,
            };
            let within = side(way.y, layers as usize);
            let mut touching = Vec::new();
            for z in side(way.z, COLS) {
                for x in side(way.x, COLS) {
                    let spans = section.water().column(x, z);
                    for s in spans.iter().filter(|s| !s.natural) {
                        let (from, to) = (s.lo as i64 / CELL, (s.hi as i64 - 1) / CELL);
                        let cells = from.max(within.start as i64)..=to.min(within.end as i64 - 1);
                        touching.extend(cells.map(|y| (x0 + x as i64, y0 + y, z0 + z as i64)));
                    }
                }
            }
            for c in touching {
                self.flow.wake(c);
            }
        }
    }

    /// Wake the cells in and round `b`: something there changed.
    pub(crate) fn stir(&mut self, b: WorldBox) {
        let grown = WorldBox {
            min: b.min - I64Vec3::new(STUD, PLATE, STUD),
            max: b.max + I64Vec3::new(STUD, PLATE, STUD),
        };
        // (Nearly always there's nothing about that could run, and a
        // plate has 300 cells in and round it.)
        let dry = |pos| {
            let section = self.world.section(pos);
            self.loaded.contains(&pos) && section.is_none_or(|s| s.water().is_empty())
        };
        let (lo, hi) = (
            SectionPos::containing(grown.min).0,
            SectionPos::containing(grown.max - 1).0,
        );
        let mut round = (lo.z..=hi.z).flat_map(|z| {
            (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| IVec3::new(x, y, z)))
        });
        if round.all(|p| dry(SectionPos(p))) {
            return;
        }
        for c in cells(grown) {
            self.flow.wake(c);
        }
    }

    /// Take the water out of where `b` goes: it's pushed aside (and
    /// gone). Sent with the tick's other water.
    pub(crate) fn dry(&mut self, b: &Brick) {
        for bx in self.boxes_of(b) {
            for z in bx.min.z.div_euclid(STUD)..=(bx.max.z - 1).div_euclid(STUD) {
                for x in bx.min.x.div_euclid(STUD)..=(bx.max.x - 1).div_euclid(STUD) {
                    let changed = self.world.set_water(x, z, bx.min.y * Q, bx.max.y * Q, &[]);
                    self.water_changed(x, z, changed);
                }
            }
        }
        self.send_water();
    }

    /// Whether there's water (or lava) anywhere in `b`.
    pub(crate) fn is_wet(&self, b: WorldBox) -> bool {
        cells(b).any(|(x, _, z)| {
            (self
                .world
                .fluid_spans(x, z, b.min.y * Q, b.max.y * Q)
                .iter())
            .any(|&(.., fluid)| !fluid.rises())
        })
    }

    pub(crate) fn water_changed(&mut self, x: i64, z: i64, sections: Vec<SectionPos>) {
        let side = COLS as i64;
        let col = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        for s in sections {
            self.flow.stale.push((s, col));
            self.flow.changed.entry(s).or_default().insert(col);
        }
    }

    /// How much cell `c` holds (steps), whether it's natural, and of what.
    pub(crate) fn held(&self, c: Cell) -> (i64, bool, Fluid) {
        // (A cell lies in one section. This is asked ten times a cell: no
        // list's made of what's in it.)
        let Some(section) = self.world.section(section_of(c)) else {
            return (0, false, Fluid::Water);
        };
        let side = COLS as i64;
        let (x, z) = (c.0.rem_euclid(side) as usize, c.2.rem_euclid(side) as usize);
        let base = (c.1 * CELL).rem_euclid(SECTION_SIZE as i64 * Q);
        (section.water().column(x, z).iter())
            .map(|s| (s, (s.hi as i64).min(base + CELL) - (s.lo as i64).max(base)))
            .filter(|&(_, amount)| amount > 0)
            .fold((0, false, Fluid::Water), |(a, n, _), (s, amount)| {
                (a + amount, n || s.natural, s.fluid)
            })
    }

    /// Set cell `c` to hold `amount` of loose `fluid`, at its bottom (one
    /// that rises, at its top).
    pub(crate) fn hold(&mut self, c: Cell, amount: i64, fluid: Fluid) {
        let base = c.1 * CELL;
        let amount = amount.clamp(0, CELL);
        let from = if fluid.rises() {
            base + CELL - amount
        } else {
            base
        };
        let spans = [(from, from + amount, false, fluid)];
        let changed = self.world.set_fluid(c.0, c.2, base, base + CELL, &spans);
        self.water_changed(c.0, c.2, changed);
    }

    /// Whether water can't go into cell `c`: a brick fills some of it, or
    /// it's not loaded.
    pub(crate) fn blocked(&self, solid: &mut Solid, c: Cell) -> bool {
        let section = section_of(c);
        let solid = solid.entry(section).or_default();
        if let Some(&s) = solid.get(&c) {
            return s;
        }
        let s = !self.loaded.contains(&section) || {
            let cell = cell_box(c);
            let mut hit = false;
            self.world.query(&self.reg, cell, |_, b| {
                // (Water runs through grass.)
                hit = hit
                    || !soft(&self.reg, &b)
                        && world_boxes(&self.reg, &b)
                            .any(|x| x.min.cmplt(cell.max).all() && x.max.cmpgt(cell.min).all());
            });
            hit
        };
        solid.insert(c, s);
        s
    }

    /// Whether `fluid` can't go into cell `c`: it's `blocked`, or there's
    /// another in it.
    fn closed(&self, solid: &mut Solid, c: Cell, fluid: Fluid) -> bool {
        let (a, _, f) = self.held(c);
        (a > 0 && f != fluid) || self.blocked(solid, c)
    }

    /// Springs and drains work the cells on top of them: a spring fills
    /// its cell where it isn't full, a drain empties its own. A full
    /// spring costs a look at its cell. Run before [`flow`](Self::flow),
    /// which runs and sends what they did.
    pub(crate) fn taps(&mut self) {
        if self.grid.taps().is_empty() {
            return;
        }
        let taps: Vec<(Tap, Cell)> = self
            .grid
            .taps()
            .values()
            .map(|&(t, c)| (t, (c.x, c.y, c.z)))
            .collect();
        if self.flow.tick.is_multiple_of(LOOKS) {
            self.follow_springs(&taps);
            self.load_springs(&taps);
        }
        let mut solid = std::mem::take(&mut self.flow.solid);
        for (t, c) in taps {
            if self.rests(c) {
                continue;
            }
            let (a, natural, fluid) = self.held(c);
            if natural {
                continue;
            }
            match t {
                Tap::Spring if a < CELL && !self.closed(&mut solid, c, Fluid::Water) => {
                    self.hold(c, CELL, Fluid::Water);
                    self.flow.wake(c);
                }
                Tap::Drain if a > 0 => {
                    self.hold(c, 0, fluid);
                    self.stir(cell_box(c));
                }
                _ => {}
            }
        }
        self.flow.solid = solid;
    }

    /// Find out where new ones run to, and forget those that are gone.
    fn follow_springs(&mut self, taps: &[(Tap, Cell)]) {
        let courses = &mut self.flow.courses;
        for &(t, c) in taps {
            if t == Tap::Spring && !courses.contains_key(&c) {
                let at = cell_box(c).min - I64Vec3::Y * PLATE;
                courses.insert(c, self.wg.course(at));
            }
        }
        if courses.len() > taps.len() {
            let all: Set<Cell> = taps.iter().map(|t| t.1).collect();
            courses.retain(|c, _| all.contains(c));
        }
    }

    /// Have the next section made that water from a spring near somebody runs
    /// in, the nearest first: its own, that under it, and those its slide goes
    /// through. Only what's right
    /// beside players is loaded otherwise, and a slide further off would be
    /// seen to be dry. (One at a time: a saved one is read right here.)
    fn load_springs(&mut self, taps: &[(Tap, Cell)]) {
        let next = (taps.iter())
            .filter(|(t, _)| *t == Tap::Spring)
            .filter_map(|&(_, c)| {
                let own = section_of(c);
                let under = SectionPos(own.0 - IVec3::Y);
                let course = self.flow.courses.get(&c).into_iter().flatten();
                let on = course.map(|p| SectionPos::containing(p.floor().as_i64vec3()));
                let missing =
                    ([own, under].into_iter().chain(on)).find(|p| !self.loaded.contains(p))?;
                let far = self.how_near(c).filter(|far| *far < WITHIN)?;
                Some((far, missing))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, pos)) = next {
            self.is_ready(pos);
        }
    }

    /// How far whoever's nearest to cell `c`, or to where what a spring under it
    /// gives runs, is from that, along the axis where that's most (units).
    fn how_near(&self, c: Cell) -> Option<f64> {
        let at = cell_box(c).min.as_dvec3();
        let all = self.clients.iter().filter_map(|c| c.pos);
        let on = self.flow.courses.get(&c);
        let on = || on.into_iter().flatten().copied().chain([at]);
        all.flat_map(|p| on().map(move |at| (p - at).abs().max_element()))
            .min_by(f64::total_cmp)
    }

    /// Whether the spring under cell `c` is the land's own and nobody's near, or
    /// what it runs down isn't all loaded: there would be holes in that.
    /// (Those that people put up always run: others may see that from afar,
    /// or wait for what it fills.)
    fn rests(&self, c: Cell) -> bool {
        let course = self.flow.courses.get(&c).into_iter().flatten();
        let mut on = course.map(|p| SectionPos::containing(p.floor().as_i64vec3()));
        let whole = on.all(|p| self.loaded.contains(&p));
        if whole && self.how_near(c).is_some_and(|far| far < WITHIN) {
            return false;
        }
        let at = cell_box(c);
        let under = WorldBox {
            min: at.min - I64Vec3::Y,
            max: at.max.with_y(at.min.y),
        };
        let mut lands = false;
        self.world.query(&self.reg, under, |_, b| {
            lands |= b.flags.contains(BrickFlags::NATURAL);
        });
        lands
    }

    /// Work through the cells that are waiting, then tell players what
    /// changed.
    pub(crate) fn flow(&mut self) {
        let mut flow = std::mem::take(&mut self.flow);
        let waits = !flow.queue.is_empty() || !flow.woken.is_empty() || !flow.slow.is_empty();
        let still = !waits && !flow.keep;
        if still || flow.solid.values().map(Map::len).sum::<usize>() > MOST_SOLID {
            flow.solid.clear();
        }
        flow.tick = flow.tick.wrapping_add(1);
        let lava = flow.tick.is_multiple_of(LAVA_PACE);
        for (pos, col) in std::mem::take(&mut flow.stale) {
            flow.cells.reread(&self.world, pos, col);
        }
        flow.doubtful.drain().for_each(|p| flow.cells.doubt(p));
        if still || flow.cells.is_full() {
            flow.cells.clear();
        }
        let land = Land {
            world: &self.world,
            reg: &self.reg,
            loaded: &self.loaded,
        };
        let mut run = Running {
            land,
            cells: &mut flow.cells,
            next: &mut flow.queue,
            met: Vec::new(),
            round: flow.tick as i64 * ROUNDS as i64,
            hot: false,
            crept: Vec::new(),
        };
        // (Sorted, as what's woken comes out of a set.)
        let mut woken: Vec<Cell> = flow.woken.drain().collect();
        woken.sort_unstable();
        let creeps = matches!(flow.tick % LAVA_PACE, 0 | 2);
        if creeps {
            woken.append(&mut flow.slow);
        }
        woken.into_iter().for_each(|c| run.wake(c));
        while let Some(&(at, c)) = flow.films.front() {
            if flow.tick.wrapping_sub(at) < DRYING {
                break;
            }
            flow.films.pop_front();
            flow.filmed.remove(&c);
            flow.drier.push(c);
        }
        for c in std::mem::take(&mut flow.drier) {
            if run.is_left(c) {
                run.hold(c, 0, Fluid::Water);
                run.wake_round(c);
                let (x, y, z) = c;
                for (dx, dz) in BESIDE {
                    flow.drier.push((x + dx, y, z + dz));
                    flow.drier.push((x + dx, y - 1, z + dz));
                }
            }
        }
        let mut budget = BUDGET;
        let hot = lava && !self.hot.is_empty();
        for round in 1..=ROUNDS {
            run.round += 1;
            run.hot = hot && round == 1;
            let creeps = creeps && round == 1;
            for _ in 0..run.next.len().min(budget) {
                let Some(c) = run.next.pop_front() else {
                    break;
                };
                budget -= 1;
                run.cells.work(land, c);
                if !creeps && matches!(run.cells.held(land, c), (1.., _, Fluid::Lava)) {
                    flow.slow.push(c);
                    continue;
                }
                let moved = run.step(c);
                if moved {
                    run.wake_round(c);
                }
                if flow.films.len() < MAX_WAITING {
                    for c in run.films(c, moved).into_iter().flatten() {
                        if flow.filmed.insert(c) {
                            flow.films.push_back((flow.tick, c));
                        }
                    }
                }
            }
        }
        let (met, crept) = (run.met, run.crept);
        let (changed, later) = (&mut flow.changed, &mut flow.later);
        (flow.cells).settle(&mut self.world, |pos, col, lava| {
            let into = if lava { &mut *later } else { &mut *changed };
            into.entry(pos).or_default().insert(col);
        });
        let moved = if lava {
            std::mem::take(later)
        } else {
            Map::default()
        };
        for (pos, cols) in &moved {
            changed.entry(*pos).or_default().extend(cols);
        }
        if flow.queue.is_empty() && flow.slow.is_empty() {
            // (Others may change the world before it's asked again.)
            flow.cells.clear();
        }
        self.flow = flow;
        if hot {
            let moved =
                (moved.into_iter()).flat_map(|(p, cols)| cols.into_iter().map(move |c| (p, c)));
            let cells = moved.flat_map(|(pos, col)| self.lava_in(pos, col));
            let cells = cells.collect();
            self.hot.all_moved(cells, self.ticks);
            self.hot.still_run(&crept, self.ticks);
        }
        for (a, b) in met {
            self.meet(a, b);
        }
        if self.flow.tick.is_multiple_of(TELL) || lava {
            self.send_water();
        }
        if lava {
            self.quench();
            self.send_water();
        }
    }

    /// Have how the water of section `pos` runs sent with the next that
    /// changed: somebody just got the section, which doesn't say.
    pub(crate) fn tell_runs(&mut self, pos: SectionPos) {
        let water = self.world.section(pos).map(|s| s.water());
        if let Some(w) = water.filter(|w| w.running().next().is_some()) {
            let changed = self.flow.changed.entry(pos).or_default();
            changed.extend(w.running());
        }
    }

    /// Send the water changed since the last time, a section at a time.
    pub(crate) fn send_water(&mut self) {
        let changed = std::mem::take(&mut self.flow.changed);
        if !changed.is_empty() {
            self.lift_sleepers(&changed);
        }
        for (pos, mut cols) in changed {
            let Some(section) = self.world.section(pos) else {
                continue;
            };
            let mut runs = 0;
            let later = cols.extract_if(.., |&(x, z)| {
                runs += section.water().runs(x, z).len();
                runs > MOST_RUNS
            });
            let later: Vec<_> = later.collect();
            if !later.is_empty() {
                self.flow.changed.entry(pos).or_default().extend(later);
            }
            #[cfg(test)]
            {
                self.flow.sent += 1;
            }
            let from_version = section.version();
            let columns: Vec<WaterColumn> = cols
                .iter()
                .map(|&(x, z)| WaterColumn::of(section.water(), x, z))
                .collect();
            self.world.set_version(pos, from_version + 1);
            let min = |f: fn(&(usize, usize)) -> usize| cols.iter().map(f).min().unwrap_or(0);
            let max = |f: fn(&(usize, usize)) -> usize| cols.iter().map(f).max().unwrap_or(0);
            let at = |x: usize, y: i64, z: usize| {
                pos.origin() + I64Vec3::new(x as i64 * STUD, y, z as i64 * STUD)
            };
            let wet = WorldBox {
                min: at(min(|c| c.0), 0, min(|c| c.1)),
                max: at(max(|c| c.0) + 1, SECTION_SIZE as i64, max(|c| c.1) + 1),
            };
            self.physics
                .note_change(pos, from_version, Change::Water(wet));
            self.modified.insert(pos);
            self.unsaved.insert(pos);
            let col = brickstead_common::layer::slab(pos);
            self.note_built(pos);
            for c in self.clients.iter_mut() {
                if c.sent.contains_key(&col) {
                    c.send(ServerMsg::Water {
                        section: pos,
                        from_version,
                        columns: columns.clone(),
                    });
                }
            }
        }
    }
}

/// Water at work: what it runs through, and what it wakes.
struct Running<'a> {
    land: Land<'a>,
    cells: &'a mut Cells,
    next: &'a mut VecDeque<Cell>,
    /// Where two fluids touch.
    met: Vec<((Cell, Held), (Cell, Held))>,
    /// Counts on from tick to tick.
    round: i64,
    /// Whether what lava goes on is noted, and where it did.
    hot: bool,
    crept: Vec<Cell>,
}

impl Running<'_> {
    fn wake(&mut self, c: Cell) {
        if self.next.len() < MAX_WAITING && self.cells.wait(self.land, c) {
            self.next.push_back(c);
        }
    }

    /// What's in `c` moved: it may again, and so may what's over, under and
    /// beside it, as there's less in it. (Where there's more than there was
    /// nothing runs that didn't.)
    fn wake_round(&mut self, c: Cell) {
        let (x, y, z) = c;
        self.wake(c);
        self.wake((x, y + 1, z));
        self.wake((x, y - 1, z));
        for (dx, dz) in BESIDE {
            self.wake((x + dx, y, z + dz));
        }
    }

    /// What's only a film (`is_left`) for `c` having moved: itself if it
    /// didn't, or, if it has run dry, what lies a step down beside it.
    fn films(&mut self, c: Cell, moved: bool) -> [Option<Cell>; 4] {
        if moved && self.held(c).0 > 0 {
            return [None; 4];
        }
        let (x, y, z) = c;
        let of = |(dx, dz)| if moved { (x + dx, y - 1, z + dz) } else { c };
        let n = if moved { BESIDE.len() } else { 1 };
        let mut out = [None; 4];
        for (out, to) in out.iter_mut().zip(BESIDE.map(of)).take(n) {
            *out = self.is_left(to).then_some(to);
        }
        out
    }

    fn held(&mut self, c: Cell) -> Held {
        self.cells.held(self.land, c)
    }

    fn hold(&mut self, c: Cell, amount: i64, fluid: Fluid) {
        self.cells.hold(self.land, c, amount, fluid);
    }

    /// Whether what's in cell `c` is only a film of water that nothing feeds:
    /// there's no more of it beside it, and none over that. (So it's gone
    /// from its highest on, and what a spring keeps wet stays.)
    fn is_left(&mut self, c: Cell) -> bool {
        let (x, y, z) = c;
        let (a, natural, fluid) = self.held(c);
        if !(1..=DRIES).contains(&a) || natural || fluid != Fluid::Water {
            return false;
        }
        self.held((x, y + 1, z)).0 == 0
            && BESIDE.into_iter().all(|(dx, dz)| {
                let (x, z) = (x + dx, z + dz);
                self.held((x, y, z)).0 <= a && self.held((x, y + 1, z)).0 == 0
            })
    }

    /// Whether what's in cell `c`, `mine`, can't go into `n`: it's blocked,
    /// or there's another fluid in it, and they've met.
    fn shut(&mut self, mine: (Cell, Held), n: Cell) -> bool {
        let at = self.cells.place(self.land, n);
        let other = self.cells.held_at(at);
        self.keeps_out(mine, (n, other)) || self.cells.blocked_at(self.land, n, at)
    }

    /// Whether what's in `other` keeps `mine` out: it's another fluid, and
    /// they've met.
    fn keeps_out(&mut self, mine: (Cell, Held), other: (Cell, Held)) -> bool {
        let out = other.1.0 > 0 && other.1.2 != mine.1.2;
        if out {
            self.met.push((mine, other));
        }
        out
    }

    /// Whether the aether in cell `c` has risen as far as it can: the
    /// column of it up to here is `RISE` tall.
    fn risen(&mut self, c: Cell) -> bool {
        let most = RISE * Q - CELL;
        let mut tall = 0;
        for down in 0.. {
            let (a, _, fluid) = self.held((c.0, c.1 - down, c.2));
            if a == 0 || fluid != Fluid::Aether || tall > most {
                break;
            }
            // (Each hangs from its cell's top.)
            tall = down * CELL + a;
        }
        tall > most
    }

    /// Move what's in cell `c`: down (aether, up), then aside. Returns
    /// whether any moved.
    fn step(&mut self, c: Cell) -> bool {
        let (mut a, natural, fluid) = self.held(c);
        if a == 0 || self.cells.blocked(self.land, c) {
            return false;
        }
        let mut moved = false;
        let nature = running::nature(fluid);
        let (x, y, z) = c;
        // Which way it falls: "below" is above for what rises.
        let fall = if fluid.rises() { 1 } else { -1 };
        let below = (x, y + fall, z);
        let mine = (c, (a, natural, fluid));
        let floor = if self.shut(mine, below) {
            true
        } else if fluid.rises() && self.risen(c) {
            // As high as it goes: it's gone.
            if natural {
                return false;
            }
            self.hold(c, a / 2, fluid);
            return true;
        } else {
            let (b, under_natural, _) = self.held(below);
            // Loose water that lands on natural water joins it (natural
            // water is a sink as well as a source: a pool joined to the
            // sea drains down to the sea's level).
            if b >= CELL && under_natural && !natural {
                self.hold(c, 0, fluid);
                return true;
            }
            // Half of it a round (all of the last step): a stream pouring
            // down holds as much on its way as it lets go, so it stays
            // put to look at.
            let m = ((a + 1) / 2).min(CELL - b);
            if m > 0 {
                if nature.is_some() && !under_natural {
                    let speed = self.cells.speed(self.land, c);
                    self.cells.pour(self.land, below, (b, m, fluid), speed);
                } else {
                    self.hold(below, b + m, fluid);
                }
                if !natural {
                    a -= m;
                    self.hold(c, a, fluid);
                }
                moved = true;
            }
            b + m >= CELL
        };
        if fluid != Fluid::Aether {
            self.cells.lies(self.land, c, floor);
        }
        if !floor || a == 0 {
            return moved;
        }
        if let Some(by) = nature {
            return self.run(c, (a, natural, fluid), by) || moved;
        }
        if fluid == Fluid::Lava {
            return self.creep(c, (a, natural, fluid)) || moved;
        }
        // Spread to the cells beside that hold less, lowest first, each a
        // share of the difference to what's left here.
        let mut lower = [(0, 0, false); 4];
        let mut n = 0;
        for (way, (dx, dz)) in BESIDE.into_iter().enumerate() {
            let to = (x + dx, y, z + dz);
            if self.shut(mine, to) {
                continue;
            }
            let (h, ..) = self.held(to);
            if h + 1 >= a {
                continue;
            }
            // Whether loose water put there would land on natural water and
            // join it (it goes straight in, rather than standing there a
            // round). Natural water doesn't spill out over natural water
            // lower down (a river's falls): it would only sink into it again.
            let sea = h == 0 && {
                let (b, under, f) = self.held((to.0, to.1 + fall, to.2));
                b >= CELL && under && f == fluid
            };
            if !(natural && sea) {
                lower[n] = (way, h, sea);
                n += 1;
            }
        }
        lower[..n].sort_by_key(|&(_, h, _)| h);
        let mut left = a;
        for &(way, h, sea) in &lower[..n] {
            let here = if natural { a } else { left };
            if h + 1 >= here {
                continue;
            }
            // (At least a step.)
            let t = ((here - h) * SPREADS / 256).max(1);
            if !sea {
                let to = (x + BESIDE[way].0, y, z + BESIDE[way].1);
                self.hold(to, h + t, fluid);
            }
            left -= t;
        }
        if left != a {
            if !natural {
                self.hold(c, left, fluid);
            }
            moved = true;
        }
        moved
    }
}
