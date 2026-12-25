//! What each pass draws with: its shaders, and how it treats depth and
//! colour.

use super::layouts::Layouts;
use super::meshes::{CLOSE_SIDES, FAR_SIDES, STUD_SIDES};
use super::targets::{AO_FORMAT, DEPTH_FORMAT, GLOW_FORMAT, NEAR_FORMAT};
use crate::post::SCENE;
use crate::shaders;

/// Faces, studs, and the faces of shapes that aren't boxes.
pub(super) struct Bricks {
    pub(super) faces: wgpu::RenderPipeline,
    pub(super) studs: wgpu::RenderPipeline,
    pub(super) free: wgpu::RenderPipeline,
}

/// Into the shadow map: just how deep.
pub(super) struct Casting {
    pub(super) faces: wgpu::RenderPipeline,
    pub(super) free: wgpu::RenderPipeline,
    pub(super) cables: wgpu::RenderPipeline,
}

pub(super) struct Pipelines {
    pub(super) shadow: Casting,
    /// The sky, drawn last, where there's nothing before it.
    pub(super) sky: wgpu::RenderPipeline,
    pub(super) scene: Bricks,
    /// The same for what has nothing left out of it (`Drawn::whole`).
    pub(super) whole: Bricks,
    /// Studs up close.
    pub(super) studs_close: wgpu::RenderPipeline,
    /// And those far enough off for fewer sides.
    pub(super) studs_far: wgpu::RenderPipeline,
    pub(super) cable: wgpu::RenderPipeline,
    /// Ambient occlusion, from the depth buffer once the opaque scene is
    /// drawn; then the two drawings that smooth it into the scene.
    pub(super) ao: wgpu::RenderPipeline,
    pub(super) ao_blend: [wgpu::RenderPipeline; 2],
    /// Water's surface, drawn after the opaque scene with its depth to hand.
    pub(super) water: wgpu::RenderPipeline,
    /// Far terrain's water, with reflections, over itself.
    pub(super) far_water: wgpu::RenderPipeline,
    /// What's far off a little soft.
    pub(super) dof: wgpu::RenderPipeline,
    /// The air wavering over lava (`heat.wgsl`).
    pub(super) heat: wgpu::RenderPipeline,
    /// Glass: just how deep it is, that behind other glass, and the nearest.
    pub(super) glass_depth: Bricks,
    pub(super) glass_behind: Bricks,
    pub(super) glass: Bricks,
    pub(super) crystals: Bricks,
    /// Fibres' clear glass, in the see-through pass.
    pub(super) cable_glass: wgpu::RenderPipeline,
    /// The placement preview.
    pub(super) ghost: Bricks,
    pub(super) ghost_cable: wgpu::RenderPipeline,
    /// A whole plan's, over its own depth.
    pub(super) plan_ghost: Bricks,
    /// The glow round it: the piece itself as a mask, then a thin halo drawn
    /// round that, green where it fits and red where not, seen through
    /// what's in front of it.
    pub(super) ghost_mask: Bricks,
    pub(super) glow: wgpu::RenderPipeline,
    /// The crosshair, hotbar and text.
    pub(super) overlay: wgpu::RenderPipeline,
}

