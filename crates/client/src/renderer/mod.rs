//! Drawing: what the game gives there is to draw, and the passes that draw
//! it each frame ([`Renderer::render`]).

mod beams;
mod capture;
mod constructs;
mod deep_glass;
mod device;
mod drawn;
mod frame;
mod globals;
pub(crate) use globals::WAVE_PERIOD;
mod far_shadow;
mod hud;
mod layouts;
mod lens;
#[cfg(not(target_arch = "wasm32"))]
mod loading;
mod making;
mod meshes;
mod pipelines;
mod plans;
mod pool;
mod progress;
mod scene;
mod see_through;
mod shadow;
mod shared;
mod standing;
mod targets;
#[cfg(test)]
mod tests;
mod world;

pub use capture::Picture;
use capture::Taken;
pub use meshes::DAYLIGHT;
#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

use brickstead_common::times::Steps;
use brickstead_common::water::Fluid;
use brickstead_worldgen::realms;
use brickstead_worldgen::swell::{self, Sizes};
use glam::{DVec3, Vec2, Vec3};
use winit::dpi::PhysicalSize;
#[cfg(target_arch = "wasm32")]
use winit::event_loop::OwnedDisplayHandle;
#[cfg(target_arch = "wasm32")]
use winit::window::Window;

use crate::camera::Camera;
use crate::eyes::Eyes;
use crate::graphics::Graphics;
use crate::post::{Post, SCENE};
use crate::ui::Layer;
use device::present_mode;
use frame::Frame;
pub use lens::Lens;
use see_through::SeeThrough;

pub use globals::MAX_RIPPLES;
#[cfg(not(target_arch = "wasm32"))]
pub use loading::Loading;
pub use plans::PlanPicture;
pub use world::Placed;

/// How long to rest instead of drawing a frame that can't be seen.
#[cfg(not(target_arch = "wasm32"))]
const UNSEEN: std::time::Duration = std::time::Duration::from_millis(50);

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    layouts: layouts::Layouts,
    pipelines: pipelines::Pipelines,
    targets: targets::Targets,
    shared: shared::Shared,
    meshes: meshes::Meshes,
    shadow: shadow::Shadow,
    post: Post,
    ui: crate::ui::UiPass,
    /// Clouds, rain and snow, and the weather they show.
    clouds: crate::clouds::Clouds,
    /// What the water reads (`Targets::surface_bind`).
    surface_bind: wgpu::BindGroup,
    sky_gpu: crate::sky_gpu::SkyGpu,
    far_lights: crate::far_lights::FarLights,
    /// The beams of lighthouses.
    beams: beams::Beams,
    lenses: lens::Lenses,
    times: Option<crate::gpu_times::GpuTimes>,

    world: world::World,
    plans: plans::Plans,
    standing: standing::Standing,
    sea: Sea,
    hud: hud::Hud,
    weather: Option<crate::weather::View>,
    /// The time of year, and where it shows.
    pub climes: crate::seasons::Climes,
    /// The roof heights' first corner, as last uploaded.
    roofs_origin: DVec3,
    /// How much the weather thickens the fog.
    fog_scale: f32,
    /// The nearest crater full of melt.
    crater: Option<(DVec3, f32)>,
    /// The scope that's looked through.
    lens: Option<Lens>,
    /// The player's eyes, and how bright they've set the world to be.
    eye: Eye,
    /// How much to draw (`set_graphics`).
    graphics: Graphics,
    /// Whether there's no window to show frames in (`dev::Hidden`).
    hidden: bool,
    /// What to do with a picture of the next frame, if one's wanted.
    capture: Option<Taken>,
}

/// What sees the picture.
struct Eye {
    eyes: Eyes,
    /// How bright all is set to be, 1 for as it is.
    bright: f32,
    /// How much light of lamps and such falls on it (`set_bright`).
    lamps: f32,
    /// When (`Sea::secs`) and where it was last.
    secs: f64,
    at: DVec3,
}

impl Eye {
    /// How many times as bright all looks to it, `at` a place with so much
    /// `light` from the sky.
    fn see(&mut self, light: f32, at: DVec3, secs: f64) -> f32 {
        if at.distance(self.at) > ELSEWHERE {
            self.eyes.forget();
        }
        let dt = (secs - self.secs) as f32;
        (self.secs, self.at) = (secs, at);
        self.eyes.see(light + 0.5 * self.lamps, dt)
    }
}

