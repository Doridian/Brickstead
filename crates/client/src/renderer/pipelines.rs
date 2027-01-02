//! What each pass draws with: its shaders, and how it treats depth and
//! colour.

use super::deep_glass::{COUNT_FORMAT, COUNTS, Ending, create_ending_pipeline};
use super::layouts::Layouts;
use super::making::{Jobs, Pipeline, Shader};
use super::meshes::{CLOSE_SIDES, FAR_SIDES, STUD_SIDES};
use super::progress::Progress;
use super::targets::{AO_FORMAT, DEPTH_FORMAT, GLOW_FORMAT, LAVA_FORMAT, NEAR_FORMAT};
use crate::post::SCENE;
use crate::shaders;

/// Faces, studs, and the faces of shapes that aren't boxes.
pub(super) struct Bricks {
    pub(super) faces: Pipeline,
    pub(super) studs: Pipeline,
    pub(super) free: Pipeline,
}

/// Into the shadow map: just how deep.
pub(super) struct Casting {
    pub(super) faces: Pipeline,
    pub(super) free: Pipeline,
    pub(super) cables: Pipeline,
    /// Faces into the far one.
    pub(super) far: Pipeline,
}

pub(super) struct Pipelines {
    pub(super) shadow: Casting,
    /// The sky, drawn last, where there's nothing before it.
    pub(super) sky: Pipeline,
    pub(super) scene: Bricks,
    /// The same for what has nothing left out of it (`Drawn::whole`).
    pub(super) whole: Bricks,
    /// Studs up close.
    pub(super) studs_close: Pipeline,
    /// And those far enough off for fewer sides.
    pub(super) studs_far: Pipeline,
    pub(super) cable: Pipeline,
    /// Ambient occlusion, from the depth buffer once the opaque scene is
    /// drawn; then the two drawings that smooth it into the scene.
    pub(super) ao: Pipeline,
    pub(super) ao_blend: [Pipeline; 2],
    /// Water's surface, drawn after the opaque scene with its depth to hand.
    pub(super) water: Pipeline,
    /// Far terrain's water, with reflections, over itself.
    pub(super) far_water: Pipeline,
    /// What's far off a little soft.
    pub(super) dof: Pipeline,
    /// The air wavering over lava (`heat.wgsl`): where there's lava, what's
    /// under each place, and about there, and then the air.
    pub(super) heat: [Pipeline; 4],
    /// Glass: just how deep it is, that behind other glass, and the nearest.
    pub(super) glass_depth: Bricks,
    pub(super) glass_behind: Bricks,
    pub(super) glass: Bricks,
    pub(super) crystals: Bricks,
    /// How many layers of it there are, and the two drawings that leave out
    /// what's behind too many (`deep_glass.rs`).
    pub(super) glass_layers: Bricks,
    pub(super) glass_end: [Pipeline; 2],
    /// Fibres' clear glass, in the see-through pass.
    pub(super) cable_glass: Pipeline,
    /// The placement preview.
    pub(super) ghost: Bricks,
    pub(super) ghost_cable: Pipeline,
    /// A whole plan's, over its own depth.
    pub(super) plan_ghost: Bricks,
    /// The glow round it: the piece itself as a mask, then a thin halo drawn
    /// round that, green where it fits and red where not, seen through
    /// what's in front of it.
    pub(super) ghost_mask: Bricks,
    pub(super) glow: Pipeline,
    /// The crosshair, hotbar and text.
    pub(super) overlay: Pipeline,
}

