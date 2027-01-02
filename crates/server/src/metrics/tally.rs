//! What's counted as it happens, wherever that is: atomics alone, so that
//! nobody waits for whoever reads them.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use brickstead_common::auth::AuthError;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// How long something took, each time.
pub struct Histogram {
    /// The longest that still counts as each of `counts`, which has one more
    /// for what's longer than all of these.
    edges: &'static [Duration],
    counts: Box<[AtomicU64]>,
    /// In nanoseconds.
    sum: AtomicU64,
}

impl Histogram {
    pub fn new(edges: &'static [Duration]) -> Self {
        Self {
            edges,
            counts: (0..=edges.len()).map(|_| AtomicU64::new(0)).collect(),
            sum: AtomicU64::new(0),
        }
    }

    pub fn add(&self, took: Duration) {
        let at = self.edges.partition_point(|&e| e < took);
        self.counts[at].fetch_add(1, Relaxed);
        self.sum.fetch_add(took.as_nanos() as u64, Relaxed);
    }

    /// How many took no longer than each of the edges, and how many there
    /// are.
    pub fn up_to(&self) -> (Vec<(Duration, u64)>, u64) {
        let mut all = 0;
        let mut counts = self.counts.iter().map(|c| {
            all += c.load(Relaxed);
            all
        });
        let edges = self.edges.iter().copied().zip(&mut counts).collect();
        counts.for_each(drop);
        (edges, all)
    }

    pub fn sum(&self) -> Duration {
        Duration::from_nanos(self.sum.load(Relaxed))
    }
}

/// Why somebody wasn't let in. (Each is a label: there may only ever be a
/// few, and nothing of who it was.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Banned,
    NotAllowed,
    Full,
    /// Somebody else's, or not fit to be one.
    Name,
    /// They have none here, or it couldn't be confirmed.
    Account,
    /// The server can't confirm any yet.
    NoHub,
    /// They had none, or a wrong one.
    Password,
    Version,
    /// Too many at the door at once.
    Busy,
    /// They took too long, hung up, couldn't prove who they are or aren't a
    /// game at all.
    Failed,
    Other,
}

impl Refusal {
    pub const ALL: [(Self, &str); 11] = [
        (Self::Banned, "banned"),
        (Self::NotAllowed, "not_allowed"),
        (Self::Full, "full"),
        (Self::Name, "name"),
        (Self::Account, "account"),
        (Self::NoHub, "no_hub"),
        (Self::Password, "password"),
        (Self::Version, "version"),
        (Self::Busy, "busy"),
        (Self::Failed, "failed"),
        (Self::Other, "other"),
    ];

    pub fn of(err: &AuthError) -> Self {
        match err {
            AuthError::Version(_) => Self::Version,
            AuthError::BadName => Self::Name,
            AuthError::NeedsAccount
            | AuthError::OtherHub(_)
            | AuthError::BadAccount
            | AuthError::Expired => Self::Account,
            AuthError::NeedsPassword | AuthError::WrongPassword => Self::Password,
            AuthError::NotOurs
            | AuthError::WrongServer
            | AuthError::BadServer
            | AuthError::WrongCertificate
            | AuthError::BadProof => Self::Failed,
        }
    }

    /// Of a greeting that came to nothing.
    pub fn of_failure(err: &anyhow::Error) -> Self {
        err.downcast_ref().map_or(Self::Failed, Self::of)
    }
}

/// Messages one way.
#[derive(Default)]
pub struct Messages {
    pub messages: AtomicU64,
    pub bytes: AtomicU64,
}

impl Messages {
    /// So many `messages` of `bytes` together.
    pub fn count(&self, messages: u64, bytes: usize) {
        self.messages.fetch_add(messages, Relaxed);
        self.bytes.fetch_add(bytes as u64, Relaxed);
    }
}

/// Pings of up to so long.
const PINGS: &[Duration] = &[
    ms(10),
    ms(25),
    ms(50),
    ms(100),
    ms(150),
    ms(250),
    ms(500),
    ms(1000),
];

/// Who came to the door, and what players and the server say to each other.
pub struct Traffic {
    pub received: Messages,
    pub sent: Messages,
    /// Of everybody there, once a second.
    pub ping: Histogram,
    joins: AtomicU64,
    refusals: [AtomicU64; Refusal::ALL.len()],
}

impl Default for Traffic {
    fn default() -> Self {
        Self {
            received: Messages::default(),
            sent: Messages::default(),
            ping: Histogram::new(PINGS),
            joins: AtomicU64::new(0),
            refusals: Default::default(),
        }
    }
}

impl Traffic {
    pub fn joined(&self) {
        self.joins.fetch_add(1, Relaxed);
    }

    pub fn joins(&self) -> u64 {
        self.joins.load(Relaxed)
    }

    pub fn refused(&self, why: Refusal) {
        // (`ALL` is in the order they're declared in: there's a test.)
        self.refusals[why as usize].fetch_add(1, Relaxed);
    }

    pub fn refusals(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        let counts = self.refusals.iter().map(|n| n.load(Relaxed));
        Refusal::ALL.iter().map(|r| r.1).zip(counts)
    }
}

/// Saves of up to so long: a disk that's kept busy takes most of a second.
const SAVES: &[Duration] = &[
    ms(1),
    ms(5),
    ms(10),
    ms(25),
    ms(50),
    ms(100),
    ms(250),
    ms(500),
    ms(1000),
    ms(5000),
];

/// How writing the world to the disk goes (`behind.rs`).
pub struct Saved {
    pub took: Histogram,
    pub failures: AtomicU64,
    /// When all of it last went well (Unix time, milliseconds), or 0.
    last: AtomicU64,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            took: Histogram::new(SAVES),
            failures: AtomicU64::new(0),
            last: AtomicU64::new(0),
        }
    }
}

impl Saved {
    pub fn wrote(&self, took: Duration, well: bool) {
        self.took.add(took);
        if well {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.unwrap_or_default().as_millis() as u64;
            self.last.store(now, Relaxed);
        } else {
            self.failures.fetch_add(1, Relaxed);
        }
    }

    /// When it last went well (Unix time, seconds), if it has yet.
    pub fn last(&self) -> Option<f64> {
        Some(self.last.load(Relaxed))
            .filter(|&t| t > 0)
            .map(|t| t as f64 / 1e3)
    }
}
