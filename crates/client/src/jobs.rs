//! Background work: section generation and meshing.
//!
//! Jobs are self-contained (a section position, or a snapshot of the
//! sections a mesh needs), and run on a pool of threads: in the browser
//! those are Web Workers sharing our memory (`web/threads.rs`).

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar};

use superbrick_common::lattice::SectionPos;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::threads::{self, Mutex};
use superbrick_common::world::World;
use superbrick_common::{compress, encode};
use superbrick_worldgen::WorldGen;

use crate::light::{self, Roof, Roofs};
use crate::lit::Light;
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::{SectionMesh, Turner};

/// At most this many workers, however many cores: in the browser each is
/// a whole worker.
const MAX_WORKERS: usize = if cfg!(target_arch = "wasm32") {
    16
} else {
    usize::MAX
};

pub enum Job {
    Generate(SectionPos),
    /// Decompress and decode a section blob from the server.
    Decode(SectionPos, Vec<u8>),
    /// Mesh and light a section; the world holds it and its 26
    /// neighbours, the roofs what's above them.
    Mesh(SectionPos, World, Box<Roofs>),
    /// Build a far-terrain node.
    Lod(LodKey),
}

pub enum Done {
    /// A section, and the cell columns it roofs over.
    Generated(SectionPos, Box<Section>, Roof),
    /// With its turning parts, which are drawn on their own.
    Meshed(SectionPos, SectionMesh, Vec<Turner>),
    Lod(LodKey, LodMesh),
}

/// What every job needs, shared by all workers.
pub struct Context {
    pub reg: ShapeRegistry,
    pub wg: WorldGen,
    pub times: crate::times::Jobs,
}

impl Context {
    fn run(&self, job: Job) -> Done {
        let start = web_time::Instant::now();
        let kind = match &job {
            Job::Generate(..) => 0,
            Job::Decode(..) => 1,
            Job::Mesh(..) => 2,
            Job::Lod(..) => 3,
        };
        let done = self.do_job(job);
        self.times.did(kind, start);
        done
    }

    fn do_job(&self, job: Job) -> Done {
        match job {
            Job::Generate(pos) => self.generated(pos, self.wg.generate(&self.reg, pos)),
            Job::Decode(pos, blob) => {
                let section = compress::decompress(&blob)
                    .map_err(|e| e.to_string())
                    .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()));
                match section {
                    Ok((section, _meta)) => self.generated(pos, section),
                    Err(err) => {
                        // Shown as a hole rather than stopping the game.
                        log::error!("section {:?} from the server: {err}", pos.0);
                        self.generated(pos, Section::new())
                    }
                }
            }
            Job::Mesh(pos, world, roofs) => {
                let (mesh, turners) = self.mesh(&world, pos, &roofs);
                Done::Meshed(pos, mesh, turners)
            }
            Job::Lod(key) => Done::Lod(key, lod::mesh(&self.wg, key)),
        }
    }

    fn generated(&self, pos: SectionPos, section: Section) -> Done {
        let roof = light::roof(&self.reg, &section);
        Done::Generated(pos, Box::new(section), roof)
    }

    /// A section's mesh and its turning parts, lit unless there's nothing to
    /// light.
    fn mesh(&self, world: &World, pos: SectionPos, roofs: &Roofs) -> (SectionMesh, Vec<Turner>) {
        let mut turners = crate::mesh::turning(&self.reg, world, pos);
        let mut m = crate::mesh::mesh_section_with(&self.reg, world, pos, true);
        if !m.is_empty() {
            let light = light::light(&self.reg, world, pos, roofs);
            for t in &mut turners {
                t.mesh.light = Light::on_turner(t, pos, &light);
            }
            m.light = Light::on(&m, &light);
        }
        (m, turners)
    }
}

/// Jobs waiting for a worker.
#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// Sections left behind, to free: dozens at once held up the frame for
    /// 2.5 ms.
    waste: Vec<Arc<Section>>,
    stopped: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

pub struct Jobs {
    queue: Shared,
    done: Receiver<Done>,
    workers: usize,
    in_flight: usize,
}

impl Jobs {
    pub fn new(ctx: Arc<Context>) -> Self {
        // Leave a core for the main thread.
        let workers = threads::count().saturating_sub(1).clamp(1, MAX_WORKERS);
        let queue = Shared::default();
        let (finished, done) = channel();
        for i in 0..workers {
            let (ctx, queue, finished) = (ctx.clone(), queue.clone(), finished.clone());
            threads::spawn(format!("worker-{i}"), move || {
                give_way();
                while let Some(job) = next_job(&queue) {
                    if finished.send(ctx.run(job)).is_err() {
                        break;
                    }
                }
            });
        }
        log::info!("started {workers} worker threads");
        Self {
            queue,
            done,
            workers,
            in_flight: 0,
        }
    }

    /// Jobs worth having queued: enough to keep every worker busy, few
    /// enough that priorities stay fresh as the camera moves.
    pub fn capacity(&self) -> usize {
        self.workers * 2
    }

    pub fn in_flight(&self) -> usize {
        self.in_flight
    }

    pub fn submit(&mut self, job: Job) {
        self.in_flight += 1;
        let (queue, wake) = &*self.queue;
        queue.lock().expect("lock poisoned").jobs.push_back(job);
        wake.notify_one();
    }

    /// The next of the jobs finished.
    pub fn poll(&mut self) -> Option<Done> {
        let done = self.done.try_recv().ok()?;
        self.in_flight -= 1;
        Some(done)
    }

    /// Have a worker free `sections`.
    pub fn free(&self, sections: Vec<Arc<Section>>) {
        let (queue, wake) = &*self.queue;
        queue.lock().expect("lock poisoned").waste.extend(sections);
        wake.notify_one();
    }
}

/// The next job, once there is one; none when it's over.
fn next_job(queue: &Shared) -> Option<Job> {
    let (lock, wake) = &**queue;
    let mut queue = lock.lock().expect("lock poisoned");
    loop {
        if queue.stopped {
            return None;
        }
        if !queue.waste.is_empty() {
            let waste = std::mem::take(&mut queue.waste);
            drop(queue);
            drop(waste);
            queue = lock.lock().expect("lock poisoned");
            continue;
        }
        if let Some(job) = queue.jobs.pop_front() {
            return Some(job);
        }
        queue = wake.wait(queue).expect("lock poisoned");
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // Each worker stops after its current job.
        let (queue, wake) = &*self.queue;
        if let Ok(mut queue) = queue.lock() {
            queue.stopped = true;
        }
        wake.notify_all();
    }
}

/// Have this thread run only when those that make the frame don't need
/// the processor: there's one of these for nearly every core.
fn give_way() {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: plain system calls on this thread; 0 is itself. (On
        // Linux niceness is each thread's own.)
        let failed = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) } != 0;
        if failed {
            log::debug!("workers run as eagerly as the rest");
        }
    }
}

/// Shared context for a seed.
pub fn context(seed: u64) -> Arc<Context> {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(seed, &reg);
    Arc::new(Context {
        reg,
        wg,
        times: Default::default(),
    })
}