impl Pipelines {
    /// (`others`: the steps of `progress` there are besides.)
    pub(super) fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        progress: &Progress,
        others: u32,
    ) -> Self {
        let mut jobs = Jobs::default();
        let all = Self::noted(&mut jobs, device, layouts);
        jobs.run(progress, others);
        all
    }

    /// All of them, for `jobs` to make.
    fn noted<'a>(jobs: &mut Jobs<'a>, device: &'a wgpu::Device, layouts: &'a Layouts) -> Self {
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
        let water = layout("water", &[globals, section, shadow, &layouts.surface]);
        let glow = layout("glow", &[globals, &layouts.texels]);

        let sides = |n: u32| format!("const SEGMENTS = {n}u;");
        let round = |n| shaders::STUDS.replace(&sides(STUD_SIDES), &sides(n));
        let terrain = Jobs::shader("terrain", shaders::TERRAIN);
        let studs = Jobs::shader("studs", shaders::STUDS);
        let free = Jobs::shader("free", shaders::FREE);
        let cable = Jobs::shader("cable", shaders::CABLE);
        let sky = Jobs::shader("sky", shaders::SKY);
        let studs_close = Jobs::shader("studs close", round(CLOSE_SIDES));
        let studs_far = Jobs::shader("studs far", round(FAR_SIDES));

        let mut pipeline = |layout: &wgpu::PipelineLayout, label: &str, shader: &Shader, pass| {
            let (layout, label, shader) = (layout.clone(), label.to_owned(), shader.clone());
            jobs.add(move || create_pipeline(device, &layout, &label, shader.get(device), pass))
        };
        let mut bricks = |layout: &wgpu::PipelineLayout, label: &str, pass| {
            let mut named =
                |kind, shader| pipeline(layout, &format!("{label} {kind}"), shader, pass);
            Bricks {
                faces: named("faces", &terrain),
                studs: named("studs", &studs),
                free: named("free", &free),
            }
        };
        // (The slowest first, or all would wait for one begun last.)
        let scene = bricks(&solid, "scene", Pass::Scene);
        let whole = bricks(&solid, "whole", Pass::Whole);
        let glass_behind = bricks(&glass, "glass behind", Pass::GlassBehind);
        let nearest_glass = bricks(&glass, "glass", Pass::Glass);
        let plan_ghost = bricks(&solid, "plan ghost", Pass::PlanGhost);
        let ghost = bricks(&solid, "ghost", Pass::Ghost);
        let glass_depth = bricks(&solid, "glass depth", Pass::GlassDepth);
        // Crystal, among the glass: each draws only its own.
        let crystals = bricks(&glass, "crystal", Pass::Crystal);
        let glass_layers = bricks(&glass, "glass layers", Pass::GlassLayers);
        let sky = pipeline(&alone, "sky", &sky, Pass::Sky);
        let studs_close = pipeline(&solid, "studs close", &studs_close, Pass::Whole);
        let studs_far = pipeline(&solid, "studs far", &studs_far, Pass::Whole);
        let cables = pipeline(&solid, "cable", &cable, Pass::Scene);
        let cable_glass = pipeline(&glass, "glass cable", &cable, Pass::Glass);
        let ghost_cable = pipeline(&solid, "ghost cable", &cable, Pass::Ghost);
        let glow = pipeline(
            &glow,
            "glow",
            &Jobs::shader("glow", shaders::GLOW),
            Pass::Overlay,
        );
        let overlay = pipeline(
            &alone,
            "overlay",
            &Jobs::shader("overlay", shaders::OVERLAY),
            Pass::Overlay,
        );

        let mut mask = |shader: &Shader| {
            let (layout, shader) = (solid.clone(), shader.clone());
            jobs.add(move || create_mask_pipeline(device, &layout, shader.get(device)))
        };
        let ghost_mask = Bricks {
            faces: mask(&terrain),
            studs: mask(&studs),
            free: mask(&free),
        };
        let mut cast = |shader: &Shader, seen: &'static str| {
            let (layout, shader) = (casting.clone(), shader.clone());
            jobs.add(move || create_shadow_pipeline(device, &layout, shader.get(device), seen))
        };
        let shadow = Casting {
            faces: cast(&terrain, "vs_shadow"),
            free: cast(&free, "vs_shadow"),
            cables: cast(&cable, "vs_shadow"),
            far: cast(&terrain, "vs_far_shadow"),
        };
        let mut surface = |far| {
            let (layout, shader) = (water.clone(), terrain.clone());
            jobs.add(move || create_water_pipeline(device, &layout, shader.get(device), far))
        };
        let (water, far_water) = (surface(false), surface(true));
        let mut over = |shader: &Shader, found, entry, target| {
            let shader = shader.clone();
            jobs.add(move || {
                let shader = shader.get(device);
                create_over_scene_pipeline(device, layouts, (shader, entry), found, target)
            })
        };
        let onto_scene = |blend| wgpu::ColorTargetState {
            format: SCENE,
            blend,
            write_mask: wgpu::ColorWrites::COLOR,
        };
        let dof = Jobs::shader("dof", shaders::DOF);
        let dof = over(&dof, None, "fs_main", onto_scene(None));
        let air = Jobs::shader("heat", shaders::HEAT);
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let heat = [
            ("fs_lava", LAVA_FORMAT.into()),
            ("fs_under", LAVA_FORMAT.into()),
            ("fs_about", LAVA_FORMAT.into()),
            ("fs_main", onto_scene(blend)),
        ]
        .map(|(entry, target)| over(&air, Some(&layouts.texels), entry, target));
        let end = Jobs::shader("glass end", shaders::DEEP_GLASS);
        let glass_end = [Ending::Find, Ending::Hide].map(|what| {
            let shader = end.clone();
            jobs.add(move || create_ending_pipeline(device, layouts, shader.get(device), what))
        });
        let ao = Jobs::shader("ao", shaders::AO);
        let [ao, darkens, darken] = [Ao::Find, Ao::Darkens, Ao::Darken].map(|what| {
            let shader = ao.clone();
            jobs.add(move || create_ao_pipeline(device, layouts, shader.get(device), what))
        });
        Self {
            shadow,
            sky,
            scene,
            whole,
            studs_close,
            studs_far,
            cable: cables,
            ao,
            ao_blend: [darkens, darken],
            water,
            far_water,
            dof,
            heat,
            glass_depth,
            glass_behind,
            glass: nearest_glass,
            crystals,
            glass_layers,
            glass_end,
            cable_glass,
            ghost,
            ghost_cable,
            plan_ghost,
            ghost_mask,
            glow,
            overlay,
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
    /// One more layer of glass, added up with the others.
    GlassLayers,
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
    shader: &wgpu::ShaderModule,
    pass: Pass,
) -> wgpu::RenderPipeline {
    let scene = matches!(pass, Pass::Scene | Pass::Whole);
    let flat = matches!(pass, Pass::Overlay | Pass::Sky);
    let drawn = [Some(wgpu::ColorTargetState {
        format: SCENE,
        blend: match pass {
            Pass::Scene
            | Pass::Whole
            | Pass::Sky
            | Pass::Crystal
            | Pass::GlassLayers
            | Pass::GlassDepth => None,
            Pass::Glass | Pass::GlassBehind => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            Pass::Ghost | Pass::PlanGhost | Pass::Overlay => Some(wgpu::BlendState::ALPHA_BLENDING),
        },
        write_mask: wgpu::ColorWrites::ALL,
    })];
    let adds = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let counted = [(); COUNTS].map(|()| {
        Some(wgpu::ColorTargetState {
            format: COUNT_FORMAT,
            blend: Some(wgpu::BlendState {
                color: adds,
                alpha: adds,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: (!flat).then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: (pass != Pass::GlassLayers).then(|| wgpu::DepthStencilState {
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
            module: shader,
            entry_point: Some(match pass {
                Pass::Ghost => "fs_ghost",
                Pass::PlanGhost => "fs_plan",
                Pass::Glass => "fs_glass",
                Pass::GlassBehind => "fs_glass_behind",
                Pass::GlassLayers => "fs_layers",
                Pass::Crystal => "fs_crystal",
                Pass::Whole => "fs_whole",
                Pass::Scene | Pass::Sky | Pass::Overlay | Pass::GlassDepth => "fs_main",
            }),
            compilation_options: Default::default(),
            targets: if pass == Pass::GlassLayers {
                &counted
            } else {
                &drawn
            },
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The placement preview, as a mask for its glow.
fn create_mask_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ghost mask"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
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
    shader: &wgpu::ShaderModule,
    seen: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(seen),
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
    shader: &wgpu::ShaderModule,
    far: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("water"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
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
            module: shader,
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ao {
    Find,
    Darkens,
    Darken,
}

fn create_ao_pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    shader: &wgpu::ShaderModule,
    what: Ao,
) -> wgpu::RenderPipeline {
    use wgpu::BlendFactor as By;
    let found = (what != Ao::Find).then_some(&layouts.texels);
    let groups = [Some(&layouts.globals), Some(&layouts.depth), found];
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ao"),
        bind_group_layouts: if found.is_some() {
            &groups
        } else {
            &groups[..2]
        },
        immediate_size: 0,
    });
    let part = |(src_factor, dst_factor)| wgpu::BlendComponent {
        src_factor,
        dst_factor,
        operation: wgpu::BlendOperation::Add,
    };
    let blend = |color, alpha, write_mask| wgpu::ColorTargetState {
        format: SCENE,
        blend: Some(wgpu::BlendState {
            color: part(color),
            alpha: part(alpha),
        }),
        write_mask,
    };
    let (entry, target) = match what {
        Ao::Find => ("fs_main", AO_FORMAT.into()),
        Ao::Darkens => (
            "fs_blend",
            blend(
                (By::Zero, By::One),
                (By::DstAlpha, By::Zero),
                wgpu::ColorWrites::ALPHA,
            ),
        ),
        Ao::Darken => (
            "fs_darken",
            blend(
                (By::Zero, By::OneMinusDstAlpha),
                (By::One, By::Zero),
                wgpu::ColorWrites::ALL,
            ),
        ),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ao"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// A pass over the finished scene (depth of field, the air over lava): a
/// fullscreen triangle that draws it again from its copy (`scene`: its depth
/// and colour, the water's group; how far the water in front is,
/// `water_near`; and what a drawing before it has `found`, if it reads that).
fn create_over_scene_pipeline(
    device: &wgpu::Device,
    layouts: &Layouts,
    (shader, entry): (&wgpu::ShaderModule, &str),
    found: Option<&wgpu::BindGroupLayout>,
    target: wgpu::ColorTargetState,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("over the scene"),
        bind_group_layouts: &[
            Some(&layouts.globals),
            Some(&layouts.water),
            found,
            Some(&layouts.near),
        ],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("over the scene"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(target)],
        }),
        multiview_mask: None,
        cache: None,
    })
}
