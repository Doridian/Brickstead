//! What players set to their liking (the menus' Settings), kept in
//! `options.json`. A few can be overridden for a run by the environment
//! (`BRICKSTEAD_VSYNC`, `BRICKSTEAD_FPS`, `BRICKSTEAD_MUTE`).

use serde::{Deserialize, Serialize};

use crate::graphics::{CLOUDS, DISTANCE, Graphics, LINES, SHADOWS};
use crate::input::bindings::Bindings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Loudness of everything, and of the weather among it, in percent.
    pub volume: u16,
    pub weather: u16,
    /// Mouse speed, in percent of the usual.
    pub mouse: u16,
    pub invert_y: bool,
    /// Goals (`ui/goals.rs`): not at all, told of when reached, or with the
    /// next in view as well.
    pub goals: u16,
    /// How much is in view up and down, in degrees.
    pub fov: u16,
    /// How much the picture's like an old video tape in the backrooms, in
    /// percent: its noise and wobble make some people unwell.
    pub tape: u16,
    /// How bright the world's shown, in percent: what's dark gains most, and
    /// white stays white.
    pub bright: u16,
    #[serde(flatten)]
    pub graphics: Graphics,
    /// "Light graphics" as it was kept up to 0.2.6: all of `Graphics::LIGHT`.
    #[serde(skip_serializing)]
    light: bool,
    pub fullscreen: bool,
    /// Whether the downloaded game updates itself.
    pub updates: bool,
    pub vsync: bool,
    /// Most frames a second; 0 for no limit.
    pub fps: u16,
    /// Which key does what.
    pub keys: Bindings,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            volume: 100,
            weather: 100,
            mouse: 100,
            invert_y: false,
            goals: 2,
            fov: 70,
            tape: 100,
            bright: 100,
            graphics: Graphics::FULL,
            light: false,
            fullscreen: false,
            updates: true,
            vsync: true,
            fps: 0,
            keys: Bindings::default(),
        }
    }
}

const FILE: &str = "options.json";
/// Metres a unit.
const METRES: f64 = 0.035;
/// How much is seen of goals.
const GOALS: [&str; 3] = ["off", "told", "next in view"];
/// The limits to pick from.
const FPS: [u16; 7] = [30, 60, 90, 120, 144, 240, 0];

/// One of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Volume,
    Weather,
    Mouse,
    InvertY,
    Goals,
    Fov,
    Tape,
    Bright,
    /// All of the graphics as one.
    Preset,
    Lines,
    Distance,
    Clouds,
    Shadows,
    Smooth,
    Corners,
    Detail,
    FarBlur,
    Fullscreen,
    Updates,
    Vsync,
    Fps,
}

/// The settings on the first page, in order.
pub const ITEMS: &[Item] = if cfg!(target_arch = "wasm32") {
    // (A page is always the latest.)
    ALL_ITEMS.split_at(9).0
} else {
    ALL_ITEMS
};
const ALL_ITEMS: &[Item] = &[
    Item::Volume,
    Item::Weather,
    Item::Mouse,
    Item::InvertY,
    Item::Fov,
    Item::Goals,
    Item::Bright,
    Item::Tape,
    Item::Fullscreen,
    Item::Updates,
];

