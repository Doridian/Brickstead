//! Making pipelines, natively many at once: it's most of the time it takes to
//! start, wherever the driver hasn't kept them from last time. So
//! they're only noted first ([`Jobs`]), then all made ([`Jobs::run`]). A
//! browser makes them side by side by itself (`web/pipes.rs`), asked for in
//! the same order each time.

use std::borrow::Cow;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use super::progress::Progress;

/// Most made at once: each may take a good hundred MB meanwhile.
#[cfg(not(target_arch = "wasm32"))]
const MOST: usize = 16;

/// A pipeline there'll be once the jobs have run.
#[derive(Clone, Default)]
pub(super) struct Pipeline(Arc<OnceLock<wgpu::RenderPipeline>>);

impl Deref for Pipeline {
    type Target = wgpu::RenderPipeline;

    fn deref(&self) -> &wgpu::RenderPipeline {
        self.0.get().expect("made before anything's drawn")
    }
}

/// A shader, read by the first job that needs it, for all that do.
#[derive(Clone)]
pub(super) struct Shader {
    label: &'static str,
    source: Cow<'static, str>,
    made: Arc<OnceLock<wgpu::ShaderModule>>,
}

impl Shader {
    pub(super) fn get(&self, device: &wgpu::Device) -> &wgpu::ShaderModule {
        self.made.get_or_init(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(self.label),
                source: wgpu::ShaderSource::Wgsl(self.source.as_ref().into()),
            })
        })
    }
}

/// (Boxed up for other threads, but for a browser, whose pipelines can't go
/// there.)
trait Job: wgpu::WasmNotSend {
    fn run(self: Box<Self>);
}

impl<F: FnOnce() + wgpu::WasmNotSend> Job for F {
    fn run(self: Box<Self>) {
        self();
    }
}

#[derive(Default)]
pub(super) struct Jobs<'a> {
    jobs: Vec<Box<dyn Job + 'a>>,
}

impl<'a> Jobs<'a> {
    pub(super) fn shader(label: &'static str, source: impl Into<Cow<'static, str>>) -> Shader {
        Shader {
            label,
            source: source.into(),
            made: Default::default(),
        }
    }

    /// Have `make` make one.
    pub(super) fn add(
        &mut self,
        make: impl FnOnce() -> wgpu::RenderPipeline + wgpu::WasmNotSend + 'a,
    ) -> Pipeline {
        let pipeline = Pipeline::default();
        let to = pipeline.clone();
        self.jobs.push(Box::new(move || {
            // (It's the only one to set it.)
            let _ = to.0.set(make());
        }));
        pipeline
    }

    /// Make them all, each a step of `progress`, which has `others` besides.
    pub(super) fn run(self, progress: &Progress, others: u32) {
        progress.expect(self.jobs.len() as u32 + others);
        #[cfg(target_arch = "wasm32")]
        for job in self.jobs {
            job.run();
            progress.did();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            // (All but one of the threads there are: the window's still drawn.)
            let threads = brickstead_common::threads::count().saturating_sub(1);
            let left = std::sync::Mutex::new(self.jobs.into_iter());
            let next = || left.lock().ok()?.next();
            std::thread::scope(|s| {
                for _ in 0..threads.clamp(1, MOST) {
                    s.spawn(|| {
                        while let Some(job) = next().filter(|_| !progress.stopped()) {
                            job.run();
                            progress.did();
                        }
                    });
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::*;

    /// Some that only count, as there's no GPU to make any.
    fn counting(ran: &AtomicU32) -> Jobs<'_> {
        let mut jobs = Jobs::default();
        for _ in 0..50 {
            jobs.jobs.push(Box::new(|| {
                ran.fetch_add(1, Relaxed);
            }));
        }
        jobs
    }

    #[test]
    fn every_job_is_done_once_and_counted() {
        let (ran, progress) = (AtomicU32::new(0), Progress::default());
        counting(&ran).run(&progress, 50);
        assert_eq!(ran.load(Relaxed), 50);
        assert_eq!(progress.share(), 0.5);
    }

    #[test]
    fn once_the_window_is_closed_no_more_jobs_are_begun() {
        let (ran, progress) = (AtomicU32::new(0), Progress::default());
        progress.stop();
        counting(&ran).run(&progress, 0);
        assert_eq!(ran.load(Relaxed), 0);
        assert!(progress.go_on().is_err());
    }
}
