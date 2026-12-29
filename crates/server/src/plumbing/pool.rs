//! The pool a mouth opens on: found from there, a layer a plate high at a
//! time, and that layer raised or lowered all at once, so it stays level
//! and `flow.rs` has nothing to do with it. All of it goes on over ticks,
//! `SEARCH` and `RAISE` in each for all mouths together.
//!
//! To fill it, that's the lowest layer with room in it that water put in at
//! the mouth would run to; if it's full, the one over it. To drain it, the
//! highest there's water in. A layer that runs over an edge after it has
//! risen is the pool's rim.
//!
//! Mouths in one pool share its layer: only one looks for it, one after the
//! other raises it.

use std::sync::Arc;

use brickstead_common::lattice::SectionPos;
use brickstead_common::quick::{Map, Set};
use brickstead_common::water::{CELL, Fluid};
use glam::IVec3;

use crate::Server;
use crate::flow::{BESIDE, Cell, Solid, cell_box, section_of};

/// Most columns of a layer; a bigger one is open country.
const MAX_LAYER: usize = 128 * 128;
/// Cells looked at, and columns raised or lowered, in a tick.
const SEARCH: usize = 600;
const RAISE: usize = 1000;
/// How far down (plates) a layer that has risen may still run over an edge
/// inside its pool: past a step in its floor, not over a wall.
const STEP_DOWN: i64 = 2;
/// How far down water falls from a mouth to its pool, at most (plates).
const FALL: i64 = 512;
/// A layer rises and falls by a unit at a time, if that's not more than
/// this (steps in all); a wide one by less.
pub const AT_ONCE: i64 = 32_768;
/// A mouth has this much ready to be pumped on.
const READY: i64 = 4 * CELL;

/// Why there's nothing to raise or lower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Full to the rim, or up to a ceiling.
    Full,
    /// There's no water at the mouth.
    Dry,
    /// Too wide to be a pool: water just runs, in or out.
    Open,
    /// It's joined to water that never ends.
    Sea,
    Hot,
    /// Some of it isn't loaded.
    Far,
}

impl End {
    /// After how many ticks it's worth looking again.
    fn lasts(self) -> u64 {
        match self {
            End::Dry | End::Far => 15,
            _ => 150,
        }
    }
}

/// Which layer: its height, its first column and how many it has. Mouths
/// in one pool find the same.
type Key = (i64, (i64, i64), usize);

/// What's to be done at a mouth: `pool` filled from what's `held`, or
/// drained into it, from `cell` on.
pub(super) struct Side<'a> {
    pub pool: &'a mut Pool,
    pub fill: bool,
    pub cell: Cell,
    pub held: &'a mut i64,
}

/// A layer being worked, whoever by.
struct Shared {
    /// Its columns, in order.
    list: Arc<Vec<(i64, i64)>>,
    /// The sections they're in.
    bounds: Option<(IVec3, IVec3)>,
    sum: i64,
    /// Whether it's to be filled or drained: what's found for one may not do
    /// for the other.
    fill: bool,
    /// Whether it's being raised or lowered now.
    busy: bool,
}

#[derive(Default)]
pub struct Levels {
    all: Map<Key, Shared>,
    /// Whether somebody's looking for one: the others wait, as it may be
    /// theirs too.
    searching: bool,
}

impl Levels {
    /// The layer that's to be filled (or drained) and has column `c` at
    /// height `y`.
    fn with(&self, fill: bool, y: i64, c: (i64, i64)) -> Option<Key> {
        (self.all.iter())
            .filter(|(k, s)| k.0 == y && s.fill == fill)
            .find(|(_, s)| s.list.binary_search(&c).is_ok())
            .map(|(k, _)| *k)
    }

    fn remove(&mut self, key: &Key) {
        self.all.remove(key);
    }
}

struct Search {
    y: i64,
    /// Whether it has gone up from a layer that was full.
    risen: bool,
    seen: Set<(i64, i64)>,
    list: Vec<(i64, i64)>,
    done: usize,
    sum: i64,
    /// It's full: the columns over it there's room in, and how many have
    /// been looked at.
    over: Option<(Vec<(i64, i64)>, usize)>,
}

impl Search {
    fn new(y: i64, risen: bool, from: impl IntoIterator<Item = (i64, i64)>) -> Self {
        let list: Vec<_> = from.into_iter().collect();
        Self {
            y,
            risen,
            seen: list.iter().copied().collect(),
            list,
            done: 0,
            sum: 0,
            over: None,
        }
    }
}

struct Layer {
    key: Key,
    list: Arc<Vec<(i64, i64)>>,
    /// What it's being set to, and how many columns are.
    to: Option<(i64, usize)>,
}

#[derive(Default)]
enum State {
    #[default]
    New,
    Search(Search),
    Layer(Layer),
    End(End, u64),
}

