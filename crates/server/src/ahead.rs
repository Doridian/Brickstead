//! Terrain worked out ahead of being needed, on threads of its own: a
//! section takes several milliseconds to generate, and a tick has 33 for
//! everything. How high and deep columns reach, before they're streamed;
//! the sections round players, as they come near, so that building there
//! needn't wait; what's built on others, for its lamps and wires
//! (`grid.rs`), and what's over its solar panels; the boats tied up there
//! (`berths.rs`); the lie of the land for animals (`ground.rs`); how what's
//! changed looks from afar (`far.rs`); and what bears too much
//! (`strain.rs`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar};

use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::{Mask, Slab};
use brickstead_common::power::{Part, Roles};
use brickstead_common::section::Section;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::sunlight::Point;
use brickstead_common::threads::{self, Mutex};
use brickstead_common::world::Brick;
use brickstead_worldgen::lighthouses::Lighthouse;
use brickstead_worldgen::{Berth, WorldGen};
use glam::IVec2;

use crate::far::cubes;
use crate::grid;
use crate::ground::{self, Changed, Tile};
use crate::strain;

/// What to work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    /// The lowest and highest sections of a column, or in the deep which
    /// have anything to show.
    Bounds(Slab),
    /// All of a section.
    Whole(SectionPos),
    /// Only what's built on it.
    Built(SectionPos),
    /// What's electrical in a saved one.
    Saved(SectionPos),
    /// The boats tied up in a column of sections (x, z).
    Berths(IVec2),
    /// The lie of the land over a column.
    Ground(Slab),
    /// What's over some solar panels.
    Sun(Panels),
    /// The lighthouses in a square (`beams.rs`).
    Lights(IVec2),
    /// How some changed sections look from afar (`far.rs`): which lot.
    Far(u32),
    /// What of a build breaks under its own weight (`strain.rs`).
    Strain,
}

/// Whose panels: a section's in the world, or a construct's (its id).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panels {
    Section(SectionPos),
    Construct(u32),
}

/// Their studs, and the sections over them that aren't as generated (what's
/// in those has been looked at).
#[derive(Default)]
pub struct Skywards {
    pub points: Vec<Point>,
    pub skip: HashSet<SectionPos>,
}

pub enum Done {
    Bounds(Slab, (i32, i32)),
    Shown(Slab, Mask),
    /// With its electrical parts, for the grid.
    Whole(SectionPos, Box<Section>, Vec<Part>),
    /// Only its parts.
    Built(SectionPos, Vec<Part>),
    /// The same of one that's saved: none if it can't be told from that
    /// alone, or can't be read.
    Saved(SectionPos, Option<Vec<Part>>),
    Berths(IVec2, Vec<Berth>),
    Ground(Slab, Tile),
    Sun(Panels, Vec<Point>),
    Lights(IVec2, Vec<Lighthouse>),
    Far(u32, Vec<cubes::Found>),
    Strain(Vec<Vec<Brick>>),
}

/// Most sections being made at once: what's asked for by someone who has
/// flown on isn't worth much.
const MOST: usize = 512;

/// Of those, how many are kept for sections players may build on.
pub const KEPT_FOR_WHOLE: usize = 128;

