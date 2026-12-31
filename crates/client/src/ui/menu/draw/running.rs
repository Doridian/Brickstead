//! How the screens for running a game look (`menu/running.rs`).

use brickstead_common::protocol::running::{Listed, Person, Show};
use brickstead_common::rules::Mode;
use glam::Vec2;

use super::{Entry, HEADING, Page};
use crate::ui;
use crate::ui::brick::{self, Brick};
use crate::ui::inventory::Rect;
use crate::ui::menu::running::{Act, Control, Press, RULES, Sheet, acts};
use crate::ui::menu::{Button, Menu};

/// Rows of a list there are at the least, on however low a screen.
pub(in crate::ui::menu) const LEAST_ROWS: usize = 5;
/// Lines what's said of a rule takes at the most, and what came of
/// something.
const ABOUT: usize = 4;
const SAID: usize = 2;
const PLAIN: [f32; 3] = [0.85; 3];

impl Page {
    /// Buttons side by side, each as wide as what it says wants. One that's
    /// `picked` is how things are, and can't be pressed.
    fn tabs(&mut self, all: &[(Button, String, bool)]) {
        let widths = all.iter().map(|t| ui::text_width(&t.1, self.px));
        let room = self.width - self.gap * (all.len() as f32 - 1.0) - widths.sum::<f32>();
        let mut x = self.left;
        for (b, label, picked) in all {
            let w = ui::text_width(label, self.px) + room / all.len() as f32;
            let rect = Rect {
                min: Vec2::new(x, self.y),
                size: Vec2::new(w, self.row_h),
            };
            if *picked {
                brick::button(
                    &mut self.out,
                    rect,
                    self.px,
                    Brick::Bright,
                    label,
                    (false, true),
                );
            } else {
                self.button(rect, *b, label, true);
            }
            x += w + self.gap;
        }
        self.y += self.row_h + self.gap;
    }

    /// `text`, in room for `lines` of it whatever it says.
    fn lines(&mut self, text: &str, lines: usize, rgb: [f32; 3]) {
        let all = self.wrapped(text);
        for (k, l) in all.iter().take(lines).enumerate() {
            let at = Vec2::new(self.left, self.y + k as f32 * self.line);
            self.text(at, l, rgb);
        }
        self.y += lines as f32 * self.line + self.gap;
    }

    /// A title with a name in it, which may be a long one.
    fn title_of(&mut self, text: &str) {
        let fits = (self.width / (ui::CELL.x * self.px)) as usize;
        let scale = if text.chars().count() * 2 <= fits {
            2.0
        } else {
            1.0
        };
        let text: String = text.chars().take(fits).collect();
        self.title(&text, scale);
    }

    /// How many rows a list can have with `under` pixels to go under it.
    fn rows_over(&self, under: f32, most: usize) -> usize {
        // (Nothing's under it if that goes beside it.)
        let under = if self.wide { 0.0 } else { under };
        // (What a list says of there being more, too, and the version.)
        let under = under + 2.0 * self.line + 9.0 * self.px;
        let rows = ((self.size.y - self.y - under) / self.row_h).floor();
        (rows.max(0.0) as usize).clamp(LEAST_ROWS, most.max(LEAST_ROWS))
    }
}

impl Menu {
    pub(super) fn sheet_page(&mut self, page: &mut Page, sheet: &Sheet) {
        page.start(0.04);
        match sheet {
            Sheet::Mode => self.mode_page(page),
            Sheet::Rules => self.rules_page(page),
            Sheet::Players => self.players_page(page),
            Sheet::Player(who) => self.player_page(page, who),
            Sheet::Sure { who, act, .. } => self.sure_page(page, who, *act),
        }
    }

    /// What's said of `who` at the right of their name.
    fn state(&self, who: &Person, show: Show) -> String {
        let all = [
            (who.you, "you"),
            (who.here && show != Show::Here, "here"),
            (who.op, "op"),
            (who.ban.is_some(), "banned"),
            (who.allowed && show != Show::Allowed, "allowed"),
        ];
        let mut out: Vec<&str> = all.iter().filter(|a| a.0).map(|a| a.1).collect();
        out.extend(who.mode.map(Mode::name));
        let ping = self.running.pings.iter().find(|p| p.1 == who.name);
        out.extend(ping.filter(|_| who.here).map(|p| p.0.as_str()));
        out.join(", ")
    }

    /// What came of what was asked.
    fn said(&self, page: &mut Page, lines: usize) {
        let said = self.running.said.as_deref().unwrap_or_default();
        page.lines(said, lines, HEADING);
    }

