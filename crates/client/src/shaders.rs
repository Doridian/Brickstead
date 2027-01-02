//! The shaders, each put together from the parts it needs (`shaders/parts/`,
//! by subject) and its own source. WGSL has no includes; what's left out is
//! that much less for the driver, or the browser, to read.

/// The sources named, one after the other.
macro_rules! wgsl {
    ($($name:literal),+ $(,)?) => {
        concat!($(include_str!(concat!("shaders/", $name, ".wgsl"))),+)
    };
}

/// What anything lit as bricks are is drawn with.
macro_rules! surface {
    ($($name:literal),+ $(,)?) => {
        concat!(
            wgsl!(
                "parts/globals",
                "parts/draw",
                "parts/noise",
                "parts/air",
                "parts/light",
                "parts/hand_lights",
                "parts/sea",
                "parts/water",
                "parts/skins",
                "parts/seasons",
                "parts/lit",
                "parts/behind",
            ),
            wgsl!($($name),+)
        )
    };
}

pub const TERRAIN: &str = surface!(
    "parts/lava",
    "parts/aether",
    "parts/glass",
    "parts/glass_layers",
    "parts/ice",
    "parts/hulls",
    "terrain",
    "fluids",
);
pub const STUDS: &str = surface!(
    "parts/lava",
    "parts/glass",
    "parts/glass_layers",
    "parts/ice",
    "studs"
);
pub const FREE: &str = surface!("parts/glass", "parts/glass_layers", "free");
pub const CABLE: &str = surface!("cable");
pub const CLOUDS: &str = surface!("space", "layers", "clouds");
pub const CLOUDS_BLEND: &str = wgsl!(
    "parts/globals",
    "parts/air",
    "parts/behind",
    "layers",
    "clouds_blend",
);
pub const SKY: &str = wgsl!("parts/globals", "parts/air", "space", "sky");
pub const WEATHER: &str = wgsl!("parts/globals", "weather");
pub const BOLTS: &str = wgsl!("parts/globals", "bolts");
pub const LIGHTS: &str = wgsl!("parts/globals", "parts/air", "lights");
pub const BEAMS: &str = wgsl!(
    "parts/globals",
    "parts/noise",
    "parts/air",
    "parts/hand_lights",
    "parts/sea",
    "beams",
);
pub const AO: &str = wgsl!("parts/globals", "ao");
pub const DEEP_GLASS: &str = wgsl!(
    "parts/globals",
    "parts/behind",
    "parts/glass_layers",
    "deep_glass"
);
pub const DOF: &str = wgsl!("parts/globals", "parts/behind", "dof");
pub const HEAT: &str = wgsl!("parts/globals", "parts/noise", "parts/behind", "heat");
pub const OVERLAY: &str = wgsl!("parts/globals", "overlay");
pub const GLOW: &str = wgsl!("parts/globals", "glow");
