//! Which key does what: every action of the game that has one, the keys it
//! starts out with, and what the player has made of that (the menus' Keys).
//! An action can have several, any of which does it.
//!
//! Keys are where they are on the keyboard (`KeyCode`), whatever's printed
//! on them, and are called what a US keyboard has there. Mouse buttons do
//! as well. Escape isn't among them: it's always the way to the menu.
//! Typing, menus and vehicles' key sensors (`keys.rs`) have keys of their
//! own.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use crate::ui::chat::Mods;

/// Something the player does with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    Sprint,
    Fly,
    Lie,
    Break,
    Place,
    Pick,
    Turn,
    Tip,
    NextColour,
    LastColour,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    /// How to build: one by one, a row, a wall and so on.
    Ways,
    /// Set up a mirror for what's built, or take it away.
    Mirror,
    /// The library of plans.
    Plans,
    /// Mark a box to make a plan of.
    Mark,
    /// Have a plan stay where it is while it's set down, or follow again;
    /// or stop building one.
    Hold,
    /// Move what's being set down by a stud or a plate.
    NudgeForward,
    NudgeBack,
    NudgeLeft,
    NudgeRight,
    NudgeUp,
    NudgeDown,
    /// A cell of the hotbar, from 0.
    Slot(u8),
    EmptyHand,
    NextPage,
    LastPage,
    Flashlight,
    /// Use what's looked at.
    Use,
    /// The inventory, or in survival the bag.
    Inventory,
    /// The page of what can be made (`ui/making.rs`).
    Make,
    /// And of goals (`ui/goals.rs`).
    Goals,
    Settle,
    Chat,
    /// Who's playing, for as long as it's held.
    Players,
    View,
    Debug,
    Mute,
    Fullscreen,
    /// Say what's wrong (`app/report.rs`).
    Report,
}

impl Act {
    /// Whether it's held to get about: that takes a key alone, which works
    /// whatever else is held with it.
    pub fn moves(self) -> bool {
        use Act::*;
        matches!(self, Forward | Back | Left | Right | Up | Down | Sprint)
    }

    /// Whether it nudges what's being set down: again and again while held.
    pub fn nudges(self) -> bool {
        use Act::*;
        matches!(
            self,
            NudgeForward | NudgeBack | NudgeLeft | NudgeRight | NudgeUp | NudgeDown
        )
    }

    /// The one that's kept under `saved`.
    pub fn named(saved: &str) -> Option<Self> {
        ROWS.iter().find(|r| r.saved == saved).map(|r| r.act)
    }

    /// What it's called in the menus.
    pub fn label(self) -> &'static str {
        row(self).label
    }
}

/// A key or a mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Key(KeyCode),
    Mouse(MouseButton),
}

impl From<KeyCode> for On {
    fn from(code: KeyCode) -> Self {
        // (Either of the two does.)
        On::Key(match code {
            KeyCode::ShiftRight => KeyCode::ShiftLeft,
            KeyCode::ControlRight => KeyCode::ControlLeft,
            code => code,
        })
    }
}

impl From<MouseButton> for On {
    fn from(button: MouseButton) -> Self {
        On::Mouse(button)
    }
}

impl On {
    /// Shift or Control, which other keys can be pressed with.
    pub fn is_modifier(self) -> bool {
        matches!(self, On::Key(KeyCode::ShiftLeft | KeyCode::ControlLeft))
    }

    /// Whether it does nothing where text is typed or a menu's gone
    /// through: F1 and the like.
    pub fn is_apart(self) -> bool {
        self.saved()
            .strip_prefix('F')
            .is_some_and(|n| n.parse::<u8>().is_ok())
    }

    /// What it's called in the options file: none if it's no use to us.
    pub fn saved(self) -> String {
        match self {
            On::Key(code) => KEYS
                .iter()
                .find(|k| k.0 == code)
                .map_or(String::new(), |k| k.1.into()),
            On::Mouse(MouseButton::Left) => "MouseLeft".into(),
            On::Mouse(MouseButton::Right) => "MouseRight".into(),
            On::Mouse(MouseButton::Middle) => "MouseMiddle".into(),
            On::Mouse(MouseButton::Back) => "MouseBack".into(),
            On::Mouse(MouseButton::Forward) => "MouseForward".into(),
            On::Mouse(MouseButton::Other(n)) => format!("Mouse{n}"),
        }
    }

