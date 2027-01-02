//! What players have changed, for clients to draw however far off it is
//! (§11.1): which sections aren't as generated, found in the saves' region
//! headers as somebody comes in sight of them, how those look from afar,
//! worked out by the threads that make terrain ahead (`far/cubes.rs`), and
//! sending each client what it can see, as fine as it'll draw it.
//!
//! Nothing of it is saved. It's worked out again each time the server runs,
//! from the sections themselves, so there's nothing to go out of date.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use brickstead_common::far::{self, PLOT};
use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::Layer;
use brickstead_common::protocol::ServerMsg;
use brickstead_common::quick::{Map, Set};
use glam::{DVec2, I64Vec3, IVec2, IVec3};

use crate::Server;
use crate::grid::Grid;
use crate::ground::Given;
use crate::players::BEHIND;

pub mod cubes;
use cubes::{BESIDE, Found, Levels, One, Task};

/// Sections looked at together, and how many lots of them at once.
const LOT: usize = 8;
const LOTS: usize = 4;
/// Region files looked for in a tick, and read.
const LOOKED_FOR: usize = 128;
const READ: usize = 2;
/// Sections with something electrical seen to in a tick, and how often each is
/// at most: what it's wired to may never be known in full.
const WIRED: usize = 16;
const TRIES: u32 = 300;
/// A change shows after so many ticks, and what goes on changing (water
/// running, lamps that blink) ever more seldom, down to this.
const SOON: u64 = 15;
const SELDOM: u64 = 16 * 30;
/// Every how many ticks it's worked out what a client should have.
const EVERY: u64 = 10;
/// Bytes sent a client in a tick: some 700 kB a second over a network.
const SENT: usize = 24 << 10;
const SENT_HERE: usize = 1 << 20;

/// The sections in a layer over a square of [`PLOT`] columns.
type Key = (Layer, IVec2);

fn plot(pos: SectionPos) -> IVec2 {
    IVec2::new(pos.0.x, pos.0.z).div_euclid(IVec2::splat(PLOT))
}

fn key(pos: SectionPos) -> Key {
    (Layer::of(pos.0.y), plot(pos))
}

#[derive(Default)]
pub struct Far {
    /// Whether it's wanted: tests of other things do without.
    pub on: bool,
    /// The squares whose saves have been looked in: those in sight of somebody.
    read: Set<IVec2>,
    parts: Map<IVec2, BTreeMap<Layer, Part>>,
    /// Those to look at, and from when on (a tick, then in this order).
    due: BinaryHeap<Reverse<(u64, u64, [i32; 3])>>,
    /// The lots being looked at.
    lots: Set<u32>,
    /// Those with something electrical the grid's to look at first, and how
    /// often it's been seen whether it has.
    wired: VecDeque<(SectionPos, u32)>,
    /// Counts everything that happens here.
    count: u64,
}

#[derive(Default)]
struct Part {
    all: Map<SectionPos, Known>,
    /// The newest of their stamps.
    stamp: u64,
}

/// What's known of a section that isn't as generated, or that something
/// reaches into from one that isn't.
#[derive(Default)]
struct Known {
    /// When it came to be known, when it was last asked about, and when it
    /// last came to look otherwise (`Far::count`).
    since: u64,
    asked: u64,
    stamp: u64,
    levels: Option<Levels>,
    reaches: (u8, u64),
    /// Whether it's been looked at, and whether it's to be again.
    done: bool,
    due: bool,
    /// When it last changed (a tick), and how long it's left till it's
    /// looked at.
    changed: u64,
    wait: u64,
}

impl Far {
    fn known(&mut self, pos: SectionPos) -> Option<&mut Known> {
        self.part(key(pos))?.all.get_mut(&pos)
    }

    /// How many sections are known of, and how many of them haven't been
    /// looked at yet.
    #[cfg(test)]
    pub fn so_far(&self) -> (usize, usize) {
        let parts = self.parts.values().flat_map(BTreeMap::values);
        let all: Vec<bool> = parts.flat_map(|p| p.all.values().map(|k| k.done)).collect();
        (all.len(), all.iter().filter(|done| !**done).count())
    }

