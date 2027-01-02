//! Dev aid: how long the GPU spends on each render pass
//! (`BRICKSTEAD_GPU_TIMES=1`), logged as means every second. Costs nothing
//! when it isn't asked for.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Passes a frame can have.
const MOST: u32 = 32;
const BYTES: u64 = MOST as u64 * 2 * 8;

pub struct GpuTimes {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    /// The passes of the frame being recorded, in order.
    names: Vec<&'static str>,
    /// Those of the frame in `read`, until it's been read.
    waiting: Option<Vec<&'static str>>,
    mapped: Arc<AtomicBool>,
    /// Per pass, how long in all (ms) and how many times.
    sums: Vec<(&'static str, f64, u32)>,
    /// How long it was from the first pass's start to the last one's end (ms,
    /// in all) and in how many frames: the copies between them are in that.
    span: (f64, u32),
    /// Nanoseconds a tick.
    tick: f64,
    since: Instant,
}

impl GpuTimes {
    pub const FEATURE: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY;

    pub fn wanted() -> bool {
        std::env::var_os("BRICKSTEAD_GPU_TIMES").is_some()
    }

    /// None if the device can't (or wasn't asked to).
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(Self::FEATURE) {
            return None;
        }
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as Use;
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass times"),
                ty: wgpu::QueryType::Timestamp,
                count: MOST * 2,
            }),
            resolved: buffer("pass times", Use::QUERY_RESOLVE | Use::COPY_SRC),
            read: buffer("pass times read", Use::MAP_READ | Use::COPY_DST),
            names: Vec::new(),
            waiting: None,
            mapped: Default::default(),
            sums: Vec::new(),
            span: (0.0, 0),
            tick: queue.get_timestamp_period() as f64,
            since: Instant::now(),
        })
    }

    /// Time the pass about to begin.
    pub fn pass(&mut self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let k = self.names.len() as u32;
        if k == MOST {
            return None;
        }
        self.names.push(name);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(2 * k),
            end_of_pass_write_index: Some(2 * k + 1),
        })
    }

    /// After the frame's last pass: have its times read, unless an earlier
    /// frame's still are being.
    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let names = std::mem::take(&mut self.names);
        if self.waiting.is_some() || names.is_empty() {
            return;
        }
        encoder.resolve_query_set(&self.queries, 0..names.len() as u32 * 2, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.read, 0, BYTES);
        self.mapped.store(false, Ordering::Release);
        let mapped = self.mapped.clone();
        encoder.map_buffer_on_submit(&self.read, wgpu::MapMode::Read, .., move |r| {
            mapped.store(r.is_ok(), Ordering::Release);
        });
        self.waiting = Some(names);
    }

    /// Take in what's been read; log the means every second.
    pub fn update(&mut self, device: &wgpu::Device) {
        let _ = device.poll(wgpu::PollType::Poll);
        if self.mapped.swap(false, Ordering::AcqRel)
            && let Some(names) = self.waiting.take()
        {
            if let Ok(data) = self.read.slice(..).get_mapped_range() {
                let at = |i: usize| u64::from_le_bytes(data[i * 8..][..8].try_into().unwrap());
                let ends = (0..names.len()).map(|k| at(2 * k + 1)).max();
                let span = ends.unwrap_or(0).saturating_sub(at(0));
                self.span.0 += span as f64 * self.tick / 1e6;
                self.span.1 += 1;
                for (k, &name) in names.iter().enumerate() {
                    let ms = at(2 * k + 1).saturating_sub(at(2 * k)) as f64 * self.tick / 1e6;
                    match self.sums.iter_mut().find(|s| s.0 == name) {
                        Some(s) => {
                            s.1 += ms;
                            // (Several passes of a frame may share a name.)
                            s.2 += !names[..k].contains(&name) as u32;
                        }
                        None => self.sums.push((name, ms, 1)),
                    }
                }
            }
            self.read.unmap();
        }
        if self.since.elapsed().as_secs_f64() >= 1.0 && !self.sums.is_empty() {
            let mean = |s: &(&str, f64, u32)| s.1 / s.2 as f64;
            let each: Vec<String> = (self.sums.iter())
                .map(|s| format!("{} {:.2}", s.0, mean(s)))
                .collect();
            let all: f64 = self.sums.iter().map(mean).sum();
            let (span, frames) = std::mem::take(&mut self.span);
            let span = span / frames.max(1) as f64;
            log::info!(
                "gpu ms: {all:.2} ({}); first to last {span:.2}",
                each.join(", ")
            );
            self.sums.clear();
            self.since = Instant::now();
        }
    }
}