impl Pipelines {
    pub(super) fn new(device: &wgpu::Device, layouts: &Layouts) -> Self {
        let layout = |label, groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<_> = groups.iter().map(|g| Some(*g)).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            })
        };
        let Layouts {
            globals,
            section,
            shadow,
            ..
        } = layouts;
        let alone = layout("overlay", &[globals]);
        let casting = layout("shadow", &[globals, section]);
        let solid = layout("terrain", &[globals, section, shadow]);
        // Glass also reads how far off the water in front of it is
        // (`water_near`), to be seen through it.
        let glass = layout("glass", &[globals, section, shadow, &layouts.near]);
        let water = layout("water", &[globals, section, shadow, &layouts.water]);
        let glow = layout("glow", &[globals, &layouts.texels]);

        let pipeline = |layout, label: &str, source, pass| {
            create_pipeline(device, layout, label, source, pass)
        };
        let bricks = |layout, label: &str, pass| {
            let named = |kind| format!("{label} {kind}");
            Bricks {
                faces: pipeline(layout, &named("faces"), shaders::TERRAIN, pass),
                studs: pipeline(layout, &named("studs"), shaders::STUDS, pass),
                free: pipeline(layout, &named("free"), shaders::FREE, pass),
            }
        };
        let sides = |n: u32| format!("const SEGMENTS = {n}u;");
        let studs = |n| shaders::STUDS.replace(&sides(STUD_SIDES), &sides(n));
        let mask = |source| create_mask_pipeline(device, &solid, source);
        let shadow = |source| create_shadow_pipeline(device, &casting, source);
        let (ao, ao_blend) = create_ao_pipelines(device, layouts);
        Self {
            shadow: Casting {
                faces: shadow(shaders::TERRAIN),
                free: shadow(shaders::FREE),
                cables: shadow(shaders::CABLE),
            },
            sky: pipeline(&alone, "sky", shaders::SKY, Pass::Sky),
            scene: bricks(&solid, "scene", Pass::Scene),
            whole: bricks(&solid, "whole", Pass::Whole),
            studs_close: pipeline(&solid, "studs close", &studs(CLOSE_SIDES), Pass::Whole),
            studs_far: pipeline(&solid, "studs far", &studs(FAR_SIDES), Pass::Whole),
            cable: pipeline(&solid, "cable", shaders::CABLE, Pass::Scene),
            ao,
            ao_blend,
            water: create_water_pipeline(device, &water, shaders::TERRAIN, false),
            far_water: create_water_pipeline(device, &water, shaders::TERRAIN, true),
            dof: create_over_scene_pipeline(device, layouts, ("dof", None, shaders::DOF)),
            heat: create_over_scene_pipeline(
                device,
                layouts,
                (
                    "heat",
                    Some(wgpu::BlendState::ALPHA_BLENDING),
                    shaders::HEAT,
                ),
            ),
            glass_depth: bricks(&solid, "glass depth", Pass::GlassDepth),
            glass_behind: bricks(&glass, "glass behind", Pass::GlassBehind),
            glass: bricks(&glass, "glass", Pass::Glass),
            // Crystal, among the glass: each draws only its own.
            crystals: bricks(&glass, "crystal", Pass::Crystal),
            cable_glass: pipeline(&glass, "glass cable", shaders::CABLE, Pass::Glass),
            ghost: bricks(&solid, "ghost", Pass::Ghost),
            ghost_cable: pipeline(&solid, "ghost cable", shaders::CABLE, Pass::Ghost),
            plan_ghost: bricks(&solid, "plan ghost", Pass::PlanGhost),
            ghost_mask: Bricks {
                faces: mask(shaders::TERRAIN),
                studs: mask(shaders::STUDS),
                free: mask(shaders::FREE),
            },
            glow: pipeline(&glow, "glow", shaders::GLOW, Pass::Overlay),
            overlay: pipeline(&alone, "overlay", shaders::OVERLAY, Pass::Overlay),
        }
    }
}

/// How a pipeline treats depth and colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    /// Opaque scene geometry: depth-tested and written, back faces culled.
    Scene,
    /// The same with nothing left out of it (`fs_whole`).
    Whole,
    /// Translucent preview: depth-tested but not written, alpha-blended,
    /// using the `fs_ghost` entry point.
    Ghost,
    /// The same with `fs_plan`, where that's just as deep as what's there
    /// already.
    PlanGhost,
    /// The nearest glass: like `Ghost`, with `fs_glass`.
    Glass,
    /// Glass behind that, with `fs_glass_behind`.
    GlassBehind,
    /// Only how deep the nearest glass is.
    GlassDepth,
    /// Crystal: opaque, showing what's behind it itself (`fs_crystal`).
    Crystal,
    /// The sky, wherever nothing's drawn yet.
    Sky,
    /// Screen overlay: drawn on top, alpha-blended.
    Overlay,
}

