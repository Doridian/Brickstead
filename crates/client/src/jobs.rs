//! Background work: section generation and meshing.
//!
//! Jobs are self-contained (a section position, or a snapshot of the
//! sections a mesh needs), and run on a pool of threads: in the browser
//! those are Web Workers sharing our memory (`web/threads.rs`).

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar};

use brickstead_common::lattice::SectionPos;
use brickstead_common::power::Roles;
use brickstead_common::section::Section;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::threads::{self, Mutex};
use brickstead_common::world::World;
use brickstead_common::{compress, encode};
use brickstead_worldgen::WorldGen;
use brickstead_worldgen::lighthouses::{self, Lighthouse};
use glam::IVec2;

use crate::glide::Gliding;
use crate::light::{self, Roof, Roofs};
use crate::lit::{Extents, Lights};
use crate::lit_air::Levels;
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::{SectionMesh, Turner};
use crate::sight::{self, Ask, Traced};
use crate::terrain::made::{self, Made};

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
    /// neighbours, the roofs what's above them, and how its water moves.
    Mesh(SectionPos, World, Box<Roofs>, Gliding),
    /// The same for one that's been meshed, of which only some is new.
    /// Its colours (if so) without lighting it, and its light.
    Again(SectionPos, World, bool, Relit),
    /// Build a far-terrain node, with what's changed in it.
    Lod(LodKey, Vec<(SectionPos, Arc<[u8]>)>),
    /// Mesh a loose construct: which, and the how-manieth to come it is.
    Construct(u32, u64, made::Ask),
    /// How far a light sees.
    Sight(Box<Ask>),
    /// The seed's lighthouses in a square (`lighthouses::SQUARE`).
    Lights(IVec2),
}

/// How a section that's been meshed is to be lit again: not at all, as it
/// was once with the same lamps lit, or anew, its meshes being where they are.
pub enum Relit {
    Not,
    Kept(Lamps, Arc<Lights>),
    New(Lamps, Arc<Extents>, Box<Roofs>),
}

/// The lit lamps that can light a section, in order.
pub type Lamps = Vec<glam::I64Vec3>;

pub enum Done {
    /// A section, and the cell columns it roofs over.
    Generated(SectionPos, Box<Section>, Roof),
    /// With its turning parts, which are drawn on their own, and how light
    /// it is in it, if there's a mesh.
    Meshed(
        SectionPos,
        SectionMesh,
        Vec<Turner>,
        Arc<Extents>,
        Option<Arc<Levels>>,
    ),
    /// What was asked for of `Job::Again`.
    Again(
        SectionPos,
        Option<SectionMesh>,
        Option<(Lamps, Arc<Lights>)>,
    ),
    Lod(LodKey, LodMesh),
    Construct(u32, u64, Box<Made>),
    Sight(Traced),
    Lights(IVec2, Vec<Lighthouse>),
}

/// What every job needs, shared by all workers.
pub struct Context {
    pub reg: ShapeRegistry,
    pub wg: WorldGen,
    /// What of the shapes does what in power and logic.
    pub roles: Roles,
    pub times: crate::times::Jobs,
    /// What of the sections lately traced through stops light.
    pub solids: sight::Cache,
}

impl Context {
    fn run(&self, job: Job) -> Done {
        let start = web_time::Instant::now();
        // (Traces are too short to tell of.)
        let kind = match &job {
            Job::Generate(..) => Some(0),
            Job::Decode(..) => Some(1),
            Job::Mesh(..) | Job::Again(..) | Job::Construct(..) => Some(2),
            Job::Lod(..) => Some(3),
            Job::Sight(..) | Job::Lights(..) => None,
        };
        let done = self.do_job(job);
        if let Some(kind) = kind {
            self.times.did(kind, start);
        }
        done
    }

    fn do_job(&self, job: Job) -> Done {
        match job {
            Job::Generate(pos) => self.generated(pos, self.wg.generate(&self.reg, pos)),
            Job::Decode(pos, blob) => {
                match unpacked(&blob, &self.reg) {
                    Ok(section) => self.generated(pos, section),
                    Err(err) => {
                        // Shown as a hole rather than stopping the game.
                        log::error!("section {:?} from the server: {err}", pos.0);
                        self.generated(pos, Section::new())
                    }
                }
            }
            Job::Mesh(pos, world, roofs, glide) => {
                let (mesh, turners, extents, levels) = self.mesh(&world, pos, &roofs, &glide);
                Done::Meshed(pos, mesh, turners, extents, levels)
            }
            Job::Again(pos, world, looks, light) => {
                let mesh =
                    looks.then(|| crate::mesh::mesh_section_with(&self.reg, &world, pos, true));
                let light = match light {
                    Relit::Not => None,
                    Relit::Kept(lamps, lights) => Some((lamps, lights)),
                    Relit::New(lamps, extents, roofs) => {
                        let light = self.light(&world, pos, &roofs);
                        Some((lamps, Arc::new(extents.lit(&light))))
                    }
                };
                Done::Again(pos, mesh, light)
            }
            Job::Lod(key, changed) => Done::Lod(key, lod::mesh(&self.wg, key, &changed)),
            Job::Construct(id, nth, ask) => {
                Done::Construct(id, nth, Box::new(made::make(self, &ask)))
            }
            Job::Sight(ask) => Done::Sight(sight::trace(&self.reg, &self.solids, *ask)),
            Job::Lights(at) => Done::Lights(at, lighthouses::in_square(&self.wg, at)),
        }
    }

