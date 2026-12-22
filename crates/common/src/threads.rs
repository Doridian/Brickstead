//! Threads and locks that work natively and in the browser.
//!
//! In the browser a thread is a Web Worker sharing our memory, which only
//! JavaScript can start: the client says how ([`set_spawner`]). And the
//! page's own thread may not sleep: where another would wait for a lock,
//! it has to keep trying ([`Mutex`], [`OnceLock`]). It may use neither
//! std's own, nor a `Condvar` but to wake others.

/// Start a thread called `name` running `f`. It ends by itself; make sure
/// that it does.
#[cfg(not(target_arch = "wasm32"))]
pub fn spawn(name: String, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .name(name)
        .spawn(f)
        .expect("failed to spawn a thread");
}

/// How many threads can run at once.
#[cfg(not(target_arch = "wasm32"))]
pub fn count() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

#[cfg(not(target_arch = "wasm32"))]
pub use std::sync::{Mutex, OnceLock};

#[cfg(target_arch = "wasm32")]
pub use web::{Mutex, OnceLock, count, set_spawner, set_waits, spawn};

#[cfg(target_arch = "wasm32")]
mod web {
    use std::cell::Cell;
    use std::sync::{LockResult, MutexGuard, TryLockError};

    pub type Work = Box<dyn FnOnce() + Send>;

    static SPAWNER: std::sync::OnceLock<(fn(Work), usize)> = std::sync::OnceLock::new();

    thread_local! {
        /// Whether this thread may sleep.
        static WAITS: Cell<bool> = const { Cell::new(false) };
    }

    /// Say how threads are started, and how many can run at once. For the
    /// page's thread to call, before there are others.
    pub fn set_spawner(spawner: fn(Work), count: usize) {
        let _ = SPAWNER.set((spawner, count));
    }

    /// This thread isn't the page's: it may sleep.
    pub fn set_waits() {
        WAITS.set(true);
    }

    pub fn spawn(_name: String, f: impl FnOnce() + Send + 'static) {
        let (spawner, _) = SPAWNER.get().expect("set at the start");
        spawner(Box::new(f));
    }

    pub fn count() -> usize {
        SPAWNER.get().map_or(1, |s| s.1)
    }

    /// A lock the page's thread can take.
    #[derive(Debug, Default)]
    pub struct Mutex<T>(std::sync::Mutex<T>);

    impl<T> Mutex<T> {
        pub const fn new(v: T) -> Self {
            Self(std::sync::Mutex::new(v))
        }

        pub fn lock(&self) -> LockResult<MutexGuard<'_, T>> {
            if WAITS.get() {
                return self.0.lock();
            }
            loop {
                match self.0.try_lock() {
                    Ok(guard) => return Ok(guard),
                    Err(TryLockError::Poisoned(err)) => return Err(err),
                    Err(TryLockError::WouldBlock) => std::hint::spin_loop(),
                }
            }
        }
    }

    /// A value worked out once, that the page's thread can ask for.
    #[derive(Debug)]
    pub struct OnceLock<T> {
        value: std::sync::OnceLock<T>,
        /// Held while working it out, so that `value` never has to be
        /// waited for.
        making: Mutex<()>,
    }

    impl<T> Default for OnceLock<T> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<T> OnceLock<T> {
        pub const fn new() -> Self {
            Self {
                value: std::sync::OnceLock::new(),
                making: Mutex::new(()),
            }
        }

        pub fn get(&self) -> Option<&T> {
            self.value.get()
        }

        pub fn get_or_init(&self, make: impl FnOnce() -> T) -> &T {
            if let Some(v) = self.value.get() {
                return v;
            }
            let _making = self.making.lock();
            self.value.get_or_init(make)
        }
    }
}
