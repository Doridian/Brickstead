//! How many are missing where somebody's fished: they grow back, one after
//! another, in the game's own time.

use std::collections::BTreeMap;

use super::Key;

/// How long (days) it takes for one more to grow up: three minutes.
const GROWS: f64 = 0.15;
/// Most homes that's kept for: those fullest again are forgotten first.
const MOST: usize = 4000;

/// By home: how many were missing, and on which day.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fished(BTreeMap<Key, (u8, f64)>);

/// As it's saved.
pub type Saved = Vec<(Key, u8, f64)>;

impl Fished {
    pub fn of(saved: Saved) -> Self {
        let ok = saved.into_iter().filter(|s| s.2.is_finite());
        Self(ok.map(|(key, n, day)| (key, (n, day))).collect())
    }

    pub fn to_save(&self) -> Saved {
        self.0.iter().map(|(k, v)| (*k, v.0, v.1)).collect()
    }

    /// How many are missing at `key` by now.
    pub fn missing(&self, key: Key, day: f64) -> u8 {
        self.0.get(&key).map_or(0, |&(n, then)| {
            // (The clock may have been put back.)
            let grown = ((day - then).max(0.0) / GROWS).min(255.0) as u8;
            n.saturating_sub(grown)
        })
    }

    /// One's been taken from `key`.
    pub fn take(&mut self, key: Key, day: f64) {
        let n = self.missing(key, day);
        self.0.insert(key, (n.saturating_add(1), day));
        if self.0.len() > MOST {
            let old = std::mem::take(&mut self.0);
            self.0 = old
                .into_iter()
                .filter(|(_, (n, then))| (day - then) / GROWS < *n as f64)
                .collect();
            while self.0.len() > MOST {
                self.0.pop_first();
            }
        }
    }
}