/// Eyes this far (units) from where they were a frame ago didn't go there.
const ELSEWHERE: f64 = 1000.0;

/// The sea and rivers, as they move.
#[derive(Default)]
struct Sea {
    /// Seconds since the start, for waves.
    secs: f64,
    /// Where, age in seconds, and strength.
    ripples: Vec<(DVec3, f32, f32)>,
    /// What the camera's in.
    inside: Option<Fluid>,
    /// How much daylight there is about it, and how far it's under the
    /// ground (`set_dark`).
    open: f32,
    buried: f32,
    /// How much the picture's like an old tape in the backrooms, 0 to 1.
    tape: f32,
    /// How wet the floors are about here, indoors (`damp.rs`), 0 to 1.
    damp: f32,
    /// The swell, as drawn (see `Globals::swell`), and how high it is about
    /// here.
    swell: [[f32; 4]; swell::COUNT],
    sizes: Option<Sizes>,
    /// How warm the sea here looks, -1 to 1.
    warmth: f32,
    /// The wave patch's corner (world x and z), if there is one.
    waves: Option<(f64, f64)>,
    /// The current grid's first point (world x and z), if there is one.
    currents: Option<(f64, f64)>,
}

impl Sea {
    /// The highest the swell is drawn over its level.
    fn highest(&self) -> f32 {
        let sizes = self.sizes.iter().flat_map(|s| s.of.as_flattened());
        let most = |size: &(f64, f64)| {
            let waves = self.swell.iter().enumerate();
            waves
                .map(|(i, w)| w[2] * if swell::is_long(i) { size.1 } else { size.0 } as f32)
                .sum()
        };
        sizes.map(most).fold(0.0, f32::max)
    }
}

impl Renderer {
    /// In a browser, whose page shows that it's loading. (Natively it's
    /// `Loading`.)
    #[cfg(target_arch = "wasm32")]
    pub async fn new(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hdr: Option<f32>,
    ) -> anyhow::Result<Self> {
        let clouds = crate::clouds::Noises::start();
        let size = window.inner_size();
        let opened = device::begin(window, display)?.open().await?;
        let progress = progress::Progress::default();
        let build = |noises: &crate::clouds::Noises| {
            let surface = device::Configured::new(&opened, size)?;
            Self::build(opened.gpu.clone(), surface, hdr, noises, &progress)
        };
        // The browser compiles pipelines one after another as they're asked
        // for, holding up the whole page, or many at once if it's told about
        // them all first: so everything's built twice, and only the second
        // time with them.
        let ahead = crate::web::pipes::Ahead::new(&opened.gpu.device);
        drop(build(&Default::default())?);
        ahead.ready().await;
        let built = build(&clouds.ready().await)?;
        Ok(built(opened.surface))
    }

