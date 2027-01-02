//! What's drawn into, made anew when the window's size or how finely to draw
//! changes: the scene's as big as `Graphics::scene_size` says, what's shown
//! as the window.

use std::cell::Cell;

use super::deep_glass::Layers;
use super::layouts::Layouts;
use crate::post::{Pictures, SCENE};

/// Depth is reversed (near = 1, infinity = 0) for precision at distance.
pub(super) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// What `ao.wgsl` finds is kept in this.
pub(super) const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// `water_near`'s format: distance and what shows, blendable (for `Min`),
/// and fine enough for a tint (a unit in a thousand).
pub(super) const NEAR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// `water_near` where there's no water: the most an f16 holds.
pub(super) const NO_WATER: f32 = 65504.0;
/// The ghost's box, as seen, for its glow: 1 where it is.
pub(super) const GLOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// What `heat.wgsl` finds of lava, and how many pixels across one is for.
pub(super) const LAVA_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(super) const HEAT_PART: u32 = 4;

/// Whether `Targets::water_near` is as it is without any water.
#[derive(Default)]
pub(super) struct Dry(Cell<bool>);

impl Dry {
    /// Whether the water has to be drawn, if there's `water`: once more after
    /// the last of it, so none of that stays behind.
    pub(super) fn draws(&self, water: bool) -> bool {
        !self.0.replace(!water) || water
    }
}

pub(super) struct Targets {
    pub(super) size: wgpu::Extent3d,
    pub(super) depth: wgpu::TextureView,
    /// To read it by.
    pub(super) depth_bind: wgpu::BindGroup,
    /// A copy of it for water to hide the water behind it in: the water
    /// reads the scene's own.
    pub(super) water_depth: wgpu::TextureView,
    /// How deep the nearest glass is.
    pub(super) glass_depth: wgpu::TextureView,
    /// How much there is behind that.
    pub(super) layers: Layers,
    pub(super) scene: wgpu::Texture,
    pub(super) scene_view: wgpu::TextureView,
    /// A copy of the scene as it was before the water, or the glass, for
    /// them to bend.
    copy: wgpu::Texture,
    copy_view: wgpu::TextureView,
    /// Whether edges are smoothed.
    smooth: bool,
    /// The scene as it's shown (`post`), menus and all, and a depth for
    /// their bricks. By then the scene, its copy and its depth have been of
    /// use, so it's those if they're big enough: whichever of the first two
    /// the last pass that's as big goes to (`Pictures`).
    pub(super) shown: wgpu::Texture,
    pub(super) shown_view: wgpu::TextureView,
    pub(super) shown_depth: wgpu::TextureView,
    /// The opaque depth and that copy.
    pub(super) water_bind: wgpu::BindGroup,
    /// How far (units along the view ray) the nearest water surface is at
    /// each pixel and how much it lets show, written by the water pass, so
    /// glass behind it is seen through it (glass is drawn after water).
    pub(super) water_near: wgpu::TextureView,
    pub(super) dry: Dry,
    pub(super) near_bind: wgpu::BindGroup,
    /// What ambient occlusion finds, before it's smoothed into the scene.
    pub(super) ao: wgpu::TextureView,
    pub(super) ao_bind: wgpu::BindGroup,
    /// Where there's lava, and what of it is under each place on the screen
    /// (`heat.wgsl`), `HEAT_PART` pixels to one: each drawn from the other.
    pub(super) lava: [wgpu::TextureView; 2],
    pub(super) lava_bind: [wgpu::BindGroup; 2],
    /// The placement preview, to glow round.
    pub(super) glow: wgpu::TextureView,
    pub(super) glow_bind: wgpu::BindGroup,
}

