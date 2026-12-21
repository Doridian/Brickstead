//! Water that runs (`water.rs` in common for how it's kept). Water lives
//! in cells a stud across and a plate high, each holding up to a plate of
//! it (`CELL` steps of a sixteenth of a unit) at its bottom. Each tick
//! the cells that may move are worked through, at most `BUDGET` of them:
//!
//! - Loose water that lands on natural water joins it, so natural water
//!   is a sink as well as a source; natural water doesn't spill over
//!   natural water lower down (a river's falls stay put when stirred).
//! - Water falls into the cell under it, half of what it holds a tick
//!   (as far as that has room), so a stream pouring down holds steady.
//! - What rests on something (a brick or a full cell) spreads to the
//!   cells beside it that hold less: a fifth of the difference to each
//!   (at least a step where it's two or more higher), so a pool levels
//!   out to within a step a column, a spill runs on until it's a film,
//!   and water running on for ever (out of a river) settles into a
//!   steady stream. Loose water that would spread onto natural water
//!   lower down goes straight into it.
//! - Natural water (seas, lakes) never runs dry: what leaves it is made
//!   good, as in a sandbox game's infinite sea. So a hole dug beside the
//!   sea floods up to the sea's level, but the sea stays put.
//!
//! Springs and drains (`power::Tap`) work the cell on top of them each
//! tick they run (`Grid::taps` keeps those, so nothing else is looked
//! at): a spring tops it up with loose water, which then runs as any
//! does, and a drain empties it (the water's gone) and wakes the cells
//! round it to run in. Neither touches natural water: a spring under the
//! sea has nothing to do, and a drain can't empty it.
//!
//! A cell that moves water wakes the cells round it; one that doesn't
//! sleeps. Water never climbs (no pressure), so a dry room under the sea
//! stays dry until it's breached. Each tick's changes go out to players
//! a section at a time (`ServerMsg::Water`).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use glam::{I64Vec3, IVec2};
use superbrick_common::lattice::{SectionPos, UNITS_PER_PLATE, UNITS_PER_STUD, WorldBox};
use superbrick_common::power::Tap;
use superbrick_common::protocol::{ServerMsg, WaterColumn};
use superbrick_common::water::{CELL, COLS, Q};
use superbrick_common::world::Brick;

use crate::Server;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;
/// Most cells worked through a tick.
const BUDGET: usize = 4096;
/// Most cells waiting: a breach into a huge dry space floods it bit by bit.
const MAX_WAITING: usize = 200_000;

/// A cell: stud column x, plate layer, stud column z.
type Cell = (i64, i64, i64);

/// Cells waiting to be worked through, and the columns changed this tick
/// (per section, section-local), to send.
#[derive(Default)]
pub struct Flow {
    queue: VecDeque<Cell>,
    waiting: HashSet<Cell>,
    changed: HashMap<SectionPos, BTreeSet<(usize, usize)>>,
    /// Sections' water sent so far (to see when it's still).
    #[cfg(test)]
    pub sent: u64,
}

impl Flow {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    fn wake(&mut self, c: Cell) {
        if self.waiting.len() < MAX_WAITING && self.waiting.insert(c) {
            self.queue.push_back(c);
        }
    }
}

fn section_of(c: Cell) -> SectionPos {
    SectionPos::containing(I64Vec3::new(c.0 * STUD, c.1 * PLATE, c.2 * STUD))
}

fn cell_box(c: Cell) -> WorldBox {
    let min = I64Vec3::new(c.0 * STUD, c.1 * PLATE, c.2 * STUD);
    WorldBox {
        min,
        max: min + I64Vec3::new(STUD, PLATE, STUD),
    }
}

/// The cells a box meets.
fn cells(b: WorldBox) -> impl Iterator<Item = Cell> {
    let (x0, x1) = (b.min.x.div_euclid(STUD), (b.max.x - 1).div_euclid(STUD));
    let (y0, y1) = (b.min.y.div_euclid(PLATE), (b.max.y - 1).div_euclid(PLATE));
    let (z0, z1) = (b.min.z.div_euclid(STUD), (b.max.z - 1).div_euclid(STUD));
    (y0..=y1).flat_map(move |y| (z0..=z1).flat_map(move |z| (x0..=x1).map(move |x| (x, y, z))))
}

