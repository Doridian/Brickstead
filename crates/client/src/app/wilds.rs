//! What's said and shown of how dangerous it is where one is
//! (docs/progression.md §1), where the rules have it harder further out.

use super::App;
use brickstead_common::lattice::SectionPos;
use brickstead_common::layer::Layer;
use brickstead_worldgen::danger;

/// It's looked at so often (seconds), told of once it's been so for a while,
/// and not again for longer: borders wander, and so do people.
const LOOKS: f32 = 0.5;
const SETTLES: f32 = 4.0;
const QUIET: f32 = 20.0;

#[derive(Default)]
pub(super) struct Wilds {
    /// How dangerous it is right here, if the rules have it so.
    pub here: Option<u8>,
    /// What the country round about was last said to be.
    told: Option<u8>,
    /// Till it's looked at again, how long it's been another, and till
    /// anything's said again.
    next: f32,
    since: f32,
    quiet: f32,
}

impl Wilds {
    /// `dt` seconds on, in country of `level`: whether that's to be said,
    /// and what it was before.
    fn crosses(&mut self, level: u8, dt: f32) -> Option<u8> {
        self.quiet = (self.quiet - dt).max(0.0);
        // (Where one starts isn't come into.)
        let told = *self.told.get_or_insert(level);
        if told == level {
            self.since = 0.0;
            return None;
        }
        self.since += dt;
        if self.since < SETTLES || self.quiet > 0.0 {
            return None;
        }
        (self.told, self.since, self.quiet) = (Some(level), 0.0, QUIET);
        Some(told)
    }
}

/// What's said in country of `level`, come from `before`.
fn said(level: u8, before: u8, on_land: bool) -> String {
    if level == 0 {
        return "Calm country: nothing out here means you harm.".into();
    }
    let what = match level {
        _ if level < before => "it's calmer here.",
        _ if !on_land => "watch yourself.",
        1 => "there are things about here at night.",
        2 => "more of them at night, and some are hardened.",
        3 => "wild country. In the woods they're about by day, too.",
        4 => "few are plain out here, and hills have been seen walking.",
        _ => "dread country. What's found here is worth it.",
    };
    format!("Danger {level} of {}: {what}", danger::MOST)
}

impl App {
    /// `dt` seconds on: how dangerous it is here, and a word if that's
    /// changed.
    pub(super) fn step_wilds(&mut self, dt: f32) {
        let on = self.session.is_playing() && self.session.rules().wilds();
        let Some(seed) = self.session.seed().filter(|_| on) else {
            self.wilds = Wilds::default();
            return;
        };
        self.wilds.next -= dt;
        if self.wilds.next > 0.0 {
            return;
        }
        self.wilds.next = LOOKS;
        let at = self.camera.pos;
        self.wilds.here = Some(danger::danger(seed, at));
        let level = danger::country(seed, at);
        if let Some(before) = self.wilds.crosses(level, LOOKS) {
            let y = SectionPos::containing(at.floor().as_i64vec3()).0.y;
            let on_land = matches!(Layer::of(y), Layer::Ground | Layer::Air);
            self.chat.push(said(level, before, on_land));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_border_is_told_of_once_however_one_dithers_on_it() {
        let mut w = Wilds::default();
        assert_eq!(w.crosses(1, LOOKS), None, "nor where one starts");
        // To and fro over it, a few steps at a time.
        for k in 0..100 {
            assert_eq!(w.crosses(1 + (k / 3 % 2), LOOKS), None);
        }
        let told: Vec<u8> = (0..60).filter_map(|_| w.crosses(2, LOOKS)).collect();
        assert_eq!(told, [1]);
        // Back at once: it's said, but not right away.
        let mut waits = 0;
        while w.crosses(1, LOOKS).is_none() {
            waits += 1;
            assert!(waits < 100);
        }
    }

    #[test]
    fn what_is_said_says_which_way_it_went() {
        assert!(said(2, 1, true).starts_with("Danger 2 of 5"));
        assert!(said(2, 3, true).contains("calmer"));
        assert!(said(0, 1, true).starts_with("Calm"));
        for level in 0..=danger::MOST {
            // (One line, even on a phone lying down.)
            assert!(said(level, 0, true).len() < 75);
        }
    }
}