    /// As if `pos` were as generated.
    #[cfg(test)]
    pub fn lose(&mut self, pos: SectionPos) {
        if let Some(part) = self.part(key(pos)) {
            part.all.remove(&pos);
        }
    }

    fn part(&mut self, (layer, at): Key) -> Option<&mut Part> {
        self.parts.get_mut(&at)?.get_mut(&layer)
    }

    /// Section `pos` isn't as generated.
    pub fn changed(&mut self, pos: SectionPos, now: u64) {
        if self.on {
            self.add(pos, now);
            self.touch(pos, now);
        }
    }

    /// Lamps went on, and off, as they do in `grid`.
    pub fn lamps_changed(
        &mut self,
        (on, off): &(Vec<I64Vec3>, Vec<I64Vec3>),
        grid: &Grid,
        now: u64,
    ) {
        if !self.on {
            return;
        }
        let sections = |of: &[I64Vec3]| -> Set<SectionPos> {
            of.iter().map(|p| SectionPos::containing(*p)).collect()
        };
        for pos in sections(off) {
            // (Those a town has go off by themselves, too: only what players
            // have done to them the seed doesn't know.)
            let known = |s: &mut Self, p: &SectionPos| s.known(*p).is_some();
            if !known(self, &pos)
                && let Some(all) = grid.along_with(pos)
                && all.iter().any(|p| known(self, p))
            {
                self.add(pos, now);
            }
            self.touch(pos, now);
        }
        for pos in sections(on) {
            self.touch(pos, now);
        }
    }

    /// The grid has looked at `pos`, which isn't as generated: lamps in others
    /// that get no power from there don't shine as the seed has it.
    fn powered(&mut self, pos: SectionPos, all: Vec<SectionPos>, grid: &Grid, now: u64) {
        for other in all {
            if grid.has_unlit(other) && self.add(other, now) {
                self.touch(other, now);
            }
        }
        self.touch(pos, now);
    }

    /// Keep track of `pos`. Whether it wasn't yet.
    fn add(&mut self, pos: SectionPos, now: u64) -> bool {
        if self.known(pos).is_some() {
            return false;
        }
        self.count += 1;
        let known = Known {
            since: self.count,
            ..Default::default()
        };
        let (layer, at) = key(pos);
        let part = self.parts.entry(at).or_default().entry(layer).or_default();
        part.all.insert(pos, known);
        // What's under it may show, that didn't.
        self.touch(SectionPos(pos.0 - IVec3::Y), now);
        true
    }

    /// Have `pos` looked at again before long, if it's known.
    fn touch(&mut self, pos: SectionPos, now: u64) {
        let read = self.read.contains(&plot(pos));
        let Some(k) = self.known(pos) else {
            return;
        };
        if k.due || !read {
            return;
        }
        let rested = now.saturating_sub(k.changed);
        k.wait = match k.done && rested < 4 * k.wait {
            true => (2 * k.wait).min(SELDOM),
            false => SOON,
        };
        (k.changed, k.due) = (now, true);
        let at = now + k.wait;
        self.put(pos, at);
    }

    fn put(&mut self, pos: SectionPos, at: u64) {
        self.count += 1;
        self.due.push(Reverse((at, self.count, pos.0.to_array())));
    }

    /// `saved` are the sections in square `at` that aren't as generated,
    /// besides those already known.
    fn learn_plot(&mut self, at: IVec2, saved: Vec<SectionPos>, now: u64) {
        self.read.insert(at);
        for pos in saved {
            self.add(pos, now);
        }
        let mut new = Vec::new();
        for part in self
            .parts
            .get_mut(&at)
            .into_iter()
            .flat_map(BTreeMap::values_mut)
        {
            for (pos, k) in part.all.iter_mut().filter(|(_, k)| !k.done && !k.due) {
                k.due = true;
                new.push(*pos);
            }
        }
        new.sort_unstable_by_key(|p| p.0.to_array());
        for pos in new {
            self.put(pos, 0);
        }
    }

