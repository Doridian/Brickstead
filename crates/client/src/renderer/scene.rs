//! The opaque scene: everything one can't see through, the sky behind it, and
//! the darker corners ambient occlusion finds in it.

use brickstead_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};
use glam::Vec3;
use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::{Draw, Drawn};
use super::frame::{Frame, cleared, over};
use super::globals::GRASS_FADE;
use super::meshes::{CLOSE_STUD, FAR_STUD, STUD, STUDS_CLOSE, STUDS_FAR, draw_faces, draw_studs};

/// What's joined nearer the eye than this (units) is in the player's own hands,
/// or the flash before them.
const AT_EYE: f64 = 40.0;

/// The pipeline for what's drawn whole, and that for what may have some of it
/// left out, set as they're needed.
struct Either<'a> {
    whole: &'a wgpu::RenderPipeline,
    part: &'a wgpu::RenderPipeline,
    set: Option<bool>,
}

impl<'a> Either<'a> {
    fn new(whole: &'a wgpu::RenderPipeline, part: &'a wgpu::RenderPipeline) -> Self {
        Self {
            whole,
            part,
            set: None,
        }
    }

    fn set(&mut self, pass: &mut wgpu::RenderPass, whole: bool) {
        if self.set.replace(whole) != Some(whole) {
            pass.set_pipeline(if whole { self.whole } else { self.part });
        }
    }
}

impl Renderer {
    /// Draw it, over a sky of `colour` at the least. `underwater`: in some
    /// fluid, so there's no sky to be seen.
    pub(super) fn draw_scene(
        &self,
        frame: &mut Frame,
        drawn: &Drawn,
        [r, g, b]: [f64; 3],
        underwater: bool,
    ) {
        let sky = cleared(&self.targets.scene_view, wgpu::Color { r, g, b, a: 1.0 });
        let depth = (&self.targets.depth, LoadOp::Clear(0.0), StoreOp::Store);
        // A scope's own tube isn't in the way of what's seen through it.
        let from = if frame.within.is_some() { AT_EYE } else { 0.0 };
        let mut pass = frame.pass("main", &[sky], Some(depth));
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        self.draw_faces(&mut pass, drawn);
        self.draw_free(&mut pass, drawn, from);
        // Cables hang past their section's bounds, so aren't culled by them.
        pass.set_pipeline(&self.pipelines.cable);
        let cables = drawn.sections().chain(drawn.moving());
        for (i, g) in cables.filter(|(_, g)| g.cables > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            pass.draw(0..g.cables, i..i + 1);
        }
        self.draw_studs(&mut pass, drawn);
        if !underwater {
            pass.set_pipeline(&self.pipelines.sky);
            pass.draw(0..3, 0..1);
        }
    }

    /// The faces of boxes: the sections', far terrain's, and of what moves.
    fn draw_faces(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn) {
        let mut with = Either::new(&self.pipelines.whole.faces, &self.pipelines.scene.faces);
        let size = Vec3::splat((SECTION_SIZE + MAX_BRICK_EXTENT) as f32);
        for (i, g) in drawn.seen().filter(|(_, g)| g.quads > 0) {
            with.set(pass, drawn.whole(i, g));
            pass.set_bind_group(1, &g.bind, &[]);
            let min = drawn.at(i);
            for run in g.facing(min, min + size) {
                draw_faces(pass, run, i..i + 1);
            }
        }
        for (i, far, whole) in drawn.far() {
            with.set(pass, whole);
            pass.set_bind_group(1, &far.mesh.bind, &[]);
            let min = drawn.at(i);
            // (In a trough one's under the sea's level, and sees it.)
            let waves = Vec3::Y * drawn.waves;
            for run in (far.mesh).facing(min - waves, min + far.extent.as_vec3() + waves) {
                draw_faces(pass, run, i..i + 1);
            }
        }
        with.set(pass, true);
        let rest = drawn.particles.iter().copied().chain(drawn.moving());
        for (i, g) in rest.filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(pass, 0..g.quads, i..i + 1);
        }
    }

    /// The faces of shapes that aren't boxes.
    fn draw_free(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn, from: f64) {
        let mut with = Either::new(&self.pipelines.whole.free, &self.pipelines.scene.free);
        let reach = GRASS_FADE[1].min(crate::lod::fade().1 as f32);
        for (i, g) in drawn.seen() {
            let n = drawn.free_within(i, g, reach);
            if n > 0 {
                with.set(pass, drawn.whole(i, g));
                pass.set_bind_group(1, &g.bind, &[]);
                draw_faces(pass, 0..n, i..i + 1);
            }
        }
        with.set(pass, true);
        drawn.draw_figures(pass, from);
        for (i, g) in drawn.moving().filter(|(_, g)| g.free + g.grass_free > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(pass, 0..g.free + g.grass_free, i..i + 1);
        }
    }

    /// Studs, which are all gone nearer than far terrain takes over.
    fn draw_studs(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn) {
        let show = |&(i, g): &Draw| g.studs > 0 && drawn.studs_show(i);
        // Nearest first, the closest rounder.
        let with = &self.pipelines;
        for (pipeline, sides, from, to) in [
            (&with.studs_close, CLOSE_STUD, 0.0, STUDS_CLOSE),
            (&with.whole.studs, STUD, STUDS_CLOSE, STUDS_FAR),
            (&with.studs_far, FAR_STUD, STUDS_FAR, f32::MAX),
        ] {
            pass.set_pipeline(pipeline);
            let there = |&(i, _): &Draw| (from..to).contains(&drawn.distance(i));
            for (i, g) in drawn.seen().filter(show).filter(there) {
                pass.set_bind_group(1, &g.bind, &[]);
                draw_studs(pass, sides.clone(), i, 0..g.studs);
            }
        }
        pass.set_pipeline(&with.whole.studs);
        for (i, g) in drawn.moving().filter(show) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_studs(pass, STUD, i, 0..g.studs);
        }
    }

    /// Find where corners are darker, and darken them.
    pub(super) fn draw_ao(&self, frame: &mut Frame) {
        let found = cleared(&self.targets.ao, wgpu::Color::WHITE);
        let mut pass = frame.pass("ao", &[found], None);
        pass.set_pipeline(&self.pipelines.ao);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(1, &self.targets.depth_bind, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        let mut pass = frame.pass("ao blend", &[over(&self.targets.scene_view)], None);
        pass.set_bind_group(0, &self.shared.bind, &[]);
        pass.set_bind_group(1, &self.targets.depth_bind, &[]);
        pass.set_bind_group(2, &self.targets.ao_bind, &[]);
        for pipeline in &self.pipelines.ao_blend {
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        }
    }
}