    fn read(name: &str) -> Option<Self> {
        if let Some(k) = KEYS.iter().find(|k| k.1 == name) {
            return Some(On::Key(k.0));
        }
        Some(On::Mouse(match name.strip_prefix("Mouse")? {
            "Left" => MouseButton::Left,
            "Right" => MouseButton::Right,
            "Middle" => MouseButton::Middle,
            "Back" => MouseButton::Back,
            "Forward" => MouseButton::Forward,
            n => MouseButton::Other(n.parse().ok()?),
        }))
    }

    fn shown(self) -> String {
        match self {
            On::Key(code) => KEYS
                .iter()
                .find(|k| k.0 == code)
                .map_or(String::new(), |k| k.2.into()),
            On::Mouse(MouseButton::Left) => "Left mouse".into(),
            On::Mouse(MouseButton::Right) => "Right mouse".into(),
            On::Mouse(MouseButton::Middle) => "Middle mouse".into(),
            On::Mouse(MouseButton::Back) => "Mouse back".into(),
            On::Mouse(MouseButton::Forward) => "Mouse forward".into(),
            On::Mouse(MouseButton::Other(n)) => format!("Mouse {n}"),
        }
    }
}

/// The keys there are, what they're called in the options file (which is
/// for good) and to the player.
macro_rules! keys {
    ($($code:ident $shown:literal,)*) => {
        const KEYS: &[(KeyCode, &str, &str)] =
            &[$((KeyCode::$code, stringify!($code), $shown),)*];
    };
}

#[rustfmt::skip]
keys! {
    KeyA "A", KeyB "B", KeyC "C", KeyD "D", KeyE "E", KeyF "F", KeyG "G",
    KeyH "H", KeyI "I", KeyJ "J", KeyK "K", KeyL "L", KeyM "M", KeyN "N",
    KeyO "O", KeyP "P", KeyQ "Q", KeyR "R", KeyS "S", KeyT "T", KeyU "U",
    KeyV "V", KeyW "W", KeyX "X", KeyY "Y", KeyZ "Z",
    Digit0 "0", Digit1 "1", Digit2 "2", Digit3 "3", Digit4 "4",
    Digit5 "5", Digit6 "6", Digit7 "7", Digit8 "8", Digit9 "9",
    Space "Space", ShiftLeft "Shift", ControlLeft "Control",
    AltLeft "Left Alt", AltRight "Right Alt", Tab "Tab", Enter "Enter",
    Backspace "Backspace", CapsLock "Caps Lock",
    ArrowUp "Arrow up", ArrowDown "Arrow down", ArrowLeft "Arrow left",
    ArrowRight "Arrow right", Insert "Insert", Delete "Delete",
    Home "Home", End "End", PageUp "Page up", PageDown "Page down",
    F1 "F1", F2 "F2", F3 "F3", F4 "F4", F5 "F5", F6 "F6", F7 "F7", F8 "F8",
    F9 "F9", F10 "F10", F11 "F11", F12 "F12", F13 "F13", F14 "F14",
    F15 "F15", F16 "F16", F17 "F17", F18 "F18", F19 "F19", F20 "F20",
    Backquote "`", Minus "-", Equal "=", BracketLeft "[", BracketRight "]",
    Backslash "\\", Semicolon ";", Quote "'", Comma ",", Period ".",
    Slash "/", IntlBackslash "Key by Shift",
    Numpad0 "Pad 0", Numpad1 "Pad 1", Numpad2 "Pad 2", Numpad3 "Pad 3",
    Numpad4 "Pad 4", Numpad5 "Pad 5", Numpad6 "Pad 6", Numpad7 "Pad 7",
    Numpad8 "Pad 8", Numpad9 "Pad 9", NumpadAdd "Pad +",
    NumpadSubtract "Pad -", NumpadMultiply "Pad *", NumpadDivide "Pad /",
    NumpadDecimal "Pad .", NumpadEnter "Pad Enter", Pause "Pause",
    ScrollLock "Scroll Lock",
}

/// A key, or one pressed while Control or Shift is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bind {
    pub on: On,
    pub control: bool,
    pub shift: bool,
}

impl Bind {
    pub const fn new(on: On) -> Self {
        Self {
            on,
            control: false,
            shift: false,
        }
    }

    const fn control(code: KeyCode) -> Self {
        Self {
            control: true,
            ..Self::new(On::Key(code))
        }
    }

    const fn shift(code: KeyCode) -> Self {
        Self {
            shift: true,
            ..Self::new(On::Key(code))
        }
    }

    fn mods(self) -> u32 {
        self.control as u32 + self.shift as u32
    }

    fn write(self, name: String, between: &str) -> String {
        let mut out = String::new();
        for (with, held) in [(self.control, "Control"), (self.shift, "Shift")] {
            if with {
                out += held;
                out += between;
            }
        }
        out + &name
    }

