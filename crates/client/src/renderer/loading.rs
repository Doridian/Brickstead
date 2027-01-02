//! From an empty window to a [`Renderer`], natively. The GPU takes a while to
//! find and longer to get its shaders ready, so that's done on a thread of its
//! own, and the window shows how far it is.
//!
//! What has to do with the window stays on the main thread, as macOS wants it:
//! making its surface, configuring it, and drawing in it.

use std::sync::Arc;
use std::thread::JoinHandle;

use glam::Vec2;
use winit::dpi::PhysicalSize;
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

use super::Renderer;
use super::device::{self, Gpu};
use super::progress::Progress;
use crate::clouds;
use crate::ui::{self, Layer, UiPass, UiRect};

/// All that was made, which wants only the surface to be a renderer.
pub(super) type Built = Box<dyn FnOnce(wgpu::Surface<'static>) -> Renderer + Send>;

pub struct Loading {
    progress: Arc<Progress>,
    /// None only while it goes from one to the next.
    stage: Option<Stage>,
    /// Told whenever a stage is over, from its thread.
    tell: Arc<dyn Fn() + Send + Sync>,
    noises: Option<clouds::Making>,
    hdr: Option<f32>,
    /// There's no window to show anything in (`dev::Hidden`).
    hidden: bool,
}

enum Stage {
    /// The GPU's being asked for.
    Opening(JoinHandle<anyhow::Result<device::Opened>>),
    /// What's drawn with is being made.
    Building(Box<Screen>, JoinHandle<anyhow::Result<Built>>),
}

/// Tells that a stage is over however it ends, even in a panic.
struct Told(Arc<dyn Fn() + Send + Sync>);

impl Drop for Told {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Loading {
    /// Begin, on the main thread. `tell` has [`Self::go_on`] called there,
    /// each time it's called.
    pub fn start(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hdr: Option<f32>,
        hidden: bool,
        tell: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let noises = Some(clouds::Noises::start());
        let begun = device::begin(window, display)?;
        let tell: Arc<dyn Fn() + Send + Sync> = Arc::new(tell);
        let opening = on_thread(&tell, "gpu", move || pollster::block_on(begun.open()))?;
        Ok(Self {
            progress: Default::default(),
            stage: Some(Stage::Opening(opening)),
            tell,
            noises,
            hdr,
            hidden,
        })
    }

    /// A stage is over: on to the next for a window that's `size` by now, or
    /// here's the renderer.
    pub fn go_on(&mut self, size: PhysicalSize<u32>) -> anyhow::Result<Option<Renderer>> {
        match self.stage.take() {
            None => Ok(None),
            Some(Stage::Opening(thread)) => {
                let opened = joined(thread)?;
                let surface = device::Configured::new(&opened, size)?;
                let (gpu, window) = (opened.gpu, opened.surface);
                window.configure(&gpu.device, &surface.config);
                let screen = Screen {
                    ui: UiPass::new(&gpu.device, surface.config.format.add_srgb_suffix()),
                    surface: window,
                    config: surface.config.clone(),
                    gpu: gpu.clone(),
                };
                let (hdr, progress) = (self.hdr, self.progress.clone());
                let noises = self.noises.take().expect("it's only opened once");
                let building = on_thread(&self.tell, "renderer", move || {
                    progress.go_on()?;
                    let noises = pollster::block_on(noises.ready());
                    progress.go_on()?;
                    let built = Renderer::build(gpu, surface, hdr, &noises, &progress)?;
                    Ok(Box::new(built) as Built)
                })?;
                self.stage = Some(Stage::Building(Box::new(screen), building));
                Ok(None)
            }
            Some(Stage::Building(screen, thread)) => {
                let mut renderer = joined(thread)?(screen.surface);
                renderer.hidden = self.hidden;
                Ok(Some(renderer))
            }
        }
    }

    /// Show how far it is in the window, now `size` big. False if there's
    /// nothing to show it with yet, or in.
    pub fn draw(&mut self, size: PhysicalSize<u32>) -> bool {
        match &mut self.stage {
            Some(Stage::Building(screen, _)) if !self.hidden => {
                screen.draw(size, self.progress.share())
            }
            _ => false,
        }
    }
}

/// Closed before it's ready, it's waited for: the driver mustn't be busy when
/// the program ends.
impl Drop for Loading {
    fn drop(&mut self) {
        self.progress.stop();
        match self.stage.take() {
            Some(Stage::Opening(thread)) => drop(thread.join()),
            Some(Stage::Building(_, thread)) => drop(thread.join()),
            None => {}
        }
    }
}

fn on_thread<T: Send + 'static>(
    tell: &Arc<dyn Fn() + Send + Sync>,
    name: &str,
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<JoinHandle<anyhow::Result<T>>> {
    let told = Told(tell.clone());
    let thread = std::thread::Builder::new().name(name.into());
    Ok(thread.spawn(move || {
        let _told = told;
        f()
    })?)
}

fn joined<T>(thread: JoinHandle<anyhow::Result<T>>) -> anyhow::Result<T> {
    thread
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("its thread panicked")))
}

/// What draws the loading screen, with next to nothing.
struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    ui: UiPass,
}

