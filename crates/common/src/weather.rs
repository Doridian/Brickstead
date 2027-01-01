//! The kinds of weather there are. What it's like where and when is the
//! generator's (`brickstead_worldgen::weather`).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum Weather {
    Clear,
    Cloudy,
    Rain,
    Storm,
    /// A storm of snow, whatever the climate.
    Snowstorm,
    /// Sand blowing, whatever the climate.
    Sandstorm,
    /// A storm of embers, down in the depths; fair above.
    Firestorm,
    /// A storm with a tornado under it, by whoever asked; elsewhere it's as
    /// it would be.
    Tornado,
    /// A hurricane, passing over whoever asked.
    Hurricane,
    /// The nearest volcano erupts; the weather's as it would be.
    Eruption,
}

/// Weather forced on the world, and for what's in one place, where that is
/// (units) and since when (on the weather clock).
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Forced {
    pub kind: Weather,
    pub x: f64,
    pub z: f64,
    pub since: f64,
}

/// The same everywhere, whenever.
impl From<Weather> for Forced {
    fn from(kind: Weather) -> Self {
        Self {
            kind,
            x: 0.0,
            z: 0.0,
            since: 0.0,
        }
    }
}

impl Weather {
    pub const ALL: [Weather; 10] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Snowstorm,
        Self::Sandstorm,
        Self::Firestorm,
        Self::Tornado,
        Self::Hurricane,
        Self::Eruption,
    ];

    /// Whether it's in one place, not all over.
    pub fn is_local(self) -> bool {
        matches!(self, Self::Tornado | Self::Hurricane | Self::Eruption)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Snowstorm => "snowstorm",
            Self::Sandstorm => "sandstorm",
            Self::Firestorm => "firestorm",
            Self::Tornado => "tornado",
            Self::Hurricane => "hurricane",
            Self::Eruption => "eruption",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }
}
