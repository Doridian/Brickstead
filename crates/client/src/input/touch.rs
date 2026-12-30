//! Playing by touch: a stick under the left thumb, buttons under the right
//! one, and a drag anywhere else looks round. What fingers do comes out as a
//! gamepad's stick and buttons do, so walking, flying and driving all go by
//! it. Menus and panels take the first finger as the mouse (`app/fingers.rs`).

use brickstead_common::power::{Input, Key};
use glam::Vec2;

use crate::input::bindings::Act;
use crate::ui::inventory::Rect;
use crate::ui::{self, UiRect};

/// What's on the screen to press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pad {
    Break,
    Place,
    Jump,
    Down,
    Use,
    Turn,
    Fly,
    Undo,
    Ways,
    Bag,
    Chat,
    Menu,
}

impl Pad {
    /// The action it stands for when that's what a key would do, too.
    pub fn act(self) -> Option<Act> {
        match self {
            Pad::Break => Some(Act::Break),
            Pad::Place => Some(Act::Place),
            Pad::Turn => Some(Act::Turn),
            _ => None,
        }
    }

    fn label(self, walking: bool, lamps: bool) -> &'static str {
        match self {
            Pad::Fly if lamps => "Lights",
            Pad::Break => "Break",
            Pad::Place => "Place",
            Pad::Jump if walking => "Jump",
            Pad::Jump => "Up",
            Pad::Down => "Down",
            Pad::Use => "Use",
            Pad::Turn => "Turn",
            Pad::Fly if walking => "Fly",
            Pad::Fly => "Walk",
            Pad::Undo => "Undo",
            Pad::Ways => "Build",
            Pad::Bag => "Bricks",
            Pad::Chat => "Chat",
            Pad::Menu => "Menu",
        }
    }
}

/// Along the top, from its right end; and by the right thumb, by column
/// from the right edge and row from the bottom.
const TOP: [Pad; 6] = [
    Pad::Menu,
    Pad::Chat,
    Pad::Bag,
    Pad::Ways,
    Pad::Undo,
    Pad::Fly,
];
const THUMB: [(Pad, u8, u8); 6] = [
    (Pad::Place, 0, 0),
    (Pad::Break, 1, 0),
    (Pad::Jump, 0, 1),
    (Pad::Down, 1, 1),
    (Pad::Use, 0, 2),
    (Pad::Turn, 1, 2),
];

/// The hotbar, as the overlay draws it (`overlay.wgsl`): a cell's size, the
/// gap between two, and how far it is off the bottom.
pub const SLOT: f32 = 56.0;
pub const GAP: f32 = 6.0;
pub const MARGIN: f32 = 14.0;

/// How far a finger may slip and still only tap, by a button's size.
const SLIP: f32 = 0.2;
/// How far a drag over the shorter side of the screen turns the view, in
/// radians.
const SWEEP: f32 = 2.2;

/// What a finger's on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    /// The stick, whose middle is where it was put down.
    Stick(Vec2),
    /// The view.
    View,
    Pad(Pad),
    /// The hotbar.
    Slot,
    /// A menu or panel.
    Menu {
        from: Vec2,
        slipped: bool,
    },
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    id: u64,
    on: On,
    at: Vec2,
}

/// What came of a finger, for the game to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Nothing,
    Press(Pad),
    Release(Pad),
    Slot(usize),
    /// Turn the view, to the left and up, in radians.
    Look(f32, f32),
}

/// What came of a finger in a menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InMenu {
    Down,
    /// Moved, by so much.
    Drag(Vec2),
    /// Lifted where it was put down.
    Tap,
    /// Lifted elsewhere.
    Up,
    Nothing,
}