/// Jobs waiting: those someone's waiting for (columns to stream, and what
/// edits wait for), then the rest.
#[derive(Default)]
struct Queue {
    urgent: VecDeque<Job>,
    rest: VecDeque<Job>,
    /// Lots of `Job::Far`, once there's nothing else to do.
    far: VecDeque<(u32, cubes::Task)>,
    /// The build of `Job::Strain`, of which there's one at a time.
    strain: Option<strain::Task>,
    /// What's changed by the columns to look at (`Job::Ground`).
    changed: HashMap<Slab, Changed>,
    /// The panels to look up from (`Job::Sun`).
    skywards: HashMap<Panels, Skywards>,
    /// Sections as they're saved (`Job::Saved`).
    saved: HashMap<SectionPos, Vec<u8>>,
    /// Sections nobody needs any more, to free: a good 50 µs each.
    waste: Vec<Arc<Section>>,
    stopped: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

pub struct Ahead {
    queue: Shared,
    done: Receiver<(Job, Done)>,
    asked: HashSet<Job>,
}

impl Ahead {
    pub fn new(seed: u64) -> Self {
        let queue = Shared::default();
        let (finished, done) = channel();
        let reg = Arc::new(ShapeRegistry::builtin());
        let wg = Arc::new(WorldGen::new(seed, &reg));
        let store = Arc::new(ground::Store::default());
        let pieces = Arc::new(cubes::Store::default());
        // Some of the cores: in singleplayer the game has work for them too.
        for i in 0..(threads::count() / 4).clamp(1, 8) {
            let (queue, finished) = (queue.clone(), finished.clone());
            let (reg, wg, store) = (reg.clone(), wg.clone(), store.clone());
            let pieces = pieces.clone();
            threads::spawn(format!("ahead-{i}"), move || {
                let roles = Roles::new(&reg);
                while let Some((job, given)) = next_job(&queue) {
                    let done = match job {
                        Job::Bounds(col) if col.0.is_deep() => {
                            Done::Shown(col, wg.deep_shown(col.0, col.1.x, col.1.y))
                        }
                        Job::Bounds(col) => {
                            let (layer, at) = col;
                            Done::Bounds(col, wg.layer_bounds(layer, at.x, at.y))
                        }
                        Job::Whole(pos) => {
                            let section = wg.generate(&reg, pos);
                            let parts = grid::parts(&reg, &roles, pos, &section);
                            Done::Whole(pos, Box::new(section), parts)
                        }
                        Job::Built(pos) => {
                            let section = wg.built(&reg, pos);
                            Done::Built(pos, grid::parts(&reg, &roles, pos, &section))
                        }
                        Job::Saved(pos) => {
                            let section = crate::sections::read(&reg, pos, &given.saved);
                            let parts = section.map(|s| grid::parts(&reg, &roles, pos, &s));
                            Done::Saved(pos, parts)
                        }
                        Job::Berths(col) => {
                            let (x, z) = crate::berths::area(col);
                            Done::Berths(col, wg.berths(&reg, x, z))
                        }
                        Job::Ground(slab) => {
                            Done::Ground(slab, ground::tile(&wg, &reg, &store, slab, given.changed))
                        }
                        Job::Lights(at) => {
                            Done::Lights(at, brickstead_worldgen::lighthouses::in_square(&wg, at))
                        }
                        Job::Far(lot) => {
                            Done::Far(lot, cubes::look(&wg, &reg, &pieces, given.task))
                        }
                        Job::Strain => Done::Strain(strain::solve(&reg, given.strain)),
                        Job::Sun(of) => {
                            let mut up = given.up;
                            wg.shade(&reg, &mut up.points, &up.skip);
                            Done::Sun(of, up.points)
                        }
                    };
                    if finished.send((job, done)).is_err() {
                        return;
                    }
                }
            });
        }
        Self {
            queue,
            done,
            asked: HashSet::new(),
        }
    }

    /// How much is being done, or waits to be.
    pub fn asked(&self) -> usize {
        self.asked.len()
    }

    /// How many more sections may be asked for now.
    pub fn room(&self) -> usize {
        MOST - self.asked.len().min(MOST)
    }

    /// Have `job` done, if it isn't being already. (Sections only while
    /// there's room.)
    pub fn ask(&mut self, job: Job) {
        let urgent = matches!(job, Job::Bounds(_));
        if (urgent || self.room() > 0) && self.asked.insert(job) {
            let (queue, wake) = &*self.queue;
            let mut queue = queue.lock().expect("not poisoned");
            match job {
                Job::Bounds(_) => queue.urgent.push_back(job),
                // The latest first: that's where they are now.
                Job::Whole(_) => queue.rest.push_front(job),
                Job::Built(_)
                | Job::Saved(_)
                | Job::Berths(_)
                | Job::Ground(_)
                | Job::Sun(_)
                | Job::Lights(_) => queue.rest.push_back(job),
                // (With what's to be done: `ask_far`.)
                Job::Far(_) | Job::Strain => {}
            }
            wake.notify_one();
        }
    }

    /// Have the electrical parts found of the section saved at `pos` as
    /// `blob`. (Only while there's room.)
    pub fn ask_saved(&mut self, pos: SectionPos, blob: Vec<u8>) {
        let job = Job::Saved(pos);
        if self.room() == 0 || self.asked.contains(&job) {
            return;
        }
        let mut queue = self.queue.0.lock().expect("not poisoned");
        queue.saved.insert(pos, blob);
        drop(queue);
        self.ask(job);
    }

    /// Have all of section `pos` made before anything else, even if there's no
    /// room: an edit waits for it. (Where many fly about there are hundreds to
    /// make, and the latest asked for come first: it would be made when it's
    /// too late.)
    pub fn ask_first(&mut self, pos: SectionPos) {
        let job = Job::Whole(pos);
        let (queue, wake) = &*self.queue;
        let mut queue = queue.lock().expect("not poisoned");
        if !self.asked.insert(job) {
            // (Or it's being made already, or comes first as it is.)
            let Some(at) = queue.rest.iter().position(|j| *j == job) else {
                return;
            };
            queue.rest.remove(at);
        }
        queue.urgent.push_back(job);
        wake.notify_one();
    }

    /// Whether there's room for a bit more of the animals' map. (Only a
    /// few are asked for at once: most is still kept for sections.)
    pub fn has_room_for_ground(&self) -> bool {
        self.room() > KEPT_FOR_WHOLE / 2
    }

    /// Have the lie of the land over `slab` worked out, given what's
    /// `changed` there. False if it's being done already (it may not have
    /// all that's changed) or there's no room.
    pub fn ask_ground(&mut self, slab: Slab, changed: impl FnOnce() -> Changed) -> bool {
        let job = Job::Ground(slab);
        if self.asked.contains(&job) || self.room() == 0 {
            return false;
        }
        let changed = changed();
        let mut queue = self.queue.0.lock().expect("not poisoned");
        queue.changed.insert(slab, changed);
        drop(queue);
        self.ask(job);
        true
    }