    pub fn shown(self) -> String {
        self.write(self.on.shown(), " ")
    }

    fn saved(self) -> String {
        self.write(self.on.saved(), "+")
    }

    fn read(text: &str) -> Option<Self> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let mut bind = Self::new(On::read(parts.pop()?)?);
        for held in parts {
            match held {
                "Control" => bind.control = true,
                "Shift" => bind.shift = true,
                _ => return None,
            }
        }
        Some(bind)
    }
}

/// An action: where it's listed, what it's called in the options file
/// (which is for good) and in the menus, and its keys at first.
struct Row {
    group: &'static str,
    act: Act,
    saved: &'static str,
    label: &'static str,
    first: &'static [Bind],
}

const fn row_of(
    group: &'static str,
    act: Act,
    saved: &'static str,
    label: &'static str,
    first: &'static [Bind],
) -> Row {
    Row {
        group,
        act,
        saved,
        label,
        first,
    }
}

const fn key(code: KeyCode) -> Bind {
    Bind::new(On::Key(code))
}

const fn mouse(button: MouseButton) -> Bind {
    Bind::new(On::Mouse(button))
}

const ABOUT: &str = "Getting about";
const BUILD: &str = "Building";
const PLANS: &str = "Plans";
const HAND: &str = "What's in hand";
const REST: &str = "Everything else";

