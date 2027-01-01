//! The menu's screens for running a game: one's own mode, the world's rules
//! and the players. What they do is asked of the server, which decides, and
//! what they show is what it last said. (How they look is in
//! `draw/running.rs`.)

use brickstead_common::auth;
use brickstead_common::protocol::running::{
    Admin, Deed, Listed, Look, People, Person, Show, Standing,
};
use brickstead_common::rules::{Mode, Rules};
use winit::keyboard::{Key, NamedKey};

use super::{Button, Menu, Screen};

/// One of these screens.
#[derive(Clone, Debug, PartialEq)]
pub enum Sheet {
    Mode,
    Rules,
    Players,
    /// One of them, and what can be done.
    Player(Person),
    /// Whether to do that to them, and why.
    Sure {
        who: Person,
        act: Act,
        why: String,
    },
}

/// Something to do to a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Kick,
    Ban,
    BanIp,
    Pardon,
    Op,
    Deop,
    Allow,
    Disallow,
    Forget,
    /// To an address.
    PardonIp,
}

impl Act {
    pub(super) fn label(self) -> &'static str {
        match self {
            Act::Kick => "Kick",
            Act::Ban => "Ban",
            Act::BanIp => "Ban address",
            Act::Pardon => "Pardon",
            Act::Op => "Make op",
            Act::Deop => "Take op away",
            Act::Allow => "Put on allowlist",
            Act::Disallow => "Off allowlist",
            Act::Forget => "Free name",
            Act::PardonIp => "Let in again",
        }
    }

    /// What it means, if it wants a yes first.
    pub(super) fn warning(self) -> Option<&'static str> {
        Some(match self {
            Act::Kick => "They can come back at once.",
            Act::Ban => "They can't join any more, until they're pardoned.",
            Act::BanIp => "Nobody gets in from their address any more, by whatever name.",
            Act::Deop => "They can't change anything for others any more.",
            Act::Forget => "Whoever takes their name next has it.",
            Act::PardonIp => "Whoever comes from there may join again.",
            Act::Pardon | Act::Op | Act::Allow | Act::Disallow => return None,
        })
    }

    /// Whether a reason goes with it.
    fn has_why(self) -> bool {
        matches!(self, Act::Kick | Act::Ban)
    }

    fn deed(self, why: String) -> Option<Deed> {
        Some(match self {
            Act::Kick => Deed::Kick { why },
            Act::Ban => Deed::Ban { why },
            Act::BanIp => Deed::BanIp,
            Act::Pardon => Deed::Pardon,
            Act::Op => Deed::Op,
            Act::Deop => Deed::Deop,
            Act::Allow => Deed::Allow,
            Act::Disallow => Deed::Disallow,
            Act::Forget => Deed::Forget,
            Act::PardonIp => return None,
        })
    }
}

/// The buttons of these screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Open the screen: a mode of one's own, the rules, the players.
    Mode,
    Rules,
    Players,
    /// Have the rule picked be the value that's so far along its choices.
    Value(usize),
    Less,
    More,
    Show(Show),
    Allowlist,
    /// Whoever's typed in, who hasn't been here.
    Stranger,
    Act(Act),
    ModeOf(Option<Mode>),
    Yes,
}

impl Press {
    /// Whether it does something to somebody that they won't like.
    pub(super) fn is_harsh(self) -> bool {
        use Act::*;
        matches!(
            self,
            Press::Yes | Press::Act(Kick | Ban | BanIp | Deop | Forget)
        )
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Press::Mode => "Game mode",
            Press::Rules => "World rules",
            Press::Players => "Players",
            // (`Menu::running_label` says which.)
            Press::Value(_) => "",
            Press::Less => "Less",
            Press::More => "More",
            Press::Show(show) => match show {
                Show::Here => "Here",
                Show::All => "All",
                Show::Banned => "Banned",
                Show::Ops => "Ops",
                Show::Allowed => "Allowed",
                Show::One(_) => "",
            },
            Press::Allowlist => "Allowlist",
            Press::Stranger => "By name or id",
            Press::Act(act) => act.label(),
            Press::ModeOf(mode) => mode.map_or("world's", Mode::name),
            Press::Yes => "Yes",
        }
    }
}

/// How a rule is set.
pub(super) enum Control {
    /// Any of these.
    Pick(&'static [&'static str]),
    /// More or less of it, by these steps. (`/rule` takes what's between.)
    Steps(&'static [&'static str]),
}

/// A rule, as people read it.
pub(super) struct About {
    /// As it's called in `/rule`.
    pub name: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    pub control: Control,
}

