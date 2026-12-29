//! From the window's first moment till there's something to draw the game with
//! (`renderer/loading.rs`): it shows how far that is, and can be closed.

use std::sync::Arc;
use std::time::Duration;

use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy, OwnedDisplayHandle};
use winit::window::Window;

use super::{App, UserEvent};
use crate::renderer::Loading;

/// Between two looks at how far it is.
const LOOKS: Duration = Duration::from_millis(12);

impl App {
    pub(super) fn load(
        &mut self,
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hdr: Option<f32>,
        proxy: EventLoopProxy<UserEvent>,
    ) {
        log::info!("window after {:.2} s", self.started.elapsed().as_secs_f64());
        window.request_redraw();
        let tell = move || {
            // Fails only if the event loop already exited.
            let _ = proxy.send_event(UserEvent::Loaded);
        };
        match Loading::start(window, display, hdr, self.dev.hidden.is_some(), tell) {
            Ok(loading) => self.loading = Some(loading),
            Err(err) => panic!("failed to initialise renderer: {err:?}"),
        }
    }

    /// A stage of it is over.
    pub(super) fn load_on(&mut self) {
        let (Some(loading), Some(window)) = (&mut self.loading, &self.window) else {
            return;
        };
        match loading.go_on(window.inner_size()) {
            Ok(None) => window.request_redraw(),
            Ok(Some(renderer)) => {
                self.loading = None;
                let secs = self.started.elapsed().as_secs_f64();
                log::info!("ready to draw after {secs:.2} s");
                self.show_with(renderer);
            }
            Err(err) => panic!("failed to initialise renderer: {err:?}"),
        }
    }

    /// Something happened to the window meanwhile. (Keys and clicks do
    /// nothing: there's no menu to be seen yet.)
    pub(super) fn while_loading(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) {
        if *event == WindowEvent::RedrawRequested {
            // (If it's to fill the screen, that's from here on.)
            self.apply_options();
        }
        let (Some(loading), Some(window)) = (&mut self.loading, &self.window) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                // (What's begun has to end first, which may take a moment.)
                window.set_visible(false);
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => {
                if loading.draw(window.inner_size()) {
                    let secs = self.started.elapsed().as_secs_f64();
                    static FIRST: std::sync::Once = std::sync::Once::new();
                    FIRST.call_once(|| log::info!("loading screen after {secs:.2} s"));
                }
                std::thread::sleep(LOOKS);
                window.request_redraw();
            }
            _ => {}
        }
    }
}