#[rustfmt::skip]
const ROWS: [Row; 56] = [
    row_of(ABOUT, Act::Forward, "forward", "Forward", &[key(KeyCode::KeyW)]),
    row_of(ABOUT, Act::Back, "back", "Back", &[key(KeyCode::KeyS)]),
    row_of(ABOUT, Act::Left, "left", "Left", &[key(KeyCode::KeyA)]),
    row_of(ABOUT, Act::Right, "right", "Right", &[key(KeyCode::KeyD)]),
    row_of(ABOUT, Act::Up, "up", "Up or jump", &[key(KeyCode::Space)]),
    row_of(ABOUT, Act::Down, "down", "Down or crouch", &[key(KeyCode::ShiftLeft)]),
    row_of(ABOUT, Act::Sprint, "sprint", "Sprint", &[key(KeyCode::ControlLeft)]),
    row_of(ABOUT, Act::Fly, "fly", "Fly or walk", &[key(KeyCode::KeyF)]),
    row_of(ABOUT, Act::Lie, "lie", "Lie down", &[key(KeyCode::KeyB)]),
    row_of(BUILD, Act::Break, "break", "Break", &[mouse(MouseButton::Left)]),
    row_of(BUILD, Act::Place, "place", "Place", &[mouse(MouseButton::Right)]),
    row_of(BUILD, Act::Pick, "pick", "Pick what's there", &[mouse(MouseButton::Middle)]),
    row_of(BUILD, Act::Turn, "turn", "Turn", &[key(KeyCode::KeyR)]),
    row_of(BUILD, Act::Tip, "tip", "Tip over", &[key(KeyCode::KeyV)]),
    row_of(BUILD, Act::NextColour, "next_colour", "Next colour", &[key(KeyCode::KeyC)]),
    row_of(BUILD, Act::LastColour, "last_colour", "Colour before", &[key(KeyCode::KeyX)]),
    row_of(BUILD, Act::Undo, "undo", "Undo", &[key(KeyCode::KeyZ)]),
    row_of(BUILD, Act::Redo, "redo", "Redo", &[key(KeyCode::KeyY)]),
    row_of(BUILD, Act::Copy, "copy", "Copy", &[Bind::control(KeyCode::KeyC)]),
    row_of(BUILD, Act::Cut, "cut", "Cut", &[Bind::control(KeyCode::KeyX)]),
    row_of(BUILD, Act::Paste, "paste", "Paste", &[Bind::control(KeyCode::KeyV)]),
    row_of(BUILD, Act::Ways, "ways", "Rows, walls, paint", &[key(KeyCode::KeyN)]),
    row_of(BUILD, Act::Mirror, "mirror", "Mirror", &[key(KeyCode::KeyU)]),
    row_of(PLANS, Act::Plans, "plans", "Plans", &[key(KeyCode::KeyP)]),
    row_of(PLANS, Act::Mark, "mark", "Mark a box", &[key(KeyCode::KeyO)]),
    row_of(PLANS, Act::Hold, "hold", "Hold a plan in place", &[key(KeyCode::KeyH)]),
    row_of(PLANS, Act::NudgeForward, "nudge_forward", "Nudge away", &[key(KeyCode::ArrowUp)]),
    row_of(PLANS, Act::NudgeBack, "nudge_back", "Nudge nearer", &[key(KeyCode::ArrowDown)]),
    row_of(PLANS, Act::NudgeLeft, "nudge_left", "Nudge left", &[key(KeyCode::ArrowLeft)]),
    row_of(PLANS, Act::NudgeRight, "nudge_right", "Nudge right", &[key(KeyCode::ArrowRight)]),
    row_of(PLANS, Act::NudgeUp, "nudge_up", "Nudge up", &[key(KeyCode::PageUp)]),
    row_of(PLANS, Act::NudgeDown, "nudge_down", "Nudge down", &[key(KeyCode::PageDown)]),
    row_of(HAND, Act::Slot(0), "slot_1", "Hotbar 1", &[key(KeyCode::Digit1)]),
    row_of(HAND, Act::Slot(1), "slot_2", "Hotbar 2", &[key(KeyCode::Digit2)]),
    row_of(HAND, Act::Slot(2), "slot_3", "Hotbar 3", &[key(KeyCode::Digit3)]),
    row_of(HAND, Act::Slot(3), "slot_4", "Hotbar 4", &[key(KeyCode::Digit4)]),
    row_of(HAND, Act::Slot(4), "slot_5", "Hotbar 5", &[key(KeyCode::Digit5)]),
    row_of(HAND, Act::Slot(5), "slot_6", "Hotbar 6", &[key(KeyCode::Digit6)]),
    row_of(HAND, Act::Slot(6), "slot_7", "Hotbar 7", &[key(KeyCode::Digit7)]),
    row_of(HAND, Act::Slot(7), "slot_8", "Hotbar 8", &[key(KeyCode::Digit8)]),
    row_of(HAND, Act::EmptyHand, "empty_hand", "Empty hand", &[key(KeyCode::Digit9)]),
    row_of(HAND, Act::NextPage, "next_page", "Next page", &[key(KeyCode::KeyQ)]),
    row_of(HAND, Act::LastPage, "last_page", "Page before", &[Bind::shift(KeyCode::KeyQ)]),
    row_of(HAND, Act::Flashlight, "flashlight", "Flashlight", &[key(KeyCode::KeyL)]),
    row_of(REST, Act::Use, "use", "Use", &[key(KeyCode::KeyE)]),
    row_of(REST, Act::Inventory, "inventory", "Inventory", &[key(KeyCode::KeyI)]),
    row_of(REST, Act::Make, "make", "Make things", &[key(KeyCode::KeyK)]),
    row_of(REST, Act::Goals, "goals", "Goals", &[key(KeyCode::KeyJ)]),
    row_of(REST, Act::Settle, "settle", "Set into world", &[key(KeyCode::KeyG)]),
    row_of(REST, Act::Chat, "chat", "Chat", &[key(KeyCode::KeyT), key(KeyCode::Enter)]),
    row_of(REST, Act::Players, "players", "Player list", &[key(KeyCode::Tab)]),
    row_of(REST, Act::View, "view", "Change view", &[key(KeyCode::F5)]),
    row_of(REST, Act::Debug, "debug", "Where am I", &[key(KeyCode::F3)]),
    row_of(REST, Act::Mute, "mute", "Sound on or off", &[key(KeyCode::KeyM)]),
    row_of(REST, Act::Fullscreen, "fullscreen", "Fullscreen", &[key(KeyCode::F11)]),
    row_of(REST, Act::Report, "report", "Report a problem", &[key(KeyCode::F2)]),
];

fn at(act: Act) -> usize {
    (ROWS.iter().position(|r| r.act == act)).expect("every action is listed")
}

fn row(act: Act) -> &'static Row {
    &ROWS[at(act)]
}

/// Every action, with the group it's listed in.
pub fn all() -> impl Iterator<Item = (&'static str, Act)> {
    ROWS.iter().map(|r| (r.group, r.act))
}

/// The most keys an action can have.
pub const MOST: usize = 4;

/// An action's keys: a list that can be copied, as the options are.
#[derive(Clone, Copy, Debug)]
struct Binds {
    all: [Bind; MOST],
    n: usize,
}

impl Binds {
    const NONE: Self = Self {
        all: [key(KeyCode::Escape); MOST],
        n: 0,
    };

    /// The first `MOST` of them.
    fn new(from: impl IntoIterator<Item = Bind>) -> Self {
        let mut out = Self::NONE;
        for b in from.into_iter().take(MOST) {
            out.all[out.n] = b;
            out.n += 1;
        }
        out
    }
}