const SWITCH: Control = Control::Pick(&["off", "on"]);
const DAMAGE: Control = Control::Pick(&["nothing", "builds", "everything"]);

pub(super) const RULES: &[About] = &[
    About {
        name: "mode",
        label: "Game mode",
        about: "What kind of game it is: creative, where all fly and nothing hurts, or \
                survival. Players can have a mode of their own.",
        control: Control::Pick(&["creative", "survival"]),
    },
    About {
        name: "breaking",
        label: "Machines break",
        about: "Whether vehicles and machines come apart when they hit something hard.",
        control: SWITCH,
    },
    About {
        name: "toughness",
        label: "Toughness",
        about: "How much the joints of vehicles, machines and builds hold: 1 is usual, 4 the most.",
        control: Control::Steps(&["0.25", "0.5", "0.75", "1", "1.5", "2", "3", "4"]),
    },
    About {
        name: "collapse",
        label: "Builds collapse",
        about: "Whether what's built breaks under its own weight, where it juts out too \
                far with nothing under it. Toughness says how far that is.",
        control: SWITCH,
    },
    About {
        name: "crashes",
        label: "Crash damage",
        about: "What crashes break of what stands in the world: nothing, what players \
                built, or everything, the land too.",
        control: DAMAGE,
    },
    About {
        name: "storms",
        label: "Storms",
        about: "What tornadoes and hurricanes do: nothing, push what's loose, or damage, \
                which breaks what's built, too.",
        control: Control::Pick(&["off", "push", "damage"]),
    },
    About {
        name: "eruptions",
        label: "Eruptions",
        about: "What volcanoes do now and then: only smoke, erupt but spare what's \
                built, or damage, where lava and rocks break it.",
        control: Control::Pick(&["off", "spare", "damage"]),
    },
    About {
        name: "death",
        label: "Bag on dying",
        about: "In survival: whether those who die keep what they carry, or drop it \
                where they died.",
        control: Control::Pick(&["keep", "drop"]),
    },
    About {
        name: "fighting",
        label: "Players can fight",
        about: "In survival: whether players can hurt each other.",
        control: SWITCH,
    },
    About {
        name: "seasons",
        label: "Seasons",
        about: "Whether there's spring, autumn and winter, or always summer.",
        control: SWITCH,
    },
    About {
        name: "hostiles",
        label: "Foes",
        about: "In survival: whether there are rust hounds, witches and others that mean \
                harm.",
        control: SWITCH,
    },
    About {
        name: "ravages",
        label: "Foe damage",
        about: "What foes break of what stands in the world: nothing, what players built, \
                or everything.",
        control: DAMAGE,
    },
    About {
        name: "danger",
        label: "Harder further out",
        about: "Foes on the land too, more and stronger ones the further from the \
                middle, and better finds. Off: foes in hell and the sky alone.",
        control: SWITCH,
    },
    About {
        name: "spectating",
        label: "All may spectate",
        about: "Whether everybody may fly about unseen and look, or only ops.",
        control: SWITCH,
    },
    About {
        name: "cheers",
        label: "Tell of big goals",
        about: "In survival: whether everybody's told in the chat when somebody reaches \
                one of the big goals.",
        control: SWITCH,
    },
    About {
        name: "debris",
        label: "Loose debris",
        about: "Whether small bits that broke off stay, or are cleared away once nobody \
                has touched them for so long.",
        control: Control::Steps(&[
            "1", "2", "4", "8", "12", "24", "48", "72", "168", "336", "720", "stays",
        ]),
    },
];

/// A step as a number; what isn't one is more than any.
fn number(step: &str) -> f32 {
    step.parse().unwrap_or(f32::INFINITY)
}

/// How many the server sends are asked for from every so many on: what's on
/// the screen is always among them.
const PAGES: usize = brickstead_common::protocol::running::PAGE / 2;

/// What these screens go by.
#[derive(Default)]
pub struct Running {
    /// What we may do; none before the server has said.
    pub standing: Option<Standing>,
    pub rules: Rules,
    /// On a dedicated server: the rules its settings set at each start.
    pub held: Option<Vec<String>>,
    /// Nobody else can be here.
    pub alone: bool,
    /// How far off those are who are here, by name.
    pub pings: Vec<(String, String)>,
    /// What came of what was last asked.
    pub said: Option<String>,
    pub(super) people: Option<People>,
    asks: Vec<Admin>,
    pub(super) show: Option<Show>,
    pub(super) find: String,
    /// The rule picked.
    pub(super) rule: usize,
    /// The player the keyboard's at.
    pub(super) pick: Option<usize>,
    /// The list last looked at.
    looked: Option<Look>,
}