#[derive(Default)]
pub struct Touch {
    /// Whether that's how it's played: from the first touch until a mouse
    /// is clicked.
    pub on: bool,
    /// Nobody flies in survival: there's no button for it then.
    pub grounded: bool,
    /// They drive something whose lamps go by a key: the button for flying is
    /// that then.
    pub lamps: bool,
    /// Who only looks on has the buttons for that, and no hotbar.
    pub looks_on: bool,
    /// How it's built, as its button says.
    pub way: &'static str,
    fingers: Vec<Finger>,
}

/// Whether this is a device played by touch, before it's been touched.
pub fn first() -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let coarse = |w: web_sys::Window| w.match_media("(pointer: coarse)").ok()?;
        web_sys::window()
            .and_then(coarse)
            .is_some_and(|m| m.matches())
    }
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Have the browser ask for some text, as phones only show their keyboard
/// for fields of its own.
pub fn ask(what: &str, now: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()?
        .prompt_with_message_and_default(what, now)
        .ok()?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (what, now);
        None
    }
}

/// How wide a button is on a screen `size`.
fn button(size: Vec2) -> f32 {
    (size.min_element() * 0.135).clamp(40.0, 130.0)
}

/// The lowest the buttons go: over the hotbar if they'd be on it.
fn floor(size: Vec2, slots: usize) -> f32 {
    let b = button(size);
    let bar = slots as f32 * (SLOT + GAP);
    if (size.x - bar) / 2.0 > 2.6 * b {
        size.y - MARGIN
    } else {
        size.y - 2.0 * MARGIN - SLOT
    }
}

fn pads(size: Vec2, slots: usize) -> impl Iterator<Item = (Pad, Rect)> {
    let b = button(size);
    let step = b * 1.15;
    let (right, bottom) = (size.x - MARGIN - b, floor(size, slots) - b);
    let top = TOP.into_iter().enumerate().map(move |(k, p)| {
        let min = Vec2::new(right - k as f32 * step, MARGIN);
        let size = Vec2::new(b, b * 0.7);
        (p, Rect { min, size })
    });
    let thumb = THUMB.into_iter().map(move |(p, x, y)| {
        let min = Vec2::new(right - x as f32 * step, bottom - y as f32 * step);
        let size = Vec2::splat(b);
        (p, Rect { min, size })
    });
    top.chain(thumb)
}

/// How far down a screen `size` the buttons along its top reach.
pub fn under_the_top(size: Vec2) -> f32 {
    MARGIN + button(size) * 0.7 + GAP
}

/// How far down a screen `size` the buttons along its top go.
pub fn under_top(size: Vec2) -> f32 {
    MARGIN + button(size) * 0.7
}

/// How far across a screen `size` there's room beside the thumb's buttons.
pub fn left_of_buttons(size: Vec2, slots: usize) -> f32 {
    let thumb = |p: &Pad| THUMB.iter().any(|t| t.0 == *p);
    pads(size, slots)
        .filter(|(p, _)| thumb(p))
        .map(|(_, r)| r.min.x)
        .fold(size.x, f32::min)
}

/// The cell of a hotbar of `slots` at `at`.
pub fn slot(size: Vec2, slots: usize, at: Vec2) -> Option<usize> {
    let left = (size.x - slots as f32 * (SLOT + GAP) + GAP) / 2.0;
    let top = size.y - MARGIN - SLOT;
    // (Whoever aims at one gets the nearest, a little over its edge.)
    let k = ((at.x - left + GAP / 2.0) / (SLOT + GAP)).floor();
    (at.y > top - 2.0 * GAP && k >= 0.0 && k < slots as f32).then_some(k as usize)
}

/// Where the stick rests when no thumb's on it.
fn rest(size: Vec2, slots: usize) -> Vec2 {
    let r = button(size) * 1.1;
    Vec2::new(MARGIN + r * 1.3, floor(size, slots) - r * 1.3)
}

impl Touch {
    pub fn new() -> Self {
        Self {
            on: first(),
            ..Self::default()
        }
    }

