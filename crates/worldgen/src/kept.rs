//! What the generator keeps once worked out, for all threads to share.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::thread::LocalKey;

use brickstead_common::quick::{Map, Quick};
use brickstead_common::threads::{Mutex, OnceLock};

/// A seed and a cell of some grid.
pub type Key = (u64, i64, i64);

/// Something being worked out, or worked out.
type Made<V> = Arc<OnceLock<V>>;

/// One lock's share: the latest, and those before them.
struct Part<V> {
    young: Map<Key, Made<V>>,
    old: Map<Key, Made<V>>,
}

/// Things kept once worked out, for all threads: one works a thing out,
/// and any others that want it meanwhile wait for it. In parts by key, each
/// with a lock of its own, so many threads asking at once seldom wait for
/// each other; when a part grows too big, what hasn't been asked for since
/// it was last half as big is forgotten.
pub struct Kept<V> {
    parts: OnceLock<Box<[Mutex<Part<V>>]>>,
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

    /// The one of `key`. What makes it must not ask for the same again.
    pub fn get(&self, key: Key, make: impl FnOnce() -> V) -> V {
        let parts = self.parts.get_or_init(|| {
            let n = (self.most / WORTH).clamp(1, PARTS);
            let part = || Part {
                young: Map::default(),
                old: Map::default(),
            };
            (0..n).map(|_| Mutex::new(part())).collect()
        });
        // (By other bits than the maps themselves go by.)
        let part = &parts[(hash(key) >> 40) as usize % parts.len()];
        let mut forgotten = Map::default();
        let made = {
            let mut part = part.lock().unwrap();
            match part.young.get(&key) {
                Some(made) => match made.get() {
                    Some(v) => return v.clone(),
                    None => made.clone(),
                },
                None => {
                    if part.young.len() >= (self.most / parts.len() / 2).max(1) {
                        let old = std::mem::take(&mut part.young);
                        forgotten = std::mem::replace(&mut part.old, old);
                    }
                    let made = part.old.remove(&key).unwrap_or_default();
                    part.young.insert(key, made.clone());
                    made
                }
            }
        };
        // (Out of the lock: it may be a lot to let go of.)
        drop(forgotten);
        made.get_or_init(make).clone()
    }

    /// The same, for what's asked for over and over (at every point of the
    /// land, say): each thread has the `latest` it asked for at hand.
    pub fn get_near(
        &self,
        latest: &'static LocalKey<Latest<V>>,
        key: Key,
        make: impl FnOnce() -> V,
    ) -> V {
        let slot = hash(key) as usize % LATEST;
        let had = latest.with(|l| match &l.0.borrow()[slot] {
            Some((k, v)) if *k == key => Some(v.clone()),
            _ => None,
        });
        had.unwrap_or_else(|| {
            let v = self.get(key, make);
            latest.with(|l| l.0.borrow_mut()[slot] = Some((key, v.clone())));
            v
        })
    }
}

/// What one thread asked for lately: see [`Kept::get_near`].
pub struct Latest<V>(RefCell<[Option<(Key, V)>; LATEST]>);

const LATEST: usize = 16;

impl<V> Latest<V> {
    pub const fn new() -> Self {
        Self(RefCell::new([const { None }; LATEST]))
    }
}

impl<V> Default for Latest<V> {
    fn default() -> Self {
        Self::new()
    }
}

fn hash(key: Key) -> u64 {
    let mut hash = Quick::default();
    key.hash(&mut hash);
    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's in use stays, however much else comes and goes.
    #[test]
    fn whats_asked_for_often_stays() {
        let kept = Kept::new(32);
        let made = std::cell::Cell::new(0);
        for i in 0..2000 {
            kept.get((1, i, 5), || 0);
            let get = || kept.get((1, -1, -1), || made.replace(made.get() + 1));
            assert_eq!(get(), 0);
        }
    }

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
        let sizes: Vec<usize> = parts
            .iter()
            .map(|p| p.lock().unwrap())
            .map(|p| p.young.len() + p.old.len())
            .collect();
        assert!(parts.len() > 1 && sizes.iter().sum::<usize>() <= 1000);
        assert!(sizes.iter().all(|&n| n > 0), "spread over all: {sizes:?}");
    }
}
