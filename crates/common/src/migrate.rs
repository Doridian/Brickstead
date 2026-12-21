//! What became of shapes since retired, so worlds and constructs saved
//! with them load: each comes back as the shape that took its place, with
//! the setting that makes it the same.

use crate::power::Key;
use crate::shape::{ShapeId, ShapeRegistry};

/// The shape that took the place of the retired `name`, and its setting.
pub fn shape(reg: &ShapeRegistry, name: &str) -> Option<(ShapeId, u32)> {
    let (to, state) = match name {
        // One key sensor, set to a key, for one per key.
        "key_w" => ("key_sensor", Key::W.code()),
        "key_a" => ("key_sensor", Key::A.code()),
        "key_s" => ("key_sensor", Key::S.code()),
        "key_d" => ("key_sensor", Key::D.code()),
        "key_space" => ("key_sensor", Key::SPACE.code()),
        "key_shift" => ("key_sensor", Key::SHIFT.code()),
        _ => return None,
    };
    Some((reg.by_name(to)?, state))
}
