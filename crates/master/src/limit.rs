//! How often each address may ask for things.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use superbrick_server::access::network_of;

/// What's asked for, each counted by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Making an account.
    Register,
    /// Starting to sign in, on the website or a device.
    SignIn,
    /// Saying something's wrong: that's kept, with a picture.
    Report,
    Other,
}

impl Kind {
    /// How many at once, and how long until there's one more.
    fn allowance(self) -> (f64, Duration) {
        match self {
            Kind::Register => (10.0, Duration::from_secs(360)),
            Kind::SignIn => (30.0, Duration::from_secs(5)),
            Kind::Report => (10.0, Duration::from_secs(300)),
            Kind::Other => (120.0, Duration::from_millis(500)),
        }
    }
}

/// What's left for each network and kind, as of when.
#[derive(Default)]
pub struct Limiter(HashMap<(IpAddr, Kind), (f64, Instant)>);

const MANY: usize = 50_000;

impl Limiter {
    /// Whether `ip` may ask for one more `kind` at `now`.
    pub fn allow(&mut self, ip: IpAddr, kind: Kind, now: Instant) -> bool {
        let left = |kind: Kind, (left, at): (f64, Instant)| {
            let (most, each) = kind.allowance();
            let since = now.saturating_duration_since(at);
            (left + since.div_duration_f64(each)).min(most)
        };
        if self.0.len() > MANY {
            // Those back to their full allowance needn't be remembered.
            self.0.retain(|&(_, k), v| left(k, *v) < k.allowance().0);
        }
        let entry = self
            .0
            .entry((network_of(ip), kind))
            .or_insert((kind.allowance().0, now));
        let have = left(kind, *entry);
        let ok = have >= 1.0;
        *entry = (if ok { have - 1.0 } else { have }, now);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowances_run_out_and_come_back() {
        let mut l = Limiter::default();
        let (a, b) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let t = Instant::now();
        assert!((0..10).all(|_| l.allow(a, Kind::Register, t)));
        assert!(!l.allow(a, Kind::Register, t));
        assert!(l.allow(a, Kind::Other, t) && l.allow(b, Kind::Register, t));
        let later = t + Duration::from_secs(361);
        assert!(l.allow(a, Kind::Register, later));
        assert!(!l.allow(a, Kind::Register, later));
    }
}
