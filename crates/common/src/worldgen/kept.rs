//! What the generator keeps once worked out: maps quick to look in, and
//! ones all threads share.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::{LazyLock, Mutex};

/// A quick hash for keys of a few integers. (No one can choose them to
/// collide, so it needn't be a strong one.)
#[derive(Clone, Copy, Default)]
pub struct Quick(u64);

impl Quick {
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(b as u64);
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.add(v as u64);
    }

    fn write_u32(&mut self, v: u32) {
        self.add(v as u64);
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    fn write_i64(&mut self, v: i64) {
        self.add(v as u64);
    }

    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    fn finish(&self) -> u64 {
        // The high bits are the best mixed; maps go by the low ones.
        self.0.rotate_left(26)
    }
}

pub type Map<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;
pub type Set<K> = HashSet<K, BuildHasherDefault<Quick>>;

/// A seed and a cell of some grid.
pub type Key = (u64, i64, i64);

/// Things kept once worked out, for all threads; all forgotten when they
/// grow past a number.
pub struct Kept<V> {
    map: LazyLock<Mutex<Map<Key, V>>>,
    most: usize,
}

impl<V: Clone> Kept<V> {
    pub const fn new(most: usize) -> Self {
        Self {
            map: LazyLock::new(Default::default),
            most,
        }
    }

    pub fn get(&self, key: Key, make: impl FnOnce() -> V) -> V {
        if let Some(v) = self.map.lock().unwrap().get(&key) {
            return v.clone();
        }
        let v = make();
        let mut map = self.map.lock().unwrap();
        if map.len() >= self.most {
            map.clear();
        }
        map.entry(key).or_insert(v).clone()
    }
}
