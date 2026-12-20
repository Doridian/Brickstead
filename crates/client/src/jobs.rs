//! Background work: section generation and meshing.
//!
//! Jobs are self-contained (a section position, or a snapshot of the
//! sections a mesh needs) so they can run anywhere. Natively they run on a
//! pool of threads. In the browser they run inline under a per-frame time
//! budget for now; Web Workers come later (§12).

use std::sync::Arc;

use superbrick_common::lattice::SectionPos;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_common::worldgen::WorldGen;
use superbrick_common::{compress, encode};

use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::{SectionMesh, mesh_section};

pub enum Job {
    Generate(SectionPos),
    /// Decompress and decode a section blob from the server.
    Decode(SectionPos, Vec<u8>),
    /// Mesh a section; the world holds it and its 26 neighbours.
    Mesh(SectionPos, World),
    /// Build a far-terrain node.
    Lod(LodKey),
}

pub enum Done {
    Generated(SectionPos, Box<Section>),
    Meshed(SectionPos, SectionMesh),
    Lod(LodKey, LodMesh),
}

/// What every job needs, shared by all workers.
pub struct Context {
    pub reg: ShapeRegistry,
    pub wg: WorldGen,
}

impl Context {
    fn run(&self, job: Job) -> Done {
        match job {
            Job::Generate(pos) => Done::Generated(pos, Box::new(self.wg.generate(&self.reg, pos))),
            Job::Decode(pos, blob) => {
                let section = compress::decompress(&blob)
                    .map_err(|e| e.to_string())
                    .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()));
                match section {
                    Ok((section, _meta)) => Done::Generated(pos, Box::new(section)),
                    Err(err) => {
                        // Shown as a hole rather than stopping the game.
                        log::error!("section {:?} from the server: {err}", pos.0);
                        Done::Generated(pos, Box::default())
                    }
                }
            }
            Job::Mesh(pos, world) => Done::Meshed(pos, mesh_section(&self.reg, &world, pos)),
            Job::Lod(key) => Done::Lod(key, lod::mesh(&self.wg, key)),
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use inline::Jobs;
#[cfg(not(target_arch = "wasm32"))]
pub use native::Jobs;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    use super::{Context, Done, Job};

    pub struct Jobs {
        /// `None` only while dropping, to stop the workers.
        submit: Option<Sender<Job>>,
        done: Receiver<Done>,
        workers: Vec<thread::JoinHandle<()>>,
        in_flight: usize,
    }

    impl Jobs {
        pub fn new(ctx: Arc<Context>) -> Self {
            // Leave a core for the main thread.
            let n = thread::available_parallelism()
                .map_or(2, |n| n.get())
                .saturating_sub(1)
                .max(1);
            let (submit, jobs) = channel::<Job>();
            let (finished, done) = channel();
            let jobs = Arc::new(Mutex::new(jobs));
            let workers = (0..n)
                .map(|i| {
                    let (ctx, jobs, finished) = (ctx.clone(), jobs.clone(), finished.clone());
                    thread::Builder::new()
                        .name(format!("worker-{i}"))
                        .spawn(move || {
                            loop {
                                // Hold the lock only while taking a job.
                                let job = jobs.lock().expect("job queue poisoned").recv();
                                let Ok(job) = job else { break };
                                if finished.send(ctx.run(job)).is_err() {
                                    break;
                                }
                            }
                        })
                        .expect("failed to spawn worker thread")
                })
                .collect();
            log::info!("started {n} worker threads");
            Self {
                submit: Some(submit),
                done,
                workers,
                in_flight: 0,
            }
        }

        /// Jobs worth having queued: enough to keep every worker busy, few
        /// enough that priorities stay fresh as the camera moves.
        pub fn capacity(&self) -> usize {
            self.workers.len() * 2
        }

        pub fn in_flight(&self) -> usize {
            self.in_flight
        }

        pub fn submit(&mut self, job: Job) {
            self.in_flight += 1;
            self.submit
                .as_ref()
                .expect("jobs are running")
                .send(job)
                .expect("workers stopped");
        }

        /// Finished jobs. Natively this never blocks; the budget is unused.
        pub fn poll(&mut self, _budget: Duration) -> Vec<Done> {
            let done: Vec<_> = self.done.try_iter().collect();
            self.in_flight -= done.len();
            done
        }
    }

    impl Drop for Jobs {
        fn drop(&mut self) {
            // Closing the queue stops each worker after its current job.
            self.submit = None;
            for w in self.workers.drain(..) {
                let _ = w.join();
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod inline {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::time::Duration;

    use web_time::Instant;

    use super::{Context, Done, Job};

    pub struct Jobs {
        ctx: Arc<Context>,
        queue: VecDeque<Job>,
    }

    impl Jobs {
        pub fn new(ctx: Arc<Context>) -> Self {
            Self {
                ctx,
                queue: VecDeque::new(),
            }
        }

        pub fn capacity(&self) -> usize {
            4
        }

        pub fn in_flight(&self) -> usize {
            self.queue.len()
        }

        pub fn submit(&mut self, job: Job) {
            self.queue.push_back(job);
        }

        /// Runs queued jobs until the budget is spent (at least one).
        pub fn poll(&mut self, budget: Duration) -> Vec<Done> {
            let start = Instant::now();
            let mut done = Vec::new();
            while let Some(job) = self.queue.pop_front() {
                done.push(self.ctx.run(job));
                if start.elapsed() >= budget {
                    break;
                }
            }
            done
        }
    }
}

/// Shared context for a seed.
pub fn context(seed: u64) -> Arc<Context> {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(seed, &reg);
    Arc::new(Context { reg, wg })
}
