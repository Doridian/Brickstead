//! What became of what's since been retired, so worlds and constructs
//! saved with it load. Everything that reads saved bricks asks here
//! ([`brick`]), so a shape or a colour can be dropped by saying what takes
//! its place: another brick (and the setting that makes it the same), or
//! nothing.

use crate::shape::{Colour, ShapeId, ShapeRegistry};

/// What a saved brick is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Became {
    /// This, with this setting unless it was saved with one.
    Brick {
        shape: ShapeId,
        colour: Colour,
        state: u32,
    },
    /// Nothing: it's left out.
    Gone,
}

/// Retired shapes, and what took their place, with its setting; or that
/// nothing did.
const SHAPES: &[(&str, Option<(&str, u32)>)] = &[
    // (Only ever in development versions: its bulb is one of these.)
    ("lighthouse_lamp", Some(("round_brick_2x2", 0))),
    #[cfg(test)]
    ("retired_sensor", Some(("key_sensor", 7))),
    #[cfg(test)]
    ("retired_for_good", None),
];

/// Retired colours, and what took their place.
const COLOURS: &[(Colour, Colour)] = &[
    #[cfg(test)]
    (Colour(9999), crate::colour::RED),
];

/// Colours that went by another name, for what's saved by it (plans are),
/// and what they're called since.
const RENAMED: &[(&str, &str)] = &[
    #[cfg(test)]
    ("retired red", "red"),
];

/// The colour saved as `name`; `None` if there's never been such a one.
pub fn colour(name: &str) -> Option<Colour> {
    let now = RENAMED.iter().find(|r| r.0 == name).map_or(name, |r| r.1);
    crate::colour::by_name(now)
}

/// What a brick saved with the shape called `name` and colour `colour` is
/// now; `None` if there's never been such a shape.
pub fn brick(reg: &ShapeRegistry, name: &str, colour: Colour) -> Option<Became> {
    let (name, state) = match SHAPES.iter().find(|s| s.0 == name) {
        Some((_, None)) => return Some(Became::Gone),
        Some((_, Some(to))) => *to,
        None => (name, 0),
    };
    let new = COLOURS.iter().find(|c| c.0 == colour);
    Some(Became::Brick {
        shape: reg.by_name(name)?,
        colour: new.map_or(colour, |c| c.1),
        state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour;

    #[test]
    fn a_lighthouse_lamp_of_old_is_a_lamp_that_fits_where_it_was() {
        let reg = ShapeRegistry::builtin();
        let now = brick(&reg, "lighthouse_lamp", colour::LAMP);
        let Some(Became::Brick { shape, colour, .. }) = now else {
            panic!("it's {now:?}");
        };
        assert_eq!(colour, colour::LAMP);
        use crate::lattice::{UNITS_PER_BRICK, UNITS_PER_STUD};
        let is = reg.get(shape).unwrap();
        let is = is.placed_bounds(crate::orientation::Orientation::IDENTITY);
        let (w, h) = (2 * UNITS_PER_STUD, 2 * UNITS_PER_BRICK);
        assert_eq!(is.min, glam::IVec3::ZERO);
        assert!(is.max.cmple(glam::IVec3::new(w, h, w)).all());
    }

    #[test]
    fn retired_bricks_come_back_as_what_took_their_place() {
        let reg = ShapeRegistry::builtin();
        let now = |name: &str, colour, state| {
            Some(Became::Brick {
                shape: reg.by_name(name).unwrap(),
                colour,
                state,
            })
        };
        let plate = |c| brick(&reg, "plate_1x1", c);
        assert_eq!(plate(colour::WHITE), now("plate_1x1", colour::WHITE, 0));
        assert_eq!(plate(Colour(9999)), now("plate_1x1", colour::RED, 0));
        assert_eq!(
            brick(&reg, "retired_sensor", colour::WHITE),
            now("key_sensor", colour::WHITE, 7)
        );
        let gone = brick(&reg, "retired_for_good", colour::WHITE);
        assert_eq!(gone, Some(Became::Gone));
        assert_eq!(brick(&reg, "no such thing", colour::RED), None);
        // What's retired is gone, and what took its place is still there.
        for (from, to) in SHAPES {
            assert!(reg.by_name(from).is_none());
            assert!(to.is_none_or(|(to, _)| reg.by_name(to).is_some()));
        }
        for (_, to) in COLOURS {
            assert!(colour::is_buildable(*to));
        }
        assert_eq!(super::colour("retired red"), Some(colour::RED));
        for (from, to) in RENAMED {
            assert!(colour::by_name(from).is_none() && colour::by_name(to).is_some());
        }
    }
}
