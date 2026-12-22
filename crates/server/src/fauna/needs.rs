//! What a group of animals wants most: sleep, a dry place, food, water, a
//! game, or to be somewhere else.
//!
//! Each need grows by itself and is seen to by doing something about it.
//! Sleep and shelter come before all else, from one mark on until another
//! well below it; of the rest it's whichever is greatest, once the last
//! thing's done. So nobody dithers, and as each group has its own
//! `temper`, they don't all do the same thing at the same time.
//!
//! Something new to do takes a `Mood`, a need here that leads to it, and
//! what each animal does in it (`mind.rs`).

use superbrick_common::fauna::Species;

use super::{Mood, Rng, TICK_HZ};

/// How long (seconds) until each is as great as it gets.
struct Pace {
    food: f64,
    water: f64,
    play: f64,
    roam: f64,
}

fn pace(species: Species) -> Pace {
    use Species::*;
    let (food, water, play, roam) = match species {
        Deer => (35.0, 200.0, 170.0, 90.0),
        // (Where there's water, there's fish.)
        Bear => (60.0, 110.0, 130.0, 80.0),
        Wolf => (90.0, 220.0, 130.0, 55.0),
        Coyote => (75.0, 240.0, 110.0, 55.0),
        // (To wash what they've found.)
        Raccoon => (50.0, 75.0, 110.0, 80.0),
        Cat => (70.0, 240.0, 80.0, 70.0),
        // Not often, but then they mean it.
        Lion => (150.0, 260.0, 180.0, 140.0),
        Cougar | SnowLeopard | Cheetah | Tiger | Panther => (100.0, 200.0, 160.0, 60.0),
        Rabbit => (30.0, 400.0, 120.0, 130.0),
        Hedgehog | Skunk => (40.0, 220.0, 150.0, 60.0),
        _ => (60.0, 240.0, 95.0, 70.0),
    };
    Pace {
        food,
        water,
        play,
        roam,
    }
}

/// How much of each need there is, 0 to 1.
#[derive(Clone, Copy, Debug)]
pub struct Needs {
    pub tired: f64,
    pub soaked: f64,
    pub hungry: f64,
    pub thirsty: f64,
    pub lively: f64,
    pub restless: f64,
    /// Its own, 0 to 1: how quick it is to go in and slow to come out.
    temper: f64,
    /// When they last grew (a tick).
    at: u64,
}

impl Needs {
    /// A group's to begin with: `asleep` if it's their time to be.
    pub fn new(rng: &mut Rng, tick: u64, asleep: bool) -> Self {
        let mut some = || 0.7 * rng.unit();
        Self {
            tired: if asleep { 0.5 + some() } else { 0.0 },
            soaked: 0.0,
            hungry: some(),
            thirsty: some(),
            lively: some(),
            restless: some(),
            temper: rng.unit(),
            at: tick,
        }
    }

    /// Time goes on while they do as `mood` has it, at `night` or not, in
    /// the `wet` or not.
    pub fn grow(&mut self, species: Species, mood: Mood, night: bool, wet: bool, tick: u64) {
        let secs = (tick - self.at.min(tick)) as f64 / TICK_HZ as f64;
        self.at = tick;
        let (p, own) = (pace(species), self.temper);
        // Up in so many seconds while it's `on`, else down in as many.
        let go = |v: &mut f64, on: bool, up: f64, down: f64| {
            let by = if on { secs / up } else { -secs / down };
            *v = (*v + by).clamp(0.0, 1.0);
        };
        if species.nocturnal() == night {
            // Up already, some sooner than others.
            go(&mut self.tired, false, 1.0, 10.0 + 60.0 * own);
        } else if night {
            // All night long.
            go(&mut self.tired, true, 8.0 + 60.0 * own, 1.0);
        } else {
            // Naps by day, and up and about between them.
            // (Lions hardly bother with the second.)
            let lazy = if species == Species::Lion { 2.5 } else { 1.0 };
            let (up, down) = (50.0 + 70.0 * own, lazy * (70.0 + 80.0 * own));
            go(&mut self.tired, mood != Mood::Sleep, up, down);
        }
        go(&mut self.soaked, wet, 4.0 + 12.0 * own, 8.0 + 20.0 * own);
        let feeds = matches!(mood, Mood::Feed | Mood::Hunt);
        go(&mut self.hungry, !feeds, p.food, 0.8 * p.food);
        go(&mut self.thirsty, mood != Mood::Drink, p.water, 15.0);
        go(&mut self.lively, mood != Mood::Play, p.play, 20.0);
        go(&mut self.restless, mood != Mood::Travel, p.roam, 15.0);
    }

