//! The menus' Keys: which keys do what, and asking for another, instead of
//! those an action has or besides them. A key
//! something else has is only taken when it's pressed again, and whatever
//! loses one so is asked about next. Escape stops the asking.

use winit::event::MouseButton;
use winit::keyboard::{Key, KeyCode, NamedKey};

use super::{Hit, Menu, Screen};
use crate::input::bindings::{self, Act, Bind, Bindings, MOST, On};
use crate::ui::chat::Mods;

/// A key being asked for.
#[derive(Default)]
pub(super) struct Asking {
    /// What it's for, by where it is in the list.
    pub(super) of: Option<usize>,
    /// What was pressed that others have: once more, and it's taken.
    pub(super) taken: Option<Bind>,
    /// It's to be one more, or one the less if the action has it.
    pub(super) more: bool,
    /// Shift or Control is down: let go with nothing pressed between, it's
    /// the key itself.
    modifier: Option<On>,
    /// Those that lost theirs just now, to be asked about after.
    lost: Vec<Act>,
    /// Whether the one asked about lost its key just now.
    pub(super) is_lost: bool,
    /// The last key pressed is none of ours.
    pub(super) unknown: bool,
    /// The list has to be moved to show the one picked.
    pub(super) reveal: bool,
}

/// The `k`th action listed.
pub(super) fn act(k: usize) -> Option<Act> {
    bindings::all().nth(k).map(|a| a.1)
}

fn place(act: Act) -> Option<usize> {
    bindings::all().position(|a| a.1 == act)
}

impl Menu {
    /// Whether the next key pressed is an action's new one.
    pub fn is_asking(&self) -> bool {
        self.asking.of.is_some()
    }

    /// Ask for the `k`th action's key.
    pub(super) fn ask_key(&mut self, k: usize) {
        self.field = k;
        self.asking = Asking {
            of: Some(k),
            reveal: true,
            ..Default::default()
        };
    }

    /// The same for one besides those it has.
    pub(super) fn ask_more(&mut self, k: usize) {
        self.ask_key(k);
        self.asking.more = true;
    }

    /// Leave it at that: which was asked about, if one was.
    pub(super) fn stop_asking(&mut self) -> Option<usize> {
        std::mem::take(&mut self.asking).of
    }

    /// A key's pressed or let go while one's asked for (none of those that
    /// have a name, if there's no `code`). True if it's been given.
    pub fn take_key(&mut self, code: Option<KeyCode>, pressed: bool, held: Mods) -> bool {
        if code == Some(KeyCode::Escape) {
            if pressed {
                self.stop_asking();
            }
            return false;
        }
        let on = code.map(On::from);
        if let Some(on) = on.filter(|on| on.is_modifier()) {
            if pressed {
                self.asking.modifier = Some(on);
                return false;
            }
            return self.asking.modifier.take() == Some(on) && self.give(Bind::new(on));
        }
        if !pressed {
            return false;
        }
        self.asking.modifier = None;
        match on.filter(|on| !on.saved().is_empty()) {
            Some(on) => self.give(self.bind(on, held)),
            None => {
                self.asking.unknown = true;
                false
            }
        }
    }

    /// The same for a mouse button. False if it's no answer: a left click
    /// is one only on the action's own row.
    pub fn take_button(&mut self, button: MouseButton, held: Mods) -> bool {
        let Some(k) = self.asking.of else {
            return false;
        };
        let on_it = self.cursor.is_some_and(|c| {
            let hit = self.hits.iter().find(|(r, _)| r.contains(c));
            hit.is_some_and(|h| h.1 == Hit::Key(k))
        });
        (on_it || button != MouseButton::Left) && {
            self.asking.modifier = None;
            self.give(self.bind(button.into(), held));
            true
        }
    }