    /// Lot `lot` has been looked at.
    pub fn learn(&mut self, lot: u32, found: Vec<Found>, now: u64) {
        self.lots.remove(&lot);
        for f in found {
            self.count += 1;
            let count = self.count;
            let Some(k) = self.known(f.pos) else {
                continue;
            };
            let first = !std::mem::replace(&mut k.done, true);
            let same = match (&k.levels, &f.levels) {
                (Some(a), Some(b)) => a[0] == b[0],
                (None, None) => true,
                _ => false,
            };
            if !same {
                k.levels = f.levels;
                k.stamp = count;
            }
            let was = std::mem::replace(&mut k.reaches, f.reaches);
            let since = k.since;
            if !same && let Some(part) = self.part(key(f.pos)) {
                part.stamp = count;
            }
            if f.asks {
                self.wired.push_back((f.pos, 0));
            }
            if was == f.reaches {
                continue;
            }
            for (i, d) in BESIDE.iter().enumerate() {
                if (was.0 | f.reaches.0) & 1 << i == 0 {
                    continue;
                }
                let beside = SectionPos(f.pos.0 + d);
                // (The first time, those looked at since this one was known
                // have been with it.)
                let new = self.add(beside, now);
                let has = |k: &mut Known| k.due || k.asked > since;
                if new || !first || !self.known(beside).is_some_and(has) {
                    self.touch(beside, now);
                }
            }
        }
    }

    /// The next sections to look at, near one another.
    fn next(&mut self, now: u64) -> Vec<SectionPos> {
        let mut out: Vec<SectionPos> = Vec::new();
        while let Some(&Reverse((at, _, pos))) = self.due.peek() {
            let pos = SectionPos(IVec3::from_array(pos));
            let near = out.first().is_none_or(|p| plot(*p) == plot(pos));
            if at > now || !near || out.len() == LOT {
                break;
            }
            self.due.pop();
            self.count += 1;
            let count = self.count;
            // (It may have been forgotten meanwhile.)
            if let Some(k) = self.known(pos).filter(|k| k.due) {
                (k.due, k.asked) = (false, count);
                if key(pos).0.shows_afar() {
                    out.push(pos);
                }
            }
        }
        out
    }
}

/// What a client's been told.
#[derive(Default)]
pub struct Told {
    /// Of each part: how fine, and up to which stamp.
    has: Map<Key, (u8, u64)>,
    /// What it lacks, the nearest last, and how fine it's to be.
    lacks: Vec<(Key, u8)>,
    /// Where it was, and what there was (`Far::count`), when that was found
    /// out.
    at: Option<(IVec2, i32, u64)>,
    /// The column from where all it can see has been looked for in the saves.
    looked: Option<IVec2>,
    /// How many bytes more than it should have it was sent.
    over: usize,
}

fn columns(p: glam::DVec3) -> DVec2 {
    DVec2::new(p.x, p.z) / SECTION_SIZE as f64
}

/// The squares in sight from `p` (in columns), with how far off they are.
fn in_sight(p: DVec2) -> impl Iterator<Item = (f64, IVec2)> {
    let r = far::range();
    let square = move |v: DVec2| (v / PLOT as f64).floor().as_ivec2();
    let (lo, hi) = (square(p - r), square(p + r));
    (lo.y..=hi.y)
        .flat_map(move |z| (lo.x..=hi.x).map(move |x| IVec2::new(x, z)))
        .map(move |at| (far::distance(at, p), at))
        .filter(move |(d, _)| *d < r)
}

impl Server {
    /// Go on finding out how what's changed looks from afar, and telling
    /// clients.
    pub(crate) fn show_far(&mut self) {
        if !self.far.on {
            return;
        }
        self.look_for_changed();
        self.look_from_afar();
        for i in 0..self.clients.len() {
            if (self.ticks + self.clients[i].id as u64).is_multiple_of(EVERY) {
                self.see_what_lacks(i);
            }
            self.send_far(i);
        }
        if self.ticks.is_multiple_of(crate::SAVE_INTERVAL) {
            self.forget_out_of_sight();
        }
    }

