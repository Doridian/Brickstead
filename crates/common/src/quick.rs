//! Maps quick to look in, by keys of a few integers.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, BuildHasherDefault, Hash, Hasher};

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

    fn write_u16(&mut self, v: u16) {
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

/// A map for hundreds of thousands: many small ones, as a big one that has
/// to grow moves all it holds at once (12 to 25 ms for 230,000), while these each
/// do at another time.
pub struct Many<K, V>([Map<K, V>; MANY]);

const MANY: usize = 64;

impl<K, V> Default for Many<K, V> {
    fn default() -> Self {
        Self(std::array::from_fn(|_| Map::default()))
    }
}

impl<K: Hash + Eq, V> Many<K, V> {
    /// Which of them `k` is in. (By other bits than each goes by itself.)
    fn of(k: &K) -> usize {
        (BuildHasherDefault::<Quick>::default().hash_one(k) >> 40) as usize % MANY
    }

    /// One of the maps it's made of, others for each `turn`.
    pub fn part(&self, turn: usize) -> &Map<K, V> {
        &self.0[turn % MANY]
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|m| m.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|m| m.is_empty())
    }

    pub fn get(&self, k: &K) -> Option<&V> {
        self.0[Self::of(k)].get(k)
    }

    pub fn contains_key(&self, k: &K) -> bool {
        self.0[Self::of(k)].contains_key(k)
    }

    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        self.0[Self::of(&k)].insert(k, v)
    }

    pub fn remove(&mut self, k: &K) -> Option<V> {
        self.0[Self::of(k)].remove(k)
    }

    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        self.0[Self::of(k)].get_mut(k)
    }

    /// Only keep those to `keep`, of one of the maps, others for each
    /// `turn`.
    pub fn sift(&mut self, turn: usize, mut keep: impl FnMut(&K) -> bool) {
        self.0[turn % MANY].retain(|k, _| keep(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_maps_are_as_one_and_about_as_full_as_each_other() {
        let mut m = Many::default();
        let at = |i: i32| glam::IVec3::new(i % 80, i / 6400, i / 80 % 80);
        for i in 0..64_000 {
            assert_eq!(m.insert(at(i), i), None);
        }
        assert!((0..64_000).all(|i| m.get(&at(i)) == Some(&i)));
        assert!(m.0.iter().all(|m| (500..2000).contains(&m.len())));
        assert_eq!(m.remove(&at(5)), Some(5));
        assert!(!m.contains_key(&at(5)) && m.contains_key(&at(6)));
        for turn in 0..MANY {
            m.sift(turn, |k| k.x < 40);
        }
        assert!(m.len() < 40_000 && m.contains_key(&at(6)) && !m.contains_key(&at(46)));
    }
}
