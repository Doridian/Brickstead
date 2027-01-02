//! What a round trip to the graphics card costs a program that draws nothing,
//! as a server would make it: bytes sent there, a shader run over them, and
//! the answer read back.
//!
//! cargo run --release -p brickstead-client --example card
//!
//! `once a tick` leaves 33 ms between trips, in which the card may go to
//! sleep; `at once` leaves none.

use std::time::{Duration, Instant};

use anyhow::Context;
use wgpu::util::DeviceExt as _;

const SHADER: &str = "
@group(0) @binding(0) var<storage, read> given: array<u32>;
@group(0) @binding(1) var<storage, read_write> answer: array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) n: vec3<u32>) {
    let i = id.x + id.y * n.x * 64u;
    if i < arrayLength(&given) {
        answer[i] = given[i] * 3u + 1u;
    }
}";

fn main() -> anyhow::Result<()> {
    let start = Instant::now();
    let instance = wgpu::Instance::default();
    let asked = wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    };
    let adapter = pollster::block_on(instance.request_adapter(&asked)).context("no card")?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: adapter.limits(),
        ..Default::default()
    }))?;
    println!(
        "{:?}, there after {:.0?}",
        adapter.get_info().name,
        start.elapsed()
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    println!(
        "{:>10} {:12} {:>10} {:>8} {:>8} {:>8}   (ms)",
        "each way", "", "handed over", "median", "99%", "longest"
    );
    for size in [4 << 10, 64 << 10, 1 << 20, 8 << 20, 64 << 20] {
        let data: Vec<u32> = (0..size as u32 / 4).collect();
        let bytes: &[u8] = bytemuck::cast_slice(&data);
        let given = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let answer = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let back = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
        let bound = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[&given, &answer]
                .map(|b| b.as_entire_binding())
                .into_iter()
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect::<Vec<_>>(),
        });
        for (name, rest) in [("at once", 0), ("once a tick", 33)] {
            let trips = if rest > 0 { 150 } else { 300 };
            let trips = if size > 8 << 20 { trips / 5 } else { trips };
            let (mut over, mut whole) = (Vec::new(), Vec::new());
            for _ in 0..trips {
                std::thread::sleep(Duration::from_millis(rest));
                let since = Instant::now();
                queue.write_buffer(&given, 0, bytes);
                let mut encoder = device.create_command_encoder(&Default::default());
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bound, &[]);
                let groups = (data.len() as u32).div_ceil(64);
                let wide = groups.min(1024);
                pass.dispatch_workgroups(wide, groups.div_ceil(wide), 1);
                drop(pass);
                encoder.copy_buffer_to_buffer(&answer, 0, &back, 0, size);
                queue.submit([encoder.finish()]);
                back.map_async(wgpu::MapMode::Read, .., |r| r.expect("the card answers"));
                over.push(since.elapsed());
                device.poll(wgpu::PollType::wait_indefinitely())?;
                let sum: u32 = {
                    let got = back.get_mapped_range(..)?;
                    let got: &[u32] = bytemuck::cast_slice(&got);
                    got.iter().fold(0, |a, b| a.wrapping_add(*b))
                };
                std::hint::black_box(sum);
                back.unmap();
                whole.push(since.elapsed());
            }
            over.sort();
            whole.sort();
            let ms = |d: Duration| d.as_secs_f64() * 1e3;
            let n = whole.len();
            println!(
                "{:>7} kB {name:12} {:10.3} {:8.3} {:8.3} {:8.3}",
                size >> 10,
                ms(over[n / 2]),
                ms(whole[n / 2]),
                ms(whole[n * 99 / 100]),
                ms(whole[n - 1]),
            );
        }
    }
    one_after_another(&device, &queue, &pipeline)
}

/// How long small steps take that each need what the one before made, as a
/// solver's do: all handed over at once, so it's the card alone.
fn one_after_another(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
) -> anyhow::Result<()> {
    const STEPS: u32 = 2000;
    for groups in [1u32, 64, 1024] {
        let buffer = || {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: groups as u64 * 256,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        let (a, b) = (buffer(), buffer());
        let bind = |from: &wgpu::Buffer, to: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: from.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: to.as_entire_binding(),
                    },
                ],
            })
        };
        let ways = [bind(&a, &b), bind(&b, &a)];
        let mut took = Vec::new();
        for _ in 0..10 {
            let since = Instant::now();
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            for k in 0..STEPS {
                pass.set_bind_group(0, &ways[k as usize % 2], &[]);
                pass.dispatch_workgroups(groups, 1, 1);
            }
            drop(pass);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            took.push(since.elapsed());
        }
        took.sort();
        println!(
            "{STEPS} steps one after another, {} numbers each: {:.1} µs a step",
            groups * 64,
            took[5].as_secs_f64() * 1e6 / STEPS as f64
        );
    }
    Ok(())
}
