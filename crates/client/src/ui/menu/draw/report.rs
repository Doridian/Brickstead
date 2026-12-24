//! Reporting a problem, as it's laid out.

use super::super::report::{Fate, MOST};
use super::{Button, Menu, Page};

/// Lines there are to type in.
const ROWS: usize = 6;
/// It's said how many more characters fit from here on.
const NEARLY: usize = 200;

impl Menu {
    pub(super) fn report_page(&self, page: &mut Page, text: &str, shot: bool) {
        page.start(0.08);
        page.title("Report a problem", 2.0);
        let room = MOST.saturating_sub(text.chars().count());
        let left = match room {
            0..NEARLY => format!("{room} left"),
            _ => String::new(),
        };
        page.area(0, "What's wrong?", text, ROWS, &left);
        page.checkbox(Button::Screenshot, "Include screenshot", shot);
        let with = "with the world's name or server's address, where you are and the time there.";
        let (fate, colour) = match Fate::now() {
            Fate::Sent { hub, name } => {
                let hub = hub.trim_start_matches("https://");
                (
                    format!("It's sent to {hub} as {name}, {with}"),
                    [0.8, 0.9, 0.8],
                )
            }
            Fate::Saved => (
                format!("You're not signed in: it's only saved on this computer, {with}"),
                [1.0, 0.85, 0.6],
            ),
            Fate::Nowhere => (
                "You're not signed in, so it can't be sent: sign in to an account first (main \
                 menu, Multiplayer)."
                    .into(),
                [1.0, 0.6, 0.45],
            ),
        };
        page.paragraph(&fate, colour);
        page.row(
            self,
            &[(Button::Send, self.can_report()), (Button::Cancel, true)],
        );
    }
}