    fn generated(&self, pos: SectionPos, section: Section) -> Done {
        let roof = light::roof(&self.reg, &section);
        Done::Generated(pos, Box::new(section), roof)
    }

    fn light(&self, world: &World, pos: SectionPos, roofs: &Roofs) -> Vec<u8> {
        let start = web_time::Instant::now();
        let light = light::light(&self.reg, world, pos, roofs);
        self.times.did(crate::times::LIGHT, start);
        light
    }

    /// A section's mesh and its turning parts, lit unless there's nothing to
    /// light, and where they are.
    fn mesh(
        &self,
        world: &World,
        pos: SectionPos,
        roofs: &Roofs,
        glide: &Gliding,
    ) -> (SectionMesh, Vec<Turner>, Arc<Extents>, Option<Arc<Levels>>) {
        let mut levels = None;
        let mut turners = crate::mesh::turning(&self.reg, world, pos);
        let mut m = crate::mesh::mesh_gliding(&self.reg, world, pos, true, glide);
        let extents = Extents::of(&m, &turners, pos);
        if !m.is_empty() {
            let lights = extents.lit(&self.light(world, pos, roofs));
            m.light = lights.mesh;
            let there = turners.iter_mut().filter(|t| !t.mesh.is_empty());
            for (t, light) in there.zip(lights.turners) {
                t.mesh.light = light;
            }
            levels = lights.levels;
        }
        m.sight = crate::hidden::sight(&self.reg, world, pos);
        (m, turners, Arc::new(extents), levels)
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
        Self::with_workers(ctx, workers)
    }

    pub fn with_workers(ctx: Arc<Context>, workers: usize) -> Self {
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

    /// Before all that's queued: it's for what's seen now.
    pub fn submit_first(&mut self, job: Job) {
        self.in_flight += 1;
        let (queue, wake) = &*self.queue;
        queue.lock().expect("lock poisoned").jobs.push_front(job);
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

/// The section that's in `blob`, from a server.
fn unpacked(blob: &[u8], reg: &ShapeRegistry) -> Result<Section, String> {
    let raw = compress::decompress_upto(blob, encode::MOST).map_err(|e| e.to_string())?;
    let (section, _meta) = encode::decode(&raw, reg).map_err(|e| e.to_string())?;
    Ok(section)
}

/// Shared context for a seed, and `things` of packs.
pub fn context(seed: u64, things: &[brickstead_common::pack::Held]) -> Arc<Context> {
    let reg = ShapeRegistry::with(things);
    let wg = WorldGen::new(seed, &reg);
    let roles = Roles::new(&reg);
    Arc::new(Context {
        reg,
        roles,
        wg,
        times: Default::default(),
        solids: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::encode::SectionMeta;
    use brickstead_common::lattice::{LocalPos, SECTION_SIZE};
    use brickstead_common::orientation::Orientation;
    use brickstead_common::section::{BrickFlags, SectionBrick};
    use brickstead_common::shape::{BrickKind, Colour};
    use glam::IVec3;

    use super::*;

    /// As many bricks as there's room for, in all colours and turned all ways.
    #[test]
    fn the_fullest_section_there_can_be_is_let_in() {
        let reg = ShapeRegistry::builtin();
        let shapes = ["plate_1x1", "tile_1x1"].map(|n| reg.by_name(n).unwrap());
        let colours: Vec<Colour> = (0..u16::MAX)
            .map(Colour)
            .take_while(|&c| colour::get(c).is_some())
            .filter(|&c| colour::is_buildable(c))
            .collect();
        let size = IVec3::new(10, 4, 10);
        let n = SECTION_SIZE / size;
        let bricks: Vec<SectionBrick> = (0..n.element_product())
            .map(|k| {
                // (Mixed up, so that it packs badly too.)
                let mixed = (k as u32).wrapping_mul(0x9e37_79b9) as usize >> 8;
                SectionBrick {
                    kind: BrickKind {
                        shape: shapes[mixed % 2],
                        colour: colours[mixed / 2 % colours.len()],
                    },
                    pos: LocalPos::new(IVec3::new(k % n.x, k / n.x / n.z, k / n.x % n.z) * size),
                    orient: Orientation::yaw((mixed / 1000 % 4) as u8),
                    flags: BrickFlags::default(),
                    state: 0,
                }
            })
            .collect();
        let section = Section::of(&reg, bricks);
        let raw = encode::encode(&section, &reg, SectionMeta::default());
        assert!(raw.len() * 2 < encode::MOST, "{} bytes", raw.len());
        let got = unpacked(&compress::compress(&raw), &reg).unwrap();
        assert_eq!(got.len(), n.element_product() as usize);
    }

    #[test]
    fn a_little_that_unpacks_to_very_much_is_refused() {
        let reg = ShapeRegistry::builtin();
        let bomb = compress::compress(&vec![0; encode::MOST + 1]);
        assert!(bomb.len() < 10_000, "{}", bomb.len());
        let err = unpacked(&bomb, &reg).err().unwrap();
        assert!(err.contains("too much"), "{err}");
    }
}
