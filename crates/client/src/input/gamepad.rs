//! Gamepads (§5.3), read through gilrs natively and in the browser, for
//! the key sensors of the vehicle being driven: buttons hold like keys,
//! sticks and triggers say how far they're pushed. The gamepad last used
//! is the one read. On foot it walks and works tools
//! (`FlyController::set_pad`).

use brickstead_common::power::{Input, Key};
use gilrs::{Axis, Button, GamepadId, Gilrs, MappingSource};

/// How far from the middle a stick (or trigger) must go before it reads
/// as pushed at all; past that it reads from 0 again.
const DEAD: f32 = 0.12;
/// How far a stick or trigger must be pushed to pick it in a key sensor's
/// settings.
const PICK: i8 = 60;

/// The buttons, and the keys they are to key sensors.
const BUTTONS: [(Button, Key); 14] = [
    (Button::South, Key::PAD_A),
    (Button::East, Key::PAD_B),
    (Button::West, Key::PAD_X),
    (Button::North, Key::PAD_Y),
    (Button::LeftTrigger, Key::PAD_LB),
    (Button::RightTrigger, Key::PAD_RB),
    (Button::Select, Key::PAD_BACK),
    (Button::Start, Key::PAD_START),
    (Button::LeftThumb, Key::PAD_L3),
    (Button::RightThumb, Key::PAD_R3),
    (Button::DPadUp, Key::PAD_UP),
    (Button::DPadDown, Key::PAD_DOWN),
    (Button::DPadLeft, Key::PAD_LEFT),
    (Button::DPadRight, Key::PAD_RIGHT),
];

/// What every gamepad has, and flight sticks don't.
const REGULAR: [Button; 3] = [Button::South, Button::East, Button::Start];

/// The sticks' axes, by their place in [`Input::axes`].
const STICKS: [(Axis, usize); 4] = [
    (Axis::LeftStickX, Input::LEFT_X),
    (Axis::LeftStickY, Input::LEFT_Y),
    (Axis::RightStickX, Input::RIGHT_X),
    (Axis::RightStickY, Input::RIGHT_Y),
];

/// A stick or trigger at `v` (-1 to 1) as a percentage, its dead middle
/// taken out.
fn percent(v: f32) -> i8 {
    let a = ((v.abs() - DEAD) / (1.0 - DEAD)).clamp(0.0, 1.0);
    (a * v.signum() * 100.0).round() as i8
}

/// What a gamepad pushed past [`PICK`] or pressed in `now` that it
/// hadn't in `was`: the first such, as a key sensor would read it (a
/// stick by the half it was pushed to).
fn picked(was: &Input, now: &Input) -> Option<Key> {
    if let Some(&(_, k)) = BUTTONS
        .iter()
        .find(|(_, k)| now.keys & k.bit() != 0 && was.keys & k.bit() == 0)
    {
        return Some(k);
    }
    let halves = [
        (Input::LEFT_X, Key::LEFT_RIGHT, Key::LEFT_LEFT),
        (Input::LEFT_Y, Key::LEFT_UP, Key::LEFT_DOWN),
        (Input::RIGHT_X, Key::RIGHT_RIGHT, Key::RIGHT_LEFT),
        (Input::RIGHT_Y, Key::RIGHT_UP, Key::RIGHT_DOWN),
    ];
    for (i, plus, minus) in halves {
        let (a, b) = (was.axes[i], now.axes[i]);
        if b >= PICK && a < PICK {
            return Some(plus);
        }
        if b <= -PICK && a > -PICK {
            return Some(minus);
        }
    }
    for (i, k) in [
        (Input::LEFT_TRIGGER, Key::LEFT_TRIGGER),
        (Input::RIGHT_TRIGGER, Key::RIGHT_TRIGGER),
    ] {
        if now.axes[i] >= PICK && was.axes[i] < PICK {
            return Some(k);
        }
    }
    None
}

