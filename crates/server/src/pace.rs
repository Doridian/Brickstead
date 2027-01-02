//! How the ticks of a world somebody hosts for themselves are going, for
//! their game to show (F3). It runs in the same process, so it's only a
//! value both can get at. (For a dedicated server see [`crate::metrics`].)

use std::sync::Arc;
use std::time::Duration;

use brickstead_common::threads::Mutex;
use web_time::Instant;

use crate::{Server, TICK_HZ};

/// The last second's ticks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pace {
    /// How long they took, all told by how many there were, and the longest.
    pub mean: Duration,
    pub longest: Duration,
    /// Their steps, and how long each took a tick: what takes most first.
    pub steps: Vec<(&'static str, Duration)>,
}

/// Where a server puts it, once it's had a second's worth.
pub type Shown = Arc<Mutex<Option<Pace>>>;

/// Every how many seconds `BRICKSTEAD_TICK_TIMES` has steps told: ten, or as
/// many as it says if that's more than one.
pub(crate) fn told_every() -> u64 {
    let said = std::env::var("BRICKSTEAD_TICK_TIMES").ok();
    let secs = said.and_then(|s| s.parse().ok());
    secs.filter(|s| *s > 1).unwrap_or(10)
}

pub(crate) struct Watch {
    shown: Shown,
    began: Instant,
    ticks: u32,
    all: Duration,
    longest: Duration,
    /// How long each step had taken in all when this second began.
    before: Vec<(&'static str, Duration)>,
}

impl Watch {
    fn new(shown: Shown) -> Self {
        Self {
            shown,
            began: Instant::now(),
            ticks: 0,
            all: Duration::ZERO,
            longest: Duration::ZERO,
            before: Vec::new(),
        }
    }

    /// A tick took `took`, and its steps `sums` in all until now.
    fn add(&mut self, took: Duration, sums: &[(&'static str, Duration)]) {
        self.ticks += 1;
        self.all += took;
        self.longest = self.longest.max(took);
        if self.ticks < TICK_HZ {
            return;
        }
        // (Steps are only ever added at the end.)
        let mut steps: Vec<_> = (sums.iter().enumerate())
            .map(|(i, &(name, sum))| {
                let before = self.before.get(i).map_or(Duration::ZERO, |b| b.1);
                (name, (sum - before) / self.ticks)
            })
            .collect();
        steps.sort_by_key(|s| std::cmp::Reverse(s.1));
        let pace = Pace {
            mean: self.all / self.ticks,
            longest: self.longest,
            steps,
        };
        *self.shown.lock().expect("lock poisoned") = Some(pace);
        self.before = sums.to_vec();
        (self.ticks, self.all, self.longest) = (0, Duration::ZERO, Duration::ZERO);
    }
}

impl Server {
    /// From here on, say in `shown` how ticks are going, every second.
    pub fn show_pace(&mut self, shown: Shown) {
        self.times.add_up();
        self.watch = Some(Watch::new(shown));
    }

    pub(crate) fn tick_begins(&mut self) {
        self.times.start();
        if let Some(watch) = &mut self.watch {
            watch.began = Instant::now();
        }
    }

    pub(crate) fn tick_ends(&mut self) {
        if let Some(watch) = &mut self.watch {
            watch.add(watch.began.elapsed(), self.times.sums());
        }
        if let Some(said) = self.times.end() {
            log::info!("ticks: {said}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_ticks_is_told_with_what_takes_most_first() {
        let ms = Duration::from_millis;
        let shown = Shown::default();
        let mut watch = Watch::new(shown.clone());
        let mut sums = vec![("water", ms(0)), ("animals", ms(0))];
        // The second round's told by itself, not with the first.
        for (water, animals) in [(9, 1), (1, 3)] {
            for tick in 1..=TICK_HZ {
                sums[0].1 += ms(water);
                sums[1].1 += ms(animals);
                let late = if tick == 5 { TICK_HZ as u64 } else { 0 };
                watch.add(ms(water + animals + late), &sums);
            }
            let pace = shown.lock().unwrap().take().expect("told");
            assert_eq!(pace.mean, ms(water + animals + 1));
            assert_eq!(pace.longest, ms(water + animals + TICK_HZ as u64));
            let mut steps = vec![("water", ms(water)), ("animals", ms(animals))];
            steps.sort_by_key(|s| std::cmp::Reverse(s.1));
            assert_eq!(pace.steps, steps);
        }
    }

    #[test]
    fn a_server_says_how_its_ticks_go() {
        let mut server = Server::new(1, None);
        let shown = Shown::default();
        server.show_pace(shown.clone());
        for _ in 0..TICK_HZ {
            assert_eq!(*shown.lock().unwrap(), None);
            server.tick();
        }
        let pace = shown.lock().unwrap().clone().expect("a second's gone by");
        assert!(
            pace.longest >= pace.mean && pace.steps.len() > 5,
            "{pace:?}"
        );
        let steps: Duration = pace.steps.iter().map(|s| s.1).sum();
        assert!(steps <= pace.mean, "{pace:?}");
    }
}
