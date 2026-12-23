//! What players set to their liking (the menus' Settings), kept in
//! `options.json`. A few can be overridden for a run by the environment
//! (`SUPERBRICK_VSYNC`, `SUPERBRICK_FPS`, `SUPERBRICK_MUTE`).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Loudness of everything, and of the weather among it, in percent.
    pub volume: u16,
    pub weather: u16,
    /// Mouse speed, in percent of the usual.
    pub mouse: u16,
    pub invert_y: bool,
    /// How much is in view up and down, in degrees.
    pub fov: u16,
    /// What's far off a little soft.
    pub far_blur: bool,
    /// Less to draw, for phones and slow graphics cards.
    pub light: bool,
    pub fullscreen: bool,
    /// In a browser: fill the screen while playing, which is what lets us
    /// have keys like Control W.
    pub fill: bool,
    pub vsync: bool,
    /// Most frames a second; 0 for no limit.
    pub fps: u16,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            volume: 100,
            weather: 100,
            mouse: 100,
            invert_y: false,
            fov: 70,
            far_blur: true,
            light: false,
            fullscreen: false,
            fill: holds_keys(),
            vsync: true,
            fps: 0,
        }
    }
}

/// Whether filling the screen gets us the browser's own keys: if so it's
/// worth doing without being asked.
fn holds_keys() -> bool {
    #[cfg(target_arch = "wasm32")]
    return crate::web::page::can_hold_keys();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

const FILE: &str = "options.json";
/// The limits to pick from.
const FPS: [u16; 7] = [30, 60, 90, 120, 144, 240, 0];

/// One of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Volume,
    Weather,
    Mouse,
    InvertY,
    Fov,
    FarBlur,
    Light,
    Fullscreen,
    Fill,
    Vsync,
    Fps,
}

/// The settings there are here, in order.
pub const ITEMS: &[Item] = if cfg!(target_arch = "wasm32") {
    // (A browser sees to the rest itself.)
    &[
        Item::Volume,
        Item::Weather,
        Item::Mouse,
        Item::InvertY,
        Item::Fov,
        Item::FarBlur,
        Item::Light,
        Item::Fill,
    ]
} else {
    &[
        Item::Volume,
        Item::Weather,
        Item::Mouse,
        Item::InvertY,
        Item::Fov,
        Item::FarBlur,
        Item::Light,
        Item::Fullscreen,
        Item::Vsync,
        Item::Fps,
    ]
};

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Volume => "Volume",
            Item::Weather => "Nature volume",
            Item::Mouse => "Mouse speed",
            Item::InvertY => "Invert mouse up/down",
            Item::Fov => "Field of view",
            Item::FarBlur => "Soft distance",
            Item::Light => "Light graphics",
            Item::Fullscreen => "Fullscreen (F11)",
            Item::Fill => "Fullscreen while playing",
            Item::Vsync => "Wait for display (vsync)",
            Item::Fps => "Frame rate limit",
        }
    }

    /// For one set with a slider: lowest, highest, and how far apart its
    /// steps are.
    fn range(self) -> Option<(u16, u16, u16)> {
        match self {
            Item::Volume | Item::Weather => Some((0, 100, 5)),
            Item::Mouse => Some((20, 300, 10)),
            Item::Fov => Some((50, 110, 5)),
            Item::Fps => Some((0, FPS.len() as u16 - 1, 1)),
            _ => None,
        }
    }
}

impl Options {
    pub fn load() -> Self {
        crate::keep::read_json::<Self>(FILE)
            // (Phones and tablets start out light.)
            .unwrap_or_else(|| Self {
                light: crate::input::touch::first()
                    || std::env::var_os("SUPERBRICK_LIGHT").is_some(),
                ..Self::default()
            })
            .sane()
    }

    pub fn save(&self) {
        crate::keep::write_json(FILE, self);
    }

    /// Within what the sliders reach, whatever the file says.
    fn sane(mut self) -> Self {
        for item in [Item::Volume, Item::Weather, Item::Mouse, Item::Fov] {
            if let (Some((lo, hi, _)), Some(v)) = (item.range(), self.number(item)) {
                *v = (*v).clamp(lo, hi);
            }
        }
        if !FPS.contains(&self.fps) {
            self.fps = 0;
        }
        self
    }

