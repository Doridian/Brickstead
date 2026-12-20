use std::sync::Arc;

use glam::DVec3;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::worldgen::WorldGen;
use web_time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::camera::{Camera, FlyController};
use crate::renderer::Renderer;

/// World seed until there is a server to ask.
const SEED: u64 = 1;
/// Spawn height above the terrain surface, in units (about 2 m).
const SPAWN_HEIGHT: i64 = 60;
/// Longest frame step fed to movement, so a stall doesn't teleport the camera.
const MAX_DT: f32 = 0.1;

/// Events sent to the event loop from outside it.
pub enum UserEvent {
    /// Async renderer setup finished (needed because wasm can't block on it).
    RendererReady(Renderer),
}

pub fn run() -> anyhow::Result<()> {
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let ground_y = WorldGen::new(SEED, &ShapeRegistry::builtin()).surface_height(0, 0);
    let app = App {
        proxy: Some(event_loop.create_proxy()),
        window: None,
        renderer: None,
        ground_y,
        camera: Camera::new(DVec3::new(0.0, (ground_y + SPAWN_HEIGHT) as f64, 0.0)),
        fly: FlyController::default(),
        last_frame: None,
        grabbed: false,
    };

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app)?;
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
    }
    Ok(())
}

struct App {
    proxy: Option<EventLoopProxy<UserEvent>>,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    /// Terrain height at the spawn point, where the placeholder grid is drawn.
    ground_y: i64,
    camera: Camera,
    fly: FlyController,
    last_frame: Option<Instant>,
    /// Whether the pointer is locked for mouse look.
    grabbed: bool,
}

impl App {
    fn set_grab(&mut self, grab: bool) {
        let Some(window) = &self.window else {
            return;
        };
        if grab {
            // Locked gives relative motion; X11 only supports Confined.
            let ok = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            if let Err(err) = ok {
                log::warn!("cursor grab failed: {err}");
                return;
            }
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        window.set_cursor_visible(!grab);
        self.grabbed = grab;
    }

    /// The browser releases pointer lock on Escape without telling winit,
    /// so check the real state before using mouse motion.
    fn pointer_locked(&mut self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if self.grabbed {
            let locked = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.pointer_lock_element())
                .is_some();
            if !locked {
                self.grabbed = false;
                self.fly.release_all();
                if let Some(window) = &self.window {
                    window.set_cursor_visible(true);
                }
            }
        }
        self.grabbed
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0.0, |last| (now - last).as_secs_f32().min(MAX_DT));
        self.last_frame = Some(now);

        self.fly.update(&mut self.camera, dt);
        if let Some(renderer) = &mut self.renderer {
            renderer.render(&self.camera);
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        // Only create the window once; `resumed` can fire again on some platforms.
        let Some(proxy) = self.proxy.take() else {
            return;
        };

        #[allow(unused_mut)]
        let mut attrs = Window::default_attributes().with_title(superbrick_common::GAME_NAME);
        #[cfg(target_arch = "wasm32")]
        {
            use winit::platform::web::WindowAttributesExtWebSys;
            attrs = attrs.with_append(true);
        }

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create window"),
        );
        self.window = Some(window.clone());

        let display = event_loop.owned_display_handle();
        let ground_y = self.ground_y;
        let init = async move {
            let renderer = Renderer::new(window, display, ground_y as f64)
                .await
                .expect("failed to initialise renderer");
            // Fails only if the event loop already exited.
            let _ = proxy.send_event(UserEvent::RendererReady(renderer));
        };

        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(init);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(init);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::RendererReady(mut renderer) => {
                if let Some(window) = &self.window {
                    renderer.resize(window.inner_size());
                    window.request_redraw();
                }
                self.renderer = Some(renderer);
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                if code == KeyCode::Escape && event.state == ElementState::Pressed {
                    self.set_grab(false);
                    self.fly.release_all();
                } else if self.pointer_locked() {
                    self.fly.key(code, event.state);
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if !self.pointer_locked() => self.set_grab(true),
            WindowEvent::MouseWheel { delta, .. } => self.fly.scroll(delta),
            WindowEvent::Focused(false) => {
                self.set_grab(false);
                self.fly.release_all();
            }
            WindowEvent::RedrawRequested => {
                self.frame();
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.pointer_locked()
        {
            self.fly.mouse_motion(&mut self.camera, dx, dy);
        }
    }
}