    /// What can't wait: a dry place, then sleep. None once they've had
    /// enough of it.
    pub fn pressing(&self, mood: Mood) -> Option<Mood> {
        // (From the first mark on, till it's under the second.)
        let held = |v: f64, what: Mood, from: f64, to: f64| {
            (v > if mood == what { to } else { from }).then_some(what)
        };
        held(self.soaked, Mood::Shelter, 0.6, 0.2).or(held(self.tired, Mood::Sleep, 0.95, 0.1))
    }

    /// What they'd do next, having done as `mood` has it, if nothing's
    /// pressing. Whether there's anyone who'd `play` is up to them.
    pub fn next(&self, mood: Mood, play: bool) -> Mood {
        let all = [
            (Mood::Feed, self.hungry),
            (Mood::Drink, self.thirsty),
            (Mood::Play, if play { self.lively } else { 0.0 }),
            (Mood::Travel, self.restless),
            (Mood::Rest, 0.55),
        ];
        // Not the same again, unless they badly want it.
        let want = |m: &(Mood, f64)| m.1 - if m.0 == mood { 0.4 } else { 0.0 };
        let most = all.iter().max_by(|a, b| want(a).total_cmp(&want(b)));
        most.expect("some").0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A group that does whatever it wants most, a second at a time.
    fn live(species: Species, secs: u64, night: bool, wet: impl Fn(u64) -> bool) -> Vec<Mood> {
        let mut rng = Rng::new(species as u64);
        let mut n = Needs::new(&mut rng, 0, species.nocturnal() != night);
        let (mut mood, mut until) = (Mood::Rest, 0);
        (1..=secs)
            .map(|s| {
                n.grow(species, mood, night, wet(s), s * TICK_HZ as u64);
                let pressing = n.pressing(mood);
                let done = matches!(mood, Mood::Sleep | Mood::Shelter) && pressing != Some(mood);
                if let Some(m) = pressing {
                    mood = m;
                } else if done || s >= until {
                    (mood, until) = (n.next(mood, true), s + 12);
                }
                mood
            })
            .collect()
    }

    #[test]
    fn a_day_has_some_of_everything_and_no_dithering() {
        for species in [Species::Deer, Species::Wolf, Species::Fox, Species::Bear] {
            let day = live(species, 1200, species.nocturnal(), |_| false);
            for m in [Mood::Feed, Mood::Drink, Mood::Play, Mood::Travel] {
                assert!(day.contains(&m), "{species:?} never does {m:?}");
            }
            assert!(!day.contains(&Mood::Sleep), "{species:?} at its best");
            let changes = day.windows(2).filter(|w| w[0] != w[1]).count();
            assert!(changes < 1200 / 12, "{species:?}: {changes}");
        }
    }

    #[test]
    fn day_animals_sleep_all_night_and_night_ones_nap_by_day() {
        let share = |all: &[Mood]| {
            all.iter().filter(|&&m| m == Mood::Sleep).count() as f64 / all.len() as f64
        };
        let deer = live(Species::Deer, 600, true, |_| false);
        assert!(deer[80..].iter().all(|&m| m == Mood::Sleep));
        let fox = share(&live(Species::Fox, 2400, false, |_| false));
        assert!((0.3..0.8).contains(&fox), "{fox}");
    }

    /// Showers that come and go every few seconds don't have them running
    /// in and out.
    #[test]
    fn they_shelter_once_a_shower() {
        let all = live(Species::Deer, 300, false, |s| (60..160).contains(&s));
        let goes_in = |all: &[Mood]| {
            let ins = |w: &&[Mood]| w[0] != Mood::Shelter && w[1] == Mood::Shelter;
            all.windows(2).filter(ins).count()
        };
        assert_eq!(goes_in(&all), 1);
        assert!(all[160 + 30..].iter().all(|&m| m != Mood::Shelter));
        let fickle = live(Species::Deer, 300, false, |s| s % 6 < 4);
        assert!(goes_in(&fickle) <= 1);
    }
}