    fn mode_page(&self, page: &mut Page) {
        page.title("Game mode", 2.0);
        let Some(standing) = self.running.standing else {
            return page.row(self, &[(Button::Back, true)]);
        };
        let modes = self.running.modes();
        let name = |mode: &Option<Mode>| match mode {
            None => ("As the world is".into(), standing.world.name().into()),
            Some(mode) => {
                let what = match mode {
                    Mode::Creative => "build with anything",
                    Mode::Survival => "stay alive",
                    Mode::Spectator => "look, unseen",
                };
                let (first, rest) = mode.name().split_at(1);
                (first.to_uppercase() + rest, what.to_string())
            }
        };
        let rows: Vec<Entry> = (modes.iter())
            .map(|mode| {
                let (left, right) = name(mode);
                Entry::new(left, right, standing.own == *mode)
            })
            .collect();
        if rows.is_empty() {
            page.paragraph("Only ops can change your mode here.", PLAIN);
        } else {
            page.list(&rows, 0, rows.len(), "");
        }
        let now = standing.own.unwrap_or(standing.world);
        let about = match now {
            Mode::Creative => "You're in creative: fly, build with everything, and nothing hurts.",
            Mode::Survival => "You're in survival: mine what you build with, and stay alive.",
            Mode::Spectator => {
                "You're a spectator: fly through anything and look. Those who play don't \
                 see you, and you can't touch anything. When you play again you're back \
                 where you began."
            }
        };
        page.lines(about, 5, PLAIN);
        self.said(page, SAID);
        page.row(self, &[(Button::Back, true)]);
    }

    fn rules_page(&mut self, page: &mut Page) {
        page.title("World rules", 2.0);
        page.halves();
        let held = self.running.held.clone();
        let is_held = |name: &str| (held.iter().flatten()).any(|n| n == name);
        let under = (ABOUT + SAID) as f32 * page.line + 2.0 * (page.row_h + 2.0 * page.gap);
        let shown = page.rows_over(under, RULES.len());
        self.scroll = self.scroll.min(RULES.len() - shown.min(RULES.len()));
        let rows: Vec<Entry> = (RULES.iter().enumerate())
            .map(|(k, r)| {
                let star = if is_held(r.name) { "*" } else { "" };
                let value = in_words(r.name, &self.running.value(r.name));
                Entry::new(format!("{}{star}", r.label), value, k == self.running.rule)
            })
            .collect();
        page.list(&rows, self.scroll, shown, "");
        page.other_half();
        let rule = &RULES[self.running.rule];
        page.lines(rule.about, ABOUT, PLAIN);
        let now = self.running.value(rule.name);
        if !self.running.is_op() {
            page.lines("Only ops can change these.", 2, HEADING);
        } else {
            match rule.control {
                Control::Pick(all) => {
                    let tabs: Vec<_> = (all.iter().enumerate())
                        .map(|(k, v)| (press(Press::Value(k)), v.to_string(), *v == now))
                        .collect();
                    page.tabs(&tabs);
                }
                Control::Steps(_) => {
                    let can = |up| self.stepped(up).is_some();
                    let buttons = [(Press::Less, can(false)), (Press::More, can(true))];
                    page.row(self, &buttons.map(|(p, can)| (press(p), can)));
                }
            }
        }
        let said = self.running.said.clone();
        let said = said.unwrap_or_else(|| match &held {
            Some(_) if is_held(rule.name) => {
                "* The server's own settings (server.toml) set this again each time it starts."
                    .into()
            }
            Some(_) => "This stays as it's set here: server.toml says nothing of it.".into(),
            None => String::new(),
        });
        page.lines(&said, SAID + 1, HEADING);
        page.row(self, &[(Button::Back, true)]);
    }