/// Those on the graphics page.
pub const GRAPHICS: &[Item] = if cfg!(target_arch = "wasm32") {
    // (A browser sees to the rest itself.)
    ALL_GRAPHICS.split_at(8).0
} else {
    ALL_GRAPHICS
};
const ALL_GRAPHICS: &[Item] = &[
    Item::Preset,
    Item::Lines,
    Item::Distance,
    Item::Clouds,
    Item::Shadows,
    Item::Smooth,
    Item::Corners,
    Item::Detail,
    Item::FarBlur,
    Item::Vsync,
    Item::Fps,
];

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Volume => "Volume",
            Item::Weather => "Nature volume",
            Item::Mouse => "Mouse speed",
            Item::InvertY => "Invert mouse up/down",
            Item::Fov => "Field of view",
            Item::Bright => "Brightness",
            Item::Tape => "Old tape in the backrooms",
            Item::Goals => "Goals in survival",
            Item::Preset => "Graphics",
            Item::Lines => "Resolution",
            Item::Distance => "Detail distance",
            Item::Clouds => "Clouds",
            Item::Shadows => "Shadows",
            Item::Smooth => "Smooth edges",
            Item::Corners => "Darker corners",
            Item::Detail => "Fine detail",
            Item::FarBlur => "Soft distance",
            Item::Fullscreen => "Fullscreen",
            Item::Updates => "Update by itself",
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
            Item::Tape => Some((0, 100, 10)),
            Item::Bright => Some((70, 160, 10)),
            Item::Fov => Some((50, 110, 5)),
            Item::Distance => Some((DISTANCE.0, DISTANCE.1, 1)),
            Item::Goals => Some((0, GOALS.len() as u16 - 1, 1)),
            Item::Clouds => Some((0, CLOUDS.len() as u16 - 1, 1)),
            Item::Shadows => Some((0, SHADOWS.len() as u16 - 1, 1)),
            _ => self.list().map(|l| (0, l.len() as u16 - 1, 1)),
        }
    }

    /// For one that's any of a list: that. 0 is for no limit.
    fn list(self) -> Option<&'static [u16]> {
        match self {
            Item::Lines => Some(&LINES),
            Item::Fps => Some(&FPS),
            _ => None,
        }
    }
}

impl Options {
    pub fn load() -> Self {
        let mut o = crate::keep::read_json::<Self>(FILE)
            // (Phones and tablets start out light.)
            .unwrap_or_else(|| Self {
                light: crate::input::touch::first()
                    || crate::app::dev::asked_at_home("light").is_some(),
                ..Self::default()
            })
            .sane();
        // A browser only fills the screen when asked just then.
        o.fullscreen &= cfg!(not(target_arch = "wasm32"));
        o
    }

    pub fn save(&self) {
        crate::keep::write_json(FILE, self);
    }

    /// Within what the sliders reach, whatever the file says.
    fn sane(mut self) -> Self {
        if std::mem::take(&mut self.light) {
            self.graphics = Graphics::LIGHT;
        }
        for &item in ITEMS.iter().chain(ALL_GRAPHICS) {
            if let (Some((lo, hi, _)), Some(v)) = (item.range(), self.number(item)) {
                *v = match item.list() {
                    Some(list) if list.contains(v) => *v,
                    Some(_) => 0,
                    None => (*v).clamp(lo, hi),
                };
            }
        }
        self
    }

    /// Put `items`, a page of them, back to what they are at first.
    pub fn reset(&mut self, items: &[Item]) {
        let first = Self::default();
        *self = if items == GRAPHICS {
            Self {
                graphics: first.graphics,
                vsync: first.vsync,
                fps: first.fps,
                ..*self
            }
        } else {
            Self {
                graphics: self.graphics,
                vsync: self.vsync,
                fps: self.fps,
                keys: self.keys,
                ..first
            }
        };
    }

    fn number(&mut self, item: Item) -> Option<&mut u16> {
        match item {
            Item::Volume => Some(&mut self.volume),
            Item::Weather => Some(&mut self.weather),
            Item::Mouse => Some(&mut self.mouse),
            Item::Fov => Some(&mut self.fov),
            Item::Tape => Some(&mut self.tape),
            Item::Bright => Some(&mut self.bright),
            Item::Goals => Some(&mut self.goals),
            Item::Lines => Some(&mut self.graphics.lines),
            Item::Distance => Some(&mut self.graphics.distance),
            Item::Clouds => Some(&mut self.graphics.clouds),
            Item::Shadows => Some(&mut self.graphics.shadows),
            Item::Fps => Some(&mut self.fps),
            _ => None,
        }
    }

    fn switch(&mut self, item: Item) -> Option<&mut bool> {
        match item {
            Item::InvertY => Some(&mut self.invert_y),
            Item::Smooth => Some(&mut self.graphics.smooth),
            Item::Corners => Some(&mut self.graphics.corners),
            Item::Detail => Some(&mut self.graphics.detail),
            Item::FarBlur => Some(&mut self.graphics.far_blur),
            Item::Fullscreen => Some(&mut self.fullscreen),
            Item::Updates => Some(&mut self.updates),
            Item::Vsync => Some(&mut self.vsync),
            _ => None,
        }
    }