    /// A finger put down at `at` while playing.
    pub fn down(&mut self, id: u64, at: Vec2, size: Vec2, slots: usize) -> Did {
        self.fingers.retain(|f| f.id != id);
        let pad = (self.pads(size, slots)).find(|(_, r)| r.contains(at));
        let stick = |f: &Finger| matches!(f.on, On::Stick(_));
        let (on, did) = if let Some((p, _)) = pad {
            (On::Pad(p), Did::Press(p))
        } else if let Some(k) = slot(size, slots, at).filter(|_| !self.looks_on) {
            (On::Slot, Did::Slot(k))
        } else if at.x < size.x * 0.4 && at.y > size.y * 0.35 && !self.fingers.iter().any(stick) {
            (On::Stick(at), Did::Nothing)
        } else {
            (On::View, Did::Nothing)
        };
        self.fingers.push(Finger { id, on, at });
        did
    }

    pub fn moved(&mut self, id: u64, at: Vec2, size: Vec2) -> Did {
        let Some(f) = self.fingers.iter_mut().find(|f| f.id == id) else {
            return Did::Nothing;
        };
        let by = at - std::mem::replace(&mut f.at, at);
        match f.on {
            // (From a button too: holding Break while looking round.)
            On::View | On::Pad(_) => {
                let turn = by * SWEEP / size.min_element();
                Did::Look(-turn.x, -turn.y)
            }
            _ => Did::Nothing,
        }
    }

    pub fn up(&mut self, id: u64) -> Did {
        let Some(k) = self.fingers.iter().position(|f| f.id == id) else {
            return Did::Nothing;
        };
        match self.fingers.remove(k).on {
            On::Pad(p) => Did::Release(p),
            _ => Did::Nothing,
        }
    }

    /// The same three in a menu, which goes by one finger.
    pub fn menu_down(&mut self, id: u64, at: Vec2) -> InMenu {
        self.fingers.retain(|f| matches!(f.on, On::Menu { .. }));
        if !self.fingers.is_empty() {
            return InMenu::Nothing;
        }
        let on = On::Menu {
            from: at,
            slipped: false,
        };
        self.fingers.push(Finger { id, on, at });
        InMenu::Down
    }

    pub fn menu_moved(&mut self, id: u64, at: Vec2, size: Vec2) -> InMenu {
        let Some(f) = self.fingers.iter_mut().find(|f| f.id == id) else {
            return InMenu::Nothing;
        };
        let On::Menu { from, slipped } = &mut f.on else {
            return InMenu::Nothing;
        };
        *slipped |= from.distance(at) > SLIP * button(size);
        if !*slipped {
            return InMenu::Nothing;
        }
        InMenu::Drag(at - std::mem::replace(&mut f.at, at))
    }

    pub fn menu_up(&mut self, id: u64) -> InMenu {
        let Some(k) = self.fingers.iter().position(|f| f.id == id) else {
            return InMenu::Nothing;
        };
        match self.fingers.remove(k).on {
            On::Menu { slipped: false, .. } => InMenu::Tap,
            On::Menu { .. } => InMenu::Up,
            _ => InMenu::Nothing,
        }
    }

    /// Every finger's forgotten: something else has opened.
    pub fn let_go(&mut self) {
        self.fingers.clear();
    }

    fn pads(&self, size: Vec2, slots: usize) -> impl Iterator<Item = (Pad, Rect)> + use<> {
        let (grounded, looks_on) = (self.grounded && !self.lamps, self.looks_on);
        let looks = |p| matches!(p, Pad::Menu | Pad::Chat | Pad::Jump | Pad::Down);
        pads(size, slots)
            .filter(move |p| !(grounded && p.0 == Pad::Fly) && (!looks_on || looks(p.0)))
    }

    fn holds(&self, p: Pad) -> bool {
        self.fingers.iter().any(|f| f.on == On::Pad(p))
    }

    /// How the stick's pushed: up to 1, up being +.
    fn stick(&self, size: Vec2) -> Option<(Vec2, Vec2)> {
        self.fingers.iter().find_map(|f| match f.on {
            On::Stick(from) => {
                let d = (f.at - from) / (button(size) * 1.1);
                Some((from, d.clamp_length_max(1.0)))
            }
            _ => None,
        })
    }

