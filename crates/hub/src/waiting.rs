//! Things begun and waited for, each for a while: passkeys being used, and
//! games that want in.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Most of each going on at once.
const PENDING: usize = 10_000;

pub struct Waiting<T> {
    time: Duration,
    all: HashMap<String, (Instant, T)>,
}

impl<T> Waiting<T> {
    pub fn new(time: Duration) -> Self {
        Self {
            time,
            all: HashMap::new(),
        }
    }

    /// Keep `value` as `key`. If there are too many the oldest makes way:
    /// refusing new ones would let whoever begins many keep everyone out
    /// until they run out, while this only hurts who takes long meanwhile.
    pub fn put(&mut self, key: String, value: T, now: Instant) {
        let time = self.time;
        self.all
            .retain(|_, (at, _)| now.saturating_duration_since(*at) < time);
        if self.all.len() >= PENDING
            && let Some(oldest) = (self.all.iter())
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            self.all.remove(&oldest);
        }
        self.all.insert(key, (now, value));
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        let (at, value) = self.all.get(key)?;
        (at.elapsed() < self.time).then_some(value)
    }

    pub fn take(&mut self, key: &str) -> Option<T> {
        let (at, value) = self.all.remove(key)?;
        (at.elapsed() < self.time).then_some(value)
    }

    /// Drop those that `which` says.
    pub fn forget(&mut self, which: impl Fn(&T) -> bool) {
        self.all.retain(|_, (_, value)| !which(value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beginning_many_keeps_nobody_out() {
        let mut w = Waiting::new(Duration::from_secs(300));
        let start = Instant::now();
        for n in 0..PENDING {
            w.put(n.to_string(), n, start + Duration::from_nanos(n as u64));
        }
        w.put("hers".into(), 1, start + Duration::from_millis(1));
        assert_eq!(w.get("hers"), Some(&1));
        assert_eq!((w.get("0"), w.get("1")), (None, Some(&1)));
        assert_eq!(w.all.len(), PENDING);
        w.put("late".into(), 2, start + Duration::from_secs(301));
        assert_eq!(w.all.len(), 1, "the rest ran out");
    }
}
