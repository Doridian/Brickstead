//! Dev aid: with `BRICKSTEAD_FRAME_TIMES=1`, how long the worker threads
//! spend on each kind of job, logged every second with the steps of the
//! frames. (What the GPU does is in `gpu_times.rs`.)

use std::sync::atomic::{AtomicU64, Ordering};

use web_time::Instant;

/// Kinds of jobs, as `Jobs` counts them.
const KINDS: [&str; 5] = ["generate", "decode", "mesh", "lod", "light"];

/// Which of them is lighting a section, which is part of meshing it and
/// counted by itself as well.
pub const LIGHT: usize = 4;

/// What frames ask of the GPU: draws of meshes, and meshes put on it.
#[derive(Default)]
pub struct Asked {
    frames: AtomicU64,
    draws: AtomicU64,
    meshes: AtomicU64,
    bytes: AtomicU64,
}

pub static ASKED: Asked = Asked {
    frames: AtomicU64::new(0),
    draws: AtomicU64::new(0),
    meshes: AtomicU64::new(0),
    bytes: AtomicU64::new(0),
};

impl Asked {
    pub fn frame(&self) {
        self.frames.fetch_add(1, Ordering::Relaxed);
    }

    pub fn drew(&self) {
        self.draws.fetch_add(1, Ordering::Relaxed);
    }

    /// A mesh of so many bytes, its light and all, went to the GPU.
    pub fn uploaded(&self, bytes: usize) {
        self.meshes.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// What a frame since last told asked for, about.
    pub fn tell(&self) -> String {
        let frames = self.frames.swap(0, Ordering::Relaxed).max(1) as f64;
        let each = |n: &AtomicU64| n.swap(0, Ordering::Relaxed) as f64 / frames;
        let (draws, meshes, bytes) = (each(&self.draws), each(&self.meshes), each(&self.bytes));
        format!(
            "{draws:.0} draws, {meshes:.2} meshes of {:.1} KB in all put on the GPU",
            bytes / 1024.0
        )
    }
}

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
    pub fn tell(&self) -> Option<String> {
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
