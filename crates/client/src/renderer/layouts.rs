//! What the passes' bind groups hold, group by group.

use wgpu::{BindGroupLayout, BindGroupLayoutEntry, ShaderStages};

const PIXELS: ShaderStages = ShaderStages::FRAGMENT;

pub(super) struct Layouts {
    /// Group 0 of all: globals, palette, draws' places, water's grids
    /// (`shared.rs`).
    pub(super) globals: BindGroupLayout,
    /// Group 1 of what's drawn from meshes (`meshes.rs`).
    pub(super) section: BindGroupLayout,
    /// The sun's shadow maps, near and far.
    pub(super) shadow: BindGroupLayout,
    /// What glass reads: the scene's depth and colour before it, how far
    /// the water in front is, and how deep the nearest glass.
    pub(super) near: BindGroupLayout,
    /// The layers of glass counted (`deep_glass.rs`).
    pub(super) layers: BindGroupLayout,
    /// The opaque scene's depth and colour.
    pub(super) water: BindGroupLayout,
    /// What the water reads: those, and the clouds as seen from under it.
    pub(super) surface: BindGroupLayout,
    /// The scene's depth alone.
    pub(super) depth: BindGroupLayout,
    /// The lighthouses' beams (`beams.rs`).
    pub(super) beams: BindGroupLayout,
    /// One picture to read texel by texel: the ambient occlusion found, or
    /// the ghost's mask.
    pub(super) texels: BindGroupLayout,
}

fn storage(binding: u32, visibility: ShaderStages) -> BindGroupLayoutEntry {
    let ty = wgpu::BufferBindingType::Storage { read_only: true };
    buffer(binding, visibility, ty)
}

fn buffer(
    binding: u32,
    visibility: ShaderStages,
    ty: wgpu::BufferBindingType,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: PIXELS,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler(binding: u32, ty: wgpu::SamplerBindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: PIXELS,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

/// A picture as big as the window, read texel by texel.
fn texels(binding: u32) -> BindGroupLayoutEntry {
    let ty = wgpu::TextureSampleType::Float { filterable: false };
    texture(binding, ty, wgpu::TextureViewDimension::D2)
}

fn depth(binding: u32) -> BindGroupLayoutEntry {
    let ty = wgpu::TextureSampleType::Depth;
    texture(binding, ty, wgpu::TextureViewDimension::D2)
}

impl Layouts {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let layout = |label, entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let smooth = wgpu::TextureSampleType::Float { filterable: true };
        let uniform = wgpu::BufferBindingType::Uniform;
        Self {
            globals: layout(
                "globals",
                &[
                    buffer(0, ShaderStages::VERTEX_FRAGMENT, uniform),
                    storage(1, PIXELS),
                    storage(2, ShaderStages::VERTEX_FRAGMENT),
                    storage(3, ShaderStages::VERTEX_FRAGMENT),
                ],
            ),
            section: layout(
                "section",
                &[
                    storage(0, ShaderStages::VERTEX),
                    storage(1, ShaderStages::VERTEX),
                    storage(2, ShaderStages::VERTEX),
                    storage(5, ShaderStages::VERTEX),
                    texture(3, smooth, wgpu::TextureViewDimension::D3),
                    sampler(4, wgpu::SamplerBindingType::Filtering),
                ],
            ),
            shadow: layout(
                "shadow map",
                &[
                    depth(0),
                    sampler(1, wgpu::SamplerBindingType::Comparison),
                    depth(2),
                ],
            ),
            near: layout("water near", &[depth(0), texels(1), texels(2), depth(3)]),
            layers: layout(
                "glass layers",
                &[texels(0), texels(1), texels(2), texels(3)],
            ),
            water: layout("water", &[depth(0), texels(1)]),
            surface: layout("water's surface", &[depth(0), texels(1), texels(4)]),
            depth: layout("depth", &[depth(0)]),
            beams: layout("beams", &[storage(0, ShaderStages::VERTEX_FRAGMENT)]),
            texels: layout("texels", &[texels(0)]),
        }
    }
}
