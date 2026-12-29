//! How far getting ready to draw is: told by what makes it, step by step, and
//! read by what shows it (`loading.rs`; a browser's page has its own way).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[derive(Default)]
pub(super) struct Progress {
    done: AtomicU32,
    /// How many steps there are, or 0 while that's not known.
    of: AtomicU32,
    /// Nobody's waiting for it any more.
    stop: AtomicBool,
}

impl Progress {
    /// There'll be this many more steps.
    pub(super) fn expect(&self, more: u32) {
        self.of.store(self.done.load(Relaxed) + more, Relaxed);
    }

    /// Another step's done. (From any thread, in any order.)
    pub(super) fn did(&self) {
        self.done.fetch_add(1, Relaxed);
    }

    /// The same, or an error if it's not to go on.
    pub(super) fn go_on(&self) -> anyhow::Result<()> {
        self.did();
        anyhow::ensure!(!self.stopped(), "it's not wanted any more");
        Ok(())
    }

    /// (Only a window can be closed meanwhile.)
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// How much of it all is done, 0 to 1.
    pub(super) fn share(&self) -> f32 {
        let (done, of) = (self.done.load(Relaxed), self.of.load(Relaxed));
        if of == 0 {
            return 0.0;
        }
        (done as f32 / of as f32).min(1.0)
    }
}
