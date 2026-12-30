//! What passes over high up in flocks, and how it flies.

/// A kind of bird, as it's seen from the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Swarming.
    Starling,
    /// In a V.
    Goose,
    /// By the sea.
    Gull,
}

/// Lengths in units, speeds in units a second.
pub struct Traits {
    /// Fewest and most together.
    pub many: (u64, u64),
    pub speed: f64,
    /// How much room each keeps.
    pub room: f64,
    /// How far over the ground they fly, at the least.
    pub over: f64,
    /// How much their way winds (radians).
    pub winds: f64,
}

/// What they're called, in order.
pub const NAMES: [&str; Kind::ALL.len()] = ["starling", "goose", "gull flock"];

impl Kind {
    pub const ALL: [Self; 3] = [Self::Starling, Self::Goose, Self::Gull];

    /// The one that variant `variant` of `Species::Flock` is.
    pub fn of(variant: u8) -> Self {
        (Self::ALL.get(variant as usize).copied()).unwrap_or(Self::Starling)
    }

    pub fn traits(self) -> Traits {
        match self {
            Self::Starling => Traits {
                many: (42, 64),
                speed: 330.0,
                room: 24.0,
                over: 450.0,
                winds: 1.1,
            },
            Self::Goose => Traits {
                many: (7, 15),
                speed: 270.0,
                room: 26.0,
                over: 700.0,
                winds: 0.12,
            },
            Self::Gull => Traits {
                many: (6, 14),
                speed: 210.0,
                room: 70.0,
                over: 350.0,
                winds: 0.7,
            },
        }
    }
}
