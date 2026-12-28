//! How often each address may ask for things.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

use brickstead_server::access::network_of;

/// What's asked for, each counted by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Making an account.
    Register,
    /// Starting to sign in, on the website or a device.
    SignIn,
    /// Having a mail sent.
    Mail,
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
            Kind::Mail => (10.0, Duration::from_secs(60)),
            Kind::Report => (10.0, Duration::from_secs(300)),
            Kind::Other => (120.0, Duration::from_millis(500)),
        }
    }
}

/// A network, by its first address and how many bits of it count.
pub type Network = (IpAddr, u8);

/// How much more than one household's /64 a /48 may do.
const WIDE: usize = 8;

/// The networks `ip` counts towards, each with how many times one address's
/// allowance it has. One IPv6 line can come with 65,536 networks as big as a
/// household's (a /48), so together those have a limit too.
pub fn networks_of(ip: IpAddr) -> impl Iterator<Item = (Network, usize)> {
    let one = network_of(ip);
    let wide = match one {
        IpAddr::V6(v6) => {
            let net = Ipv6Addr::from(u128::from(v6) >> 80 << 80);
            Some(((net.into(), 48), WIDE))
        }
        IpAddr::V4(_) => None,
    };
    std::iter::once(((one, 64), 1)).chain(wide)
}

/// What's left for each network and kind, as of when.
#[derive(Default)]
pub struct Limiter {
    left: HashMap<(Network, Kind), Left>,
    /// How many there may be before those that needn't be remembered go.
    sweep: usize,
}

/// How much of an allowance is left, as of when, and how many times the
/// usual one it is.
#[derive(Clone, Copy)]
struct Left {
    left: f64,
    at: Instant,
    times: f64,
}

impl Left {
    fn most(&self, kind: Kind) -> f64 {
        kind.allowance().0 * self.times
    }

    /// What it is at `now`.
    fn at(self, kind: Kind, now: Instant) -> Self {
        let since = now.saturating_duration_since(self.at);
        let more = since.div_duration_f64(kind.allowance().1) * self.times;
        Self {
            left: (self.left + more).min(self.most(kind)),
            at: now,
            ..self
        }
    }
}

const MANY: usize = 50_000;

impl Limiter {
    /// Whether `ip` may ask for one more `kind` at `now`.
    pub fn allow(&mut self, ip: IpAddr, kind: Kind, now: Instant) -> bool {
        if self.left.len() > self.sweep.max(MANY) {
            // Those back to their full allowance needn't be remembered. (Not
            // looked over again until there are twice as many as stay, or
            // with many each request would.)
            self.left.retain(|&(_, k), l| l.at(k, now).left < l.most(k));
            self.sweep = 2 * self.left.len();
        }
        let have: Vec<_> = networks_of(ip)
            .map(|(network, times)| {
                let key = (network, kind);
                let times = times as f64;
                let full = Left {
                    left: kind.allowance().0 * times,
                    at: now,
                    times,
                };
                let left = self.left.get(&key).map_or(full, |l| l.at(kind, now));
                (key, left)
            })
            .collect();
        // One that's refused uses up nothing, of its neighbours' either.
        let ok = have.iter().all(|(_, l)| l.left >= 1.0);
        if ok {
            for (key, mut l) in have {
                l.left -= 1.0;
                self.left.insert(key, l);
            }
        }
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

    #[test]
    fn one_line_with_many_networks_has_a_limit_too() {
        let mut l = Limiter::default();
        let t = Instant::now();
        let from = |net: u16, host: u16| IpAddr::from([0x2a01, 0x4f8, 1, net, 0, 0, 0, host]);
        let ok = (0..1000).filter(|&n| l.allow(from(n, 1), Kind::Register, t));
        assert_eq!(ok.count(), 80);
        // One household asking a lot doesn't use up its neighbours'.
        let mut l = Limiter::default();
        let ok = (0..1000).filter(|&n| l.allow(from(1, n), Kind::Register, t));
        assert_eq!(ok.count(), 10);
        assert!(l.allow(from(2, 1), Kind::Register, t));
    }

    #[test]
    fn many_networks_arent_looked_over_at_each_request() {
        let mut l = Limiter::default();
        let t = Instant::now();
        let from = |n: u32| IpAddr::from(n.to_be_bytes());
        for n in 0..=MANY as u32 + 1 {
            l.allow(from(n), Kind::Register, t);
        }
        // Looked over, and all still counted: not again for a while.
        assert!(l.sweep >= 2 * MANY);
        // Those done with are forgotten the next time.
        let later = t + Duration::from_secs(400);
        for n in 0..=MANY as u32 + 1 {
            l.allow(from(n + (1 << 24)), Kind::Register, later);
        }
        assert!(l.left.len() <= MANY + 2);
    }
}
