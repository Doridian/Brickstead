//! Dev aid: with `SUPERBRICK_FRAME_TIMES=1`, how long the worker threads
//! spend on each kind of job, logged every second with the steps of the
//! frames. (What the GPU does is in `gpu_times.rs`.)

use std::sync::atomic::{AtomicU64, Ordering};

use web_time::Instant;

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
