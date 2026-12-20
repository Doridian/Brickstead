//! Background work: section generation and meshing.
//!
//! Jobs are self-contained (a section position, or a snapshot of the
//! sections a mesh needs) so they can run anywhere. Natively they run on a
//! pool of threads. In the browser they run in Web Workers, each with its
//! own instance of the client's wasm, as bytes in and bytes out (see
//! `web`); without workers, inline under a per-frame time budget.

use std::sync::Arc;

use superbrick_common::lattice::SectionPos;
use superbrick_common::power::{self, Part, Roles};
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_common::worldgen::WorldGen;
use superbrick_common::{compress, encode};

use crate::light::{self, Roof, Roofs};
use crate::lod::{self, LodKey, LodMesh};
use crate::mesh::{SectionMesh, mesh_section};

pub enum Job {
    Generate(SectionPos),
    /// Decompress and decode a section blob from the server.
    Decode(SectionPos, Vec<u8>),
    /// Mesh and light a section; the world holds it and its 26
    /// neighbours, the roofs what's above them.
    Mesh(SectionPos, World, Box<Roofs>),
    /// Build a far-terrain node.
    Lod(LodKey),
    /// Find the electrical parts of a section the client doesn't have:
    /// from its blob from the server, or else as generated.
    Parts(SectionPos, Option<Vec<u8>>),
}

pub enum Done {
    /// A section, and the cell columns it roofs over.
    Generated(SectionPos, Box<Section>, Roof),
    Meshed(SectionPos, SectionMesh),
    Lod(LodKey, LodMesh),
    Parts(SectionPos, Vec<Part>),
}