impl Running {
    pub(super) fn is_op(&self) -> bool {
        self.standing.is_some_and(|s| s.op)
    }

    /// The modes to choose from for oneself, none for the world's: nothing if
    /// it isn't for us to choose.
    pub(super) fn modes(&self) -> Vec<Option<Mode>> {
        let modes = self.standing.map_or(&[][..], |s| s.modes());
        let own = modes.iter().copied().map(Some);
        own.chain((!modes.is_empty()).then_some(None)).collect()
    }

    /// What the rule `name` is.
    pub(super) fn value(&self, name: &str) -> String {
        let of = |s: Standing| match name {
            // (Ours have our own mode in them.)
            "mode" => Some(s.world.name().to_string()),
            "debris" => Some(s.debris.map_or("stays".into(), |h| h.to_string())),
            _ => None,
        };
        (self.standing.and_then(of))
            .or_else(|| self.rules.get(name))
            .unwrap_or_default()
    }

    pub(super) fn shown(&self) -> Show {
        self.show.filter(|_| self.is_op()).unwrap_or(Show::Here)
    }

    /// The list looked at, if the server's sent it.
    pub(super) fn listed(&self) -> Option<&People> {
        let look = Look::new(self.shown(), &self.find, 0);
        self.people.as_ref().filter(|p| p.look.is_of(&look))
    }

    /// The one listed `k`th, if they've been sent.
    pub(super) fn listed_at(&self, k: usize) -> Option<&Listed> {
        let people = self.listed()?;
        people.some.get(k.checked_sub(people.look.from as usize)?)
    }

    /// Whether whoever's typed in could be somebody who hasn't been here.
    pub(super) fn could_be_stranger(&self) -> bool {
        let find = self.find.trim();
        self.is_op()
            && (auth::valid_name(find) || auth::parse_uuid(find).is_some())
            && self.listed().is_some_and(|p| p.count == 0)
    }
}

/// How the server's told who's meant. (Whoever hasn't been here has no id we
/// know.)
fn called(who: &Person) -> String {
    if who.id == [0; 16] {
        who.name.clone()
    } else {
        auth::uuid(&who.id)
    }
}

/// What would work on `who`, by an op.
pub(super) fn acts(who: &Person) -> Vec<Act> {
    let stranger = who.id == [0; 16];
    let banned = who.ban.is_some();
    // (Without a name they're called by their id.)
    let named = auth::parse_uuid(&who.name).is_none();
    let all = [
        (Act::Kick, who.here && !who.you),
        (Act::Ban, !banned && !who.op && !who.you),
        (Act::BanIp, who.can_ban_ip && !who.you),
        (Act::Pardon, banned),
        (Act::Allow, !who.allowed && !who.op && !banned),
        (Act::Disallow, who.allowed),
        (Act::Op, !who.op && !banned),
        (Act::Deop, who.op),
        (Act::Forget, !who.here && !stranger && named),
    ];
    let would = all.into_iter().filter(|a| a.1 && !who.host);
    would.map(|a| a.0).collect()
}

impl Menu {
    fn sheet(&self) -> Option<&Sheet> {
        match &self.screen {
            Some(Screen::Running(sheet)) => Some(sheet),
            _ => None,
        }
    }

    /// Whether one of these screens shows.
    pub fn is_running(&self) -> bool {
        self.sheet().is_some()
    }

    /// What's to be asked of the server since last time.
    pub fn take_asks(&mut self) -> Vec<Admin> {
        std::mem::take(&mut self.running.asks)
    }

    /// The people this screen shows, if any, for the server to tell of.
    pub fn looks_at(&mut self) -> Option<Look> {
        match self.sheet()? {
            Sheet::Player(who) | Sheet::Sure { who, .. } if who.id != [0; 16] => {
                Some(Look::new(Show::One(who.id), "", 0))
            }
            Sheet::Players => {
                let look = Look::new(self.running.shown(), &self.running.find, 0);
                if !(self.running.looked.as_ref()).is_some_and(|l| l.is_of(&look)) {
                    self.running.looked = Some(look.clone());
                    self.running.pick = None;
                    self.scroll = 0;
                }
                let from = (self.scroll / PAGES * PAGES) as u32;
                Some(Look { from, ..look })
            }
            _ => None,
        }
    }

