//! Background work: section generation and meshing.
//!
//! Jobs are self-contained (a section position, or a snapshot of the
//! sections a mesh needs) so they can run anywhere. Natively they run on a
//! pool of threads. In the browser they run in Web Workers, each with its
//! own instance of the client's wasm, as bytes in and bytes out (see
//! `web`); without workers, inline under a per-frame time budget.

use std::sync::Arc;

use superbrick_common::lattice::SectionPos;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_common::worldgen::WorldGen;
use superbrick_common::{compress, encode};

use crate::light::{self, Roof, Roofs};
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::SectionMesh;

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
            Job::Mesh(pos, world, roofs) => Done::Meshed(pos, self.mesh(&world, pos, &roofs)),
            Job::Lod(key) => Done::Lod(key, lod::mesh(&self.wg, key)),
        }
    }

    fn generated(&self, pos: SectionPos, section: Section) -> Done {
        let roof = light::roof(&self.reg, &section);
        Done::Generated(pos, Box::new(section), roof)
    }

    /// A section's mesh, lit unless there's nothing to light.
    fn mesh(&self, world: &World, pos: SectionPos, roofs: &Roofs) -> SectionMesh {
        let mut m = crate::mesh::mesh_section_with(&self.reg, world, pos, true);
        if !m.is_empty() {
            m.light = light::light(&self.reg, world, pos, roofs);
        }
        m
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::Jobs;
#[cfg(target_arch = "wasm32")]
pub use web::Jobs;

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
                            give_way();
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

#[cfg(target_arch = "wasm32")]
pub mod web {
    //! Jobs in Web Workers. A job crosses as `bitcode` bytes, with
    //! sections in the save encoding; what comes back is the same.

    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use glam::{DVec3, IVec3};
    use js_sys::Uint8Array;
    use superbrick_common::compress;
    use superbrick_common::encode::{self, SectionMeta};
    use superbrick_common::lattice::SectionPos;
    use superbrick_common::section::Section;
    use superbrick_common::world::World;
    use superbrick_common::worldgen::GEN_VERSION;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::*;

    use super::{Context, Done, Job, inline};
    use superbrick_common::worldgen::realms::Layer;

    use crate::lod::{LodKey, LodMesh};
    use crate::mesh::{FreeQuad, Quad, SectionMesh, Stud};

    /// At most this many workers, however many cores.
    const MAX_WORKERS: usize = 6;

    #[derive(bitcode::Encode, bitcode::Decode)]
    enum WireJob {
        Generate([i32; 3]),
        Decode([i32; 3], Vec<u8>),
        Mesh([i32; 3], Vec<([i32; 3], Vec<u8>)>, Vec<[u64; 16]>),
        Lod(Layer, u8, i32, i32),
    }

    #[derive(bitcode::Encode, bitcode::Decode)]
    enum WireDone {
        /// A section in the save encoding, uncompressed.
        Section([i32; 3], Vec<u8>, [u64; 16]),
        Meshed([i32; 3], WireMesh),
        Lod((Layer, u8, i32, i32), [f64; 3], f32, WireMesh),
    }

    #[derive(bitcode::Encode, bitcode::Decode)]
    struct WireMesh {
        quads: Vec<u8>,
        studs: Vec<u8>,
        free: Vec<u8>,
        cables: Vec<u8>,
        light: Vec<u8>,
        clear_quads: u32,
        clear_studs: u32,
        glass_quads: u32,
        glass_studs: u32,
        glass_cables: u32,
        glass_free: u32,
        grass_free: u32,
    }

    impl WireMesh {
        fn new(m: &SectionMesh) -> Self {
            Self {
                quads: bytemuck::cast_slice(&m.quads).to_vec(),
                studs: bytemuck::cast_slice(&m.studs).to_vec(),
                free: bytemuck::cast_slice(&m.free).to_vec(),
                cables: bytemuck::cast_slice(&m.cables).to_vec(),
                light: m.light.clone(),
                clear_quads: m.clear_quads,
                clear_studs: m.clear_studs,
                glass_quads: m.glass_quads,
                glass_studs: m.glass_studs,
                glass_cables: m.glass_cables,
                glass_free: m.glass_free,
                grass_free: m.grass_free,
            }
        }

        fn mesh(&self) -> SectionMesh {
            SectionMesh {
                quads: bytemuck::pod_collect_to_vec::<u8, Quad>(&self.quads),
                studs: bytemuck::pod_collect_to_vec::<u8, Stud>(&self.studs),
                free: bytemuck::pod_collect_to_vec::<u8, FreeQuad>(&self.free),
                cables: bytemuck::pod_collect_to_vec::<u8, crate::cables::CableVertex>(
                    &self.cables,
                ),
                light: self.light.clone(),
                clear_quads: self.clear_quads,
                clear_studs: self.clear_studs,
                glass_quads: self.glass_quads,
                glass_studs: self.glass_studs,
                glass_cables: self.glass_cables,
                glass_free: self.glass_free,
                grass_free: self.grass_free,
            }
        }
    }

    fn encode_section(ctx: &Context, s: &Section) -> Vec<u8> {
        let meta = SectionMeta {
            gen_version: GEN_VERSION,
            pristine: false,
        };
        encode::encode(s, &ctx.reg, meta)
    }

    /// Run one job, in a worker.
    pub fn run(ctx: &Context, job: &[u8]) -> Vec<u8> {
        let job = bitcode::decode::<WireJob>(job).expect("the client sent a bad job");
        let done = match job {
            WireJob::Generate(p) => {
                let s = ctx.wg.generate(&ctx.reg, SectionPos(IVec3::from_array(p)));
                WireDone::Section(p, encode_section(ctx, &s), crate::light::roof(&ctx.reg, &s))
            }
            WireJob::Decode(p, blob) => {
                // Passed on still encoded; the decompression is the work.
                let raw = compress::decompress(&blob).unwrap_or_else(|err| {
                    log::error!("section {p:?} from the server: {err}");
                    encode_section(ctx, &Section::new())
                });
                let roof = encode::decode(&raw, &ctx.reg)
                    .map_or([0; 16], |(s, _)| crate::light::roof(&ctx.reg, &s));
                WireDone::Section(p, raw, roof)
            }
            WireJob::Mesh(p, sections, roofs) => {
                let mut world = World::new();
                for (q, data) in sections {
                    if let Ok((s, _)) = encode::decode(&data, &ctx.reg) {
                        world.insert_section(SectionPos(IVec3::from_array(q)), s);
                    }
                }
                let pos = SectionPos(IVec3::from_array(p));
                let roofs: [[u64; 16]; 9] = roofs.try_into().unwrap_or([[0; 16]; 9]);
                WireDone::Meshed(p, WireMesh::new(&ctx.mesh(&world, pos, &roofs)))
            }
            WireJob::Lod(layer, level, x, z) => {
                let key = LodKey { layer, level, x, z };
                let m = crate::lod::mesh(&ctx.wg, key);
                WireDone::Lod(
                    (layer, level, x, z),
                    m.origin.to_array(),
                    m.scale,
                    WireMesh::new(&m.mesh),
                )
            }
        };
        bitcode::encode(&done)
    }

    /// Answers from the workers, with the worker each came from.
    type Answers = Rc<RefCell<VecDeque<(usize, Vec<u8>)>>>;

    struct Pool {
        workers: Vec<web_sys::Worker>,
        /// Jobs out with each worker.
        busy: Vec<usize>,
        done: Answers,
        _handlers: Vec<Closure<dyn FnMut(web_sys::MessageEvent)>>,
    }

    impl Pool {
        fn start(seed: u64) -> Result<Self, JsValue> {
            // ?workers=0 runs jobs inline, for comparison.
            let search = web_sys::window().and_then(|w| w.location().search().ok());
            if search.is_some_and(|s| s.contains("workers=0")) {
                return Err("turned off by ?workers=0".into());
            }
            let cores =
                web_sys::window().map_or(2.0, |w| w.navigator().hardware_concurrency()) as usize;
            let n = cores.saturating_sub(1).clamp(1, MAX_WORKERS);
            let done = Answers::default();
            let options = web_sys::WorkerOptions::new();
            options.set_type(web_sys::WorkerType::Module);
            let mut workers = Vec::new();
            let mut handlers = Vec::new();
            for i in 0..n {
                let worker = web_sys::Worker::new_with_options("worker.js", &options)?;
                let queue = done.clone();
                let handler = Closure::<dyn FnMut(_)>::new(move |e: web_sys::MessageEvent| {
                    let bytes = Uint8Array::new(&e.data()).to_vec();
                    queue.borrow_mut().push_back((i, bytes));
                });
                worker.set_onmessage(Some(handler.as_ref().unchecked_ref()));
                let init = js_sys::Array::of2(
                    &JsValue::from(seed as u32),
                    &JsValue::from((seed >> 32) as u32),
                );
                worker.post_message(&init)?;
                workers.push(worker);
                handlers.push(handler);
            }
            log::info!("started {n} web workers");
            Ok(Self {
                busy: vec![0; n],
                workers,
                done,
                _handlers: handlers,
            })
        }
    }

    impl Drop for Pool {
        fn drop(&mut self) {
            for w in &self.workers {
                w.terminate();
            }
        }
    }

    pub struct Jobs {
        ctx: Arc<Context>,
        pool: Option<Pool>,
        /// Without workers, jobs run inline.
        inline: inline::Jobs,
    }

    impl Jobs {
        pub fn new(ctx: Arc<Context>) -> Self {
            let pool = Pool::start(ctx.wg.seed())
                .inspect_err(|err| log::warn!("no web workers ({err:?}): working inline"))
                .ok();
            Self {
                inline: inline::Jobs::new(ctx.clone()),
                ctx,
                pool,
            }
        }

        pub fn capacity(&self) -> usize {
            self.pool
                .as_ref()
                .map_or(self.inline.capacity(), |p| p.workers.len() * 2)
        }

        pub fn in_flight(&self) -> usize {
            self.pool
                .as_ref()
                .map_or(self.inline.in_flight(), |p| p.busy.iter().sum())
        }

        pub fn submit(&mut self, job: Job) {
            let Some(pool) = &mut self.pool else {
                self.inline.submit(job);
                return;
            };
            let wire = match job {
                Job::Generate(p) => WireJob::Generate(p.0.to_array()),
                Job::Decode(p, blob) => WireJob::Decode(p.0.to_array(), blob),
                Job::Mesh(p, world, roofs) => WireJob::Mesh(
                    p.0.to_array(),
                    world
                        .sections()
                        .map(|(q, s)| (q.0.to_array(), encode_section(&self.ctx, s)))
                        .collect(),
                    roofs.to_vec(),
                ),
                Job::Lod(k) => WireJob::Lod(k.layer, k.level, k.x, k.z),
            };
            let bytes = Uint8Array::from(&bitcode::encode(&wire)[..]);
            let (i, _) = pool
                .busy
                .iter()
                .enumerate()
                .min_by_key(|&(_, &b)| b)
                .expect("at least one worker");
            pool.busy[i] += 1;
            let transfer = js_sys::Array::of1(&bytes.buffer());
            if let Err(err) = pool.workers[i].post_message_with_transfer(&bytes, &transfer) {
                log::error!("posting a job: {err:?}");
            }
        }

        /// Answers that have come back; the budget is spent decoding them.
        pub fn poll(&mut self, budget: Duration) -> Vec<Done> {
            let Some(pool) = &mut self.pool else {
                return self.inline.poll(budget);
            };
            let start = web_time::Instant::now();
            let mut out = Vec::new();
            loop {
                let Some((i, bytes)) = pool.done.borrow_mut().pop_front() else {
                    break;
                };
                pool.busy[i] -= 1;
                match bitcode::decode::<WireDone>(&bytes) {
                    Ok(WireDone::Section(p, raw, roof)) => {
                        let section = encode::decode(&raw, &self.ctx.reg)
                            .map(|(s, _)| s)
                            .unwrap_or_else(|err| {
                                log::error!("section {p:?}: {err}");
                                Section::new()
                            });
                        out.push(Done::Generated(
                            SectionPos(IVec3::from_array(p)),
                            Box::new(section),
                            roof,
                        ));
                    }
                    Ok(WireDone::Meshed(p, m)) => {
                        out.push(Done::Meshed(SectionPos(IVec3::from_array(p)), m.mesh()));
                    }
                    Ok(WireDone::Lod((layer, level, x, z), origin, scale, m)) => {
                        out.push(Done::Lod(
                            LodKey { layer, level, x, z },
                            LodMesh {
                                origin: DVec3::from_array(origin),
                                scale,
                                mesh: m.mesh(),
                            },
                        ))
                    }
                    Err(err) => log::error!("a worker's answer: {err}"),
                }
                if start.elapsed() >= budget {
                    break;
                }
            }
            out
        }
    }
}

/// Shared context for a seed.
pub fn context(seed: u64) -> Arc<Context> {
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(seed, &reg);
    Arc::new(Context { reg, wg })
}
