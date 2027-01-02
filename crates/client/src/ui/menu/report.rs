//! Reporting a problem: what's typed, whether what was seen goes with it,
//! and what becomes of it.

use super::{Action, Menu, Screen};
use crate::net::profile;

/// Characters there's room for: a few sentences, and a message copied from
/// somewhere. (All of them of four bytes, with what the game adds, it's
/// still less than `hub::REPORT_TEXT`.)
pub(super) const MOST: usize = 1500;

/// What becomes of a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// It's sent to a hub, as somebody with an account there.
    Sent { hub: String, name: String },
    /// Nobody's signed in, so it can't be.
    Nowhere,
}

impl Fate {
    pub(super) fn now() -> Self {
        let sent = profile::with(|p| {
            Some(Fate::Sent {
                hub: p.hub()?.into(),
                name: p.account()?.user.name.clone(),
            })
        });
        sent.unwrap_or(Fate::Nowhere)
    }
}

impl Screen {
    /// Reporting, with `text` to begin with, over the pause menu or not.
    pub fn report(text: String, paused: bool) -> Self {
        Screen::Report {
            text,
            shot: true,
            paused,
        }
    }
}

impl Menu {
    pub fn is_reporting(&self) -> bool {
        matches!(self.screen, Some(Screen::Report { .. }))
    }

    /// Whether there's something to send, and somewhere to send it.
    pub(super) fn can_report(&self) -> bool {
        matches!(&self.screen, Some(Screen::Report { text, .. }) if !text.trim().is_empty())
            && Fate::now() != Fate::Nowhere
    }

    pub(super) fn send_report(&self) -> Option<Action> {
        match &self.screen {
            Some(Screen::Report { text, shot, .. }) if self.can_report() => {
                Some(Action::SendReport {
                    text: text.trim().into(),
                    shot: *shot,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::hub::{Account, User};
    use glam::Vec2;
    use winit::keyboard::{Key, NamedKey};

    use super::super::{Button, Hit};
    use super::*;

    fn sign_in() {
        profile::with(|p| {
            p.set("Somebody", "https://m.example").unwrap();
            let account = Account {
                user: User {
                    id: String::new(),
                    name: "Member".into(),
                },
                certificate: String::new(),
                expires: 0,
            };
            let asked = p.asking().unwrap();
            assert!(p.set_account(&asked, Some(account)));
        });
    }

    fn menu(paused: bool) -> Menu {
        let mut m = Menu::closed();
        m.show(Screen::report(String::new(), paused));
        m
    }

    fn click_on(m: &mut Menu, b: Button) -> Option<Action> {
        m.draw(Vec2::new(1280.0, 720.0), true);
        let hit = m.hits.iter().find(|h| h.1 == Hit::Button(b));
        m.cursor = Some(hit.expect("there and enabled").0.centre());
        m.click()
    }

    fn typed(m: &Menu) -> &str {
        match m.screen() {
            Some(Screen::Report { text, .. }) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_report_says_what_was_typed_and_whether_a_picture_goes_with_it() {
        sign_in();
        let mut m = menu(false);
        m.draw(Vec2::new(1280.0, 720.0), true);
        let sends = |m: &Menu| m.hits.iter().any(|h| h.1 == Hit::Button(Button::Send));
        assert!(!sends(&m), "nothing's typed yet");
        assert_eq!(m.key(&Key::Named(NamedKey::Enter), None), None);
        m.key(&Key::Character("a".into()), Some("a"));
        m.key(&Key::Named(NamedKey::Space), Some(" "));
        m.paste("wall fell\r\non\tme ");
        assert_eq!(typed(&m), "a wall fell\non me ");
        let sent = |shot| {
            let text = "a wall fell\non me".into();
            Some(Action::SendReport { text, shot })
        };
        assert_eq!(click_on(&mut m, Button::Send), sent(true));
        assert_eq!(click_on(&mut m, Button::Screenshot), None);
        assert_eq!(click_on(&mut m, Button::Send), sent(false));
        assert_eq!(click_on(&mut m, Button::Screenshot), None);
        assert_eq!(m.key(&Key::Named(NamedKey::Enter), None), sent(true));
    }

    #[test]
    fn nothing_is_sent_or_kept_without_an_account() {
        let mut m = menu(false);
        m.paste("a wall fell");
        m.draw(Vec2::new(1280.0, 720.0), true);
        assert!(!m.hits.iter().any(|h| h.1 == Hit::Button(Button::Send)));
        assert_eq!(m.key(&Key::Named(NamedKey::Enter), None), None);
        sign_in();
        assert!(click_on(&mut m, Button::Send).is_some());
    }

    #[test]
    fn leaving_a_report_goes_back_to_where_it_was_asked_for() {
        let mut m = menu(false);
        assert_eq!(click_on(&mut m, Button::Cancel), Some(Action::Resume));
        let mut m = menu(true);
        assert_eq!(click_on(&mut m, Button::Cancel), None);
        assert_eq!(m.screen(), Some(&Screen::Pause));
        assert_eq!(click_on(&mut m, Button::Report), Some(Action::Report));
        let mut m = menu(true);
        assert_eq!(m.key(&Key::Named(NamedKey::Escape), None), None);
        assert_eq!(m.screen(), Some(&Screen::Pause));
    }

    #[test]
    fn no_more_is_taken_than_a_report_may_hold() {
        let mut m = menu(false);
        m.paste(&"long ".repeat(200));
        m.paste(&"\u{1f9f1}".repeat(2 * MOST));
        assert_eq!(typed(&m).chars().count(), MOST);
        const { assert!(4 * MOST + 1500 < brickstead_common::hub::REPORT_TEXT) };
        for size in [Vec2::new(1280.0, 720.0), Vec2::new(390.0, 844.0)] {
            for r in m.draw(size, true).under {
                let [x, y, w, h] = r.rect;
                let on = x >= 0.0 && y >= 0.0 && x + w <= size.x && y + h <= size.y;
                assert!(on, "{size}: {:?}", r.rect);
            }
        }
    }
}
