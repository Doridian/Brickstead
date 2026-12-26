//! The GPU and the window's surface, as they're asked for.

use std::sync::Arc;

use anyhow::Context;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use crate::post::SCENE;

/// Native builds use Vulkan, but Metal on macOS, which comes without Vulkan
/// (override with `WGPU_BACKEND`); the web build uses WebGPU.
fn backends() -> wgpu::Backends {
    #[cfg(not(any(target_arch = "wasm32", target_os = "macos")))]
    let default = wgpu::Backends::VULKAN;
    #[cfg(target_os = "macos")]
    let default = wgpu::Backends::METAL;
    #[cfg(target_arch = "wasm32")]
    let default = wgpu::Backends::BROWSER_WEBGPU;
    wgpu::Backends::from_env().unwrap_or(default)
}

pub(super) fn present_mode(vsync: bool) -> wgpu::PresentMode {
    #[cfg(not(target_arch = "wasm32"))]
    let vsync = vsync && std::env::var("BRICKSTEAD_VSYNC").map_or(true, |v| v != "0");
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

pub(super) struct Opened {
    pub(super) surface: wgpu::Surface<'static>,
    pub(super) adapter: wgpu::Adapter,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
}

pub(super) async fn open(
    window: Arc<Window>,
    display: OwnedDisplayHandle,
) -> anyhow::Result<Opened> {
    let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
    desc.backends = backends();
    let instance = wgpu::Instance::new(desc);
    let surface = instance.create_surface(window)?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .context("no compatible GPU adapter found")?;
    log::info!("using adapter: {:?}", adapter.get_info());

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("device"),
            required_features: if crate::gpu_times::GpuTimes::wanted() {
                adapter.features() & crate::gpu_times::GpuTimes::FEATURE
            } else {
                wgpu::Features::empty()
            },
            // Storage buffers in the vertex stage rule out WebGL2.
            // Sections pull five storage buffers into the vertex stage,
            // more than the downlevel four; WebGPU always has eight.
            required_limits: wgpu::Limits {
                max_storage_buffers_per_shader_stage: adapter
                    .limits()
                    .max_storage_buffers_per_shader_stage
                    .min(8),
                ..wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
            },
            ..Default::default()
        })
        .await?;
    Ok(Opened {
        surface,
        adapter,
        device,
        queue,
    })
}

/// How to have the surface to begin with, `size` across, and what it can do.
pub(super) fn configuration(
    surface: &wgpu::Surface,
    adapter: &wgpu::Adapter,
    size: winit::dpi::PhysicalSize<u32>,
) -> anyhow::Result<(wgpu::SurfaceConfiguration, wgpu::SurfaceCapabilities)> {
    let mut config = surface
        .get_default_config(adapter, size.width.max(1), size.height.max(1))
        .context("surface not supported by adapter")?;
    // Out through an sRGB format, unless it's to be HDR (post.rs): the
    // surface's own if it has one, else an sRGB view of it (WebGPU
    // canvases only come in plain formats).
    let caps = surface.get_capabilities(adapter);
    if let Some(format) = caps
        .formats
        .iter()
        .copied()
        .find(|f| f.remove_srgb_suffix() != *f)
    {
        config.format = format;
    } else if config.format == SCENE {
        // (Half floats have no such view.)
        let eight = caps.formats.iter().find(|&&f| f != SCENE);
        config.format = *eight.context("no surface format to draw in")?;
    }
    Ok((config, caps))
}