impl std::ops::Deref for Binds {
    type Target = [Bind];

    fn deref(&self) -> &[Bind] {
        &self.all[..self.n]
    }
}

impl PartialEq for Binds {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Binds {}

/// The keys of each action, the one that hints name first. No two that could
/// be meant by the same press have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bindings([Binds; ROWS.len()]);

impl Default for Bindings {
    fn default() -> Self {
        Self(std::array::from_fn(|i| {
            Binds::new(ROWS[i].first.iter().copied())
        }))
    }
}

/// What the player's told of an action without a key.
const NONE: &str = "(no key)";

/// Whether `act` having `bind` and `other` having `theirs` could both be
/// meant by one press.
fn clash(act: Act, bind: Bind, other: Act, theirs: Bind) -> bool {
    other != act && theirs.on == bind.on && (theirs == bind || act.moves() || other.moves())
}

impl Bindings {
    pub fn of(&self, act: Act) -> &[Bind] {
        &self.0[at(act)]
    }

    /// Whether they're what they are at first.
    pub fn is_first(&self, act: Act) -> bool {
        self.of(act) == Self::first(act)
    }

    pub fn first(act: Act) -> &'static [Bind] {
        row(act).first
    }

    /// Every key there is, with what it does.
    fn each(&self) -> impl Iterator<Item = (Act, Bind)> {
        (ROWS.iter().zip(&self.0)).flat_map(|(r, all)| all.iter().map(|&b| (r.act, b)))
    }

    /// What pressing `on` does with `held` held: Control C is something
    /// else than C, but Control 1 is 1.
    pub fn find(&self, on: On, held: Mods) -> Option<Act> {
        self.each()
            .filter(|(_, b)| b.on == on && (!b.control || held.control) && (!b.shift || held.shift))
            .max_by_key(|(_, b)| b.mods())
            .map(|(act, _)| act)
    }

    /// All that `on` does, with whatever's held: what ends as it's let go.
    pub fn all_on(&self, on: On) -> Vec<Act> {
        let mut all: Vec<Act> = (self.each().filter(|(_, b)| b.on == on))
            .map(|(act, _)| act)
            .collect();
        // (Those of one action are side by side.)
        all.dedup();
        all
    }

    /// The others that could be meant by `bind` too, if `act` had it.
    pub fn clashes(&self, act: Act, bind: Bind) -> Vec<Act> {
        let mut all: Vec<Act> = (self.each())
            .filter(|&(other, theirs)| clash(act, bind, other, theirs))
            .map(|(other, _)| other)
            .collect();
        all.dedup();
        all
    }

    /// Have `bind` be free for `act`: whatever clashes with that goes
    /// without it.
    pub fn free(&mut self, act: Act, bind: Bind) {
        for (r, all) in ROWS.iter().zip(&mut self.0) {
            let kept = |&theirs: &Bind| !clash(act, bind, r.act, theirs);
            *all = Binds::new(all.iter().copied().filter(kept));
        }
    }

    /// Give `act` these keys. Whatever else has them has to be dealt with
    /// first (`clashes`, `free`).
    pub fn set(&mut self, act: Act, binds: &[Bind]) {
        self.0[at(act)] = Binds::new(binds.iter().copied());
    }

    /// Give `act` a key besides those it has, if it hasn't the most already.
    pub fn add(&mut self, act: Act, bind: Bind) {
        let all = &mut self.0[at(act)];
        if !all.contains(&bind) {
            *all = Binds::new(all.iter().copied().chain([bind]));
        }
    }

    /// Those without a key.
    pub fn without(&self) -> impl Iterator<Item = Act> {
        (ROWS.iter().zip(&self.0)).filter_map(|(r, all)| all.is_empty().then_some(r.act))
    }

    /// Its key, as hints say it: "E", "Control V". The first, if it has
    /// several.
    pub fn name(&self, act: Act) -> String {
        (self.of(act).first()).map_or(NONE.into(), |b| b.shown())
    }

    /// The same, where a mouse button is what it does: "right click".
    pub fn click(&self, act: Act) -> String {
        match self.of(act).first() {
            Some(b) if b.mods() == 0 && b.on == On::Mouse(MouseButton::Left) => "left click".into(),
            Some(b) if b.mods() == 0 && b.on == On::Mouse(MouseButton::Right) => {
                "right click".into()
            }
            _ => self.name(act),
        }
    }

    /// The same, to be held: "the right mouse button".
    pub fn held(&self, act: Act) -> String {
        match self.click(act).as_str() {
            "left click" => "the left mouse button".into(),
            "right click" => "the right mouse button".into(),
            _ => self.name(act),
        }
    }