    /// What it's set to, as shown.
    pub fn shown(mut self, item: Item) -> String {
        if item == Item::Preset {
            let name = self.graphics.preset().map(|i| Graphics::PRESETS[i].0);
            return name.unwrap_or("custom").into();
        }
        if let Some(on) = self.switch(item) {
            return if *on { "on" } else { "off" }.into();
        }
        let n = self.number(item).map_or(0, |n| *n);
        match item {
            Item::Fov => format!("{n} deg"),
            Item::Tape if n == 0 => "off".into(),
            Item::Fps if n == 0 => "none".into(),
            Item::Fps => n.to_string(),
            Item::Lines if n == 0 => "full".into(),
            Item::Lines => format!("{n} lines"),
            Item::Distance => {
                let units = crate::lod::fade_for(n as i32).1;
                format!("{:.0} m", units * METRES)
            }
            Item::Goals => GOALS[n as usize].into(),
            Item::Clouds => CLOUDS[n as usize].into(),
            Item::Shadows => SHADOWS[n as usize].into(),
            _ => format!("{n}%"),
        }
    }

    /// How far along its slider it is (0 to 1), if it has one.
    pub fn along(mut self, item: Item) -> Option<f32> {
        let (lo, hi, _) = item.range()?;
        let n = *self.number(item)?;
        let at = match item.list() {
            Some(list) => list.iter().position(|&v| v == n)? as u16,
            None => n,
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
        if let Some(n) = self.number(item) {
            *n = item.list().map_or(to, |list| list[to as usize]);
        }
    }

    /// All it can be, if that's few enough to pick from side by side.
    pub fn choices(item: Item) -> Option<Vec<String>> {
        let words = |all: &[&str]| Some(all.iter().map(|s| s.to_string()).collect());
        match item {
            Item::Preset => words(&Graphics::PRESETS.map(|p| p.0)),
            Item::Goals => words(&GOALS),
            Item::Clouds => words(&CLOUDS),
            Item::Shadows => words(&SHADOWS),
            Item::Lines | Item::Fps => {
                let none = if item == Item::Fps { "none" } else { "full" };
                let word = |&n: &u16| if n == 0 { none.into() } else { n.to_string() };
                Some(item.list()?.iter().map(word).collect())
            }
            _ if Self::default().switch(item).is_some() => words(&["off", "on"]),
            _ => None,
        }
    }

    /// Which of `choices` it is, if any.
    pub fn chosen(mut self, item: Item) -> Option<usize> {
        if item == Item::Preset {
            return self.graphics.preset();
        }
        if let Some(on) = self.switch(item) {
            return Some(*on as usize);
        }
        let n = Self::choices(item)?.len();
        Some((self.along(item)? * (n - 1) as f32).round() as usize)
    }

    /// Have it be the `k`th of `choices`.
    pub fn choose(&mut self, item: Item, k: usize) {
        if item == Item::Preset {
            if let Some(p) = Graphics::PRESETS.get(k) {
                self.graphics = p.1;
            }
        } else if let Some(on) = self.switch(item) {
            *on = k > 0;
        } else if let Some(n) = Self::choices(item).map(|c| c.len()) {
            self.slide(item, k as f32 / (n - 1) as f32);
        }
    }

    /// A step up or down; a switch goes over.
    pub fn step(&mut self, item: Item, up: bool) {
        if item == Item::Preset {
            // (From one's own, to the least or the most.)
            let n = Graphics::PRESETS.len();
            let to = match (self.graphics.preset(), up) {
                (Some(i), true) => (i + 1) % n,
                (Some(i), false) => (i + n - 1) % n,
                (None, true) => 0,
                (None, false) => n - 1,
            };
            self.graphics = Graphics::PRESETS[to].1;
        } else if let Some(on) = self.switch(item) {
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
        for &item in ITEMS.iter().chain(ALL_GRAPHICS) {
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
    fn what_is_chosen_is_what_it_says() {
        for &item in ITEMS.iter().chain(ALL_GRAPHICS) {
            let Some(all) = Options::choices(item) else {
                assert!(Options::default().along(item).is_some(), "{item:?} slides");
                continue;
            };
            let mut o = Options::default();
            for (k, word) in all.iter().enumerate() {
                o.choose(item, k);
                assert_eq!(o.chosen(item), Some(k), "{item:?}");
                assert!(o.shown(item).starts_with(word), "{item:?}: {word}");
            }
        }
    }

    #[test]
    fn a_preset_sets_the_rest_until_one_is_changed() {
        let mut o = Options::default();
        let shown = |o: &Options| o.shown(Item::Preset);
        assert_eq!(shown(&o), "full");
        o.step(Item::Preset, true);
        assert_eq!((shown(&o).as_str(), o.graphics), ("light", Graphics::LIGHT));
        o.step(Item::Corners, true);
        assert_eq!(shown(&o), "custom");
        o.step(Item::Preset, true);
        assert_eq!(shown(&o), "light");
    }

    #[test]
    fn each_pages_defaults_leave_the_other_alone() {
        let mut o = Options::default();
        o.step(Item::Preset, true);
        o.step(Item::Volume, false);
        let both = o;
        o.reset(ITEMS);
        assert_eq!((o.graphics, o.volume), (Graphics::LIGHT, 100));
        o = both;
        o.reset(GRAPHICS);
        assert_eq!((o.graphics, o.volume), (Graphics::FULL, 95));
    }

    #[test]
    fn light_graphics_from_before_there_was_more_to_set_stay_light() {
        let was = r#"{"volume":40,"far_blur":true,"light":true,"fps":60}"#;
        let o = serde_json::from_str::<Options>(was).unwrap().sane();
        assert_eq!((o.graphics, o.volume, o.fps), (Graphics::LIGHT, 40, 60));
        // And what's changed after isn't undone by it.
        let mut o = o;
        o.step(Item::Preset, false);
        let kept = serde_json::to_string(&o).unwrap();
        let back = serde_json::from_str::<Options>(&kept).unwrap().sane();
        assert_eq!((back, back.graphics), (o, Graphics::FULL));
        let was = r#"{"far_blur":false,"light":false}"#;
        let o = serde_json::from_str::<Options>(was).unwrap().sane();
        assert_eq!((o.graphics.far_blur, o.graphics.lines), (false, 0));
    }

    #[test]
    fn nonsense_in_the_file_is_put_right() {
        let o: Options = serde_json::from_str("{\"fov\": 900, \"fps\": 7, \"mouse\": 0}").unwrap();
        let o = o.sane();
        assert_eq!((o.fov, o.fps, o.mouse, o.volume), (110, 0, 20, 100));
        let o: Options =
            serde_json::from_str(r#"{"lines": 1, "distance": 99, "clouds": 9}"#).unwrap();
        assert_eq!(o.sane().graphics, Graphics::FULL);
    }

    #[test]
    fn keys_are_kept_with_the_rest_and_nonsense_among_them_costs_nothing_else() {
        use crate::input::bindings::Act;
        let was = r#"{"volume":40,"clouds":1}"#;
        let o: Options = serde_json::from_str(was).unwrap();
        assert_eq!(o.keys, Bindings::default(), "there were none yet");
        let was = r#"{"volume":40,"keys":{"use":"Comma","dance":"KeyI","undo":"Nope","redo":7}}"#;
        let mut o: Options = serde_json::from_str(was).unwrap();
        assert_eq!((o.volume, o.keys.name(Act::Use)), (40, ",".into()));
        assert_eq!(o.keys.without().count(), 0);
        let back: Options = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
        // The settings' defaults leave them alone.
        o.reset(ITEMS);
        assert_eq!((o.volume, o.keys), (100, back.keys));
        let o: Options = serde_json::from_str(r#"{"volume":40,"keys":3}"#).unwrap();
        assert_eq!((o.volume, o.keys), (40, Bindings::default()));
    }
}