    /// Find what's saved in squares somebody's come in sight of, the nearest
    /// first.
    fn look_for_changed(&mut self) {
        let turn = self.ticks as usize % self.clients.len().max(1);
        let Some(p) = self.clients.get(turn).and_then(|c| c.pos) else {
            return;
        };
        let column = columns(p).floor().as_ivec2();
        if self.clients[turn].far.looked == Some(column) {
            return;
        }
        let mut new: Vec<(f64, IVec2)> = (in_sight(columns(p)))
            .filter(|(_, at)| !self.far.read.contains(at))
            .collect();
        new.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        if new.is_empty() {
            self.clients[turn].far.looked = Some(column);
        }
        let mut read = 0;
        for (_, at) in new.into_iter().take(LOOKED_FOR) {
            let saved = match self.saves.as_mut().map(|s| s.saved_in(at.x, at.y)) {
                Some(Ok(saved)) => saved,
                Some(Err(err)) => {
                    log::error!("finding what's saved at ({}, {}): {err}", at.x, at.y);
                    Vec::new()
                }
                None => Vec::new(),
            };
            read += usize::from(!saved.is_empty());
            self.far.learn_plot(at, saved, self.ticks);
            if read == READ {
                break;
            }
        }
    }

    /// Have the next changed sections looked at.
    fn look_from_afar(&mut self) {
        for _ in 0..self.far.wired.len().min(WIRED) {
            let Some((pos, tries)) = self.far.wired.pop_front() else {
                break;
            };
            self.grid.want(pos);
            let all = (self.grid.has(pos)).then(|| self.grid.along_with(pos));
            match all.flatten() {
                Some(all) => self.far.powered(pos, all, &self.grid, self.ticks),
                None if tries < TRIES => self.far.wired.push_back((pos, tries + 1)),
                None => self.far.touch(pos, self.ticks),
            }
        }
        if self.far.lots.len() >= LOTS {
            return;
        }
        let next = self.far.next(self.ticks);
        if next.is_empty() {
            return;
        }
        let task = self.task(&next);
        self.far.count += 1;
        let lot = self.far.count as u32;
        self.far.lots.insert(lot);
        match &mut self.ahead {
            Some(ahead) => ahead.ask_far(lot, task),
            // (Tests have none.)
            None => {
                let found = cubes::look(&self.wg, &self.reg, &Default::default(), task);
                self.far.learn(lot, found, self.ticks);
            }
        }
    }

    /// `todo`, and all it takes to look at them.
    fn task(&mut self, todo: &[SectionPos]) -> Task {
        let mut task = Task::default();
        for &pos in todo {
            for d in std::iter::once(IVec3::ZERO).chain(BESIDE) {
                let of = SectionPos(pos.0 - d);
                if task.given.contains_key(&of) || self.far.known(of).is_none() {
                    continue;
                }
                if let Some(given) = self.given(of) {
                    task.given.insert(of, given);
                }
            }
            let opened = self.far.known(SectionPos(pos.0 + IVec3::Y)).is_some();
            let lit = self.grid.has(pos).then(|| self.grid.lit_in(pos));
            task.todo.push(One { pos, opened, lit });
        }
        task
    }

    /// Section `pos`, if it isn't as generated.
    fn given(&mut self, pos: SectionPos) -> Option<Given> {
        if self.modified.contains(&pos) && self.loaded.contains(&pos) {
            let section = self.world.section_arc(pos).cloned();
            return Some(Given::Whole(section.unwrap_or_default()));
        }
        // (What can't be read is seen to when somebody's there.)
        let blob = self.saves.as_mut()?.load(pos).ok()??;
        Some(Given::Saved(blob))
    }