    /// What a climber holds on with: either button of the mouse.
    pub fn grip(&self) -> String {
        let (one, other) = (self.held(Act::Break), self.held(Act::Place));
        if one.ends_with("mouse button") && other.ends_with("mouse button") {
            return "a mouse button".into();
        }
        format!("{one} or {other}")
    }

    /// The four that get one about: "W A S D".
    pub fn ways(&self) -> String {
        let four = [Act::Forward, Act::Left, Act::Back, Act::Right].map(|a| self.name(a));
        if four.iter().all(|n| n.starts_with("Arrow ")) {
            return "the arrow keys".into();
        }
        let short = four.iter().all(|n| n.len() == 1);
        four.join(if short { " " } else { ", " })
    }
}

/// Only what's been changed is written, so that who changed nothing gets
/// what later versions start with.
impl Serialize for Bindings {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_map(
            (ROWS.iter().zip(&self.0))
                .filter(|(r, all)| ***all != *r.first)
                .map(|(r, all)| (r.saved, all.iter().map(|b| b.saved()).collect::<Vec<_>>())),
        )
    }
}

/// The player's own keys for `r` in `kept`, if it says any that make sense.
/// Up to 0.5.0 an action had one, written without a list, or "" for none.
fn own(kept: &serde_json::Value, r: &Row) -> Option<Vec<Bind>> {
    let fits = |b: &Bind| b.mods() == 0 || !r.act.moves();
    let read = |v: &serde_json::Value| v.as_str().and_then(Bind::read).filter(fits);
    match kept.get(r.saved)? {
        serde_json::Value::String(none) if none.is_empty() => Some(Vec::new()),
        serde_json::Value::Array(all) => {
            let good: Vec<Bind> = all.iter().filter_map(read).take(MOST).collect();
            (all.is_empty() || !good.is_empty()).then_some(good)
        }
        one => read(one).map(|b| vec![b]),
    }
}

/// Up to 0.5.0 chat's second key was an action of its own, "chat_too". What
/// chat has by a file from then: the player's own keys, and those that are
/// as they were at first.
fn old_chat(kept: &serde_json::Value) -> Option<(Vec<Bind>, Vec<Bind>)> {
    let (chat, too) = (kept.get("chat"), kept.get("chat_too"));
    if chat.is_some_and(|v| v.is_array()) || (chat.is_none() && too.is_none()) {
        return None;
    }
    let (mut mine, mut first) = (Vec::new(), Vec::new());
    for (said, was) in [(chat, KeyCode::KeyT), (too, KeyCode::Enter)] {
        match said.and_then(|v| v.as_str()) {
            Some("") => {}
            said => match said.and_then(Bind::read) {
                Some(b) => mine.push(b),
                None => first.push(key(was)),
            },
        }
    }
    Some((mine, first))
}

