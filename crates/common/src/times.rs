//! Dev aid: how long each step of something done over and over takes, a
//! frame or a server's tick.

#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};
#[cfg(target_arch = "wasm32")]
use web_time::{Duration, Instant};

pub struct Steps {
    /// Off, it costs next to nothing.
    on: bool,
    /// How often it's told how they went.
    every: Duration,
    /// When this round started, and its last step ended.
    start: Instant,
    last: Instant,
    /// Each step, by name: how long in all, and the longest.
    steps: Vec<(&'static str, Duration, Duration)>,
    /// How long each whole round took.
    whole: Vec<Duration>,
    told: Instant,
    /// How long each step has taken since the start, if anybody asks
    /// ([`Self::add_up`]).
    sums: Option<Vec<(&'static str, Duration)>>,
}

impl Steps {
    pub fn new(on: bool, every: Duration) -> Self {
        let now = Instant::now();
        Self {
            on,
            every,
            start: now,
            last: now,
            steps: Vec::new(),
            whole: Vec::new(),
            told: now,
            sums: None,
        }
    }

    /// From here on, add up how long each step takes, too.
    pub fn add_up(&mut self) {
        self.sums.get_or_insert_default();
    }

    /// How long each step has taken in all since [`Self::add_up`].
    pub fn sums(&self) -> &[(&'static str, Duration)] {
        self.sums.as_deref().unwrap_or_default()
    }

    pub fn start(&mut self) {
        if self.on || self.sums.is_some() {
            self.start = Instant::now();
            self.last = self.start;
        }
    }

    /// The step called `name` is done.
    pub fn done(&mut self, name: &'static str) {
        if !self.on && self.sums.is_none() {
            return;
        }
        let now = Instant::now();
        let took = now - self.last;
        self.last = now;
        if let Some(sums) = &mut self.sums {
            match sums.iter_mut().find(|s| s.0 == name) {
                Some((_, all)) => *all += took,
                None => sums.push((name, took)),
            }
        }
        if !self.on {
            return;
        }
        match self.steps.iter_mut().find(|s| s.0 == name) {
            Some((_, all, most)) => {
                *all += took;
                *most = took.max(*most);
            }
            None => self.steps.push((name, took, took)),
        }
    }

    /// The round's done. Every so often, how they went.
    pub fn end(&mut self) -> Option<String> {
        if !self.on {
            return None;
        }
        self.whole.push(self.start.elapsed());
        if self.told.elapsed() < self.every {
            return None;
        }
        self.told = Instant::now();
        Some(self.sum_up())
    }

    /// How the rounds since the last time went.
    pub fn sum_up(&mut self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        self.whole.sort();
        let n = self.whole.len();
        let at = |part: f64| ms(self.whole[(part * (n - 1) as f64) as usize]);
        let steps: Vec<String> = (self.steps.iter())
            .map(|(name, all, most)| format!("{name} {:.3}/{:.2}", ms(*all / n as u32), ms(*most)))
            .collect();
        let said = format!(
            "{n}, ms: median {:.2}, 95% {:.2}, longest {:.2}; mean/longest: {}",
            at(0.5),
            at(0.95),
            at(1.0),
            steps.join(", ")
        );
        self.steps.clear();
        self.whole.clear();
        said
    }
}
