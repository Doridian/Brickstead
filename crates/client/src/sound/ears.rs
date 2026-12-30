//! Which way a sound comes from, as two ears tell it: the further one hears
//! it softer, duller and a moment later, and what's behind is duller to both.
//! It's worked out again each frame, as turning one's head is how one finds
//! where something is.

use glam::DVec3;

/// What passes through as it is (Hz).
pub(super) const OPEN: f32 = 18_000.0;
/// What's left of that to the far ear of a sound straight from the side,
/// and to both of one straight behind.
const SHADOW: f32 = 0.12;
const BEHIND: f32 = 0.2;
/// How much softer the far ear hears it, and both what's behind.
const SOFTER: f32 = 0.85;
const SOFTER_BEHIND: f32 = 0.25;
/// How much later (seconds) the far ear hears it: a head's width.
pub(super) const LATER: f32 = 0.000_66;
/// Nearer than this (units) it's hardly on any side.
const CLOSE: f64 = 60.0;

/// The player's: where they are, and which way they face.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ears {
    pub at: DVec3,
    pub yaw: f64,
}

/// How one ear hears a sound: how loud, how much later (seconds), and up to
/// which pitch (Hz).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Heard {
    pub gain: f32,
    pub later: f32,
    pub hz: f32,
}

impl Heard {
    const PLAIN: Self = Self {
        gain: 1.0,
        later: 0.0,
        hz: OPEN,
    };
}

impl Ears {
    /// How the left and the right one hear what's made at `from`, or, if
    /// that's nowhere, in the player's head.
    pub fn hear(&self, from: Option<DVec3>) -> [Heard; 2] {
        let Some(from) = from else {
            return [Heard::PLAIN; 2];
        };
        let off = from - self.at;
        let (sin, cos) = self.yaw.sin_cos();
        let far = off.length().max(CLOSE);
        let right = ((off.x * cos - off.z * sin) / far) as f32;
        let behind = ((off.x * sin + off.z * cos) / far).max(0.0) as f32;
        [-right, right].map(|side| {
            let away = (-side).max(0.0);
            Heard {
                gain: (1.0 - SOFTER * away) * (1.0 - SOFTER_BEHIND * behind),
                later: LATER * away,
                hz: OPEN * SHADOW.powf(away) * BEHIND.powf(behind),
            }
        })
    }
}
