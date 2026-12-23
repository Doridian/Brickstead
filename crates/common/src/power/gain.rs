//! How far amplifiers and attenuators turn a signal up or down.

use super::*;

/// How an attenuator or amplifier changes a signal: by a fixed amount,
/// or by a share of it, in steps of 5% up to 100%. Kept in its brick's
/// state: the step in its low byte (0 as built: 50%), and bit 8 for a
/// fixed amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Gain {
    pub fixed: bool,
    pub step: u8,
}

/// Steps of a [`Gain`]'s amount.
pub const GAIN_STEPS: u8 = 20;
const GAIN_DEFAULT: u8 = 10;

impl Default for Gain {
    fn default() -> Self {
        Gain {
            fixed: false,
            step: GAIN_DEFAULT,
        }
    }
}

impl Gain {
    pub fn from_state(state: u32) -> Option<Gain> {
        if state >> 9 != 0 {
            return None;
        }
        let step = match (state & 0xff) as u8 {
            0 => GAIN_DEFAULT,
            s if s <= GAIN_STEPS => s,
            _ => return None,
        };
        Some(Gain {
            fixed: state & 0x100 != 0,
            step,
        })
    }

    pub fn state(self) -> u32 {
        let step = if self.step == GAIN_DEFAULT {
            0
        } else {
            self.step as u32
        };
        step | (self.fixed as u32) << 8
    }

    /// How much, 0.05 to 1: a level, or a share.
    pub fn amount(self) -> f32 {
        self.step as f32 * LEVEL_STEP
    }

    /// `v` made weaker, towards 0 but never past it.
    pub fn down(self, v: f32) -> f32 {
        if self.fixed {
            v.signum() * (v.abs() - self.amount()).max(0.0)
        } else {
            v * (1.0 - self.amount())
        }
    }

    /// `v` made stronger, the way it already is (nothing stays nothing),
    /// at most to ±1.
    pub fn up(self, v: f32) -> f32 {
        if v == 0.0 {
            0.0
        } else if self.fixed {
            v.signum() * (v.abs() + self.amount()).min(1.0)
        } else {
            (v * (1.0 + self.amount())).clamp(-1.0, 1.0)
        }
    }
}
