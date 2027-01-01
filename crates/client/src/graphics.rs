//! How much there is to draw: what players trade looks for speed with (the
//! menus' Graphics). Kept among the other settings (`ui/options.rs`), gone
//! by in `Renderer::set_graphics` and `lod`.

use serde::{Deserialize, Serialize};

/// The settings for clouds and for shadows, from least to most.
pub const CLOUDS: [&str; 4] = ["off", "low", "medium", "high"];
pub const SHADOWS: [&str; 3] = ["off", "low", "high"];
/// How many lines the world can be drawn in; 0 for as many as the window
/// has.
pub const LINES: [u16; 6] = [540, 720, 900, 1080, 1440, 0];
/// How many columns off there can be full detail, at the least and most.
pub const DISTANCE: (u16, u16) = (5, brickstead_server::STREAM_RADIUS as u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// How many lines (of the window's shorter side) the world is drawn in,
    /// at most, and then stretched; one of `LINES`. Menus and the hotbar
    /// stay as sharp as the window.
    pub lines: u16,
    /// Columns of full detail round the player.
    pub distance: u16,
    /// Which of `CLOUDS` and `SHADOWS`.
    pub clouds: u16,
    pub shadows: u16,
    /// Edges without steps (`smooth.rs`).
    pub smooth: bool,
    /// Corners a little darker (ambient occlusion).
    pub corners: bool,
    /// Studs, relief and reflections as far and as fine as they go, and hot
    /// air.
    pub detail: bool,
    /// What's far off a little soft.
    pub far_blur: bool,
}

impl Graphics {
    pub const FULL: Self = Self {
        lines: 0,
        distance: DISTANCE.1,
        clouds: 3,
        shadows: 2,
        smooth: true,
        corners: true,
        detail: true,
        far_blur: true,
    };
    pub const MEDIUM: Self = Self {
        lines: 1440,
        distance: 6,
        clouds: 2,
        far_blur: false,
        ..Self::FULL
    };
    /// For phones and slow graphics cards.
    pub const LIGHT: Self = Self {
        lines: 720,
        distance: DISTANCE.0,
        clouds: 2,
        shadows: 1,
        smooth: true,
        corners: false,
        detail: false,
        far_blur: false,
    };
    /// Those to pick from as a whole.
    pub const PRESETS: [(&str, Self); 3] = [
        ("light", Self::LIGHT),
        ("medium", Self::MEDIUM),
        ("full", Self::FULL),
    ];

    /// Which of `PRESETS` it is, if any.
    pub fn preset(&self) -> Option<usize> {
        Self::PRESETS.iter().position(|(_, g)| g == self)
    }

    /// How big to draw the world for a window of `size` pixels.
    pub fn scene_size(&self, (w, h): (u32, u32)) -> (u32, u32) {
        let (short, lines) = (w.min(h), self.lines as u32);
        if lines == 0 || lines >= short {
            return (w, h);
        }
        let by = lines as f64 / short as f64;
        let part = |v: u32| ((v as f64 * by).round() as u32).max(1);
        (part(w), part(h))
    }
}

impl Default for Graphics {
    fn default() -> Self {
        Self::FULL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_is_drawn_no_bigger_than_the_window_and_in_its_shape() {
        let at = |lines| Graphics {
            lines,
            ..Default::default()
        };
        assert_eq!(at(0).scene_size((4112, 2572)), (4112, 2572));
        assert_eq!(at(1440).scene_size((1920, 1080)), (1920, 1080));
        assert_eq!(at(720).scene_size((2560, 1440)), (1280, 720));
        // The shorter side counts, whichever that is.
        assert_eq!(at(720).scene_size((1440, 2560)), (720, 1280));
        assert_eq!(at(540).scene_size((100_000, 541)), (99_815, 540));
    }
}