#[derive(Default)]
pub struct Pool {
    state: State,
    /// The cells looked at for it.
    bounds: Option<(IVec3, IVec3)>,
}

/// What's left to do in a tick.
pub struct Work {
    ticks: u64,
    search: usize,
    raise: usize,
    pub wants: Vec<SectionPos>,
    /// Whether anything went into the world or out of it.
    pub moved: bool,
}

impl Work {
    pub fn new(ticks: u64) -> Self {
        Self {
            ticks,
            search: SEARCH,
            raise: RAISE,
            wants: Vec::new(),
            moved: false,
        }
    }
}

/// What a cell is to a pool.
enum Seen {
    Wall,
    Holds(i64),
    End(End),
}

impl Pool {
    pub fn end(&self) -> Option<End> {
        match self.state {
            State::End(e, _) => Some(e),
            _ => None,
        }
    }

    fn see(&mut self, c: Cell) {
        let s = section_of(c).0;
        self.bounds = Some(match self.bounds {
            Some((lo, hi)) => (lo.min(s), hi.max(s)),
            None => (s, s),
        });
    }

    /// Bricks in sections `news` changed: if it's near any it's looked for
    /// again.
    pub fn heed(&mut self, news: &[SectionPos], levels: &mut Levels) {
        let Some((lo, hi)) = self.bounds else {
            return;
        };
        // (Bricks may reach into the next, and it's looked at from beside.)
        let near = |s: &SectionPos| s.0.cmpge(lo - 1).all() && s.0.cmple(hi + 1).all();
        if news.iter().any(near) {
            self.forget(levels);
        }
    }

    pub fn forget(&mut self, levels: &mut Levels) {
        match &self.state {
            State::Layer(l) => levels.remove(&l.key),
            State::Search(_) => levels.searching = false,
            _ => {}
        }
        *self = Self::default();
    }
}

impl Server {
    fn water_at(&self, solid: &mut Solid, c: Cell, work: &mut Work) -> Seen {
        let section = section_of(c);
        if !self.loaded.contains(&section) {
            work.wants.push(section);
            return Seen::End(End::Far);
        }
        if self.blocked(solid, c) {
            return Seen::Wall;
        }
        match self.held(c) {
            (1.., true, Fluid::Water) => Seen::End(End::Sea),
            (1.., _, Fluid::Lava | Fluid::Aether) => Seen::End(End::Hot),
            (a, ..) => Seen::Holds(a),
        }
    }

    /// Bring a pool on by a tick: look for it from `cell`, or fill it with
    /// what's `held` (or drain it into that).
    pub(super) fn work_pool(
        &mut self,
        side: Side,
        levels: &mut Levels,
        work: &mut Work,
        solid: &mut Solid,
    ) {
        let Side {
            pool,
            fill,
            cell,
            held,
        } = side;
        if let State::End(_, until) = pool.state
            && work.ticks >= until
        {
            pool.forget(levels);
        }
        let new = matches!(pool.state, State::New);
        if new && if fill { *held == 0 } else { *held >= READY } {
            return;
        }
        if new && (work.search == 0 || levels.searching) {
            return;
        }
        if new {
            pool.state = match self.start(pool, fill, cell, work, solid) {
                Ok(s) => {
                    if let Some(key) = levels.with(fill, s.y, s.list[0])
                        && let Some(shared) = levels.all.get(&key)
                    {
                        pool.bounds = shared.bounds;
                        let list = shared.list.clone();
                        State::Layer(Layer {
                            key,
                            list,
                            to: None,
                        })
                    } else {
                        levels.searching = true;
                        State::Search(s)
                    }
                }
                Err(e) => State::End(e, work.ticks + e.lasts()),
            };
        }
        if let State::Search(s) = &mut pool.state {
            let mut found = Ok(false);
            let mut found_one = None;
            let mut looked = Vec::new();
            while work.search > 0 && found == Ok(false) {
                work.search -= 1;
                looked.extend(s.list.get(s.done).map(|&(x, z)| (x, s.y, z)));
                found = if fill {
                    self.look_to_fill(s, work, solid)
                } else {
                    self.look_to_drain(s, work, solid)
                };
            }
            let next = match found {
                Ok(false) => None,
                Err(e) => Some(State::End(e, work.ticks + e.lasts())),
                Ok(true) => {
                    let mut list = std::mem::take(&mut s.list);
                    list.sort_unstable();
                    let key = (s.y, list[0], list.len());
                    let list = Arc::new(list);
                    let sum = s.sum;
                    let layer = Layer {
                        key,
                        list: list.clone(),
                        to: None,
                    };
                    found_one = Some((key, list, sum));
                    Some(State::Layer(layer))
                }
            };
            for c in looked {
                pool.see(c);
            }
            if let Some(next) = next {
                pool.state = next;
                levels.searching = false;
            }
            if let Some((key, list, sum)) = found_one {
                let bounds = pool.bounds;
                let busy = false;
                levels.all.insert(
                    key,
                    Shared {
                        list,
                        bounds,
                        sum,
                        fill,
                        busy,
                    },
                );
            }
        }
        match pool.state {
            State::Layer(_) => self.set_layer(pool, fill, held, levels, work, solid),
            State::End(End::Open, _) => self.run_free(fill, cell, held, work, solid),
            State::End(End::Sea, _) if fill => *held = 0,
            _ => {}
        }
    }