    /// Whether what's over `of` can be looked at now: not if it's being
    /// done already (something may have changed since), or there's no room.
    pub fn has_room_for_sun(&self, of: Panels) -> bool {
        self.room() > KEPT_FOR_WHOLE && !self.asked.contains(&Job::Sun(of))
    }

    /// Have what the generator puts over `of`'s panels looked at.
    pub fn ask_sun(&mut self, of: Panels, up: Skywards) {
        let mut queue = self.queue.0.lock().expect("not poisoned");
        queue.skywards.insert(of, up);
        drop(queue);
        self.ask(Job::Sun(of));
    }

    /// Have the sections of `task` looked at from afar, as lot `lot`.
    pub fn ask_far(&mut self, lot: u32, task: cubes::Task) {
        self.asked.insert(Job::Far(lot));
        let (queue, wake) = &*self.queue;
        let mut queue = queue.lock().expect("not poisoned");
        queue.far.push_back((lot, task));
        wake.notify_one();
    }

    /// Have it worked out what of `task` doesn't hold.
    pub fn ask_strain(&mut self, task: strain::Task) {
        self.asked.insert(Job::Strain);
        let (queue, wake) = &*self.queue;
        queue.lock().expect("not poisoned").strain = Some(task);
        wake.notify_one();
    }

    /// Have `waste` freed.
    pub fn discard(&self, waste: Vec<Arc<Section>>) {
        let (queue, wake) = &*self.queue;
        queue.lock().expect("not poisoned").waste.extend(waste);
        wake.notify_one();
    }

    /// Something that's done.
    pub fn next(&mut self) -> Option<Done> {
        let (job, done) = self.done.try_recv().ok()?;
        self.asked.remove(&job);
        Some(done)
    }
}

/// What some jobs come with.
#[derive(Default)]
struct With {
    /// What's changed there, for a `Ground`.
    changed: Changed,
    /// The panels, for a `Sun`.
    up: Skywards,
    /// The section as it's saved, for a `Saved`.
    saved: Vec<u8>,
    /// The sections, for a `Far`.
    task: cubes::Task,
    /// The build, for `Strain`.
    strain: strain::Task,
}

/// The next job, once there is one; none when it's over.
fn next_job(queue: &Shared) -> Option<(Job, With)> {
    let (all, wake) = &**queue;
    let mut queue = all.lock().expect("not poisoned");
    loop {
        if queue.stopped {
            return None;
        }
        let job = queue.urgent.pop_front();
        if job.is_none() && !queue.waste.is_empty() {
            let waste = std::mem::take(&mut queue.waste);
            std::mem::drop(queue);
            std::mem::drop(waste);
            queue = all.lock().expect("not poisoned");
            continue;
        }
        let mut with = With::default();
        if let Some(job) = job.or_else(|| queue.rest.pop_front()) {
            match job {
                Job::Ground(slab) => {
                    with.changed = queue.changed.remove(&slab).unwrap_or_default();
                }
                Job::Saved(pos) => with.saved = queue.saved.remove(&pos).unwrap_or_default(),
                Job::Sun(of) => with.up = queue.skywards.remove(&of).unwrap_or_default(),
                _ => {}
            }
            return Some((job, with));
        }
        if let Some(task) = queue.strain.take() {
            with.strain = task;
            return Some((Job::Strain, with));
        }
        if let Some((lot, task)) = queue.far.pop_front() {
            with.task = task;
            return Some((Job::Far(lot), with));
        }
        queue = wake.wait(queue).expect("not poisoned");
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        let (queue, wake) = &*self.queue;
        if let Ok(mut queue) = queue.lock() {
            queue.stopped = true;
        }
        wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use glam::IVec3;

    use super::*;

    /// With more to make than there's room for, what an edit waits for comes
    /// first all the same, and once.
    #[test]
    fn what_an_edit_waits_for_is_made_before_all_else() {
        // (Nobody takes anything up but the test.)
        let (queue, (_finished, done)) = (Shared::default(), channel());
        let mut ahead = Ahead {
            queue: queue.clone(),
            done,
            asked: HashSet::new(),
        };
        let at = |x: i32| SectionPos(IVec3::new(x, 0, 0));
        for x in 0..2 * MOST as i32 {
            ahead.ask(Job::Whole(at(x)));
        }
        assert_eq!(ahead.room(), 0);
        // One long asked for, and one there was no room for.
        let wanted = [at(0), at(2 * MOST as i32 - 1)];
        for pos in wanted.iter().chain(&wanted) {
            ahead.ask_first(*pos);
        }
        let mut made: Vec<Job> = Vec::new();
        while made.len() < MOST + 1 {
            made.push(next_job(&queue).expect("it isn't over").0);
        }
        assert_eq!(made[..2], wanted.map(Job::Whole));
        let all: HashSet<&Job> = made.iter().collect();
        assert_eq!(all.len(), made.len());
        let queue = queue.0.lock().unwrap();
        assert!(queue.rest.is_empty() && queue.urgent.is_empty());
    }
}
