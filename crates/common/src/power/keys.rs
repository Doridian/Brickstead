//! The keys and gamepad parts a key sensor can listen to.

/// A key the pilot of a vehicle can hold, which a key sensor (§5.3) can
/// be set to read: a letter, a digit, Space, Shift, Control or an arrow.
/// Its bit in [`protocol::ClientMsg::Drive`](crate::protocol)'s `keys`
/// is its code; E and T aren't among them (they get out and chat).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key(u8);

/// Each key's name, by code (none is 0: a sensor not set reads W): the
/// keyboard's, then a gamepad's buttons (from 44), then its sticks and
/// triggers (from 58), which read how far they're pushed.
const KEY_NAMES: [&str; 72] = [
    "",
    "A",
    "B",
    "C",
    "D",
    "E",
    "F",
    "G",
    "H",
    "I",
    "J",
    "K",
    "L",
    "M",
    "N",
    "O",
    "P",
    "Q",
    "R",
    "S",
    "T",
    "U",
    "V",
    "W",
    "X",
    "Y",
    "Z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "Space",
    "Shift",
    "Ctrl",
    "Up",
    "Down",
    "Left",
    "Right",
    // Buttons.
    "Pad A",
    "Pad B",
    "Pad X",
    "Pad Y",
    "Pad LB",
    "Pad RB",
    "Pad Back",
    "Pad Start",
    "Pad L3",
    "Pad R3",
    "Pad Up",
    "Pad Down",
    "Pad Left",
    "Pad Right",
    // Sticks, each way across (-100% to +100%: left to right, down to
    // up), then each half (0 to +100%), then the triggers (0 to +100%).
    "Left stick X",
    "Left stick Y",
    "Right stick X",
    "Right stick Y",
    "Left stick right",
    "Left stick left",
    "Left stick up",
    "Left stick down",
    "Right stick right",
    "Right stick left",
    "Right stick up",
    "Right stick down",
    "Left trigger",
    "Right trigger",
];

/// The first gamepad button's code.
const PAD: u8 = 44;
/// The first stick or trigger's code.
const ANALOG: u8 = 58;

/// What the pilot holds (§5.3): keys and gamepad buttons (a bit each, by
/// [`Key::bit`]), and how far a gamepad's sticks and triggers are pushed,
/// in percent (`Input::LEFT_X` and on; up is +).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Input {
    pub keys: u64,
    pub axes: [i8; 6],
}

impl Input {
    pub const LEFT_X: usize = 0;
    pub const LEFT_Y: usize = 1;
    pub const RIGHT_X: usize = 2;
    pub const RIGHT_Y: usize = 3;
    pub const LEFT_TRIGGER: usize = 4;
    pub const RIGHT_TRIGGER: usize = 5;

    /// Holding just `keys`.
    pub fn keys(keys: u64) -> Self {
        Self { keys, axes: [0; 6] }
    }
}

impl Key {
    pub const A: Key = Key(1);
    pub const D: Key = Key(4);
    /// The one ready-made vehicles have for their lamps.
    pub const L: Key = Key(12);
    pub const S: Key = Key(19);
    pub const W: Key = Key(23);
    pub const SPACE: Key = Key(37);
    pub const SHIFT: Key = Key(38);
    pub const CTRL: Key = Key(39);
    pub const UP: Key = Key(40);
    pub const DOWN: Key = Key(41);
    pub const LEFT: Key = Key(42);
    pub const RIGHT: Key = Key(43);
    pub const PAD_A: Key = Key(PAD);
    pub const PAD_B: Key = Key(PAD + 1);
    pub const PAD_X: Key = Key(PAD + 2);
    pub const PAD_Y: Key = Key(PAD + 3);
    pub const PAD_LB: Key = Key(PAD + 4);
    pub const PAD_RB: Key = Key(PAD + 5);
    pub const PAD_BACK: Key = Key(PAD + 6);
    pub const PAD_START: Key = Key(PAD + 7);
    pub const PAD_L3: Key = Key(PAD + 8);
    pub const PAD_R3: Key = Key(PAD + 9);
    pub const PAD_UP: Key = Key(PAD + 10);
    pub const PAD_DOWN: Key = Key(PAD + 11);
    pub const PAD_LEFT: Key = Key(PAD + 12);
    pub const PAD_RIGHT: Key = Key(PAD + 13);
    pub const LEFT_X: Key = Key(ANALOG);
    pub const LEFT_Y: Key = Key(ANALOG + 1);
    pub const RIGHT_X: Key = Key(ANALOG + 2);
    pub const RIGHT_Y: Key = Key(ANALOG + 3);
    pub const LEFT_RIGHT: Key = Key(ANALOG + 4);
    pub const LEFT_LEFT: Key = Key(ANALOG + 5);
    pub const LEFT_UP: Key = Key(ANALOG + 6);
    pub const LEFT_DOWN: Key = Key(ANALOG + 7);
    pub const RIGHT_RIGHT: Key = Key(ANALOG + 8);
    pub const RIGHT_LEFT: Key = Key(ANALOG + 9);
    pub const RIGHT_UP: Key = Key(ANALOG + 10);
    pub const RIGHT_DOWN: Key = Key(ANALOG + 11);
    pub const LEFT_TRIGGER: Key = Key(ANALOG + 12);
    pub const RIGHT_TRIGGER: Key = Key(ANALOG + 13);

