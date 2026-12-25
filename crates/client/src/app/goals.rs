//! Goals at work here: notes of those reached, the next one in view, and
//! what's pressed on their page (`ui/goals.rs`).

use superbrick_common::goals::GOALS;

use super::App;
use crate::input::bindings::Act;
use crate::sound::Sound;
use crate::ui::UiRect;
use crate::ui::goals::{self, Doing};

/// What's kept of them between frames.
#[derive(Default)]
pub(super) struct Goals {
    pub trees: goals::Trees,
    /// The one asked to be kept in view.
    pub kept: Option<usize>,
    /// Those reached that are still to be told of, the first being shown
    /// for so many seconds.
    notes: Vec<usize>,
    age: f32,
}

impl App {
    /// Whether goals are to be seen at all.
    pub(super) fn shows_goals(&self) -> bool {
        self.menu.options.goals > 0
    }

    pub(super) fn doing(&self) -> Doing<'_> {
        Doing {
            progress: self.session.goals(),
            foes: self.session.rules().foes(),
            kept: self.goals.kept,
        }
    }

    /// What's been reached since the last frame, `dt` seconds ago.
    pub(super) fn hear_goals(&mut self, dt: f32) {
        let reached = self.session.take_reached();
        if !self.shows_goals() || !self.session.survival() {
            self.goals.notes.clear();
            return;
        }
        self.goals.notes.extend(reached);
        if self.goals.notes.is_empty() {
            return;
        }
        if self.goals.age == 0.0 {
            let big = GOALS[self.goals.notes[0]].big;
            self.audio
                .play(if big { Sound::StarBurst } else { Sound::Chime }, 1.0);
        }
        self.goals.age += dt.max(1e-3);
        if self.goals.age > goals::STAYS {
            self.goals.notes.remove(0);
            self.goals.age = 0.0;
        }
    }

    /// The note, and the one kept in view, for a screen of `size`.
    pub(super) fn goals_ui(&self, size: glam::Vec2, bar: &[UiRect]) -> Vec<UiRect> {
        let mut out = Vec::new();
        if !self.shows_goals() || !self.session.survival() || self.is_dead() {
            return out;
        }
        // (By touch there are buttons along the top.)
        let top = match self.touch.on {
            true => crate::input::touch::under_the_top(size),
            false => 12.0,
        };
        // (Under the bar along the top, where they'd lie on each other.)
        let wide = (size.x * 0.5).clamp(180.0, 330.0);
        let edge = bar.iter().map(|r| r.rect[0]).fold(f32::MAX, f32::min);
        let under = bar.iter().map(|r| r.rect[1] + r.rect[3]);
        let under = under.fold(top, f32::max) + if bar.is_empty() { 0.0 } else { 6.0 };
        let noted = self.goals.notes.first().filter(|_| self.goals.age > 0.0);
        let doing = self.doing();
        // (The debug overlay has that corner, and a note may need its room.)
        let room = !self.debug && !(noted.is_some() && size.x < 900.0);
        if let Some(k) = doing.next().filter(|_| self.menu.options.goals > 1 && room) {
            let key = match self.touch.on {
                true => String::new(),
                false => self.keys().name(Act::Goals),
            };
            let at = glam::Vec2::new(12.0, if edge < 12.0 + wide { under } else { top });
            goals::corner(&mut out, at, wide, k, doing.progress, &key);
        }
        if let Some(&k) = noted {
            goals::note(&mut out, size, under, &GOALS[k], self.goals.age);
        }
        out
    }

    /// The button under goal `k` pressed: keep it in view, or no longer.
    pub(super) fn keep_goal(&mut self, k: usize) {
        self.goals.kept = (self.goals.kept != Some(k)).then_some(k);
        self.tick();
    }
}
