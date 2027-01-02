//! What's seen through, over the opaque scene: water, then glass and
//! crystal, far lights, rain and snow, and the placement preview; and what
//! the air does to the view in between.

use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::{Draw, Drawn};
use super::frame::{Colour, Frame, cleared, over};
use super::meshes::{GpuSection, STUD, draw_whole};
use super::pipelines::Bricks;
use super::targets::NO_WATER;

/// Where the clouds start: matches `CLOUD_BASE` in layers.wgsl.
pub(super) const CLOUD_BASE: f64 = 5200.0;

/// What there is of it in a frame.
pub(super) struct SeeThrough<'a> {
    /// Sections and nodes of far terrain with water in view.
    water: Vec<Draw<'a>>,
    far_water: Vec<Draw<'a>>,
    /// What has glass or crystal.
    glass: Vec<Draw<'a>>,
}

impl<'a> SeeThrough<'a> {
    pub(super) fn of(drawn: &Drawn<'a>, underwater: bool) -> Self {
        // Far terrain's water with reflections: not from over the clouds,
        // which are drawn by now.
        let far = (drawn.far()).filter(|_| !underwater && drawn.eye.y < CLOUD_BASE);
        Self {
            water: drawn.seen().filter(|(_, g)| g.clear_quads > 0).collect(),
            far_water: (far.map(|(i, far, _)| (i, &far.mesh)))
                .filter(|(_, g)| g.clear_quads > 0)
                .collect(),
            glass: (drawn.seen().chain(drawn.moving()).chain(drawn.figures()))
                .filter(|(_, g)| g.glass_quads + g.glass_studs + g.glass_free > 0)
                .collect(),
        }
    }

    pub(super) fn any_water(&self) -> bool {
        !self.water.is_empty() || !self.far_water.is_empty()
    }

    pub(super) fn any_glass(&self) -> bool {
        !self.glass.is_empty()
    }

    /// How many faces it has, counting a stud as one.
    pub(super) fn glass_faces(&self) -> u32 {
        let of = |g: &GpuSection| g.glass_quads + g.glass_studs + g.glass_free;
        self.glass.iter().map(|(_, g)| of(g)).sum()
    }

    pub(super) fn draw_glass(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn, with: &Bricks) {
        pass.set_pipeline(&with.faces);
        for &(i, g) in self.glass.iter().filter(|(_, g)| g.glass_quads > 0) {
            let from = g.quads + g.clear_quads;
            g.draw_quads(pass, from..from + g.glass_quads, i..i + 1);
        }
        pass.set_pipeline(&with.studs);
        for &(i, g) in self.glass.iter().filter(|(_, g)| g.glass_studs > 0) {
            if drawn.studs_show(i) {
                let from = g.studs + g.clear_studs;
                g.draw_studs(pass, STUD, i, from..from + g.glass_studs);
            }
        }
        // What's round, and cut crystals.
        pass.set_pipeline(&with.free);
        for &(i, g) in self.glass.iter().filter(|(_, g)| g.glass_free > 0) {
            let all = g.all_free();
            g.draw_free(pass, all - g.glass_free..all, i..i + 1);
        }
    }
}

impl Renderer {
    /// Water's surface, reading the opaque scene's depth (so what it writes
    /// its own to is a copy). Glass looks at how deep the scene is, and how
    /// far the water, so this goes before it, water or not.
    pub(super) fn draw_water(&self, frame: &mut Frame, clear: &SeeThrough) {
        let glass = clear.any_glass();
        let water = clear.any_water();
        if water || glass {
            self.targets.copy_depth(&mut frame.encoder);
        }
        // (Full passes cost weak machines much, even those that draw nothing.)
        if !self.targets.dry.draws(water) {
            return;
        }
        if water {
            // For the water to bend and tint.
            self.targets.copy_scene(&mut frame.encoder);
        }
        let none = wgpu::Color {
            r: NO_WATER as f64,
            g: 1.0,
            b: 0.0,
            a: 0.0,
        };
        let colours = [
            over(&self.targets.scene_view),
            cleared(&self.targets.water_near, none),
        ];
        let depth = (
            &self.targets.water_depth,
            if water || glass {
                LoadOp::Load
            } else {
                LoadOp::Clear(0.0)
            },
            if glass {
                StoreOp::Store
            } else {
                StoreOp::Discard
            },
        );
        let mut pass = frame.pass("water", &colours, Some(depth));
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        pass.set_bind_group(3, &self.surface_bind, &[]);
        pass.set_pipeline(&self.pipelines.far_water);
        for &(i, g) in &clear.far_water {
            g.draw_quads(&mut pass, g.quads - g.clear_quads..g.quads, i..i + 1);
        }
        pass.set_pipeline(&self.pipelines.water);
        for &(i, g) in &clear.water {
            g.draw_quads(&mut pass, g.quads..g.quads + g.clear_quads, i..i + 1);
        }
    }

    /// Draw the scene again from its copy, what's far off a little soft.
    pub(super) fn draw_far_soft(&self, frame: &mut Frame) {
        let onto = over(&self.targets.scene_view);
        self.draw_over(frame, ("dof", onto), &self.pipelines.dof, None);
    }