impl Targets {
    pub(super) fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        drawn: (u32, u32),
        window: (u32, u32),
        smooth: bool,
    ) -> Self {
        use wgpu::TextureUsages as Use;
        let extent = |(width, height)| wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let size = extent(drawn);
        let sized = |label, size, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: Use::RENDER_ATTACHMENT | Use::TEXTURE_BINDING | usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let texture = |label, format, usage| sized(label, size, format, usage);
        let view = |t: wgpu::Texture| t.create_view(&Default::default());
        let copied = Use::COPY_SRC | Use::COPY_DST;
        let depth = |label| view(texture(label, DEPTH_FORMAT, copied));
        let bind = |label, layout, views: &[&wgpu::TextureView]| {
            let entries: Vec<_> = (0..)
                .zip(views)
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &entries,
            })
        };
        let [scene, copy] = ["scene", "scene copy"].map(|label| texture(label, SCENE, copied));
        let scene_view = scene.create_view(&Default::default());
        let copy_view = copy.create_view(&Default::default());
        let water_depth = depth("water depth");
        let glass_depth = depth("glass depth");
        let depth = depth("depth");
        let (shown, shown_depth) = if window == drawn {
            (if smooth { &scene } else { &copy }.clone(), depth.clone())
        } else {
            let size = extent(window);
            let depth = sized("shown depth", size, DEPTH_FORMAT, Use::empty());
            (sized("shown", size, SCENE, Use::empty()), view(depth))
        };
        let shown_view = shown.create_view(&Default::default());
        let water_near = view(texture("water near", NEAR_FORMAT, Use::empty()));
        // (Found for every other pixel: `found_at` in ao.wgsl.)
        let half = extent((drawn.0.div_ceil(2).max(1), drawn.1));
        let ao = view(sized("ao", half, AO_FORMAT, Use::empty()));
        let glow = view(texture("glow mask", GLOW_FORMAT, Use::empty()));
        let small = extent((
            drawn.0.div_ceil(HEAT_PART).max(1),
            drawn.1.div_ceil(HEAT_PART).max(1),
        ));
        let lava = ["lava", "lava again"]
            .map(|label| view(sized(label, small, LAVA_FORMAT, Use::empty())));
        Self {
            size,
            depth_bind: bind("depth", &layouts.depth, &[&depth]),
            water_bind: bind("water", &layouts.water, &[&depth, &copy_view]),
            near_bind: bind(
                "water near",
                &layouts.near,
                &[&water_depth, &copy_view, &water_near, &glass_depth],
            ),
            ao_bind: bind("ao", &layouts.texels, &[&ao]),
            glow_bind: bind("glow mask", &layouts.texels, &[&glow]),
            lava_bind: [0, 1].map(|i| bind("lava", &layouts.texels, &[&lava[i]])),
            depth,
            water_depth,
            glass_depth,
            layers: Layers::new(device, layouts, size),
            scene,
            scene_view,
            copy,
            copy_view,
            smooth,
            shown,
            shown_view,
            shown_depth,
            water_near,
            dry: Dry::default(),
            ao,
            lava,
            glow,
        }
    }

    /// What the scene goes through on its way to being shown.
    pub(super) fn pictures(&self) -> Pictures<'_> {
        Pictures {
            scene: &self.scene,
            toned: &self.copy,
            shown: &self.shown,
            smooth: self.smooth,
        }
    }

    /// What the water reads, `clouds` being those seen from under it.
    pub(super) fn surface_bind(
        &self,
        device: &wgpu::Device,
        layouts: &Layouts,
        clouds: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let views = [(0, &self.depth), (1, &self.copy_view), (4, clouds)];
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water's surface"),
            layout: &layouts.surface,
            entries: &views.map(|(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            }),
        })
    }

    /// Copy the scene as it is now, for what's drawn next to bend.
    pub(super) fn copy_scene(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_texture(
            self.scene.as_image_copy(),
            self.copy.as_image_copy(),
            self.size,
        );
    }

    /// Copy how deep the scene is, for the water to write its own to.
    pub(super) fn copy_depth(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_texture(
            self.depth.texture().as_image_copy(),
            self.water_depth.texture().as_image_copy(),
            self.size,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_water_is_cleared_away_once() {
        let dry = Dry::default();
        let water = [false, false, true, true, false, false, true];
        let draws = water.map(|w| dry.draws(w));
        assert_eq!(draws, [true, false, true, true, true, false, true]);
    }
}
