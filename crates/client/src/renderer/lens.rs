//! A rifle's scope: the world drawn a second time, magnified, only where the
//! eyepiece is, and laid in it (`lens.wgsl`). What's round it isn't magnified.

use glam::{DVec3, Mat4, Vec2};

use super::frame::{Frame, over};
use crate::camera::Camera;
use crate::post::SCENE;

/// An eyepiece, looked through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    pub at: DVec3,
    pub radius: f64,
    pub power: f32,
    /// How much of it shows, 0 to 1.
    pub shows: f32,
}

/// Matches `Lens` in the shader.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Told {
    at: [f32; 2],
    radius: f32,
    shows: f32,
}

/// Where on a picture an eyepiece is, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Round {
    pub at: Vec2,
    pub radius: f32,
}

impl Lens {
    /// Where it is in a picture `size` big of what `camera` sees; none if
    /// it's behind it, or out of it.
    pub(super) fn round(&self, camera: &Camera, view_proj: Mat4, size: Vec2) -> Option<Round> {
        let clip = view_proj * (self.at - camera.pos).as_vec3().extend(1.0);
        if clip.w <= 0.5 || self.shows <= 0.0 {
            return None;
        }
        let ndc = clip.truncate().truncate() / clip.w;
        let round = Round {
            at: (Vec2::new(ndc.x, -ndc.y) * 0.5 + 0.5) * size,
            radius: self.radius as f32 / (clip.w * (camera.fov_y * 0.5).tan()) * 0.5 * size.y,
        };
        (round.radius >= 2.0 && round.within(size).is_some()).then_some(round)
    }

    /// The view through it.
    pub(super) fn camera(&self, camera: &Camera) -> Camera {
        Camera {
            fov_y: 2.0 * ((camera.fov_y * 0.5).tan() / self.power).atan(),
            ..*camera
        }
    }
}

impl Round {
    /// The part of a picture that's drawn for it: a corner, width and height.
    pub fn within(&self, size: Vec2) -> Option<[u32; 4]> {
        let lo = (self.at - self.radius - 4.0)
            .floor()
            .clamp(Vec2::ZERO, size);
        let hi = (self.at + self.radius + 4.0).ceil().clamp(Vec2::ZERO, size);
        let wide = hi - lo;
        (wide.min_element() >= 1.0).then_some([lo.x, lo.y, wide.x, wide.y].map(|v| v as u32))
    }

    /// Where a label at `wide` (pixels) goes that's at `through` in the
    /// magnified picture: there if that's in the glass, nowhere if the glass
    /// is over it.
    pub fn label(&self, wide: Vec2, through: Vec2) -> Option<Vec2> {
        if through.distance(self.at) < self.radius * 0.9 {
            return Some(through);
        }
        (wide.distance(self.at) > self.radius).then_some(wide)
    }
}

/// What it's drawn with.
pub(super) struct Lenses {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    told: wgpu::Buffer,
    pipeline: wgpu::RenderPipeline,
    /// The magnified picture, once there's been one, as big as the scene.
    picture: Option<(wgpu::Texture, wgpu::BindGroup)>,
}

impl Lenses {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lens"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    2,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lens"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/lens.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lens"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lens"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("lens"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            told: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lens"),
                size: size_of::<Told>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            layout,
            pipeline,
            picture: None,
        }
    }

    /// Have somewhere to keep a picture `size` big, and say where it goes.
    pub fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: wgpu::Extent3d,
        (round, shows): (Round, f32),
    ) {
        if self.picture.as_ref().is_none_or(|p| p.0.size() != size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("lens"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&Default::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("lens"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.told.as_entire_binding(),
                    },
                ],
            });
            self.picture = Some((texture, bind));
        }
        let told = Told {
            at: round.at.to_array(),
            radius: round.radius,
            shows,
        };
        queue.write_buffer(&self.told, 0, bytemuck::bytes_of(&told));
    }

    /// Keep what's `within` the scene as the magnified picture.
    pub fn take(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &wgpu::Texture,
        [x, y, width, height]: [u32; 4],
    ) {
        let Some((picture, _)) = &self.picture else {
            return;
        };
        let part = |texture| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(part(scene), part(picture), size);
    }

    /// Lay it in the `scene`.
    pub fn draw(&self, frame: &mut Frame, scene: &wgpu::TextureView) {
        let Some((_, bind)) = &self.picture else {
            return;
        };
        let mut pass = frame.pass("lens", &[over(scene)], None);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    #[test]
    fn what_is_aimed_at_stays_in_the_middle_and_looks_as_many_times_as_big() {
        let size = Vec2::new(1920.0, 1080.0);
        let camera = Camera::new(DVec3::ZERO);
        let ahead = camera.forward();
        let lens = Lens {
            at: ahead.as_dvec3() * 4.0,
            radius: 1.0,
            power: 4.0,
            shows: 1.0,
        };
        let aspect = size.x / size.y;
        let round = (lens.round(&camera, camera.view_proj(aspect), size)).unwrap();
        assert!(round.at.distance(size * 0.5) < 0.01);
        let up = |camera: &Camera| {
            let clip = camera.view_proj(aspect) * (ahead * 100.0 + Vec3::Y).extend(1.0);
            clip.y / clip.w
        };
        assert!((up(&lens.camera(&camera)) / up(&camera) - 4.0).abs() < 0.01);
        let [x, y, w, h] = round.within(size).unwrap();
        assert!(x + w <= 1920 && y + h <= 1080 && w < 1080);
        let behind = Lens {
            at: -lens.at,
            ..lens
        };
        assert!((behind.round(&camera, camera.view_proj(aspect), size)).is_none());
    }

    #[test]
    fn names_are_where_the_glass_shows_who_they_belong_to() {
        let round = Round {
            at: Vec2::splat(500.0),
            radius: 100.0,
        };
        let v = |x: f32| Vec2::new(x, 500.0);
        assert_eq!(round.label(v(510.0), v(540.0)), Some(v(540.0)));
        assert_eq!(round.label(v(560.0), v(740.0)), None);
        assert_eq!(round.label(v(700.0), v(1300.0)), Some(v(700.0)));
    }
}