pub struct Pads {
    /// None if gamepads can't be read here.
    gilrs: Option<Gilrs>,
    /// The gamepad last used.
    active: Option<GamepadId>,
    /// What it holds, as of the last poll.
    now: Input,
    /// Whether it's laid out as gamepads are.
    regular: bool,
}

impl Pads {
    pub fn new() -> Self {
        let gilrs = Gilrs::new()
            .map_err(|e| log::warn!("no gamepads: {e}"))
            .ok();
        Self {
            gilrs,
            active: None,
            now: Input::default(),
            regular: false,
        }
    }

    /// Catch up with the gamepads. Returns what was newly pressed or
    /// pushed, to set a key sensor to.
    pub fn poll(&mut self) -> Option<Key> {
        let g = self.gilrs.as_mut()?;
        while let Some(ev) = g.next_event() {
            if !matches!(ev.event, gilrs::EventType::Disconnected) {
                self.active = Some(ev.id);
            } else if self.active == Some(ev.id) {
                self.active = None;
            }
        }
        let id = self
            .active
            .or_else(|| g.gamepads().next().map(|(id, _)| id));
        self.regular = id.is_some_and(|id| {
            let pad = g.gamepad(id);
            pad.mapping_source() == MappingSource::SdlMappings
                || REGULAR.iter().all(|&b| pad.button_code(b).is_some())
        });
        let now = match id.map(|id| g.gamepad(id)).filter(|p| p.is_connected()) {
            Some(pad) => {
                let mut input = Input::default();
                for (b, k) in BUTTONS {
                    if pad.is_pressed(b) {
                        input.keys |= k.bit();
                    }
                }
                for (a, i) in STICKS {
                    input.axes[i] = percent(pad.value(a));
                }
                let trigger =
                    |b: Button| percent(pad.button_data(b).map_or(0.0, |d| d.value()).max(0.0));
                input.axes[Input::LEFT_TRIGGER] = trigger(Button::LeftTrigger2);
                input.axes[Input::RIGHT_TRIGGER] = trigger(Button::RightTrigger2);
                input
            }
            None => Input::default(),
        };
        let was = std::mem::replace(&mut self.now, now);
        picked(&was, &now)
    }

    /// As if a gamepad held these.
    #[cfg(test)]
    pub fn hold(&mut self, keys: u64) {
        (self.gilrs, self.regular, self.now.keys) = (None, true, keys);
    }

    /// What the gamepad holds now.
    pub fn input(&self) -> Input {
        self.now
    }

    /// The same for going about on foot: nothing from a flight stick or a
    /// wheel, whose throttle or pedals, left wherever they are, would keep
    /// turning the view.
    pub fn on_foot(&self) -> Input {
        if self.regular {
            self.now
        } else {
            Input::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stick's dead middle reads 0, and past it the rest of the way
    /// reads 0 to 100%.
    #[test]
    fn sticks_have_a_dead_middle() {
        assert_eq!(percent(0.1), 0);
        assert_eq!(percent(-0.1), 0);
        assert_eq!(percent(1.0), 100);
        assert_eq!(percent(-1.0), -100);
        assert_eq!(percent(0.56), 50);
    }

    /// Pressing a button or pushing a stick far picks it; holding it
    /// doesn't again.
    #[test]
    fn new_presses_pick() {
        let idle = Input::default();
        let a = Input::keys(Key::PAD_A.bit());
        assert_eq!(picked(&idle, &a), Some(Key::PAD_A));
        assert_eq!(picked(&a, &a), None);
        let mut left = idle;
        left.axes[Input::LEFT_X] = -80;
        assert_eq!(picked(&idle, &left), Some(Key::LEFT_LEFT));
        assert_eq!(picked(&left, &left), None);
        let mut up = idle;
        up.axes[Input::RIGHT_Y] = 90;
        assert_eq!(picked(&idle, &up), Some(Key::RIGHT_UP));
        let mut rt = idle;
        rt.axes[Input::RIGHT_TRIGGER] = 100;
        assert_eq!(picked(&idle, &rt), Some(Key::RIGHT_TRIGGER));
    }
}
