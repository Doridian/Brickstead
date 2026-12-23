//! What the generator keeps once worked out, for all threads to share.

use std::hash::{Hash, Hasher};

use superbrick_common::quick::{Map, Quick};
use superbrick_common::threads::{Mutex, OnceLock};

/// A seed and a cell of some grid.
pub type Key = (u64, i64, i64);

type Part<V> = Mutex<Map<Key, V>>;

/// Things kept once worked out, for all threads. In parts by key, each
/// with a lock of its own, so many threads asking at once seldom wait for
/// each other; a part's things are all forgotten when it grows too big.
pub struct Kept<V> {
    parts: OnceLock<Box<[Part<V>]>>,
    most: usize,
}

/// Most parts, and how many things one is worth having for.
const PARTS: usize = 128;
const WORTH: usize = 64;

impl<V: Clone> Kept<V> {
    /// About `most` things at most.
    pub const fn new(most: usize) -> Self {
        Self {
            parts: OnceLock::new(),
            most,
        }
    }

    pub fn get(&self, key: Key, make: impl FnOnce() -> V) -> V {
        let parts = self.parts.get_or_init(|| {
            let n = (self.most / WORTH).clamp(1, PARTS);
            (0..n).map(|_| Mutex::default()).collect()
        });
        let mut hash = Quick::default();
        key.hash(&mut hash);
        // (By other bits than the maps themselves go by.)
        let part = &parts[(hash.finish() >> 40) as usize % parts.len()];
        if let Some(v) = part.lock().unwrap().get(&key) {
            return v.clone();
        }
        let v = make();
        let mut map = part.lock().unwrap();
        if map.len() >= self.most / parts.len() {
            map.clear();
        }
        map.entry(key).or_insert(v).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_are_made_once_and_forgotten_in_time() {
        let kept = Kept::new(1000);
        let made = std::cell::Cell::new(0);
        let get = |i: i64| {
            kept.get((7, i, -i), || {
                made.set(made.get() + 1);
                i * 2
            })
        };
        assert!((0..300).all(|i| get(i) == i * 2));
        assert!((0..300).all(|i| get(i) == i * 2));
        assert_eq!(made.get(), 300);
        for i in 0..20_000 {
            get(i);
        }
        let parts = kept.parts.get().unwrap();
        let sizes: Vec<usize> = parts.iter().map(|p| p.lock().unwrap().len()).collect();
        assert!(parts.len() > 1 && sizes.iter().sum::<usize>() <= 1000);
        assert!(sizes.iter().all(|&n| n > 0), "spread over all: {sizes:?}");
    }
}