    /// The server's told of these people.
    pub fn meet(&mut self, people: People) {
        let Show::One(id) = people.look.show else {
            self.running.people = Some(people);
            return;
        };
        if let Some(Screen::Running(Sheet::Player(who) | Sheet::Sure { who, .. })) =
            &mut self.screen
            && who.id == id
            && let Some(Listed::Player(now)) = people.some.into_iter().next()
            && now.id == id
        {
            *who = now;
        }
    }

    /// What we may do is `standing`, or there's no game.
    pub fn stand(&mut self, standing: Option<Standing>) {
        if standing.is_none() && self.running.standing.is_some() {
            self.running = Running::default();
        }
        self.running.standing = standing;
        // (An op no more.)
        let of_ops = matches!(self.sheet(), Some(Sheet::Player(_) | Sheet::Sure { .. }));
        if of_ops && !self.running.is_op() {
            self.open(Sheet::Players);
        }
    }

    pub fn open(&mut self, sheet: Sheet) {
        self.running.pick = None;
        self.show(Screen::Running(sheet));
    }

    fn ask(&mut self, ask: Admin) {
        self.running.said = None;
        self.running.asks.push(ask);
    }

    pub(super) fn running_label(&self, p: Press) -> String {
        match p {
            Press::Value(k) => match RULES[self.running.rule].control {
                Control::Pick(all) => all[k].into(),
                Control::Steps(_) => String::new(),
            },
            Press::Allowlist => {
                let on = self.running.listed().and_then(|p| p.allowlist);
                let on = if on == Some(true) { "on" } else { "off" };
                format!("Allowlist: {on}")
            }
            Press::Yes => match self.sheet() {
                Some(Sheet::Sure { act, .. }) => act.label().into(),
                _ => p.label().into(),
            },
            _ => p.label().into(),
        }
    }

    pub(super) fn running_press(&mut self, p: Press) {
        match p {
            Press::Mode | Press::Rules | Press::Players => {
                self.running.said = None;
                self.scroll = 0;
                self.open(match p {
                    Press::Mode => Sheet::Mode,
                    Press::Rules => Sheet::Rules,
                    _ => Sheet::Players,
                });
            }
            Press::Value(k) => {
                if let Control::Pick(all) = RULES[self.running.rule].control
                    && let Some(value) = all.get(k)
                {
                    self.set_rule(value);
                }
            }
            Press::Less => self.step_rule(false),
            Press::More => self.step_rule(true),
            Press::Show(show) => {
                self.running.said = None;
                self.running.show = Some(show);
            }
            Press::Allowlist => {
                let on = self.running.listed().and_then(|p| p.allowlist);
                self.ask(Admin::Allowlist(on != Some(true)));
            }
            Press::Stranger => {
                self.running.said = None;
                // (By id or name: the server takes either.)
                let name = self.running.find.trim().to_string();
                self.open(Sheet::Player(Person {
                    name,
                    ..Person::default()
                }));
            }
            Press::Act(act) => {
                let Some(Sheet::Player(who)) = self.sheet().cloned() else {
                    return;
                };
                if act.warning().is_some() {
                    let why = String::new();
                    self.running.said = None;
                    self.open(Sheet::Sure { who, act, why });
                } else if let Some(deed) = act.deed(String::new()) {
                    let who = called(&who);
                    self.ask(Admin::Do { who, deed });
                }
            }
            Press::ModeOf(mode) => {
                if let Some(Sheet::Player(who)) = self.sheet() {
                    let (who, deed) = (called(who), Deed::Mode(mode));
                    self.ask(Admin::Do { who, deed });
                }
            }
            Press::Yes => {
                let Some(Sheet::Sure { who, act, why }) = self.sheet().cloned() else {
                    return;
                };
                match act.deed(why) {
                    Some(deed) => {
                        let who = called(&who);
                        self.ask(Admin::Do { who, deed });
                    }
                    None => self.ask(Admin::PardonIp(who.name)),
                }
                self.running_back();
            }
        }
    }

    /// Row `k` of the list on this screen was clicked.
    pub(super) fn running_row(&mut self, k: usize) {
        match self.sheet() {
            Some(Sheet::Mode) => {
                if let Some(&mode) = self.running.modes().get(k) {
                    self.ask(Admin::Mode(mode));
                }
            }
            Some(Sheet::Rules) => {
                self.running.said = None;
                self.running.rule = k.min(RULES.len() - 1);
            }
            Some(Sheet::Players) if self.running.is_op() => {
                let sheet = match self.running.listed_at(k) {
                    Some(Listed::Player(who)) => Sheet::Player(who.clone()),
                    Some(Listed::Address(ip)) => Sheet::Sure {
                        who: Person {
                            name: ip.clone(),
                            ..Person::default()
                        },
                        act: Act::PardonIp,
                        why: String::new(),
                    },
                    None => return,
                };
                self.running.said = None;
                self.open(sheet);
            }
            _ => {}
        }
    }

