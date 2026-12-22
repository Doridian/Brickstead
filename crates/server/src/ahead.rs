//! Terrain worked out ahead of being needed, on threads of its own: a
//! section takes several milliseconds to generate, and a tick has 33 for
//! everything. How high and deep columns reach, before they're streamed;
//! the sections round players, as they come near, so that building there
//! needn't wait; and what's built on others, for its lamps and wires
//! (`grid.rs`).

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};

use superbrick_common::lattice::SectionPos;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::worldgen::WorldGen;
use superbrick_common::worldgen::realms::Slab;

/// What to work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    /// The lowest and highest sections of a column.
    Bounds(Slab),
    /// All of a section.
    Whole(SectionPos),
    /// Only what's built on it.
    Built(SectionPos),
}

pub enum Done {
    Bounds(Slab, (i32, i32)),
    Whole(SectionPos, Section),
    Built(SectionPos, Section),
}

/// Most sections being made at once: what's asked for by someone who has
/// flown on isn't worth much.
const MOST: usize = 512;

/// Of those, how many are kept for sections players may build on.
pub const KEPT_FOR_WHOLE: usize = 128;

/// Jobs waiting: those someone's waiting for, then the rest.
#[derive(Default)]
struct Queue {
    urgent: VecDeque<Job>,
    rest: VecDeque<Job>,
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
        // Some of the cores: in singleplayer the game has work for them too.
        let n = std::thread::available_parallelism().map_or(1, |n| n.get());
        for i in 0..(n / 4).clamp(1, 8) {
            let (queue, finished) = (queue.clone(), finished.clone());
            let (reg, wg) = (reg.clone(), wg.clone());
            std::thread::Builder::new()
                .name(format!("ahead-{i}"))
                .spawn(move || {
                    while let Some(job) = next_job(&queue) {
                        let done = match job {
                            Job::Bounds(col) => {
                                let (layer, at) = col;
                                Done::Bounds(col, wg.layer_bounds(layer, at.x, at.y))
                            }
                            Job::Whole(pos) => Done::Whole(pos, wg.generate(&reg, pos)),
                            Job::Built(pos) => Done::Built(pos, wg.built(&reg, pos)),
                        };
                        if finished.send((job, done)).is_err() {
                            return;
                        }
                    }
                })
                .expect("failed to spawn a thread");
        }
        Self {
            queue,
            done,
            asked: HashSet::new(),
        }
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
                Job::Built(_) => queue.rest.push_back(job),
            }
            wake.notify_one();
        }
    }

    /// Something that's done.
    pub fn next(&mut self) -> Option<Done> {
        let (job, done) = self.done.try_recv().ok()?;
        self.asked.remove(&job);
        Some(done)
    }
}

/// The next job, once there is one; none when it's over.
fn next_job(queue: &Shared) -> Option<Job> {
    let (queue, wake) = &**queue;
    let mut queue = queue.lock().expect("not poisoned");
    loop {
        if queue.stopped {
            return None;
        }
        let job = queue.urgent.pop_front();
        if let Some(job) = job.or_else(|| queue.rest.pop_front()) {
            return Some(job);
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
