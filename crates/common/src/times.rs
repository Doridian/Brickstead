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
    /// Each step, by name, and how long it took in each round it was in.
    steps: Vec<(&'static str, Vec<Duration>)>,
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
            Some((_, all)) => all.push(took),
            None => self.steps.push((name, vec![took])),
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
        // (Rounds a step wasn't in took none of it. One that's done twice in a
        // round counts as two.)
        let at = |of: &[Duration], part: f64| {
            let back = ((1.0 - part) * (n - 1) as f64).ceil() as usize;
            (of.len().checked_sub(back + 1)).map_or(0.0, |i| ms(of[i]))
        };
        let mut steps = Vec::new();
        for (name, all) in &mut self.steps {
            all.sort();
            let mean = ms(all.iter().sum()) / n as f64;
            let (most, worst) = (at(all, 0.99), at(all, 1.0));
            steps.push(format!("{name} {mean:.3}/{most:.2}/{worst:.2}"));
        }
        let whole = |part| at(&self.whole, part);
        let said = format!(
            "{n}, ms: median {:.2}, 95% {:.2}, 99% {:.2}, longest {:.2}; mean/99%/longest: {}",
            whole(0.5),
            whole(0.95),
            whole(0.99),
            whole(1.0),
            steps.join(", ")
        );
        self.steps.clear();
        self.whole.clear();
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_thats_seldom_done_is_told_over_all_rounds() {
        let ms = Duration::from_millis;
        let mut steps = Steps::new(true, Duration::MAX);
        steps.whole = (1..=200).map(ms).collect();
        steps.steps = vec![("often", steps.whole.clone()), ("once", vec![ms(50)])];
        let said = steps.sum_up();
        assert!(said.contains("99% 198.00, longest 200.00"), "{said}");
        assert!(said.contains("often 100.500/198.00/200.00"), "{said}");
        assert!(said.contains("once 0.250/0.00/50.00"), "{said}");
    }
}