fn create_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    label: &str,
    source: &str,
    pass: Pass,
) -> wgpu::RenderPipeline {
    let scene = matches!(pass, Pass::Scene | Pass::Whole);
    let flat = matches!(pass, Pass::Overlay | Pass::Sky);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: (!flat).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(scene || matches!(pass, Pass::Crystal | Pass::GlassDepth)),
            depth_compare: Some(match pass {
                Pass::Overlay => wgpu::CompareFunction::Always,
                // (It's drawn as far off as can be: 0.)
                Pass::Sky => wgpu::CompareFunction::Equal,
                Pass::PlanGhost => wgpu::CompareFunction::GreaterEqual,
                _ => wgpu::CompareFunction::Greater,
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: (pass != Pass::GlassDepth).then_some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(match pass {
                Pass::Ghost => "fs_ghost",
                Pass::PlanGhost => "fs_plan",
                Pass::Glass => "fs_glass",
                Pass::GlassBehind => "fs_glass_behind",
                Pass::Crystal => "fs_crystal",
                Pass::Whole => "fs_whole",
                Pass::Scene | Pass::Sky | Pass::Overlay | Pass::GlassDepth => "fs_main",
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: SCENE,
                blend: match pass {
                    Pass::Scene | Pass::Whole | Pass::Sky | Pass::Crystal | Pass::GlassDepth => {
                        None
                    }
                    Pass::Glass | Pass::GlassBehind => {
                        Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)
                    }
                    Pass::Ghost | Pass::PlanGhost | Pass::Overlay => {
                        Some(wgpu::BlendState::ALPHA_BLENDING)
                    }
                },
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The placement preview, as a mask for its glow.
fn create_mask_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &'static str,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ghost mask"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ghost mask"),
        layout: Some(layout),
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
            entry_point: Some("fs_mask"),
            compilation_options: Default::default(),
            targets: &[Some(GLOW_FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &'static str,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("shadow"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_shadow"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 1,
                slope_scale: 1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

/// Water's surface: drawn from both sides, depth-tested but not written,
/// blended premultiplied (it works out its own coverage from how much
/// water the view passes through).
fn create_water_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &'static str,
    far: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("water"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("water"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            // Far terrain's is drawn again over itself.
            depth_compare: Some(if far {
                wgpu::CompareFunction::GreaterEqual
            } else {
                wgpu::CompareFunction::Greater
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(if far { "fs_far_water" } else { "fs_water" }),
            compilation_options: Default::default(),
            targets: &[
                Some(wgpu::ColorTargetState {
                    format: SCENE,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                // The nearest water surface wins.
                Some(wgpu::ColorTargetState {
                    format: NEAR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Min,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN,
                }),
            ],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Ambient occlusion, fullscreen triangles all: finding it, then darkening
/// the scene by it in two drawings. The opaque scene's alpha says how much
/// of it each pixel takes (none where it glows): the first makes that how
/// much the pixel darkens, the second darkens it and leaves its alpha 1.
fn create_ao_pipelines(
    device: &wgpu::Device,
    layouts: &Layouts,
) -> (wgpu::RenderPipeline, [wgpu::RenderPipeline; 2]) {
    use wgpu::BlendFactor as By;
    let Layouts {
        globals,
        depth,
        texels: found,
        ..
    } = layouts;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ao"),
        source: wgpu::ShaderSource::Wgsl(shaders::AO.into()),
    });
    let pipeline =
        |entry: &str, groups: &[Option<&wgpu::BindGroupLayout>], target: wgpu::ColorTargetState| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ao"),
                bind_group_layouts: groups,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ao"),
                layout: Some(&layout),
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
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(target)],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
    let blend = |entry: &str, color: (By, By), alpha: (By, By), write_mask| {
        let part = |(src_factor, dst_factor)| wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        pipeline(
            entry,
            &[Some(globals), Some(depth), Some(found)],
            wgpu::ColorTargetState {
                format: SCENE,
                blend: Some(wgpu::BlendState {
                    color: part(color),
                    alpha: part(alpha),
                }),
                write_mask,
            },
        )
    };
    (
        pipeline(
            "fs_main",
            &[Some(globals), Some(depth)],
            wgpu::ColorTargetState {
                format: AO_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        ),
        [
            blend(
                "fs_blend",
                (By::Zero, By::One),
                (By::DstAlpha, By::Zero),
                wgpu::ColorWrites::ALPHA,
            ),
            blend(
                "fs_darken",
                (By::Zero, By::OneMinusDstAlpha),
                (By::One, By::Zero),
                wgpu::ColorWrites::ALL,
            ),
        ],
    )
}

/// A pass over the finished scene (depth of field, the air over lava): a
/// fullscreen triangle that draws it again from its copy (`scene`: its depth
/// and colour, the water's group; and how far the water in front is,
/// `water_near`).
fn create_over_scene_pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    (label, blend, source): (&str, Option<wgpu::BlendState>, &str),
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[
            Some(&layouts.globals),
            Some(&layouts.water),
            None,
            Some(&layouts.near),
        ],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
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
                blend,
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