    /// Up a level.
    pub(super) fn running_back(&mut self) {
        let to = match self.sheet() {
            Some(Sheet::Player(_)) => Sheet::Players,
            Some(Sheet::Sure { act, .. }) if *act == Act::PardonIp => Sheet::Players,
            Some(Sheet::Sure { who, .. }) => Sheet::Player(who.clone()),
            _ => return self.show(Screen::Pause),
        };
        self.open(to);
    }

    /// A key on one of these screens: whether it was for them.
    pub(super) fn running_key(&mut self, key: &Key) -> bool {
        let Some(sheet) = self.sheet() else {
            return false;
        };
        let Key::Named(key) = key else {
            return false;
        };
        let count = match sheet {
            Sheet::Rules => RULES.len(),
            Sheet::Players => self.running.listed().map_or(0, |p| p.count as usize),
            _ => 0,
        };
        let is_rules = *sheet == Sheet::Rules;
        let at = match sheet {
            Sheet::Rules => Some(self.running.rule),
            _ => self.running.pick,
        };
        match key {
            NamedKey::ArrowUp | NamedKey::ArrowDown if count > 0 => {
                let next = match (key, at) {
                    (_, None) => 0,
                    (NamedKey::ArrowUp, Some(k)) => k.saturating_sub(1),
                    (_, Some(k)) => (k + 1).min(count - 1),
                };
                if is_rules {
                    self.running.rule = next;
                } else {
                    self.running.pick = Some(next);
                }
                // (As many as show at the least.)
                let shown = super::draw::LEAST_ROWS;
                self.scroll = self.scroll.clamp((next + 1).saturating_sub(shown), next);
            }
            NamedKey::ArrowLeft | NamedKey::ArrowRight if is_rules => {
                self.step_rule(*key == NamedKey::ArrowRight);
            }
            NamedKey::Enter => match sheet {
                Sheet::Sure { .. } => self.running_press(Press::Yes),
                Sheet::Players => {
                    let only = (count == 1).then_some(0);
                    if let Some(k) = self.running.pick.or(only) {
                        self.running_row(k);
                    }
                }
                _ => {}
            },
            _ => return false,
        }
        true
    }

    fn set_rule(&mut self, value: &str) {
        let name = RULES[self.running.rule].name;
        if self.running.is_op() && self.running.value(name) != value {
            self.ask(Admin::Rule {
                name: name.into(),
                value: value.into(),
            });
        }
    }

    /// The rule picked a step on or back.
    fn step_rule(&mut self, up: bool) {
        if let Some(value) = self.stepped(up) {
            self.set_rule(value);
        }
    }

    /// The value a step on or back from what the rule picked is, if there is
    /// one.
    pub(super) fn stepped(&self, up: bool) -> Option<&'static str> {
        let rule = &RULES[self.running.rule];
        let now = self.running.value(rule.name);
        match rule.control {
            Control::Pick(all) => {
                let at = all.iter().position(|v| *v == now)?;
                all.get(if up { at + 1 } else { at.checked_sub(1)? })
            }
            Control::Steps(all) => {
                let now = number(&now);
                if up {
                    all.iter().find(|v| number(v) > now)
                } else {
                    all.iter().rev().find(|v| number(v) < now)
                }
            }
        }
        .copied()
    }
}

/// The field on `sheet`, if it has one: what's looked for in the list is
/// `find`.
pub(super) fn fields<'a>(
    sheet: &'a mut Sheet,
    find: &'a mut String,
) -> Vec<(&'static str, &'a mut String)> {
    match sheet {
        Sheet::Players => vec![("Find by name", find)],
        Sheet::Sure { act, why, .. } if act.has_why() => vec![("Why (they're told)", why)],
        _ => Vec::new(),
    }
}

/// The buttons that open these screens, for the pause menu.
pub(super) fn ways_in(running: &Running) -> Vec<(Button, bool)> {
    let all = [
        (Press::Mode, !running.modes().is_empty()),
        (Press::Players, running.standing.is_some() && !running.alone),
        (Press::Rules, running.standing.is_some()),
    ];
    let there = all.into_iter().filter(|b| b.1);
    there.map(|(p, _)| (Button::Running(p), true)).collect()
}

#[cfg(test)]
mod tests;