    /// `on`, with what's held where that's any use.
    fn bind(&self, on: On, held: Mods) -> Bind {
        let moves = self.asking.of.and_then(act).is_some_and(Act::moves);
        Bind {
            control: held.control && !moves,
            shift: held.shift && !moves,
            ..Bind::new(on)
        }
    }

    /// Have `bind` be the key asked for, if nothing else has it or that's
    /// been said already. True if it is then.
    fn give(&mut self, bind: Bind) -> bool {
        let Some(act) = self.asking.of.and_then(act) else {
            return false;
        };
        self.asking.unknown = false;
        let keys = &mut self.options.keys;
        let others = keys.clashes(act, bind);
        if !others.is_empty() && self.asking.taken != Some(bind) {
            self.asking.taken = Some(bind);
            return false;
        }
        keys.free(act, bind);
        let mut mine = keys.of(act).to_vec();
        if !self.asking.more {
            mine = vec![bind];
        } else if mine.contains(&bind) {
            mine.retain(|&b| b != bind);
        } else {
            // (Full, the last makes way.)
            mine.truncate(MOST - 1);
            mine.push(bind);
        }
        keys.set(act, &mine);
        let others: Vec<Act> = (others.into_iter())
            .filter(|&other| keys.of(other).is_empty())
            .collect();
        self.options.save();
        let mut lost = std::mem::take(&mut self.asking.lost);
        lost.extend(others);
        self.stop_asking();
        if !lost.is_empty() {
            let next = lost.remove(0);
            if let Some(k) = place(next) {
                self.ask_key(k);
                (self.asking.lost, self.asking.is_lost) = (lost, true);
            }
        }
        true
    }

    /// The action picked gets the keys it had at first. One that something
    /// else has is asked about.
    pub(super) fn reset_key(&mut self) {
        if let Some(act) = act(self.field)
            && !self.options.keys.is_first(act)
        {
            let keys = &mut self.options.keys;
            let (free, taken): (Vec<Bind>, Vec<Bind>) =
                (Bindings::first(act).iter()).partition(|&&b| keys.clashes(act, b).is_empty());
            if !free.is_empty() {
                keys.set(act, &free);
                self.options.save();
            }
            if let Some(&bind) = taken.first() {
                self.ask_key(self.field);
                self.asking.more = !free.is_empty();
                self.give(bind);
            }
        }
    }

    /// Go through the list with `key`. True if that's what it does here.
    pub(super) fn keys_page_key(&mut self, key: &Key) -> bool {
        if !matches!(self.screen, Some(Screen::Keys(_))) {
            return false;
        }
        let n = bindings::all().count();
        match key {
            Key::Named(NamedKey::ArrowUp) => self.field = (self.field + n - 1) % n,
            Key::Named(NamedKey::ArrowDown | NamedKey::Tab) => self.field = (self.field + 1) % n,
            Key::Named(NamedKey::Enter) => self.ask_key(self.field),
            _ => return false,
        }
        self.asking.reveal = true;
        true
    }