    /// Where to start looking from, for a mouth that opens on `cell`.
    fn start(
        &self,
        pool: &mut Pool,
        fill: bool,
        cell: Cell,
        work: &mut Work,
        solid: &mut Solid,
    ) -> Result<Search, End> {
        let (x, mut y, z) = cell;
        pool.see(cell);
        let mut here = match self.water_at(solid, cell, work) {
            Seen::Holds(a) => a,
            Seen::Wall => return Err(if fill { End::Full } else { End::Dry }),
            Seen::End(e) => return Err(e),
        };
        if !fill && here == 0 {
            return Err(End::Dry);
        }
        let first = y;
        // Up through what's there already.
        while if fill { here >= CELL } else { here > 0 } {
            match self.water_at(solid, (x, y + 1, z), work) {
                Seen::Holds(0) if !fill => break,
                Seen::Holds(a) => (y, here) = (y + 1, a),
                Seen::Wall => break,
                Seen::End(e) => return Err(e),
            }
            work.search = work.search.saturating_sub(1);
        }
        pool.see((x, y, z));
        if fill && y == first && here < CELL {
            y = self.falls_to((x, y, z), work, solid)?;
            pool.see((x, y, z));
        }
        Ok(Search::new(y, y > first, [(x, z)]))
    }

    /// How far down water let go in cell `c` falls.
    fn falls_to(&self, c: Cell, work: &mut Work, solid: &mut Solid) -> Result<i64, End> {
        let (x, mut y, z) = c;
        while c.1 - y < FALL {
            match self.water_at(solid, (x, y - 1, z), work) {
                Seen::Holds(a) if a < CELL => y -= 1,
                Seen::Holds(_) | Seen::Wall => return Ok(y),
                Seen::End(e) => return Err(e),
            }
            work.search = work.search.saturating_sub(1);
        }
        Err(End::Open)
    }

    /// Look at the next column of a layer to fill. Whether it's all found.
    fn look_to_fill(
        &self,
        s: &mut Search,
        work: &mut Work,
        solid: &mut Solid,
    ) -> Result<bool, End> {
        let wide = if s.risen { End::Full } else { End::Open };
        let Some(&(x, z)) = s.list.get(s.done) else {
            if s.sum < s.list.len() as i64 * CELL {
                return Ok(true);
            }
            // It's full: on with the one over it.
            let (over, done) = s.over.get_or_insert_default();
            if let Some(&(x, z)) = s.list.get(*done) {
                *done += 1;
                match self.water_at(solid, (x, s.y + 1, z), work) {
                    Seen::Holds(_) => over.push((x, z)),
                    Seen::Wall => {}
                    Seen::End(e) => return Err(e),
                }
                return Ok(false);
            }
            if over.is_empty() {
                return Err(End::Full);
            }
            let over = std::mem::take(over);
            *s = Search::new(s.y + 1, true, over);
            return Ok(false);
        };
        s.done += 1;
        let c = (x, s.y, z);
        match self.water_at(solid, (x, s.y - 1, z), work) {
            Seen::Holds(a) if a < CELL => {
                // It runs down here.
                let y = match self.falls_to(c, work, solid) {
                    Err(_) if s.risen => return Err(End::Full),
                    y => y?,
                };
                if s.risen && s.y - y > STEP_DOWN {
                    return Err(End::Full);
                }
                *s = Search::new(y, s.risen, [(x, z)]);
                return Ok(false);
            }
            Seen::End(_) if s.risen => return Err(End::Full),
            Seen::End(e) => return Err(e),
            _ => {}
        }
        if let Seen::Holds(a) = self.water_at(solid, c, work) {
            s.sum += a;
        }
        for (dx, dz) in BESIDE {
            let n = (x + dx, z + dz);
            if s.seen.contains(&n) {
                continue;
            }
            match self.water_at(solid, (n.0, s.y, n.1), work) {
                Seen::Wall => continue,
                Seen::Holds(_) => {}
                Seen::End(e) => return Err(e),
            }
            s.seen.insert(n);
            s.list.push(n);
        }
        if s.list.len() > MAX_LAYER {
            return Err(wide);
        }
        Ok(false)
    }