const BESIDE: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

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
        let (lo, hi) = (
            o.y * Q,
            (o.y + superbrick_common::lattice::SECTION_SIZE as i64) * Q,
        );
        for z in z0..z0 + COLS as i64 {
            for x in x0..x0 + COLS as i64 {
                for (a, b, natural) in self.world.water_spans(x, z, lo, hi) {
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

    /// Wake the cells in and round `b`: something there changed.
    pub(crate) fn stir(&mut self, b: WorldBox) {
        let grown = WorldBox {
            min: b.min - I64Vec3::new(STUD, PLATE, STUD),
            max: b.max + I64Vec3::new(STUD, PLATE, STUD),
        };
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

    pub(crate) fn water_changed(&mut self, x: i64, z: i64, sections: Vec<SectionPos>) {
        let side = COLS as i64;
        let col = (x.rem_euclid(side) as usize, z.rem_euclid(side) as usize);
        for s in sections {
            self.flow.changed.entry(s).or_default().insert(col);
        }
    }

    /// How much water cell `c` holds (steps), and whether it's
    /// natural.
    fn held(&self, c: Cell) -> (i64, bool) {
        let base = c.1 * CELL;
        self.world
            .water_spans(c.0, c.2, base, base + CELL)
            .iter()
            .fold((0, false), |(a, n), &(lo, hi, natural)| {
                (a + hi - lo, n || natural)
            })
    }

    /// Set cell `c` to hold `amount` of loose water, at its bottom.
    fn hold(&mut self, c: Cell, amount: i64) {
        let base = c.1 * CELL;
        let spans = [(base, base + amount.clamp(0, CELL), false)];
        let changed = self.world.set_water(c.0, c.2, base, base + CELL, &spans);
        self.water_changed(c.0, c.2, changed);
    }

    /// Whether water can't go into cell `c`: a brick fills some of it, or
    /// it's not loaded.
    fn blocked(&self, solid: &mut HashMap<Cell, bool>, c: Cell) -> bool {
        if let Some(&s) = solid.get(&c) {
            return s;
        }
        let s = !self.loaded.contains(&section_of(c)) || {
            let cell = cell_box(c);
            let mut hit = false;
            self.world.query(&self.reg, cell, |_, b| {
                hit = hit
                    || self
                        .boxes_of(&b)
                        .iter()
                        .any(|x| x.min.cmplt(cell.max).all() && x.max.cmpgt(cell.min).all());
            });
            hit
        };
        solid.insert(c, s);
        s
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
        let mut solid = HashMap::new();
        for (t, c) in taps {
            let (a, natural) = self.held(c);
            if natural {
                continue;
            }
            match t {
                Tap::Spring if a < CELL && !self.blocked(&mut solid, c) => {
                    self.hold(c, CELL);
                    self.flow.wake(c);
                }
                Tap::Drain if a > 0 => {
                    self.hold(c, 0);
                    self.stir(cell_box(c));
                }
                _ => {}
            }
        }
    }

    /// Work through the cells that are waiting, then tell players what
    /// changed.
    pub(crate) fn flow(&mut self) {
        let mut solid = HashMap::new();
        let mut budget = BUDGET;
        while budget > 0
            && let Some(c) = self.flow.queue.pop_front()
        {
            self.flow.waiting.remove(&c);
            budget -= 1;
            if self.step_cell(&mut solid, c) {
                let (x, y, z) = c;
                self.flow.wake(c);
                self.flow.wake((x, y + 1, z));
                self.flow.wake((x, y - 1, z));
                for (dx, dz) in BESIDE {
                    self.flow.wake((x + dx, y, z + dz));
                    self.flow.wake((x + dx, y + 1, z + dz));
                }
            }
        }
        self.send_water();
    }

    /// Move cell `c`'s water: down, then aside. Returns whether any moved.
    fn step_cell(&mut self, solid: &mut HashMap<Cell, bool>, c: Cell) -> bool {
        let (mut a, natural) = self.held(c);
        if a == 0 || self.blocked(solid, c) {
            return false;
        }
        let mut moved = false;
        let (x, y, z) = c;
        let below = (x, y - 1, z);
        let floor = if self.blocked(solid, below) {
            true
        } else {
            let (b, under_natural) = self.held(below);
            // Loose water that lands on natural water joins it (natural
            // water is a sink as well as a source: a pool joined to the
            // sea drains down to the sea's level).
            if b >= CELL && under_natural && !natural {
                self.hold(c, 0);
                return true;
            }
            // Half of it a tick (all of the last step): a stream pouring
            // down holds as much on its way as it lets go, so it stays
            // put to look at.
            let m = ((a + 1) / 2).min(CELL - b);
            if m > 0 {
                self.hold(below, b + m);
                if !natural {
                    a -= m;
                    self.hold(c, a);
                }
                moved = true;
            }
            b + m >= CELL
        };
        if !floor || a == 0 {
            return moved;
        }
        // Whether loose water put in `n` would land on natural water and
        // join it (it goes straight in, rather than standing there a tick).
        let into_sea = |server: &Self, n: Cell| {
            let (b, under) = server.held((n.0, n.1 - 1, n.2));
            b >= CELL && under
        };
        // Spread to the cells beside that hold less, lowest first, each a
        // share of the difference to what's left here.
        let mut lower = Vec::new();
        for (dx, dz) in BESIDE {
            let n = (x + dx, y, z + dz);
            if self.blocked(solid, n) {
                continue;
            }
            let (h, _) = self.held(n);
            // Natural water doesn't spill out over natural water lower down
            // (a river's falls): it would only sink into it again.
            let sea = h == 0 && into_sea(self, n);
            if natural && sea {
                continue;
            }
            if h + 1 < a {
                lower.push((n, h, sea));
            }
        }
        lower.sort_by_key(|&(_, h, _)| h);
        let mut left = a;
        for (n, h, sea) in lower {
            let here = if natural { a } else { left };
            if h + 1 >= here {
                continue;
            }
            // A fifth of the difference (at least a step): gently, so
            // water running on for ever (out of a river) settles into a
            // steady stream rather than sloshing from cell to cell.
            let t = ((here - h) / 5).max(1);
            if !sea {
                self.hold(n, h + t);
            }
            left -= t;
        }
        if left != a {
            if !natural {
                self.hold(c, left);
            }
            moved = true;
        }
        moved
    }

    /// Send the water changed since the last time, a section at a time.
    pub(crate) fn send_water(&mut self) {
        for (pos, cols) in std::mem::take(&mut self.flow.changed) {
            let Some(section) = self.world.section(pos) else {
                continue;
            };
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
            self.modified.insert(pos);
            self.unsaved.insert(pos);
            let col = IVec2::new(pos.0.x, pos.0.z);
            if let Some(top) = self.tops.get_mut(&col) {
                *top = (*top).max(pos.0.y);
            }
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