    /// What's held, as a gamepad would say it.
    pub fn input(&self, size: Vec2) -> Input {
        let mut input = Input::default();
        for (p, k) in [(Pad::Jump, Key::PAD_A), (Pad::Down, Key::PAD_B)] {
            if self.holds(p) {
                input.keys |= k.bit();
            }
        }
        if let Some((_, d)) = self.stick(size) {
            input.axes[Input::LEFT_X] = (d.x * 100.0) as i8;
            input.axes[Input::LEFT_Y] = (-d.y * 100.0) as i8;
            // Pushed all the way forward, it runs.
            if d.y < -0.95 {
                input.keys |= Key::PAD_L3.bit();
            }
        }
        input
    }

    /// The same for driving, where most things built go by keys.
    pub fn driving(&self, size: Vec2) -> Input {
        let mut input = self.input(size);
        let [x, y] = [Input::LEFT_X, Input::LEFT_Y].map(|k| input.axes[k]);
        for (on, k) in [
            (y > 40, Key::W),
            (y < -40, Key::S),
            (x < -40, Key::A),
            (x > 40, Key::D),
            (self.holds(Pad::Jump), Key::SPACE),
            (self.holds(Pad::Down), Key::SHIFT),
            (self.lamps && self.holds(Pad::Fly), Key::L),
        ] {
            if on {
                input.keys |= k.bit();
            }
        }
        input
    }

    /// The stick and buttons, for a screen `size` with a hotbar of `slots`.
    pub fn draw(&self, size: Vec2, slots: usize, walking: bool) -> Vec<UiRect> {
        let mut out = Vec::new();
        for (p, r) in self.pads(size, slots) {
            let held = self.holds(p);
            let label = match p {
                Pad::Ways if !self.way.is_empty() => self.way,
                _ => p.label(walking, self.lamps),
            };
            let px = (r.size.x * 0.86 / ui::text_width("Bricks", 1.0)).floor();
            let px = px.max(1.0);
            let back = if held { [0.45, 0.5, 0.62] } else { [0.05; 3] };
            out.push(UiRect::srgb(r.min, r.size, back, 0.4));
            let line = (px * 0.75).max(1.0);
            ui::outline(&mut out, r.min, r.size, line, [1.0; 3], 0.45);
            let text = Vec2::new(ui::text_width(label, px), ui::CELL.y * px);
            let at = (r.min + (r.size - text) / 2.0).floor();
            ui::text(&mut out, at, label, px, [1.0; 3]);
        }
        let r = button(size) * 1.1;
        let (at, push) = self.stick(size).unwrap_or((rest(size, slots), Vec2::ZERO));
        disc(&mut out, at, r, [0.05; 3], 0.35);
        disc(&mut out, at + push * r, r * 0.45, [0.9; 3], 0.55);
        out
    }
}

