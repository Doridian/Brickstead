//! The kinds of weather there are. What it's like where and when is the
//! generator's (`superbrick_worldgen::weather`).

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
}

impl Weather {
    pub const ALL: [Weather; 7] = [
        Self::Clear,
        Self::Cloudy,
        Self::Rain,
        Self::Storm,
        Self::Snowstorm,
        Self::Sandstorm,
        Self::Firestorm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Cloudy => "cloudy",
            Self::Rain => "rain",
            Self::Storm => "storm",
            Self::Snowstorm => "snowstorm",
            Self::Sandstorm => "sandstorm",
            Self::Firestorm => "firestorm",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.name() == name)
    }
}
