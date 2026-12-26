//! Something worked out off the main thread, to look for each frame.

use std::sync::Arc;

use brickstead_common::threads::{self, Mutex};

type Slot<T> = Arc<Mutex<Option<T>>>;

pub struct Later<T>(Slot<T>);

/// Whoever works it out has this, to hand it over with.
pub struct Give<T>(Slot<T>);

impl<T: Send + 'static> Later<T> {
    /// Have `f` worked out by a thread.
    pub fn of(name: &str, f: impl FnOnce() -> T + Send + 'static) -> Self {
        let (later, give) = Self::new();
        threads::spawn(name.into(), move || give.give(f()));
        later
    }

    pub fn new() -> (Self, Give<T>) {
        let slot = Slot::default();
        (Self(slot.clone()), Give(slot))
    }

    /// It, once it's there.
    pub fn take(&self) -> Option<T> {
        self.0.lock().ok()?.take()
    }

    /// Whether nobody's working on it any more: it's been taken, or whoever
    /// did fell over.
    pub fn is_over(&self) -> bool {
        Arc::strong_count(&self.0) == 1 && self.0.lock().map_or(true, |v| v.is_none())
    }
}

impl<T> Give<T> {
    pub fn give(self, value: T) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_never_comes_is_known_to() {
        let (later, give) = Later::new();
        assert!(!later.is_over());
        give.give(5);
        assert!(!later.is_over());
        assert_eq!(later.take(), Some(5));
        assert!(later.is_over());
        let (later, give) = Later::<u8>::new();
        drop(give);
        assert!(later.is_over() && later.take().is_none());
    }
}