/// A round of pixel blocks, like everything here.
fn disc(out: &mut Vec<UiRect>, at: Vec2, r: f32, rgb: [f32; 3], alpha: f32) {
    const ROWS: i32 = 16;
    let h = 2.0 * r / ROWS as f32;
    for k in 0..ROWS {
        let y = (k as f32 + 0.5) * h - r;
        let half = ((r * r - y * y).sqrt() / h).round() * h;
        let min = at + Vec2::new(-half, k as f32 * h - r);
        out.push(UiRect::srgb(min, Vec2::new(2.0 * half, h), rgb, alpha));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLOTS: usize = 9;
    const SCREENS: [Vec2; 3] = [
        Vec2::new(1385.0, 640.0),
        Vec2::new(640.0, 1385.0),
        Vec2::new(960.0, 720.0),
    ];

    fn middle(p: Pad, size: Vec2) -> Vec2 {
        let (_, r) = pads(size, SLOTS).find(|(q, _)| *q == p).unwrap();
        r.centre()
    }

    #[test]
    fn nothing_lies_on_anything_else() {
        for size in SCREENS {
            let all: Vec<_> = pads(size, SLOTS).collect();
            for (k, (p, r)) in all.iter().enumerate() {
                let far = r.min + r.size;
                assert!(r.min.cmpge(Vec2::ZERO).all() && far.cmple(size).all());
                assert_eq!(slot(size, SLOTS, Vec2::new(r.min.x, far.y - 1.0)), None);
                for (q, s) in &all[k + 1..] {
                    let apart = r.min.cmpge(s.min + s.size) | s.min.cmpge(far);
                    assert!(apart.any(), "{p:?} and {q:?} on {size}");
                }
            }
            // The stick's clear of the thumb's buttons.
            let r = button(size) * 1.1;
            assert!(rest(size, SLOTS).x + r < middle(Pad::Break, size).x - button(size) / 2.0);
        }
    }

    #[test]
    fn thumbs_walk_look_and_press_at_once() {
        let size = SCREENS[0];
        let mut t = Touch::default();
        let from = rest(size, SLOTS);
        assert_eq!(t.down(1, from, size, SLOTS), Did::Nothing);
        t.moved(1, from + Vec2::new(0.0, -500.0), size);
        let i = t.input(size);
        assert_eq!((i.axes[Input::LEFT_X], i.axes[Input::LEFT_Y]), (0, 100));
        assert_eq!(i.keys, Key::PAD_L3.bit());
        // Another finger on the left looks, as the stick's taken.
        t.down(2, Vec2::new(300.0, 300.0), size, SLOTS);
        let Did::Look(left, up) = t.moved(2, Vec2::new(200.0, 300.0), size) else {
            panic!("looks");
        };
        assert!(left > 0.0 && up == 0.0);
        let jump = middle(Pad::Jump, size);
        assert_eq!(t.down(3, jump, size, SLOTS), Did::Press(Pad::Jump));
        assert!(t.input(size).keys & Key::PAD_A.bit() != 0);
        assert_eq!(t.up(3), Did::Release(Pad::Jump));
        assert!(t.driving(size).keys & Key::W.bit() != 0);
        // Driving something with lamps, the button for flying is theirs.
        for lamps in [false, true] {
            t.lamps = lamps;
            t.down(4, middle(Pad::Fly, size), size, SLOTS);
            assert_eq!(t.driving(size).keys & Key::L.bit() != 0, lamps);
            t.up(4);
        }
        t.up(1);
        assert_eq!(t.input(size), Input::default());
    }

    #[test]
    fn the_hotbar_is_tapped() {
        for size in SCREENS {
            let y = size.y - MARGIN - SLOT / 2.0;
            let left = (size.x - SLOTS as f32 * (SLOT + GAP) + GAP) / 2.0;
            for k in 0..SLOTS {
                let x = left + k as f32 * (SLOT + GAP) + SLOT / 2.0;
                let did = Touch::default().down(1, Vec2::new(x, y), size, SLOTS);
                assert_eq!(did, Did::Slot(k));
            }
        }
    }

    #[test]
    fn menus_tell_a_tap_from_a_drag() {
        let size = SCREENS[1];
        let mut t = Touch::default();
        let at = Vec2::splat(200.0);
        assert_eq!(t.menu_down(1, at), InMenu::Down);
        assert_eq!(t.menu_down(2, at), InMenu::Nothing, "one finger");
        assert_eq!(t.menu_moved(1, at + 3.0, size), InMenu::Nothing);
        assert_eq!(t.menu_up(1), InMenu::Tap);
        t.menu_down(1, at);
        let to = at + Vec2::new(0.0, 60.0);
        assert_eq!(t.menu_moved(1, to, size), InMenu::Drag(to - at));
        assert_eq!(t.menu_up(1), InMenu::Up);
    }
}
