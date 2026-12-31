//! Opening a world of ours to others: on the local network, or from the
//! internet, which takes a password. And the password a server asks for.

use brickstead_common::auth::{PASSWORD_MIN, password};

use super::draw::Page;
use super::{Action, Button, Menu, Screen};

/// How far a world of ours is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    /// Where, if it is.
    pub port: Option<u16>,
    pub password: String,
    /// Whether from the internet too, and how that's going.
    pub outside: Option<Outside>,
}

/// How it goes having the router let others in.
#[derive(Clone, Debug, PartialEq)]
pub enum Outside {
    Asking,
    /// It does: where, and the link to give to friends.
    At {
        address: String,
        link: String,
    },
    /// It doesn't, and why.
    Shut(String),
}

const PLAIN: [f32; 3] = [0.85; 3];
const GOOD: [f32; 3] = [0.7, 1.0, 0.7];
const BAD: [f32; 3] = [1.0, 0.85, 0.7];

impl Menu {
    pub(super) fn show_open(&mut self) {
        let password = self.lan.as_ref().map(|o| o.password.clone());
        self.show(Screen::Open {
            password: password.unwrap_or_default(),
        });
    }

    /// Open it, to the `internet` or only near by. None, saying why, if it
    /// can't be with the password typed in.
    pub(super) fn open_world(&mut self, internet: bool) -> Option<Action> {
        let Some(Screen::Open { password: typed }) = &self.screen else {
            return None;
        };
        let password = password(typed).unwrap_or_default();
        if internet && password.chars().count() < PASSWORD_MIN {
            let back = self.screen.clone()?;
            self.show(Screen::Message(
                format!(
                    "Anyone can knock from the internet, so choose a password first, of at \
                     least {PASSWORD_MIN} characters."
                ),
                Box::new(back),
            ));
            return None;
        }
        Some(Action::Open { password, internet })
    }

    /// The link to give to friends, if there is one.
    pub(super) fn open_link(&self) -> Option<String> {
        match self.lan.as_ref()?.outside.as_ref()? {
            Outside::At { link, .. } => Some(link.clone()),
            _ => None,
        }
    }

    pub(super) fn open_page(&mut self, page: &mut Page) {
        page.title("Open to others", 2.0);
        self.fields_part(page);
        let open = self.lan.clone().unwrap_or_default();
        let (text, rgb) = match (open.port, &open.outside) {
            (None, _) => (
                "Others on your network find it under Multiplayer. From the internet they need \
                 a link and the password. Those on the allowlist never need the password, \
                 and with that on nobody else gets in."
                    .into(),
                PLAIN,
            ),
            (Some(port), None) => (
                format!("Open to your network, at port {port}. It closes when you leave."),
                GOOD,
            ),
            (Some(_), Some(Outside::Asking)) => (
                "Asking your router to let others in. This can take some seconds...".into(),
                PLAIN,
            ),
            (Some(port), Some(Outside::At { address, .. })) => (
                format!(
                    "Open to the internet, at {address}. Send friends the link, and the \
                     password: they open it to play in the browser, or put it in Add server in \
                     the game. If they can't get in, let port {port} (UDP) through this \
                     computer's firewall."
                ),
                GOOD,
            ),
            (Some(port), Some(Outside::Shut(why))) => (
                format!(
                    "Open to your network, but not from outside by itself: {why}. You can \
                     forward a port (UDP) to port {port} of this computer in your router's settings."
                ),
                BAD,
            ),
        };
        page.paragraph(&text, rgb);
        let outside = matches!(open.outside, Some(Outside::Asking | Outside::At { .. }));
        let ways = [
            (Button::OpenLan, open.port.is_none()),
            (Button::OpenInternet, !outside),
        ];
        page.row(self, &ways);
        let mut rest = vec![(Button::Back, true)];
        if self.open_link().is_some() {
            rest.insert(0, (Button::CopyLink, true));
        }
        page.row(self, &rest);
    }

    pub(super) fn password_page(&mut self, page: &mut Page, wrong: bool) {
        page.title("Password", 2.0);
        let (text, rgb) = match wrong {
            true => ("That isn't this server's password. Try again:", BAD),
            false => ("You need a password to join this server:", PLAIN),
        };
        page.paragraph(text, rgb);
        self.fields_part(page);
        page.row(self, &[(Button::Join, true), (Button::Back, true)]);
    }
}
