//! Dev aid: with `SUPERBRICK_FRAME_TIMES=1`, how long the main thread spends
//! on each step of a frame and the worker threads on each kind of job,
//! logged every second. (What the GPU does is in `gpu_times.rs`.)

use std::sync::atomic::{AtomicU64, Ordering};

use web_time::{Duration, Instant};

/// How long each step of the frames took since last told.
pub struct Frames {
    on: bool,
    /// When this frame started, and its last step ended.
    start: Instant,
    last: Instant,
    /// Each step, by name: how long in all, and the longest.
    steps: Vec<(&'static str, Duration, Duration)>,
    /// How long each whole frame took.
    whole: Vec<Duration>,
    told: Instant,
}

impl Frames {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            on: std::env::var_os("SUPERBRICK_FRAME_TIMES").is_some(),
            start: now,
            last: now,
            steps: Vec::new(),
            whole: Vec::new(),
            told: now,
        }
    }

    pub fn start(&mut self) {
        if self.on {
            self.start = Instant::now();
            self.last = self.start;
        }
    }

    /// The step called `name` is done.
    pub fn done(&mut self, name: &'static str) {
        if !self.on {
            return;
        }
        let now = Instant::now();
        let took = now - self.last;
        self.last = now;
        match self.steps.iter_mut().find(|s| s.0 == name) {
            Some((_, all, most)) => {
                *all += took;
                *most = took.max(*most);
            }
            None => self.steps.push((name, took, took)),
        }
    }

    /// The frame's done. Every second, says how they went, and `jobs`.
    pub fn end(&mut self, jobs: Option<&Jobs>) {
        if !self.on {
            return;
        }
        self.whole.push(self.start.elapsed());
        if self.told.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.told = Instant::now();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        self.whole.sort();
        let n = self.whole.len();
        let at = |part: f64| ms(self.whole[(part * (n - 1) as f64) as usize]);
        log::info!(
            "{n} frames, ms: median {:.2}, 95% {:.2}, longest {:.2}",
            at(0.5),
            at(0.95),
            at(1.0)
        );
        let steps: Vec<String> = (self.steps.iter())
            .map(|(name, all, most)| format!("{name} {:.3}/{:.2}", ms(*all / n as u32), ms(*most)))
            .collect();
        log::info!("  mean/longest: {}", steps.join(", "));
        if let Some(told) = jobs.and_then(Jobs::tell) {
            log::info!("  jobs: {told}");
        }
        self.steps.clear();
        self.whole.clear();
    }
}

/// Kinds of jobs, as `Jobs` counts them.
const KINDS: [&str; 4] = ["generate", "decode", "mesh", "lod"];

/// How many jobs of each kind the workers did, and in how many
/// nanoseconds.
#[derive(Default)]
pub struct Jobs([(AtomicU64, AtomicU64); KINDS.len()]);

impl Jobs {
    /// One of the `kind`th kind was done, begun at `start`.
    pub fn did(&self, kind: usize, start: Instant) {
        let (count, nanos) = &self.0[kind];
        count.fetch_add(1, Ordering::Relaxed);
        nanos.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }

    /// What was done since last told, if anything.
    fn tell(&self) -> Option<String> {
        let mut said = Vec::new();
        for (name, (count, nanos)) in KINDS.iter().zip(&self.0) {
            let n = count.swap(0, Ordering::Relaxed);
            let each = nanos.swap(0, Ordering::Relaxed) as f64 / n.max(1) as f64 / 1e6;
            if n > 0 {
                said.push(format!("{n} {name} of {each:.2} ms"));
            }
        }
        (!said.is_empty()).then(|| said.join(", "))
    }
}
