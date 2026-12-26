//! The keys a vehicle's key sensors can be set to (§5.3), as the keyboard
//! has them.

use brickstead_common::power::Key;
use winit::keyboard::KeyCode;

/// The key sensors' key that `code` is, if it's one.
pub fn of(code: KeyCode) -> Option<Key> {
    use KeyCode as K;
    let letters = [
        K::KeyA,
        K::KeyB,
        K::KeyC,
        K::KeyD,
        K::KeyE,
        K::KeyF,
        K::KeyG,
        K::KeyH,
        K::KeyI,
        K::KeyJ,
        K::KeyK,
        K::KeyL,
        K::KeyM,
        K::KeyN,
        K::KeyO,
        K::KeyP,
        K::KeyQ,
        K::KeyR,
        K::KeyS,
        K::KeyT,
        K::KeyU,
        K::KeyV,
        K::KeyW,
        K::KeyX,
        K::KeyY,
        K::KeyZ,
    ];
    let digits = [
        K::Digit0,
        K::Digit1,
        K::Digit2,
        K::Digit3,
        K::Digit4,
        K::Digit5,
        K::Digit6,
        K::Digit7,
        K::Digit8,
        K::Digit9,
    ];
    if let Some(n) = letters.iter().position(|&c| c == code) {
        return Key::letter(n as u8);
    }
    if let Some(n) = digits.iter().position(|&c| c == code) {
        return Key::digit(n as u8);
    }
    Some(match code {
        K::Space => Key::SPACE,
        K::ShiftLeft | K::ShiftRight => Key::SHIFT,
        K::ControlLeft | K::ControlRight => Key::CTRL,
        K::ArrowUp => Key::UP,
        K::ArrowDown => Key::DOWN,
        K::ArrowLeft => Key::LEFT,
        K::ArrowRight => Key::RIGHT,
        _ => return None,
    })
}

/// Which of them are held, a bit each by [`Key::bit`].
#[derive(Default)]
pub struct Held(u64);

impl Held {
    pub fn key(&mut self, code: KeyCode, pressed: bool) {
        if let Some(k) = of(code) {
            if pressed {
                self.0 |= k.bit();
            } else {
                self.0 &= !k.bit();
            }
        }
    }

    pub fn bits(&self) -> u64 {
        self.0
    }

    pub fn clear(&mut self) {
        self.0 = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_a_sensor_reads_is_on_the_keyboard() {
        let all: Vec<_> = Key::all().filter(|k| !k.is_pad()).collect();
        assert_eq!(all.len(), 41, "A to Z but E and T, 0 to 9, and seven more");
        assert_eq!(Key::all().filter(|k| k.is_pad()).count(), 28, "a gamepad's");
        assert_eq!(of(KeyCode::KeyW), Some(Key::W));
        assert_eq!(of(KeyCode::KeyE), None, "E gets out");
        assert_eq!(of(KeyCode::KeyT), None, "T chats");
        assert_eq!(of(KeyCode::ShiftRight), Some(Key::SHIFT));
        assert_eq!(of(KeyCode::Digit0).map(|k| k.name()), Some("0"));
    }
}
