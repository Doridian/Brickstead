//! What became of what's since been retired, so worlds and constructs
//! saved with it load. Everything that reads saved bricks asks here
//! ([`brick`]), so a shape or a colour can be dropped by saying what takes
//! its place: another brick (and the setting that makes it the same), a
//! fluid where it stood, or nothing.

use crate::power::Key;
use crate::shape::{Colour, ShapeId, ShapeRegistry};
use crate::water::Fluid;

/// What a saved brick is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Became {
    /// This, with this setting unless it was saved with one.
    Brick {
        shape: ShapeId,
        colour: Colour,
        state: u32,
    },
    /// The fluid, filling where the shape is.
    Fluid { shape: ShapeId, fluid: Fluid },
    /// Nothing: it's left out.
    Gone,
}

/// What a brick saved with the shape called `name` and colour `colour` is
/// now; `None` if there's never been such a shape.
pub fn brick(reg: &ShapeRegistry, name: &str, colour: Colour) -> Option<Became> {
    if GONE.contains(&name) {
        return Some(Became::Gone);
    }
    let (shape, state) = reg
        .by_name(name)
        .map(|s| (s, 0))
        .or_else(|| self::shape(reg, name))?;
    // Fluids were bricks of their colour once (water, before format 3).
    if let Some(fluid) = Fluid::ALL.into_iter().find(|f| f.colour() == colour) {
        return Some(Became::Fluid { shape, fluid });
    }
    Some(Became::Brick {
        shape,
        colour: RECOLOURED
            .iter()
            .find(|c| c.0 == colour)
            .map_or(colour, |c| c.1),
        state,
    })
}

/// Shapes retired with nothing in their place.
const GONE: &[&str] = &[];

/// Retired colours, and what took their place. (The lava that was a brick
/// is magma now: the same colour, renamed.)
const RECOLOURED: &[(Colour, Colour)] = &[];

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour;

    #[test]
    fn retired_bricks_come_back_as_what_took_their_place() {
        let reg = ShapeRegistry::builtin();
        let plate = reg.by_name("plate_1x1").unwrap();
        assert_eq!(
            brick(&reg, "plate_1x1", colour::RED),
            Some(Became::Brick {
                shape: plate,
                colour: colour::RED,
                state: 0
            })
        );
        assert_eq!(
            brick(&reg, "key_w", colour::RED),
            Some(Became::Brick {
                shape: reg.by_name("key_sensor").unwrap(),
                colour: colour::RED,
                state: Key::W.code()
            })
        );
        assert_eq!(
            brick(&reg, "plate_1x1", colour::WATER),
            Some(Became::Fluid {
                shape: plate,
                fluid: Fluid::Water
            })
        );
        assert_eq!(brick(&reg, "no such thing", colour::RED), None);
        // What's recoloured goes to a colour that's still there.
        for (_, to) in RECOLOURED {
            assert!(colour::is_buildable(*to));
        }
    }
}