    /// The air wavering over lava: once it's found where that is.
    pub(super) fn draw_heat(&self, frame: &mut Frame) {
        let [one, other] = &self.targets.lava;
        let [by_one, by_other] = &self.targets.lava_bind;
        let [find, under, about, air] = &self.pipelines.heat;
        // (These are smaller than the scene, and so cheap that all of them is
        // drawn for a part of it, too.)
        let within = frame.within.take();
        let onto = |view| cleared(view, wgpu::Color::TRANSPARENT);
        // (The first reads neither, but has to be given one.)
        self.draw_over(frame, ("lava", onto(one)), find, Some(by_other));
        self.draw_over(frame, ("lava under", onto(other)), under, Some(by_one));
        self.draw_over(frame, ("lava about", onto(one)), about, Some(by_other));
        frame.within = within;
        let onto = over(&self.targets.scene_view);
        self.draw_over(frame, ("heat", onto), air, Some(by_one));
    }

    /// Draw `with` all over `onto`, from the scene's copy and what was
    /// `found` before.
    fn draw_over(
        &self,
        frame: &mut Frame,
        (name, onto): (&'static str, Colour),
        with: &wgpu::RenderPipeline,
        found: Option<&wgpu::BindGroup>,
    ) {
        let mut pass = frame.pass(name, &[onto], None);
        pass.set_pipeline(with);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(1, &self.targets.water_bind, &[]);
        if let Some(found) = found {
            pass.set_bind_group(2, found, &[]);
        }
        pass.set_bind_group(3, &self.targets.near_bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// The placement preview, if it has a glow round it. (A cable's hasn't.)
    fn glowing<'a>(&self, drawn: &Drawn<'a>) -> Option<Draw<'a>> {
        let glows = |g: &GpuSection| g.cables + g.glass_cables == 0;
        drawn.ghost.filter(|(_, g)| glows(g))
    }

    /// The placement preview as a mask, to glow round.
    pub(super) fn draw_glow_mask(&self, frame: &mut Frame, drawn: &Drawn) {
        let Some((i, ghost)) = self.glowing(drawn) else {
            return;
        };
        let mask = cleared(&self.targets.glow, wgpu::Color::TRANSPARENT);
        let mut pass = frame.pass("glow mask", &[mask], None);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        draw_whole(&mut pass, &[(i, ghost)], &self.pipelines.ghost_mask);
    }

    /// Which glass is nearest, then crystal (solid as far as the rest goes)
    /// and the glass behind that.
    pub(super) fn draw_glass_behind(&self, frame: &mut Frame, drawn: &Drawn, clear: &SeeThrough) {
        if !clear.any_glass() {
            return;
        }
        let begin = |pass: &mut wgpu::RenderPass| {
            pass.set_bind_group(0, &self.shared.bind, &[]);
            self.meshes.corners.bind(pass);
            pass.set_bind_group(2, &self.shadow.bind, &[]);
        };
        let targets = &self.targets;
        let depth = (&targets.glass_depth, LoadOp::Clear(0.0), StoreOp::Store);
        let mut pass = frame.pass("glass depth", &[], Some(depth));
        begin(&mut pass);
        clear.draw_glass(&mut pass, drawn, &self.pipelines.glass_depth);
        drop(pass);
        self.end_deep_glass(frame, drawn, clear);
        let depth = (&targets.depth, LoadOp::Load, StoreOp::Store);
        let mut pass = frame.pass("glass behind", &[over(&targets.scene_view)], Some(depth));
        begin(&mut pass);
        pass.set_bind_group(3, &targets.near_bind, &[]);
        clear.draw_glass(&mut pass, drawn, &self.pipelines.crystals);
        clear.draw_glass(&mut pass, drawn, &self.pipelines.glass_behind);
        drop(pass);
        // As it is now, for the nearest to bend.
        targets.copy_scene(&mut frame.encoder);
    }

    /// The nearest glass, and all there is in the air before the scene.
    pub(super) fn draw_see_through(
        &self,
        frame: &mut Frame,
        drawn: &Drawn,
        clear: &SeeThrough,
        underwater: bool,
    ) {
        // (Plans' ghosts go by it after this.)
        let store = match drawn.no_ghosts() {
            true => StoreOp::Discard,
            false => StoreOp::Store,
        };
        let depth = (&self.targets.depth, LoadOp::Load, store);
        let mut pass = frame.pass(
            "see-through",
            &[over(&self.targets.scene_view)],
            Some(depth),
        );
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        pass.set_bind_group(3, &self.targets.near_bind, &[]);
        if clear.any_glass() {
            clear.draw_glass(&mut pass, drawn, &self.pipelines.glass);
        }
        // Fibres' glass, in the world and on constructs.
        pass.set_pipeline(&self.pipelines.cable_glass);
        let cables = drawn.sections().chain(drawn.moving());
        for (i, g) in cables.filter(|(_, g)| g.glass_cables > 0) {
            g.draw_cables(&mut pass, g.cables..g.cables + g.glass_cables, i);
        }
        if !underwater {
            self.clouds.bind_found(&mut pass);
            self.far_lights.draw(&mut pass, drawn.far_keys());
            pass.set_bind_group(2, &self.shadow.bind, &[]);
        }
        if let Some(w) = self.weather.as_ref().filter(|_| !underwater) {
            self.sky_gpu.draw_bolts(&mut pass, w);
            self.sky_gpu.draw_precip(&mut pass, w);
        }
        if let Some((i, ghost)) = drawn.ghost {
            draw_whole(&mut pass, &[(i, ghost)], &self.pipelines.ghost);
            let cables = ghost.cables + ghost.glass_cables;
            if cables > 0 {
                pass.set_pipeline(&self.pipelines.ghost_cable);
                ghost.draw_cables(&mut pass, 0..cables, i);
            }
        }
        if self.glowing(drawn).is_some() {
            pass.set_pipeline(&self.pipelines.glow);
            pass.set_bind_group(1, &self.targets.glow_bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