    /// The same for one to drain.
    fn look_to_drain(
        &self,
        s: &mut Search,
        work: &mut Work,
        solid: &mut Solid,
    ) -> Result<bool, End> {
        let Some(&(x, z)) = s.list.get(s.done) else {
            return Ok(true);
        };
        s.done += 1;
        // Water stands higher here: from there on.
        if let Seen::Holds(1..) = self.water_at(solid, (x, s.y + 1, z), work) {
            *s = Search::new(s.y + 1, true, [(x, z)]);
            return Ok(false);
        }
        if let Seen::Holds(a) = self.water_at(solid, (x, s.y, z), work) {
            s.sum += a;
        }
        for (dx, dz) in BESIDE {
            let n = (x + dx, z + dz);
            if s.seen.contains(&n) {
                continue;
            }
            match self.water_at(solid, (n.0, s.y, n.1), work) {
                Seen::Wall | Seen::Holds(0) => continue,
                Seen::Holds(_) => {}
                Seen::End(e) => return Err(e),
            }
            s.seen.insert(n);
            s.list.push(n);
        }
        if s.list.len() > MAX_LAYER {
            return Err(End::Open);
        }
        Ok(false)
    }

    /// Raise a layer as far as what's `held` goes, or lower it into that.
    fn set_layer(
        &mut self,
        pool: &mut Pool,
        fill: bool,
        held: &mut i64,
        levels: &mut Levels,
        work: &mut Work,
        solid: &mut Solid,
    ) {
        let State::Layer(layer) = &mut pool.state else {
            return;
        };
        let n = layer.list.len() as i64;
        // (Forgotten: something's not as it was.)
        let Some(Shared { sum, busy, .. }) = levels.all.get_mut(&layer.key) else {
            pool.forget(levels);
            return;
        };
        let (to, mut done) = match layer.to {
            Some(to) => to,
            // (Another mouth's at it.)
            None if *busy => return,
            None => {
                let by = (AT_ONCE / n).clamp(1, 16);
                let now = *sum / n;
                let to = if fill {
                    let to = ((*sum + *held) / n).min(CELL);
                    if to < CELL && to < now + by || *sum >= n * CELL {
                        if *sum >= n * CELL {
                            pool.forget(levels);
                        }
                        return;
                    }
                    to
                } else {
                    if *held >= READY {
                        return;
                    }
                    if *sum == 0 {
                        pool.forget(levels);
                        return;
                    }
                    (now - by).max(0)
                };
                *busy = true;
                (to, 0)
            }
        };
        let y = layer.key.0;
        let mut whole = true;
        while done < layer.list.len() && work.raise > 0 {
            work.raise -= 1;
            let (x, z) = layer.list[done];
            let c = (x, y, z);
            let Seen::Holds(a) = self.water_at(solid, c, work) else {
                whole = false;
                break;
            };
            // It stands on something, and there's nothing over what's let
            // out: or another has been at it.
            let still = if fill {
                !matches!(self.water_at(solid, (x, y - 1, z), work), Seen::Holds(b) if b < CELL - 1)
            } else {
                !matches!(self.water_at(solid, (x, y + 1, z), work), Seen::Holds(1..))
            };
            if !still || to - a > *held {
                whole = false;
                break;
            }
            if to != a {
                self.hold(c, to, Fluid::Water);
                *held -= to - a;
                work.moved = true;
            }
            done += 1;
        }
        if !whole {
            for &(x, z) in &layer.list[..done] {
                self.flow.wake((x, y, z));
            }
            pool.forget(levels);
        } else if done < layer.list.len() {
            layer.to = Some((to, done));
        } else {
            layer.to = None;
            if let Some(l) = levels.all.get_mut(&layer.key) {
                (l.sum, l.busy) = (to * n, false);
            }
            if to == if fill { CELL } else { 0 } {
                pool.forget(levels);
            }
        }
    }

    /// Water at a mouth in the open runs as it will: out of it like a
    /// spring's, or into it like a drain's.
    fn run_free(
        &mut self,
        fill: bool,
        cell: Cell,
        held: &mut i64,
        work: &mut Work,
        solid: &mut Solid,
    ) {
        let Seen::Holds(a) = self.water_at(solid, cell, work) else {
            return;
        };
        if fill && *held > 0 && a < CELL {
            let n = (*held).min(CELL - a);
            self.hold(cell, a + n, Fluid::Water);
            self.flow.wake(cell);
            *held -= n;
            work.moved = true;
        } else if !fill && a > 0 && *held < READY {
            self.hold(cell, 0, Fluid::Water);
            self.stir(cell_box(cell));
            *held += a;
            work.moved = true;
        }
    }
}