    /// All there is to draw with on `gpu`, for a surface that's to be
    /// configured as `on`: given that, on the main thread, it's a renderer.
    /// Tells `progress` as it goes, and gives up if that says so.
    fn build(
        gpu: device::Gpu,
        on: device::Configured,
        hdr: Option<f32>,
        noises: &crate::clouds::Noises,
        progress: &progress::Progress,
    ) -> anyhow::Result<impl FnOnce(wgpu::Surface<'static>) -> Self + use<>> {
        let device::Gpu { device, queue, .. } = gpu;
        let device::Configured {
            mut config,
            caps,
            display,
        } = on;
        let layouts = layouts::Layouts::new(&device);
        let size = (config.width, config.height);
        let targets = targets::Targets::new(&device, &layouts, size, size, true);
        let scene = targets.pictures();
        let post = Post::new(&device, &mut config, &caps, &display, scene, hdr);
        log::info!("surface {:?} {:?}", config.format, config.color_space);
        // Wait for the display (which with variable refresh follows the
        // frame rate up to its maximum) rather than drawing thousands of
        // frames nobody sees; BRICKSTEAD_VSYNC=0 draws flat out.
        config.present_mode = present_mode(true);
        log::info!("present mode {:?}", config.present_mode);

        let pipelines = pipelines::Pipelines::new(&device, &layouts, progress, 3);
        progress.go_on()?;
        let clouds = crate::clouds::Clouds::new(
            (&device, &queue),
            &layouts.globals,
            &layouts.depth,
            SCENE,
            size,
            &targets.water_near,
            noises,
        );
        let surface_bind = targets.surface_bind(&device, &layouts, clouds.found());
        progress.go_on()?;
        let depth = targets::DEPTH_FORMAT;
        let shared = shared::Shared::new(&device, &layouts.globals);
        let meshes = meshes::Meshes::new(&device, &queue, &layouts.section);
        let shadow = shadow::Shadow::new(&device, &layouts, Graphics::FULL.shadows);
        let ui = crate::ui::UiPass::new(&device, SCENE);
        let sky_gpu = crate::sky_gpu::SkyGpu::new(&device, &layouts.globals, SCENE, depth);
        let far_lights = crate::far_lights::FarLights::new(
            &device,
            &layouts.globals,
            clouds.found_layout(),
            SCENE,
            depth,
        );
        let beams = beams::Beams::new(&device, &layouts);
        let lenses = lens::Lenses::new(&device);
        let times = crate::gpu_times::GpuTimes::new(&device, &queue);
        progress.go_on()?;
        Ok(move |surface: wgpu::Surface<'static>| {
            surface.configure(&device, &config);
            Self {
                pipelines,
                shared,
                meshes,
                shadow,
                ui,
                sky_gpu,
                far_lights,
                beams,
                lenses,
                times,
                surface,
                device,
                queue,
                config,
                layouts,
                targets,
                post,
                clouds,
                surface_bind,
                world: world::World {
                    ghost_fits: true,
                    ..Default::default()
                },
                plans: Default::default(),
                standing: Default::default(),
                sea: Default::default(),
                eye: Eye {
                    eyes: Eyes::default(),
                    bright: 1.0,
                    lamps: 0.0,
                    secs: 0.0,
                    at: DVec3::ZERO,
                },
                hud: hud::Hud::new(),
                weather: None,
                climes: Default::default(),
                roofs_origin: DVec3::ZERO,
                fog_scale: 1.0,
                crater: None,
                lens: None,
                graphics: Graphics::FULL,
                hidden: false,
                capture: None,
            }
        })
    }

    /// Give the card what there is for it, with nothing drawn: till then it
    /// waits in memory.
    pub fn hand_over(&self) {
        self.queue.submit([]);
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        (self.config.width, self.config.height) = (size.width, size.height);
        self.surface.configure(&self.device, &self.config);
        self.fit_targets();
    }

    /// Make what's drawn into as big as the window and the settings want it.
    fn fit_targets(&mut self) {
        let window = (self.config.width, self.config.height);
        let size = self.graphics.scene_size(window);
        let smooth = self.graphics.smooth;
        self.targets = targets::Targets::new(&self.device, &self.layouts, size, window, smooth);
        let targets = &self.targets;
        self.post.resize(&self.device, targets.pictures());
        self.clouds.resize(&self.device, size, &targets.water_near);
        self.surface_bind = targets.surface_bind(&self.device, &self.layouts, self.clouds.found());
    }

    /// The window's size in pixels.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.config.width as f32, self.config.height as f32)
    }

    /// How bright HDR goes, in times white (1: off); none without HDR.
    pub fn hdr(&self) -> Option<f32> {
        self.post.peak()
    }

    /// Wait for the display before each frame, or don't.
    pub fn set_vsync(&mut self, on: bool) {
        let mode = present_mode(on);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Draw as much as `to` says from now on.
    pub fn set_graphics(&mut self, to: Graphics) {
        let was = std::mem::replace(&mut self.graphics, to);
        if was.shadows != to.shadows {
            self.shadow = shadow::Shadow::new(&self.device, &self.layouts, to.shadows);
        }
        if (was.lines, was.clouds, was.smooth) != (to.lines, to.clouds, to.smooth) {
            self.clouds.set_quality(to.clouds);
            self.fit_targets();
        }
    }

    /// How much wider the picture is than high.
    pub fn aspect(&self) -> f32 {
        self.config.width as f32 / self.config.height as f32
    }

    pub fn set_hdr(&mut self, peak: f32) {
        self.post.set_peak(&self.device, &mut self.config, peak);
        self.surface.configure(&self.device, &self.config);
    }

    /// Forget everything of the world being left: its terrain, things in
    /// it and the preview, for another world (or none) to come.
    pub fn clear_world(&mut self) {
        self.world.clear();
        self.plans.clear();
        self.far_lights.clear();
        self.hud.clear();
    }

    /// Water: seconds since the start (for waves), ripples (where, age in
    /// seconds, strength) and whether the camera is under water.
    pub fn set_water(&mut self, time: f64, ripples: Vec<(DVec3, f32, f32)>, inside: Option<Fluid>) {
        (self.sea.secs, self.sea.ripples, self.sea.inside) = (time, ripples, inside);
    }

    /// How much the picture's to be like an old tape in the backrooms, 0 to 1.
    pub fn set_tape(&mut self, much: f32) {
        self.sea.tape = much;
    }

    /// How wet the floors are about here, indoors, 0 to 1.
    pub fn set_damp(&mut self, much: f32) {
        self.sea.damp = much;
    }

    /// How bright the player has set the world to be, 1 for as it is, and how
    /// much light of lamps and such falls on the eye: none if that's not known
    /// yet.
    pub fn set_bright(&mut self, bright: f32, lamps: Option<f32>) {
        (self.eye.bright, self.eye.lamps) = (bright, lamps.unwrap_or(0.0));
        if lamps.is_none() {
            self.eye.eyes.forget();
        }
    }

    /// How much daylight there is in the air about the eye, and how far it's
    /// under the ground in the dark, 0 to 1 each.
    pub fn set_dark(&mut self, open: f32, buried: f32) {
        (self.sea.open, self.sea.buried) = (open, buried);
    }

    /// The swell, as high as `sizes` in a `wind`, its phases taken at the
    /// camera (x, z) at `secs` on the weather clock.
    /// (`warmth`: how warm the water looks, `biome::water_warmth`.)
    pub fn set_swell(
        &mut self,
        sizes: &Sizes,
        wind: [f32; 2],
        (x, z): (f64, f64),
        secs: f64,
        warmth: f64,
    ) {
        self.sea.warmth = warmth as f32;
        let sea = swell::Sea::sized((1.0, 1.0), wind);
        let ph = sea.phases(x, z, secs);
        self.sea.sizes = Some(*sizes);
        self.sea.swell = std::array::from_fn(|i| {
            [
                sea.k[i].0 as f32,
                sea.k[i].1 as f32,
                sea.amp[i] as f32,
                ph[i] as f32,
            ]
        });
    }

    /// Wakes and splashes: the patch's corner (world x and z) and, if
    /// they changed, its cells (`Patch::texels`); or no patch.
    pub fn set_waves(&mut self, waves: Option<crate::water::WaveDraw<'_>>) {
        self.sea.waves = waves.map(|w| w.0);
        if let Some((_, Some(cells))) = waves {
            self.shared.set_waves(&self.queue, cells);
        }
    }

    /// The rivers' current grid: its first point (world x and z) and, if
    /// they changed, its texels (`water::Currents`); or none.
    pub fn set_currents(&mut self, currents: Option<crate::water::WaveDraw<'_>>) {
        self.sea.currents = currents.map(|c| c.0);
        if let Some((_, Some(texels))) = currents {
            self.shared.set_currents(&self.queue, texels);
        }
    }

    /// The weather to draw, and how much it thickens the fog.
    pub fn set_weather(&mut self, view: crate::weather::View, fog_scale: f32) {
        self.sky_gpu.upload(&self.queue, &view);
        if let Some((origin, _)) = &view.roofs {
            self.roofs_origin = *origin;
        }
        self.weather = Some(view);
        self.fog_scale = fog_scale;
    }

    /// The nearest crater full of melt, for the hot air over it.
    pub fn set_crater(&mut self, crater: Option<(DVec3, f32)>) {
        self.crater = crater;
    }

    /// The scope that's looked through, if one is.
    pub fn set_lens(&mut self, lens: Option<Lens>) {
        self.lens = lens;
    }

    /// The window's next frame, if there's one to draw.
    fn next_frame(&self) -> Option<wgpu::SurfaceTexture> {
        if self.hidden {
            return None;
        }
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                None
            }
            // Nothing of it can be seen (macOS), and there's no display to
            // wait for: without a rest this would go round as fast as it can.
            wgpu::CurrentSurfaceTexture::Occluded => {
                #[cfg(not(target_arch = "wasm32"))]
                std::thread::sleep(UNSEEN);
                None
            }
            other => {
                log::warn!("skipping frame: {other:?}");
                None
            }
        }
    }

    /// Draw a frame, telling `steps` how long its steps take.
    pub fn render(&mut self, camera: &Camera, sky: crate::sky::Sky, steps: &mut Steps) {
        crate::times::ASKED.frame();
        self.hang_ropes(camera.pos);
        self.show_hulls(camera.pos);
        self.shadow.follow(sky.sun, camera.pos);
        let view_proj = camera.view_proj(self.size().x / self.size().y);
        let globals = self.globals(camera, view_proj, &sky);
        if let Some(w) = &self.weather {
            let suns = (sky.sun, sky.dir);
            self.clouds
                .upload(&self.queue, w, camera.pos, view_proj, suns);
        }
        let (hud_globals, hud_places) = self.hud_view(&globals);
        self.shared.set_globals(&self.queue, &globals, &hud_globals);
        let view = drawn::View {
            eye: camera.pos,
            view_proj,
            stud_end: globals.stud_fade[1],
            waves: self.sea.highest(),
        };
        let drawn = self.world.drawn(&self.plans, &view, &hud_places);
        self.shared
            .set_places(&self.device, &self.queue, &drawn.places);
        self.meshes.fit_corners();
        steps.done("sorting");
        let window = self.next_frame();
        if window.is_none() && !self.hidden {
            return;
        }
        steps.done("waiting");

        // (In the depths there's no sun.)
        let sunny = sky.sun != Vec3::ZERO;
        let [r, g, b, _] = globals.sky.map(f64::from);
        let size = self.targets.size;
        let wide = Vec2::new(size.width as f32, size.height as f32);
        let lens = (self.lens).and_then(|l| Some((l, l.round(camera, view_proj, wide)?)));
        let glass = lens.and_then(|(l, round)| Some((l, round, round.within(wide)?)));
        if let Some((lens, round, within)) = glass {
            // First what's seen through it, of the same things from the same
            // place, handed over by itself: the globals are for one view.
            let through = lens.camera(camera);
            let magnified = through.view_proj(self.size().x / self.size().y);
            let theirs = self.globals(&through, magnified, &sky);
            self.shared.set_globals(&self.queue, &theirs, &hud_globals);
            if let Some(w) = &self.weather {
                let suns = (sky.sun, sky.dir);
                self.clouds
                    .upload(&self.queue, w, camera.pos, magnified, suns);
            }
            self.lenses
                .ready(&self.device, &self.queue, size, (round, lens.shows));
            let mut frame = Frame::new(&self.device, None);
            frame.within = Some(within);
            if sunny {
                self.draw_shadows(&mut frame, &drawn);
                self.draw_far_shadows(&mut frame, &drawn);
            }
            self.draw_world(&mut frame, &drawn, camera, [r, g, b]);
            self.lenses
                .take(&mut frame.encoder, &self.targets.scene, within);
            self.queue.submit([frame.encoder.finish()]);
            self.shared.set_globals(&self.queue, &globals, &hud_globals);
            if let Some(w) = &self.weather {
                let suns = (sky.sun, sky.dir);
                self.clouds
                    .upload(&self.queue, w, camera.pos, view_proj, suns);
            }
        }

        let mut frame = Frame::new(&self.device, self.times.take());
        let f = &mut frame;
        if sunny && glass.is_none() {
            self.draw_shadows(f, &drawn);
            self.draw_far_shadows(f, &drawn);
        }
        self.draw_world(f, &drawn, camera, [r, g, b]);
        if glass.is_some() {
            self.lenses.draw(f, &self.targets.scene_view);
        }

        let saving = self.capture.is_some();
        let much = self.sea.tape * realms::rooms::inside(camera.pos.y);
        let night = 1.0 - crate::sky::smoothstep(0.25, 0.6, sky.ambient);
        let light = sky.ambient * self.sea.open;
        let seen = self.eye.see(light, camera.pos, self.sea.secs);
        let looks = crate::post::Looks {
            tape: much,
            secs: self.sea.secs.rem_euclid(1000.0) as f32,
            night,
            seen,
            bright: self.eye.bright,
        };
        let shown = &self.targets.shown_view;
        let times = f.times.as_mut();
        self.post
            .tone(&self.queue, &mut f.encoder, saving, looks, times);
        self.draw_overlay(f);
        let size = self.size();
        let gpu = (&self.device, &self.queue);
        self.ui.draw(gpu, &mut f.encoder, shown, size, Layer::Under);
        self.draw_hud_bricks(f, &drawn);
        self.ui.draw(gpu, &mut f.encoder, shown, size, Layer::Over);
        if let Some(window) = &window {
            self.post.present(&mut f.encoder, &window.texture);
        }
        steps.done("recording");
        self.finish(frame, window, steps);
    }

    /// Draw the world as the globals have it, over a sky of `colour` at the
    /// least: all there is before the light's toned and the interface comes.
    fn draw_world(&self, f: &mut Frame, drawn: &drawn::Drawn, camera: &Camera, colour: [f64; 3]) {
        let targets = &self.targets;
        // In some fluid, and in the depths or the rock over them.
        let under = self.sea.inside.is_some();
        let deep = realms::buried(camera.pos.y) > 0.9;
        self.draw_scene(f, drawn, colour, under);
        if self.graphics.corners {
            self.draw_ao(f);
        }
        let clouds = self.weather.is_some() && !under && !deep;
        let (scene, depth) = (&targets.scene_view, &targets.depth_bind);
        let part = f.within.map(|[x, y, w, h]| {
            let (wide, high) = (targets.size.width as f32, targets.size.height as f32);
            [
                x as f32 / wide,
                y as f32 / high,
                w as f32 / wide,
                h as f32 / high,
            ]
        });
        if clouds {
            let times = f.times.as_mut();
            self.clouds
                .draw(&mut f.encoder, scene, &self.shared.bind, depth, times, part);
        }
        let clear = SeeThrough::of(drawn, under);
        if self.clouds_from_under(camera.pos.y) && clear.any_water() {
            let times = f.times.as_mut();
            self.clouds
                .find(&mut f.encoder, &self.shared.bind, depth, times, part);
        }
        self.draw_water(f, &clear);
        if clouds && clear.any_water() {
            let times = f.times.as_mut();
            self.clouds
                .draw_over_water(&mut f.encoder, scene, &self.shared.bind, depth, times);
        }
        // (Fog's lit by them as the clouds are, but nothing in the depths.)
        if !under && !deep {
            self.draw_beams(f);
        }
        let hell = deep && realms::rooms::inside(camera.pos.y) < 0.5;
        let hot = || hell || self.crater.is_some() || drawn.seen().any(|(_, g)| g.lava);
        // (A scope's for seeing far off.)
        let soft = !under && self.graphics.far_blur && f.within.is_none();
        let hot = !under && self.graphics.detail && hot();
        if soft || hot || clear.any_glass() {
            // As it is now, for that and for crystal to bend.
            targets.copy_scene(&mut f.encoder);
        }
        if soft {
            self.draw_far_soft(f);
        }
        if hot {
            self.draw_heat(f);
        }
        self.draw_glow_mask(f, drawn);
        self.draw_glass_behind(f, drawn, &clear);
        self.draw_see_through(f, drawn, &clear, under);
        self.draw_ghosts(f, drawn);
    }

    /// Hand the frame to the GPU, and show it.
    fn finish(
        &mut self,
        mut frame: Frame,
        window: Option<wgpu::SurfaceTexture>,
        steps: &mut Steps,
    ) {
        if let Some(t) = &mut frame.times {
            t.resolve(&mut frame.encoder);
        }
        match self.capture.take() {
            Some(then) => self.take_picture(frame.encoder, then),
            None => {
                let commands = frame.encoder.finish();
                steps.done("encoding");
                self.queue.submit([commands]);
            }
        }
        steps.done("submitting");
        // (Run by tools/picture.sh, this waits for the GPU and copies the
        // picture; on a screen it doesn't.)
        match window {
            Some(window) => self.queue.present(window),
            // Nothing else keeps frames from piling up.
            None => {
                if let Err(err) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
                    log::error!("waiting for the GPU: {err}");
                }
            }
        }
        if let Some(t) = &mut frame.times {
            t.update(&self.device);
        }
        self.times = frame.times;
        steps.done("presenting");
    }
}