    fn players_page(&mut self, page: &mut Page) {
        page.title("Players", 2.0);
        page.halves();
        let (op, show) = (self.running.is_op(), self.running.shown());
        let lists = |page: &mut Page| {
            let all = [
                Show::Here,
                Show::All,
                Show::Banned,
                Show::Ops,
                Show::Allowed,
            ];
            let tab = |s: Show| {
                let p = Press::Show(s);
                (press(p), p.label().to_string(), s == show)
            };
            page.tabs(&all.map(tab));
        };
        if op && !page.wide {
            lists(page);
        }
        page.field(
            0,
            "Find by name",
            &self.running.find,
            false,
            Some(&self.edit),
        );
        let under = 2.0 * (page.row_h + page.gap) + SAID as f32 * page.line + page.gap;
        let shown = page.rows_over(under, 16);
        let count = self.running.listed().map_or(0, |p| p.count as usize);
        // (Not while it's yet to be heard how many there are.)
        if self.running.listed().is_some() {
            self.scroll = self.scroll.min(count.saturating_sub(shown));
        }
        let rows: Vec<Entry> = (self.scroll..count.min(self.scroll + shown))
            .map(|k| {
                let picked = self.running.pick == Some(k);
                match self.running.listed_at(k) {
                    Some(Listed::Player(who)) => {
                        Entry::new(who.name.clone(), self.state(who, show), picked)
                    }
                    Some(Listed::Address(ip)) => Entry::new(ip.clone(), "address".into(), picked),
                    None => Entry::new("...".into(), String::new(), picked),
                }
            })
            .collect();
        let empty = match self.running.listed() {
            None => "...",
            Some(_) if self.running.find.trim().is_empty() => "Nobody",
            Some(_) => "Nobody like that",
        };
        page.list_part(&rows, count, self.scroll, shown, empty);
        page.other_half();
        if op && page.wide {
            lists(page);
        }
        if op && self.running.said.is_none() {
            let how = "Whoever hasn't been here is found by their whole name, or their id.";
            page.lines(how, SAID, PLAIN);
        } else {
            self.said(page, SAID);
        }
        if op {
            let stranger = self.running.could_be_stranger();
            let known = self.running.listed().is_some();
            page.row(
                self,
                &[
                    (press(Press::Allowlist), known),
                    (press(Press::Stranger), stranger),
                ],
            );
        }
        page.row(self, &[(Button::Back, true)]);
    }

    fn player_page(&self, page: &mut Page, who: &Person) {
        page.title_of(&who.name);
        let stranger = who.id == [0; 16];
        let mut about = vec![match who {
            _ if stranger => "They haven't been here.",
            p if p.host => "This is their world.",
            p if p.here => "They're here.",
            _ => "They aren't here now.",
        }];
        if who.you {
            about = vec!["That's you."];
        }
        if who.op && !who.host {
            about.push("An op.");
        }
        if who.allowed {
            about.push("On the allowlist.");
        }
        page.paragraph(&about.join(" "), PLAIN);
        if let Some(ban) = &who.ban {
            let by = match ban.by.as_str() {
                "" => String::new(),
                by => format!(" by {by}"),
            };
            let why = match ban.why.as_str() {
                "" => String::new(),
                why => format!(": {why}"),
            };
            page.paragraph(&format!("Banned{by}{why}"), [1.0, 0.7, 0.6]);
        }
        let acts: Vec<_> = (acts(who).into_iter())
            .map(|a| (press(Press::Act(a)), true))
            .collect();
        for two in acts.chunks(2) {
            page.row(self, two);
        }
        if !stranger && who.ban.is_none() {
            page.y += page.gap;
            page.lines("Plays by this mode:", 1, PLAIN);
            let modes = (Mode::ALL.iter().copied().map(Some)).chain([None]);
            let tabs: Vec<_> = modes
                .map(|m| {
                    let p = Press::ModeOf(m);
                    (press(p), p.label().to_string(), m == who.mode)
                })
                .collect();
            page.tabs(&tabs);
        }
        page.y += page.gap;
        self.said(page, ABOUT);
        page.row(self, &[(Button::Back, true)]);
    }

    fn sure_page(&mut self, page: &mut Page, who: &Person, act: Act) {
        page.title_of(&format!("{}: {}?", act.label(), who.name));
        let warning = match act {
            Act::Deop if who.you => "You can't make yourself an op again.",
            _ => act.warning().unwrap_or_default(),
        };
        page.paragraph(warning, [1.0, 0.7, 0.6]);
        let edit = self.edit.clone();
        for (k, (label, value)) in self.fields().into_iter().enumerate() {
            page.field(k, label, value, false, Some(&edit));
        }
        page.row(self, &[(press(Press::Yes), true), (Button::Back, true)]);
    }
}

fn press(p: Press) -> Button {
    Button::Running(p)
}

/// The value of a rule, for people to read.
fn in_words(name: &str, value: &str) -> String {
    match (name, value.parse::<u16>()) {
        ("debris", Ok(1)) => "goes in 1 hour".into(),
        ("debris", Ok(h)) if h > 48 && h.is_multiple_of(24) => format!("goes in {} days", h / 24),
        ("debris", Ok(h)) => format!("goes in {h} hours"),
        _ => value.into(),
    }
}