    /// Dev aid: as it is when a key's pressed that something else has.
    pub fn ask_for_taken(&mut self) {
        self.ask_key(1);
        self.give(Bindings::first(Act::Use)[0]);
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;

    const NOTHING: Mods = Mods {
        control: false,
        shift: false,
    };
    const CONTROL: Mods = Mods {
        control: true,
        shift: false,
    };

    fn menu() -> Menu {
        let mut m = Menu::new();
        m.show(Screen::Keys(Box::new(Screen::Main)));
        m
    }

    fn ask(m: &mut Menu, act: Act) {
        m.ask_key(place(act).unwrap());
        m.draw(Vec2::new(1280.0, 720.0), false);
    }

    fn press(m: &mut Menu, code: KeyCode) -> bool {
        m.take_key(Some(code), true, NOTHING)
    }

    fn name(m: &Menu, act: Act) -> String {
        m.options.keys.name(act)
    }

    #[test]
    fn the_next_key_pressed_is_the_new_one_and_is_kept() {
        let mut m = menu();
        ask(&mut m, Act::Use);
        assert!(m.is_asking() && press(&mut m, KeyCode::Comma));
        assert!(!m.is_asking());
        assert_eq!(name(&m, Act::Use), ",");
        assert_eq!(super::super::Options::load().keys, m.options.keys);
        // With Control, where that's any use.
        ask(&mut m, Act::Undo);
        assert!(!m.take_key(Some(KeyCode::ControlLeft), true, NOTHING));
        assert!(m.take_key(Some(KeyCode::KeyZ), true, CONTROL));
        assert!(!m.take_key(Some(KeyCode::ControlLeft), false, NOTHING));
        assert_eq!(name(&m, Act::Undo), "Control Z");
        ask(&mut m, Act::Forward);
        assert!(m.take_key(Some(KeyCode::F7), true, CONTROL));
        assert_eq!(name(&m, Act::Forward), "F7");
        // Back to what it was, by the button for it.
        m.reset_key();
        assert_eq!(name(&m, Act::Forward), "W");
    }

    #[test]
    fn an_action_can_have_more_keys_and_lose_one_again() {
        let mut m = menu();
        let k = place(Act::Forward).unwrap();
        let more = |m: &mut Menu, code| {
            m.ask_more(k);
            press(m, code)
        };
        assert!(more(&mut m, KeyCode::F7));
        let keys = |m: &Menu, act| -> Vec<String> {
            (m.options.keys.of(act).iter().map(|b| b.shown())).collect()
        };
        assert_eq!(keys(&m, Act::Forward), ["W", "F7"]);
        // The one it has is taken from it.
        assert!(more(&mut m, KeyCode::KeyW));
        assert_eq!(keys(&m, Act::Forward), ["F7"]);
        // One of two that chat has: it isn't asked about, as it has another.
        assert!(!more(&mut m, KeyCode::Enter) && press(&mut m, KeyCode::Enter));
        assert!(!m.is_asking());
        assert_eq!(keys(&m, Act::Chat), ["T"]);
        assert_eq!(keys(&m, Act::Forward), ["F7", "Enter"]);
        // Never more than there's room for.
        for code in [KeyCode::F8, KeyCode::F9, KeyCode::F10] {
            assert!(more(&mut m, code));
        }
        assert_eq!(keys(&m, Act::Forward), ["F7", "Enter", "F8", "F10"]);
        // Chat's back to both once Enter's given up.
        m.field = place(Act::Chat).unwrap();
        m.reset_key();
        assert!(m.is_asking() && press(&mut m, KeyCode::Enter));
        assert_eq!(keys(&m, Act::Chat), ["T", "Enter"]);
        // Picked anew, the next key's the only one.
        ask(&mut m, Act::Forward);
        assert!(press(&mut m, KeyCode::KeyW));
        assert_eq!(keys(&m, Act::Forward), ["W"]);
    }

    #[test]
    fn escape_leaves_the_key_as_it_was() {
        let mut m = menu();
        ask(&mut m, Act::Use);
        assert!(!press(&mut m, KeyCode::Escape));
        assert!(!m.is_asking());
        assert_eq!(name(&m, Act::Use), "E");
        assert!(matches!(m.screen(), Some(Screen::Keys(_))));
    }

    #[test]
    fn a_key_in_use_is_taken_only_when_pressed_again_and_its_loser_asked_about() {
        let mut m = menu();
        ask(&mut m, Act::Use);
        assert!(!press(&mut m, KeyCode::KeyG));
        assert_eq!(
            (name(&m, Act::Use), name(&m, Act::Settle)),
            ("E".into(), "G".into())
        );
        // Another in between, and it has to be said anew.
        assert!(!press(&mut m, KeyCode::KeyT));
        assert!(!press(&mut m, KeyCode::KeyG));
        assert!(press(&mut m, KeyCode::KeyG));
        assert_eq!(m.asking.of, place(Act::Settle));
        assert!(m.asking.is_lost);
        // Which makes swapping two easy.
        assert!(press(&mut m, KeyCode::KeyE));
        assert!(!m.is_asking());
        assert_eq!(
            (name(&m, Act::Use), name(&m, Act::Settle)),
            ("G".into(), "E".into())
        );
        assert_eq!(m.options.keys.without().count(), 0);
        // One that loses two asks about both.
        ask(&mut m, Act::Forward);
        press(&mut m, KeyCode::KeyC);
        assert!(press(&mut m, KeyCode::KeyC));
        assert_eq!(m.asking.of, place(Act::NextColour));
        assert!(press(&mut m, KeyCode::KeyW));
        assert_eq!(m.asking.of, place(Act::Copy));
        // Left without, it's seen in the list.
        press(&mut m, KeyCode::Escape);
        assert_eq!(m.options.keys.without().collect::<Vec<_>>(), [Act::Copy]);
    }

    #[test]
    fn shift_and_control_are_keys_too_once_let_go() {
        let mut m = menu();
        ask(&mut m, Act::Sprint);
        // (Either Shift is the same one.)
        assert!(!press(&mut m, KeyCode::ShiftRight));
        assert!(
            !m.take_key(Some(KeyCode::ShiftRight), false, NOTHING),
            "it's in use"
        );
        assert!(!press(&mut m, KeyCode::ShiftLeft));
        assert!(m.take_key(Some(KeyCode::ShiftLeft), false, NOTHING));
        assert_eq!(m.asking.of, place(Act::Down));
        press(&mut m, KeyCode::ControlLeft);
        assert!(m.take_key(Some(KeyCode::ControlLeft), false, NOTHING));
        assert_eq!(
            (name(&m, Act::Sprint), name(&m, Act::Down)),
            ("Shift".into(), "Control".into())
        );
    }

    #[test]
    fn mouse_buttons_answer_too_but_a_click_elsewhere_stops_the_asking() {
        let mut m = menu();
        ask(&mut m, Act::Flashlight);
        assert!(m.take_button(MouseButton::Back, NOTHING));
        assert_eq!(name(&m, Act::Flashlight), "Mouse back");
        ask(&mut m, Act::Flashlight);
        let k = place(Act::Flashlight).unwrap();
        let row = *m.hits.iter().find(|h| h.1 == Hit::Key(k)).unwrap();
        m.cursor = Some(row.0.centre());
        assert!(m.take_button(MouseButton::Left, NOTHING));
        assert_eq!(m.asking.taken, Some(Bind::new(MouseButton::Left.into())));
        m.cursor = Some(Vec2::ZERO);
        assert!(!m.take_button(MouseButton::Left, NOTHING));
        assert!(m.click().is_none() && !m.is_asking());
        // By touch there's only the clicking: a second one stops it.
        for asking in [true, false] {
            m.cursor = Some(row.0.centre());
            m.click();
            assert_eq!(m.is_asking(), asking);
        }
    }

    #[test]
    fn a_key_without_a_name_is_refused() {
        let mut m = menu();
        ask(&mut m, Act::Use);
        assert!(!press(&mut m, KeyCode::LaunchMail) && !m.take_key(None, true, NOTHING));
        assert!(m.is_asking() && m.asking.unknown);
        assert_eq!(name(&m, Act::Use), "E");
    }

    #[test]
    fn the_list_moves_to_the_one_picked() {
        for size in [Vec2::new(1280.0, 720.0), Vec2::new(390.0, 844.0)] {
            let mut m = menu();
            for k in 0..bindings::all().count() {
                m.draw(size, false);
                assert!(m.hits.iter().any(|h| h.1 == Hit::Key(k)), "{k} at {size}");
                m.key(&Key::Named(NamedKey::ArrowDown), None);
            }
            assert_eq!(m.field, 0, "and round");
        }
    }
}