/// What every job needs, shared by all workers.
pub struct Context {
    pub reg: ShapeRegistry,
    pub wg: WorldGen,
    pub roles: Roles,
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
            Job::Parts(pos, blob) => Done::Parts(pos, self.parts(pos, blob)),
        }
    }

    /// The electrical parts of a section: in its blob, or as generated
    /// (where only what's built can have any).
    fn parts(&self, pos: SectionPos, blob: Option<Vec<u8>>) -> Vec<Part> {
        let section = match blob {
            Some(blob) => compress::decompress(&blob)
                .map_err(|e| e.to_string())
                .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()))
                .map(|(s, _)| s)
                .unwrap_or_else(|err| {
                    log::error!("section {:?} from the server: {err}", pos.0);
                    Section::new()
                }),
            None => self.wg.built(&self.reg, pos),
        };
        power::parts(
            &self.reg,
            &self.roles,
            pos.origin(),
            section.iter().map(|(_, b)| b),
        )
    }

    fn generated(&self, pos: SectionPos, section: Section) -> Done {
        let roof = light::roof(&self.reg, &section);
        Done::Generated(pos, Box::new(section), roof)
    }

    /// A section's mesh, lit unless there's nothing to light.
    fn mesh(&self, world: &World, pos: SectionPos, roofs: &Roofs) -> SectionMesh {
        let mut m = mesh_section(&self.reg, world, pos);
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

    use super::{Context, Done, Job, Part, inline};
    use crate::lod::{LodKey, LodMesh};
    use crate::mesh::{FreeQuad, Quad, SectionMesh, Stud};
    use superbrick_common::orientation::Dir;
    use superbrick_common::power::{Gate, Role};

    const GATES: [Gate; 4] = [Gate::Not, Gate::And, Gate::Or, Gate::Xor];

    /// At most this many workers, however many cores.
    const MAX_WORKERS: usize = 6;

    #[derive(bitcode::Encode, bitcode::Decode)]
    enum WireJob {
        Generate([i32; 3]),
        Decode([i32; 3], Vec<u8>),
        Mesh([i32; 3], Vec<([i32; 3], Vec<u8>)>, Vec<[u64; 16]>),
        Lod(u8, i32, i32),
        Parts([i32; 3], Option<Vec<u8>>),
    }

    #[derive(bitcode::Encode, bitcode::Decode)]
    enum WireDone {
        /// A section in the save encoding, uncompressed.
        Section([i32; 3], Vec<u8>, [u64; 16]),
        Meshed([i32; 3], WireMesh),
        Lod((u8, i32, i32), [f64; 3], f32, WireMesh),
        Parts([i32; 3], Vec<WirePart>),
    }

    /// A part: its brick's position and its cells, both corners, then its
    /// role (0 wire, 1 lamp, 2 panel, 3 battery, 4 light pipe, 5 gate, 6
    /// switch, 7 sensor) and amount (a gate's kind × 8 + its facing's
    /// index in `Dir::ALL`; 1 for a switch that's on).
    type WirePart = ([i64; 9], u8, f32);

    fn wire_part(p: &Part) -> WirePart {
        let mut a = [0; 9];
        a[..3].copy_from_slice(&p.pos.to_array());
        a[3..6].copy_from_slice(&p.lo.to_array());
        a[6..].copy_from_slice(&p.hi.to_array());
        let (tag, amount) = match p.role {
            Role::Wire => (0, 0.0),
            Role::Lamp => (1, 0.0),
            Role::Panel(w) => (2, w),
            Role::Battery(c) => (3, c),
            Role::Fiber => (4, 0.0),
            Role::Gate(g, d) => {
                let d = Dir::ALL.iter().position(|&e| e == d).unwrap_or(0);
                (
                    5,
                    (GATES.iter().position(|&h| h == g).unwrap_or(0) * 8 + d) as f32,
                )
            }
            Role::Switch(on) => (6, on as u8 as f32),
            Role::Sensor => (7, 0.0),
        };
        (a, tag, amount)
    }

    fn part((a, tag, amount): WirePart) -> Option<Part> {
        let v = |i: usize| glam::I64Vec3::new(a[i], a[i + 1], a[i + 2]);
        let role = match tag {
            0 => Role::Wire,
            1 => Role::Lamp,
            2 => Role::Panel(amount),
            3 => Role::Battery(amount),
            4 => Role::Fiber,
            5 => {
                let k = amount as usize;
                Role::Gate(*GATES.get(k / 8)?, *Dir::ALL.get(k % 8)?)
            }
            6 => Role::Switch(amount > 0.5),
            7 => Role::Sensor,
            _ => return None,
        };
        Some(Part {
            pos: v(0),
            lo: v(3),
            hi: v(6),
            role,
        })
    }

    #[derive(bitcode::Encode, bitcode::Decode)]
    struct WireMesh {
        quads: Vec<u8>,
        studs: Vec<u8>,
        free: Vec<u8>,
        light: Vec<u8>,
        clear_quads: u32,
        clear_studs: u32,
        glass_quads: u32,
        glass_studs: u32,
    }

    impl WireMesh {
        fn new(m: &SectionMesh) -> Self {
            Self {
                quads: bytemuck::cast_slice(&m.quads).to_vec(),
                studs: bytemuck::cast_slice(&m.studs).to_vec(),
                free: bytemuck::cast_slice(&m.free).to_vec(),
                light: m.light.clone(),
                clear_quads: m.clear_quads,
                clear_studs: m.clear_studs,
                glass_quads: m.glass_quads,
                glass_studs: m.glass_studs,
            }
        }

        fn mesh(&self) -> SectionMesh {
            SectionMesh {
                quads: bytemuck::pod_collect_to_vec::<u8, Quad>(&self.quads),
                studs: bytemuck::pod_collect_to_vec::<u8, Stud>(&self.studs),
                free: bytemuck::pod_collect_to_vec::<u8, FreeQuad>(&self.free),
                light: self.light.clone(),
                clear_quads: self.clear_quads,
                clear_studs: self.clear_studs,
                glass_quads: self.glass_quads,
                glass_studs: self.glass_studs,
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
            WireJob::Parts(p, blob) => WireDone::Parts(
                p,
                ctx.parts(SectionPos(IVec3::from_array(p)), blob)
                    .iter()
                    .map(wire_part)
                    .collect(),
            ),
            WireJob::Lod(level, x, z) => {
                let m = crate::lod::mesh(&ctx.wg, LodKey { level, x, z });
                WireDone::Lod(
                    (level, x, z),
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
                Job::Lod(k) => WireJob::Lod(k.level, k.x, k.z),
                Job::Parts(p, blob) => WireJob::Parts(p.0.to_array(), blob),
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
                    Ok(WireDone::Lod((level, x, z), origin, scale, m)) => out.push(Done::Lod(
                        LodKey { level, x, z },
                        LodMesh {
                            origin: DVec3::from_array(origin),
                            scale,
                            mesh: m.mesh(),
                        },
                    )),
                    Ok(WireDone::Parts(p, parts)) => out.push(Done::Parts(
                        SectionPos(IVec3::from_array(p)),
                        parts.into_iter().filter_map(part).collect(),
                    )),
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
    let roles = Roles::new(&reg);
    Arc::new(Context { reg, wg, roles })
}