impl Screen {
    fn draw(&mut self, size: PhysicalSize<u32>, share: f32) -> bool {
        use wgpu::CurrentSurfaceTexture as Got;
        let Gpu { device, queue, .. } = &self.gpu;
        if size.width == 0 || size.height == 0 {
            return false;
        }
        if (self.config.width, self.config.height) != (size.width, size.height) {
            (self.config.width, self.config.height) = (size.width, size.height);
            self.surface.configure(device, &self.config);
        }
        let frame = match self.surface.get_current_texture() {
            Got::Success(frame) | Got::Suboptimal(frame) => frame,
            Got::Outdated | Got::Lost => {
                self.surface.configure(device, &self.config);
                return false;
            }
            _ => return false,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.config.format.add_srgb_suffix()),
            ..Default::default()
        });
        let screen = Vec2::new(size.width as f32, size.height as f32);
        let mut encoder = device.create_command_encoder(&Default::default());
        self.ui.set(&picture(screen, share), Layer::Under);
        let gpu = (device, queue);
        self.ui.draw(gpu, &mut encoder, &view, screen, Layer::Under);
        queue.submit([encoder.finish()]);
        queue.present(frame);
        true
    }
}

/// Bricks in the bar, how wide a stud is in font pixels, and a brick.
const BRICKS: usize = 12;
const STUD: f32 = 4.0;
const BRICK: Vec2 = Vec2::new(4.0 * STUD, 3.0 * STUD);
/// The bricks' colours, over and over.
const COLOURS: [[f32; 3]; 6] = [
    [0.79, 0.10, 0.04],
    [0.99, 0.54, 0.09],
    [0.95, 0.80, 0.22],
    [0.14, 0.60, 0.28],
    [0.20, 0.50, 0.80],
    [0.50, 0.32, 0.62],
];
const BACK: [f32; 3] = [0.10, 0.12, 0.16];
const EMPTY: [f32; 3] = [0.17, 0.20, 0.26];

/// The loading screen: the game's name over a row of bricks, laid one after
/// another as things get done.
fn picture(screen: Vec2, share: f32) -> Vec<UiRect> {
    let mut out = vec![UiRect::srgb(Vec2::ZERO, screen, BACK, 1.0)];
    // As big as leaves a margin, in whole pixels, or things would be uneven.
    let row = BRICK * Vec2::new(BRICKS as f32, 1.0);
    let px = (screen.x * 0.5 / row.x).min(screen.y * 0.1 / row.y);
    let px = px.floor().max(1.0);
    let at = ((screen - row * px) / 2.0).floor();
    let name = brickstead_common::GAME_NAME;
    let big = 3.0 * px;
    let left = ((screen.x - ui::text_width(name, big)) / 2.0).floor();
    let over = at.y - (ui::CELL.y + 4.0) * big;
    ui::text(&mut out, Vec2::new(left, over), name, big, [1.0; 3]);
    let laid = share.clamp(0.0, 1.0) * BRICKS as f32;
    for i in 0..BRICKS {
        let min = at + Vec2::new(i as f32 * BRICK.x, 0.0) * px;
        brick(&mut out, min, px, 1.0, EMPTY);
        // (One being laid grows from its left.)
        let part = (laid - i as f32).clamp(0.0, 1.0);
        if part > 0.0 {
            brick(&mut out, min, px, part, COLOURS[i % COLOURS.len()]);
        }
    }
    out
}

/// The first `part` of a brick from the side, `px` pixels a font pixel, its
/// body's top left corner at `min`.
fn brick(out: &mut Vec<UiRect>, min: Vec2, px: f32, part: f32, colour: [f32; 3]) {
    let end = (min.x + BRICK.x * px * part).round();
    let mut put = |x: f32, y: f32, w: f32, h: f32, light: f32| {
        let at = min + Vec2::new(x, y) * px;
        let wide = (w * px).min(end - at.x);
        if wide > 0.0 {
            let c = colour.map(|c| (c * light).min(1.0));
            out.push(UiRect::srgb(at, Vec2::new(wide, h * px), c, 1.0));
        }
    };
    // (A gap to the next.)
    put(0.0, 0.0, BRICK.x - 1.0, BRICK.y, 1.0);
    put(0.0, 0.0, BRICK.x - 1.0, 1.0, 1.25);
    put(0.0, BRICK.y - 1.0, BRICK.x - 1.0, 1.0, 0.75);
    for stud in 0..2 {
        let x = 2.0 + 7.0 * stud as f32;
        put(x, -3.0, STUD, 3.0, 1.1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of the bar's pixels are laid.
    fn laid(share: f32) -> f32 {
        let all = picture(Vec2::new(1280.0, 720.0), share);
        let empty = picture(Vec2::new(1280.0, 720.0), 0.0);
        let wide = |r: &[UiRect]| r.iter().map(|r| r.rect[2]).sum::<f32>();
        wide(&all) - wide(&empty)
    }

    #[test]
    fn the_bar_only_grows() {
        let all: Vec<f32> = (0..=100).map(|i| laid(i as f32 / 100.0)).collect();
        assert_eq!(all[0], 0.0);
        assert!(all.windows(2).all(|w| w[0] <= w[1]), "{all:?}");
        assert!(all[100] > all[90]);
        assert_eq!(laid(2.0), all[100]);
    }

    #[test]
    fn the_loading_screen_stays_in_its_window() {
        for (w, h) in [
            (320.0, 200.0),
            (640.0, 480.0),
            (1280.0, 720.0),
            (3840.0, 2160.0),
            (720.0, 1600.0),
        ] {
            for r in picture(Vec2::new(w, h), 1.0) {
                let [x, y, rw, rh] = r.rect;
                assert!(x >= 0.0 && y >= 0.0, "{w}x{h}: {:?}", r.rect);
                assert!(x + rw <= w && y + rh <= h, "{w}x{h}: {:?}", r.rect);
            }
        }
    }
}