    fn number(&mut self, item: Item) -> Option<&mut u16> {
        match item {
            Item::Volume => Some(&mut self.volume),
            Item::Weather => Some(&mut self.weather),
            Item::Mouse => Some(&mut self.mouse),
            Item::Fov => Some(&mut self.fov),
            _ => None,
        }
    }

    fn switch(&mut self, item: Item) -> Option<&mut bool> {
        match item {
            Item::InvertY => Some(&mut self.invert_y),
            Item::FarBlur => Some(&mut self.far_blur),
            Item::Light => Some(&mut self.light),
            Item::Fullscreen => Some(&mut self.fullscreen),
            Item::Fill => Some(&mut self.fill),
            Item::Vsync => Some(&mut self.vsync),
            _ => None,
        }
    }

    /// What it's set to, as shown.
    pub fn shown(mut self, item: Item) -> String {
        match (item, self.fps) {
            (Item::Fps, 0) => return "none".into(),
            (Item::Fps, n) => return n.to_string(),
            _ => {}
        }
        if let Some(on) = self.switch(item) {
            return if *on { "on" } else { "off" }.into();
        }
        let n = self.number(item).map_or(0, |n| *n);
        match item {
            Item::Fov => format!("{n} deg"),
            _ => format!("{n}%"),
        }
    }

    /// How far along its slider it is (0 to 1), if it has one.
    pub fn along(mut self, item: Item) -> Option<f32> {
        let (lo, hi, _) = item.range()?;
        let at = match item {
            Item::Fps => FPS.iter().position(|&f| f == self.fps)? as u16,
            _ => *self.number(item)?,
        };
        Some((at - lo) as f32 / (hi - lo) as f32)
    }

    /// Slide it to `along` (0 to 1).
    pub fn slide(&mut self, item: Item, along: f32) {
        let Some((lo, hi, step)) = item.range() else {
            return;
        };
        let steps = ((hi - lo) / step) as f32;
        let to = lo + (along.clamp(0.0, 1.0) * steps).round() as u16 * step;
        match item {
            Item::Fps => self.fps = FPS[to as usize],
            _ => {
                if let Some(n) = self.number(item) {
                    *n = to;
                }
            }
        }
    }

    /// A step up or down; a switch goes over.
    pub fn step(&mut self, item: Item, up: bool) {
        if let Some(on) = self.switch(item) {
            *on = !*on;
        } else if let (Some((lo, hi, step)), Some(at)) = (item.range(), self.along(item)) {
            let by = step as f32 / (hi - lo) as f32;
            self.slide(item, if up { at + by } else { at - by });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_reach_both_ends_and_switches_go_over() {
        for &item in ITEMS {
            let mut o = Options::default();
            if o.along(item).is_none() {
                let was = o.shown(item);
                o.step(item, true);
                assert_ne!(o.shown(item), was, "{item:?}");
                o.step(item, false);
                assert_eq!(o, Options::default());
                continue;
            }
            for end in [0.0, 1.0] {
                o.slide(item, end);
                assert_eq!(o.along(item), Some(end), "{item:?}");
                o.step(item, end == 1.0);
                assert_eq!(o.along(item), Some(end), "{item:?} no further");
                assert_eq!(o.sane(), o);
            }
            let mut n = 0;
            while o.along(item) != Some(0.0) {
                o.step(item, false);
                n += 1;
                assert!(n < 100, "{item:?} gets there");
            }
        }
        let mut o = Options::default();
        o.slide(Item::Fps, 0.0);
        assert_eq!((o.fps, o.shown(Item::Fps).as_str()), (30, "30"));
    }

    #[test]
    fn nonsense_in_the_file_is_put_right() {
        let o: Options = serde_json::from_str("{\"fov\": 900, \"fps\": 7, \"mouse\": 0}").unwrap();
        let o = o.sane();
        assert_eq!((o.fov, o.fps, o.mouse, o.volume), (110, 0, 20, 100));
    }
}