    /// Find out what client `i` lacks of what it can see, and have it drop
    /// what it can't.
    fn see_what_lacks(&mut self, i: usize) {
        let c = &mut self.clients[i];
        let Some(p) = c.pos.filter(|_| c.player.is_some() && !c.gone) else {
            return;
        };
        let at = columns(p);
        let here = (
            at.floor().as_ivec2(),
            (p.y / SECTION_SIZE as f64).floor() as i32,
            self.far.count,
        );
        if c.far.at.replace(here) == Some(here) {
            return;
        }
        // (Kept a bit longer than they're sent from.)
        const SLACK: f64 = PLOT as f64;
        let gone: Vec<Key> = (c.far.has.keys())
            .filter(|(layer, plot)| {
                far::distance(*plot, at) > far::range() + SLACK || !layer.changes_seen_from(p.y)
            })
            .copied()
            .collect();
        for key in gone {
            c.far.has.remove(&key);
            let (layer, IVec2 { x, y: z }) = key;
            c.send(ServerMsg::ForgetFar { x, z, layer });
        }
        let mut lacks: Vec<(f64, Key, u8)> = Vec::new();
        for (d, plot) in in_sight(at) {
            for (&layer, part) in self.far.parts.get(&plot).into_iter().flatten() {
                if part.stamp == 0 || !layer.changes_seen_from(p.y) {
                    continue;
                }
                let level = far::level_at(d);
                // (Much coarser than it has takes less to keep and to mesh.)
                let as_it_is = |&(has, _): &(u8, u64)| has <= level && has + 2 > level;
                match c.far.has.get(&(layer, plot)).filter(|h| as_it_is(h)) {
                    Some(&(has, stamp)) if stamp < part.stamp => {
                        lacks.push((d, (layer, plot), has));
                    }
                    Some(_) => {}
                    None => lacks.push((d, (layer, plot), level)),
                }
            }
        }
        lacks.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        c.far.lacks = lacks
            .into_iter()
            .map(|(_, key, level)| (key, level))
            .collect();
    }

    /// Send client `i` some of what it lacks.
    fn send_far(&mut self, i: usize) {
        let c = &mut self.clients[i];
        let most = if c.proven.is_some() { SENT } else { SENT_HERE };
        c.far.over = c.far.over.saturating_sub(most);
        if c.proven.is_some() && c.end.unsent() > BEHIND {
            return;
        }
        while c.far.over < most
            && let Some((key, level)) = c.far.lacks.pop()
        {
            let Some(part) = self.far.parts.get(&key.1).and_then(|p| p.get(&key.0)) else {
                continue;
            };
            let from = (c.far.has.get(&key)).filter(|h| h.0 == level);
            let from = from.map_or(0, |h| h.1);
            // In the order they changed in, to go on from there next time.
            let mut new: Vec<(&SectionPos, &Known)> =
                part.all.iter().filter(|(_, k)| k.stamp > from).collect();
            new.sort_unstable_by_key(|(_, k)| k.stamp);
            let mut upto = part.stamp;
            for (&section, k) in new {
                let shown = k.levels.as_ref().map(|l| l[level as usize - 1].to_vec());
                c.far.over += shown.as_ref().map_or(0, Vec::len) + 16;
                c.send(ServerMsg::Far { section, shown });
                if c.far.over >= most {
                    upto = k.stamp;
                    break;
                }
            }
            c.far.has.insert(key, (level, upto));
            if upto < part.stamp {
                c.far.lacks.push((key, level));
            }
        }
    }

    /// Forget all about squares nobody can see any more, once what's changed
    /// there is saved.
    fn forget_out_of_sight(&mut self) {
        const SLACK: f64 = 2.0 * PLOT as f64;
        let eyes: Vec<DVec2> = (self.clients.iter())
            .filter_map(|c| Some(columns(c.pos?)))
            .collect();
        let seen = |at: IVec2| {
            let near = |p: &DVec2| far::distance(at, *p) < far::range() + SLACK;
            eyes.iter().any(near)
        };
        let unsaved = match self.saves {
            Some(_) => &self.unsaved,
            None => &self.modified,
        };
        let keep: Set<IVec2> = unsaved.iter().map(|p| plot(*p)).collect();
        let far = &mut self.far;
        far.read.retain(|at| seen(*at) || keep.contains(at));
        let read = &far.read;
        far.parts
            .retain(|at, _| read.contains(at) || keep.contains(at));
        far.wired.retain(|(p, _)| read.contains(&plot(*p)));
    }
}
