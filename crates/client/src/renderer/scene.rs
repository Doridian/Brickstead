//! The opaque scene: the sky, then everything one can't see through, and the
//! darker corners ambient occlusion finds in it.

use glam::Vec3;
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE};
use wgpu::{LoadOp, StoreOp};

use super::Renderer;
use super::drawn::Drawn;
use super::frame::{Frame, cleared, over};
use super::globals::GRASS_FADE;
use super::meshes::{CLOSE_STUD, STUD, draw_faces, draw_studs};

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
        let mut pass = frame.pass("main", &[sky], Some(depth));
        pass.set_bind_group(0, &self.shared.bind, &[]);
        self.meshes.corners.bind(&mut pass);
        if !underwater {
            pass.set_pipeline(&self.pipelines.sky);
            pass.draw(0..3, 0..1);
        }
        pass.set_bind_group(2, &self.shadow.bind, &[]);
        self.draw_faces(&mut pass, drawn);
        self.draw_free(&mut pass, drawn);
        // Cables hang past their section's bounds, so aren't culled by them.
        pass.set_pipeline(&self.pipelines.cable);
        let cables = drawn.sections().chain(drawn.moving());
        for (i, g) in cables.filter(|(_, g)| g.cables > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            pass.draw(0..g.cables, i..i + 1);
        }
        self.draw_studs(&mut pass, drawn);
    }

    /// The faces of boxes: the sections', far terrain's, and of what moves.
    fn draw_faces(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn) {
        pass.set_pipeline(&self.pipelines.scene.faces);
        let size = Vec3::splat((SECTION_SIZE + MAX_BRICK_EXTENT) as f32);
        for (i, g) in drawn.seen().filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            let min = drawn.at(i);
            for run in g.facing(min, min + size) {
                draw_faces(pass, run, i..i + 1);
            }
        }
        for (i, far) in drawn.far() {
            pass.set_bind_group(1, far.mesh.bind_from(drawn.eye.y), &[]);
            let min = drawn.at(i);
            for run in far.mesh.facing(min, min + far.extent.as_vec3()) {
                draw_faces(pass, run, i..i + 1);
            }
        }
        let rest = drawn.particles.into_iter().chain(drawn.moving());
        for (i, g) in rest.filter(|(_, g)| g.quads > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(pass, 0..g.quads, i..i + 1);
        }
    }

    /// The faces of shapes that aren't boxes.
    fn draw_free(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn) {
        pass.set_pipeline(&self.pipelines.scene.free);
        let reach = GRASS_FADE[1].min(crate::lod::fade().1 as f32);
        for (i, g) in drawn.seen() {
            let n = drawn.free_within(i, g, reach);
            if n > 0 {
                pass.set_bind_group(1, &g.bind, &[]);
                draw_faces(pass, 0..n, i..i + 1);
            }
        }
        drawn.draw_figures(pass);
        for (i, g) in drawn.moving().filter(|(_, g)| g.free + g.grass_free > 0) {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_faces(pass, 0..g.free + g.grass_free, i..i + 1);
        }
    }

    fn draw_studs(&self, pass: &mut wgpu::RenderPass, drawn: &Drawn) {
        let show = |&(i, g): &super::drawn::Draw| g.studs > 0 && drawn.studs_show(i);
        let (close, rest): (Vec<_>, Vec<_>) =
            (drawn.seen().filter(show)).partition(|&(i, _)| drawn.studs_close(i));
        pass.set_pipeline(&self.pipelines.studs_close);
        for (i, g) in close {
            pass.set_bind_group(1, &g.bind, &[]);
            draw_studs(pass, CLOSE_STUD, i, 0..g.studs);
        }
        pass.set_pipeline(&self.pipelines.scene.studs);
        for (i, g) in rest.into_iter().chain(drawn.moving().filter(show)) {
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