    /// The key with this code, if it's one a sensor can read: not E (5)
    /// or T (20).
    pub fn from_code(code: u32) -> Option<Key> {
        let k = Key(u8::try_from(code).ok()?);
        (code >= 1 && code < KEY_NAMES.len() as u32 && code != 5 && code != 20).then_some(k)
    }

    /// The `n`th letter, from A (0).
    pub fn letter(n: u8) -> Option<Key> {
        if n < 26 {
            Key::from_code(n as u32 + 1)
        } else {
            None
        }
    }

    /// The digit `n`.
    pub fn digit(n: u8) -> Option<Key> {
        (n < 10).then(|| Key(27 + n))
    }

    /// Every key a sensor can read.
    pub fn all() -> impl Iterator<Item = Key> {
        (0..KEY_NAMES.len() as u32).filter_map(Key::from_code)
    }

    /// What a key sensor's setting is for it: its code.
    pub fn code(self) -> u32 {
        self.0 as u32
    }

    /// Its bit in [`Input::keys`]: none for a stick or trigger.
    pub fn bit(self) -> u64 {
        if self.0 < ANALOG { 1 << self.0 } else { 0 }
    }

    /// Whether it's on a gamepad.
    pub fn is_pad(self) -> bool {
        self.0 >= PAD
    }

    /// How far it's pushed given `input`: 0 or 1 for a key or button, -1
    /// to 1 for a stick across, 0 to 1 for half a stick or a trigger.
    pub fn value(self, input: &Input) -> f32 {
        if self.0 < ANALOG {
            return if input.keys & self.bit() != 0 {
                1.0
            } else {
                0.0
            };
        }
        let axis = |i: usize| input.axes[i] as f32 / 100.0;
        match self.0 - ANALOG {
            n @ 0..4 => axis(n as usize),
            n @ 4..12 => {
                let n = n - 4;
                let v = axis((n / 2) as usize);
                (if n % 2 == 0 { v } else { -v }).max(0.0)
            }
            12 => axis(Input::LEFT_TRIGGER).max(0.0),
            _ => axis(Input::RIGHT_TRIGGER).max(0.0),
        }
    }

    pub fn name(self) -> &'static str {
        KEY_NAMES[self.0 as usize]
    }

    /// What a key sensor set to `state` reads (its low byte): W unless
    /// set.
    pub fn of_state(state: u32) -> Key {
        Key::from_code(state & 0xff).unwrap_or(Key::W)
    }
}

/// Signal levels (§5.3) are set in steps of 5%, from -100% to +100%.
pub const LEVEL_STEP: f32 = 0.05;
/// Steps from +100% down to -100%.
pub const LEVEL_STEPS: u32 = 40;

/// The level a key sensor set to `state` drives its fibres at while its
/// key is held: its second byte, in steps down from +100% (so 0, as
/// built, is +100%).
pub fn key_level(state: u32) -> f32 {
    1.0 - ((state >> 8) & 0xff).min(LEVEL_STEPS) as f32 * LEVEL_STEP
}

/// A key sensor's state for reading `key` and driving at `level` (rounded
/// to a step).
pub fn key_state(key: Key, level: f32) -> u32 {
    let steps = ((1.0 - level.clamp(-1.0, 1.0)) / LEVEL_STEP).round() as u32;
    let code = if key == Key::W { 0 } else { key.code() };
    code | steps.min(LEVEL_STEPS) << 8
}
