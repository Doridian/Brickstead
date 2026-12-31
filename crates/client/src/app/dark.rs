//! How much daylight there is about the eye: what the fog, the sky under a
//! cave and the bits in the air go by.

use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::Layer;
use glam::DVec3;

use super::App;
use crate::camera::Camera;
use crate::lit_air::LitAir;

/// Seconds it takes to go most of the way to what it is now, so nothing jumps
/// coming out of a cave.
const EASES: f32 = 0.25;
/// Under this much ground (units) there's rock all round a dark place, and
/// under this much it's sure.
const UNDER: [f64; 2] = [60.0, 200.0];

/// How far `eye` is under the ground, whose height there is `ground`.
fn buried(eye: DVec3, ground: f64) -> f32 {
    let layer = Layer::of(SectionPos::containing(eye.floor().as_i64vec3()).0.y);
    if layer != Layer::Ground {
        return 0.0;
    }
    ((ground - eye.y - UNDER[0]) / (UNDER[1] - UNDER[0])).clamp(0.0, 1.0) as f32
}

impl App {
    /// Tell the renderer how dark it is about the eye, and about vehicles.
    pub(super) fn show_dark(&mut self, view: &Camera, dt: f64) {
        let (Some(renderer), Some(terrain)) = (&mut self.renderer, self.session.terrain()) else {
            return;
        };
        let air = LitAir::new(terrain);
        let in_water = crate::water::under(terrain, view.pos).is_some();
        let open = air.open(view.pos, in_water);
        // (It's there at once on coming into a world.)
        let was = self.eye_open.unwrap_or(open);
        let k = 1.0 - (-dt as f32 / EASES).exp();
        let open = was + (open - was) * k;
        self.eye_open = terrain.is_loaded().then_some(open);
        let buried = (1.0 - open) * buried(view.pos, terrain.ground(view.pos.x, view.pos.z));
        renderer.set_dark(open, buried);
        let damp = crate::damp::about(terrain.seed(), view.pos.y);
        self.damp += (damp - self.damp) * k;
        renderer.set_damp(self.damp);
        renderer.set_tape(self.menu.options.tape as f32 / 100.0);
        let lamps = |l: [f32; 4]| l[1..].iter().fold(0.0, |m: f32, &l| m.max(l));
        let lamps = (terrain.is_loaded()).then(|| air.at(view.pos).map_or(0.0, lamps));
        renderer.set_bright(self.menu.options.bright as f32 / 100.0, lamps);
        renderer.light_constructs(|p| air.packed(p));
    }
}