/// Whatever's written there it's read: what makes no sense is as at first.
impl<'de> Deserialize<'de> for Bindings {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let kept = serde_json::Value::deserialize(from)?;
        let mut all = Self([Binds::NONE; ROWS.len()]);
        let mut rest: Vec<(Act, Vec<Bind>)> = Vec::new();
        for r in &ROWS {
            let old = (r.act == Act::Chat).then(|| old_chat(&kept)).flatten();
            let (mine, first) = match old {
                Some(both) => both,
                None => match own(&kept, r) {
                    Some(mine) => (mine, Vec::new()),
                    None => (Vec::new(), r.first.to_vec()),
                },
            };
            let some = !mine.is_empty();
            for b in mine {
                if all.clashes(r.act, b).is_empty() {
                    all.add(r.act, b);
                }
            }
            let taken = some && all.of(r.act).is_empty();
            rest.push((r.act, if taken { r.first.to_vec() } else { first }));
        }
        // The player's own go first: another whose key one of them has is
        // without, which the menu shows.
        for (act, first) in rest {
            for b in first {
                if all.clashes(act, b).is_empty() {
                    all.add(act, b);
                }
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Mods = Mods {
        control: false,
        shift: false,
    };
    const CONTROL: Mods = Mods {
        control: true,
        shift: false,
    };
    const SHIFT: Mods = Mods {
        control: false,
        shift: true,
    };

    fn on(code: KeyCode) -> On {
        code.into()
    }

    fn read(json: &str) -> Bindings {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn every_action_is_listed_once_with_a_key_nothing_else_has() {
        let keys = Bindings::default();
        for (i, r) in ROWS.iter().enumerate() {
            assert_eq!((at(r.act), r.act.label()), (i, r.label));
            assert!((1..=MOST).contains(&r.first.len()));
            for &b in r.first {
                assert_eq!(keys.clashes(r.act, b), [], "{:?}", r.act);
                assert_eq!(Bind::read(&b.saved()), Some(b));
                assert!(b.mods() == 0 || !r.act.moves());
            }
            assert_eq!(ROWS.iter().filter(|o| o.saved == r.saved).count(), 1);
        }
        // Listed group by group.
        let mut groups: Vec<_> = all().map(|a| a.0).collect();
        groups.dedup();
        assert_eq!(groups, [ABOUT, BUILD, PLANS, HAND, REST]);
    }

    #[test]
    fn every_key_has_a_name_of_its_own_that_the_font_can_write() {
        for (i, k) in KEYS.iter().enumerate() {
            assert_eq!(On::read(k.1), Some(On::Key(k.0)));
            assert!(k.2.chars().all(|c| c.is_ascii_graphic() || c == ' '));
            assert!(!KEYS[..i].iter().any(|o| o.0 == k.0 || o.2 == k.2), "{k:?}");
        }
        assert_eq!(on(KeyCode::ShiftRight).shown(), "Shift");
        assert_eq!(On::read("Escape"), None, "that's the menu's");
        let side = On::Mouse(MouseButton::Other(9));
        assert_eq!(On::read(&side.saved()), Some(side));
        assert!(on(KeyCode::F11).is_apart() && !on(KeyCode::KeyF).is_apart());
    }

    #[test]
    fn what_is_held_with_a_key_only_matters_if_something_wants_it() {
        let keys = Bindings::default();
        let find = |code: KeyCode, held| keys.find(code.into(), held);
        assert_eq!(find(KeyCode::KeyC, NOTHING), Some(Act::NextColour));
        assert_eq!(find(KeyCode::KeyC, CONTROL), Some(Act::Copy));
        assert_eq!(find(KeyCode::KeyC, SHIFT), Some(Act::NextColour));
        assert_eq!(find(KeyCode::KeyQ, SHIFT), Some(Act::LastPage));
        assert_eq!(find(KeyCode::KeyQ, CONTROL), Some(Act::NextPage));
        assert_eq!(find(KeyCode::KeyW, CONTROL), Some(Act::Forward));
        assert_eq!(find(KeyCode::Tab, SHIFT), Some(Act::Players));
        assert_eq!(find(KeyCode::Comma, NOTHING), None);
        assert_eq!(find(KeyCode::Escape, NOTHING), None);
        let left = On::Mouse(MouseButton::Left);
        assert_eq!(keys.find(left, CONTROL), Some(Act::Break));
    }

    #[test]
    fn getting_about_shares_its_keys_with_nothing_whatever_is_held() {
        let keys = Bindings::default();
        let chord = Bind::control(KeyCode::KeyW);
        assert_eq!(keys.clashes(Act::Mute, chord), [Act::Forward]);
        // Nor may it take one that means something else with Control.
        assert_eq!(
            keys.clashes(Act::Forward, key(KeyCode::KeyC)),
            [Act::NextColour, Act::Copy]
        );
        assert_eq!(keys.clashes(Act::Mute, Bind::shift(KeyCode::KeyC)), []);
    }

    #[test]
    fn only_what_is_changed_is_kept() {
        let mut keys = Bindings::default();
        assert_eq!(serde_json::to_string(&keys).unwrap(), "{}");
        keys.set(Act::Use, &[key(KeyCode::Comma)]);
        keys.set(Act::Copy, &[Bind::shift(KeyCode::Insert), key(KeyCode::F7)]);
        keys.set(Act::Mute, &[]);
        let kept = serde_json::to_string(&keys).unwrap();
        assert_eq!(
            kept,
            r#"{"copy":["Shift+Insert","F7"],"use":["Comma"],"mute":[]}"#
        );
        assert_eq!(read(&kept), keys);
        assert_eq!(keys.without().collect::<Vec<_>>(), [Act::Mute]);
    }

    #[test]
    fn nonsense_among_the_keys_is_as_at_first() {
        let first = Bindings::default();
        for odd in [
            "{}",
            "null",
            "[3]",
            r#""KeyE""#,
            r#"{"use":[5,"Nope"],"undo":[["KeyA"]]}"#,
            r#"{"use":5,"dance":"Comma"}"#,
            r#"{"use":"Escape","undo":"Hyper+KeyZ","redo":"KeyÄ","forward":"Control+Comma"}"#,
        ] {
            assert_eq!(read(odd), first, "{odd}");
        }
        assert_eq!(
            read(r#"{"use":"Comma","undo":"Nope"}"#).find(on(KeyCode::Comma), NOTHING),
            Some(Act::Use)
        );
    }

    #[test]
    fn two_never_come_out_of_the_file_with_one_key() {
        // As a later version's new action would find its key taken.
        let keys = read(r#"{"use":"KeyM"}"#);
        assert_eq!(keys.find(on(KeyCode::KeyM), NOTHING), Some(Act::Use));
        assert_eq!(keys.of(Act::Mute), []);
        // Of two the first has it, and the other's as it was.
        let keys = read(r#"{"undo":"Comma","use":"Comma"}"#);
        assert_eq!(keys.find(on(KeyCode::Comma), NOTHING), Some(Act::Undo));
        assert_eq!(keys.of(Act::Use), [key(KeyCode::KeyE)]);
        // Two that changed places are both the player's own.
        let keys = read(r#"{"use":"KeyG","settle":"KeyE"}"#);
        assert_eq!(
            (keys.name(Act::Use), keys.name(Act::Settle)),
            ("G".into(), "E".into())
        );
    }

    #[test]
    fn hints_say_the_key_there_is() {
        let mut keys = Bindings::default();
        assert_eq!(keys.name(Act::Paste), "Control V");
        assert_eq!(keys.click(Act::Place), "right click");
        assert_eq!(keys.held(Act::Break), "the left mouse button");
        assert_eq!(keys.grip(), "a mouse button");
        assert_eq!(keys.ways(), "W A S D");
        assert_eq!(keys.name(Act::Chat), "T", "the first");
        keys.set(Act::Chat, &[]);
        assert_eq!(keys.name(Act::Chat), NONE);
        keys.set(Act::Place, &[key(KeyCode::KeyK)]);
        assert_eq!(keys.grip(), "the left mouse button or K");
        keys.set(Act::Left, &[key(KeyCode::ArrowLeft)]);
        assert_eq!(keys.ways(), "W, Arrow left, S, D");
    }

    #[test]
    fn any_of_an_actions_keys_does_it() {
        let mut keys = Bindings::default();
        for code in [KeyCode::KeyT, KeyCode::Enter] {
            assert_eq!(keys.find(on(code), NOTHING), Some(Act::Chat));
            assert_eq!(keys.all_on(on(code)), [Act::Chat]);
        }
        keys.add(Act::Forward, key(KeyCode::F7));
        keys.add(Act::Forward, key(KeyCode::F7));
        assert_eq!(keys.of(Act::Forward).len(), 2);
        assert_eq!(keys.find(on(KeyCode::F7), CONTROL), Some(Act::Forward));
        // Taking one leaves the other.
        keys.free(Act::Mute, key(KeyCode::KeyT));
        assert_eq!(keys.of(Act::Chat), [key(KeyCode::Enter)]);
        for code in [KeyCode::F8, KeyCode::F9, KeyCode::F10] {
            keys.add(Act::Forward, key(code));
        }
        assert_eq!(keys.of(Act::Forward).len(), MOST);
        let kept = serde_json::to_string(&keys).unwrap();
        assert_eq!(read(&kept), keys);
    }

    #[test]
    fn keys_kept_by_0_5_0_are_read() {
        let chat = |json: &str| -> Vec<String> {
            (read(json).of(Act::Chat).iter().map(|b| b.shown())).collect()
        };
        assert_eq!(chat(r#"{"use":"Comma"}"#), ["T", "Enter"]);
        assert_eq!(chat(r#"{"chat":"Comma"}"#), [",", "Enter"]);
        assert_eq!(chat(r#"{"chat_too":"Comma"}"#), [",", "T"]);
        assert_eq!(chat(r#"{"chat":""}"#), ["Enter"]);
        assert_eq!(chat(r#"{"chat_too":""}"#), ["T"]);
        assert!(chat(r#"{"chat":"","chat_too":""}"#).is_empty());
        // Somebody's own key goes before what chat had at first.
        let keys = read(r#"{"chat_too":"Comma","mute":"KeyT"}"#);
        assert_eq!(keys.of(Act::Chat), [key(KeyCode::Comma)]);
        assert_eq!(keys.of(Act::Mute), [key(KeyCode::KeyT)]);
        assert_eq!(read(r#"{"mute":""}"#).of(Act::Mute), []);
        // Written by this version, one key is all it has.
        assert_eq!(chat(r#"{"chat":["Comma"]}"#), [","]);
    }
}
