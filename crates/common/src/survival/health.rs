//! How well a player is, in half hearts, and what hurts how much.

use crate::fauna::Species;

/// All one has: ten hearts.
pub const MOST: u8 = 20;
/// Seconds without harm until it mends, and per half heart then.
const REST: f32 = 8.0;
const MENDS: f32 = 1.0;
/// Falling this fast (units a second) does nothing yet: some 4 m, as
/// gravity is for players. Then half a heart for each so much more.
const SOFT_FALL: f64 = 950.0;
const PER_HALF: f64 = 75.0;
/// Seconds one can go without air, and between harm from that.
pub const BREATH: f32 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Harm {
    Fall,
    Drowning,
    /// Lava, magma and fire.
    Heat,
    /// Hit by something heavy, or hitting something in a vehicle.
    Crash,
    Animal,
    Storm,
    Player,
    /// One of those that mean it (`Species::hostile`).
    Foe(Species),
    /// A rock out of a volcano.
    Eruption,
}

impl Harm {
    /// What's told everyone of somebody who died of it.
    pub fn told(self, name: &str) -> String {
        let how = match self {
            Harm::Foe(by) => return format!("{name} {} a {}", got(by), by.called(0, false)),
            Harm::Fall => "fell too far",
            Harm::Drowning => "ran out of air",
            Harm::Heat => "got too hot",
            Harm::Crash => "crashed",
            Harm::Animal => "got too close to the wildlife",
            Harm::Storm => "was taken by the storm",
            Harm::Eruption => "stood too near a volcano",
            Harm::Player => "lost a fight",
        };
        format!("{name} {how}")
    }
}

/// What a foe does to people, in a word or two.
pub fn got(by: Species) -> &'static str {
    match by {
        Species::Cinder => "was burnt by",
        Species::Wrecker => "was flattened by",
        Species::Witch => "was spirited away by",
        Species::Bramble => "was rolled over by",
        Species::Scarecrow => "was raked up by",
        Species::Snowman => "was snowed under by",
        Species::Colossus => "was stepped on by",
        Species::Grin => "was smiled at by",
        Species::Wireman => "was heard by",
        Species::Papercut => "was cut by",
        Species::BathDuck => "was ducked by",
        Species::Snatchbox => "was robbed by",
        _ => "was torn up by",
    }
}

/// Half hearts lost by landing at `speed` (units a second, down).
pub fn fall(speed: f64) -> u8 {
    ((speed - SOFT_FALL) / PER_HALF).clamp(0.0, MOST as f64) as u8
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    pub halves: u8,
    /// Seconds since anything hurt, and mending towards the next half.
    unhurt: f32,
    mending: f32,
}

impl Default for Health {
    fn default() -> Self {
        Self::of(MOST)
    }
}

impl Health {
    pub fn of(halves: u8) -> Self {
        Self {
            halves: halves.min(MOST),
            unhurt: 0.0,
            mending: 0.0,
        }
    }

    pub fn alive(&self) -> bool {
        self.halves > 0
    }

    /// Lose `halves`. True if that was the end.
    pub fn hurt(&mut self, halves: u8) -> bool {
        if halves == 0 || !self.alive() {
            return false;
        }
        self.halves = self.halves.saturating_sub(halves);
        (self.unhurt, self.mending) = (0.0, 0.0);
        !self.alive()
    }

    /// Whether there's anything to mend.
    pub fn is_hurt(&self) -> bool {
        self.alive() && self.halves < MOST
    }

    /// Mend `halves` at once.
    pub fn mend(&mut self, halves: u8) {
        if self.alive() {
            self.halves = self.halves.saturating_add(halves).min(MOST);
        }
    }

    /// `dt` seconds go by. True if it's better.
    pub fn rest(&mut self, dt: f32) -> bool {
        if !self.alive() || self.halves >= MOST {
            return false;
        }
        self.unhurt += dt;
        if self.unhurt < REST {
            return false;
        }
        self.mending += dt;
        if self.mending < MENDS {
            return false;
        }
        self.mending -= MENDS;
        self.halves += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speed from falling so many metres, as players do (11 m/s²).
    fn after(metres: f64) -> f64 {
        (2.0 * 1100.0 * metres * 100.0).sqrt()
    }

    #[test]
    fn short_falls_do_nothing_and_long_ones_kill() {
        assert_eq!(fall(after(1.0)), 0);
        assert_eq!(fall(after(4.0)), 0);
        assert!((1..=6).contains(&fall(after(7.0))));
        assert!(fall(after(12.0)) < MOST);
        assert_eq!(fall(after(40.0)), MOST);
    }

    #[test]
    fn one_mends_only_after_a_while_unhurt() {
        let mut h = Health::default();
        assert!(!h.hurt(3) && h.halves == 17);
        let run = |h: &mut Health, secs: usize| (0..secs * 10).filter(|_| h.rest(0.1)).count();
        assert_eq!(run(&mut h, 7), 0);
        assert!(!h.hurt(1));
        assert_eq!(run(&mut h, 7), 0, "it starts over");
        run(&mut h, 60);
        assert_eq!(h.halves, MOST);
    }

    #[test]
    fn the_dead_stay_so() {
        let mut h = Health::of(2);
        assert!(h.hurt(5));
        assert!(!h.hurt(5) && !h.rest(1000.0) && !h.alive());
    }
}
