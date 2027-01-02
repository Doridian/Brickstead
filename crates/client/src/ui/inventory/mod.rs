//! The inventory, creative or the bag in survival: a list of categories,
//! the shapes of the one chosen, and every colour, to put in the hotbar with
//! a click. While it's open the mouse is free to point.
//!
//! Where it all goes is worked out in `layout.rs`, in screen pixels (y
//! down), and drawn as flat rectangles by `draw.rs`, with each shape's icon a
//! small 3D brick drawn over its cell the way the hotbar draws its bricks.

mod draw;
mod layout;
#[cfg(test)]
mod tests;

use brickstead_common::plumb::{PUMPS, VALVES};
use brickstead_common::rail::POINTS;
use brickstead_common::shape::{DOORS, ShapeId, ShapeRegistry, TORCH, TORCH_ON_WALL};
use brickstead_common::survival::bag::HEARTSTONE;
use brickstead_common::survival::gear;
use glam::Vec2;

use crate::ui::book;
use layout::{Layout, PITCH, TITLE, View};

/// What the player carries, in survival.
#[derive(Clone, Copy)]
pub struct Carried<'a> {
    /// How full their bag is, in percent.
    pub full: u32,
    /// How much of a colour's in it.
    pub of: &'a dyn Fn(u16) -> u32,
    /// What a piece takes, and for how many there's enough.
    pub told: &'a dyn Fn(ShapeId) -> String,
}

/// What a cell holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Shape(ShapeId),
    Colour(u16),
    /// A vehicle of `craft::ready`.
    Ready(usize),
    /// One of the list's: shows what's in it.
    Category(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub min: Vec2,
    pub size: Vec2,
}

impl Rect {
    pub fn contains(&self, p: Vec2) -> bool {
        p.cmpge(self.min).all() && p.cmplt(self.min + self.size).all()
    }

    /// Whether what's `tall` from `y` down is all in its height, give or take
    /// what was lost in working it out.
    fn spans(&self, y: f32, tall: f32) -> bool {
        y >= self.min.y - 0.5 && y + tall <= self.min.y + self.size.y + 0.5
    }

    pub fn centre(&self) -> Vec2 {
        self.min + self.size / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub rect: Rect,
    pub target: Target,
}

/// Categories, in the order shown.
const CATEGORIES: [&str; 14] = [
    "Bricks",
    "Plates",
    "Tiles",
    "Slopes",
    "Arches and wedges",
    "Round",
    "Windows and doors",
    "Nature",
    "Treasure",
    "Electrical",
    "Tools",
    "Other",
    "Vehicles",
    "Everything",
];
/// What each has for a picture: any of its shapes, if there's none so called.
const PICTURES: [&str; 14] = [
    "brick_2x4",
    "plate_2x4",
    "tile_2x2",
    "slope_2x2",
    "arch_1x4",
    "round_brick_2x2",
    "window_1x2x2",
    "cactus_2x2",
    "gold_bar",
    "battery_2x2",
    "compass",
    "seat_2x2",
    "wheel",
    "brick_2x2",
];
/// The one that isn't of shapes: what `craft::ready` has.
const VEHICLES: usize = 12;
/// All of the others, one under the other.
const EVERYTHING: usize = 13;

/// Which of [`CATEGORIES`] a shape is in, by its name; anything new and
/// unknown lands in "Other", so every shape shows somewhere.
fn category(name: &str) -> usize {
    let starts = |p: &[&str]| p.iter().any(|p| name.starts_with(p));
    let has = |p: &[&str]| p.iter().any(|p| name.contains(p));
    if starts(&["round_", "cone_", "dome_", "dish_", "slide_", "rebar"])
        || has(&["_round_", "_quarter_"])
    {
        5
    } else if starts(&["arch_", "plate_cut_", "plate_wing_"]) {
        4
    } else if starts(&["window_", "door_", "panel_", "fence_"]) {
        6
    } else if starts(&["brick_"]) {
        0
    } else if starts(&["plate_"]) {
        1
    } else if starts(&["tile_"]) {
        2
    } else if starts(&["slope_"]) {
        3
    } else if starts(&[
        "flower",
        "cactus_",
        "palm_leaf",
        "plant",
        "seaweed",
        "coral",
        "fern",
        "vine",
        "grass_",
        "tulip",
        "trunk_",
        "palm_trunk",
        "crystal_",
        "stala",
    ]) {
        7
    } else if name == HEARTSTONE || starts(&["coin", "gold_"]) {
        8
    } else if starts(&[
        "lamp",
        "solar_",
        "battery_",
        "wire",
        "pipe_",
        "key_",
        "fiber",
        "gate_",
        "diode",
        "inverter",
        "attenuator",
        "amplifier",
        "switch_",
        "breaker_",
        "daylight",
        "relay",
        "motor",
        "axle_",
        "gear_",
        "wheel",
        "small_wheels",
        "bearing",
        "servo",
        "spring",
        "drain",
        "pulley_",
        "rope_",
        "belt",
        "propeller",
        "rotor",
        "skirt_",
        "jet_",
        "turntable",
        "rail_",
        "coupler",
        "water_",
        "hose_",
    ]) {
        9
    } else if name.contains(':')
        || name == TORCH
        || name.ends_with("trowel")
        || crate::tools::Tool::of(name).is_some()
    {
        10
    } else {
        11
    }
}

/// A torch is one piece, wherever it goes, and a door one, open or shut, as
/// are a pump and a valve.
fn is_left_out(name: &str) -> bool {
    let set = [
        TORCH_ON_WALL,
        DOORS[1],
        PUMPS[1],
        VALVES[1],
        POINTS[0][1],
        POINTS[1][1],
    ];
    set.contains(&name) || gear::of(name).is_some()
}

/// A shape's or colour's name as shown: words, not identifiers.
pub fn display_name(name: &str) -> String {
    if name.contains(':') {
        return crate::packs::title_of(name);
    }
    if let Some(crate::tools::Tool::Rifle(skin)) = crate::tools::Tool::of(name) {
        return format!("{} rifle", crate::tools::rifle::brand(skin));
    }
    // (Which of its states a valve is in shows.)
    let name = if VALVES.contains(&name) {
        "water_valve"
    } else {
        name
    };
    if let Some(kind) = brickstead_common::fauna::band::sea::Kind::of_piece(name) {
        return kind.name().into();
    }
    name.replace('_', " ")
}

/// Whether the inventory is open, where the pointer is over it, and its
/// layout for the current screen.
#[derive(Default)]
pub struct Inventory {
    open: bool,
    /// The pointer, in window pixels.
    pub cursor: Option<Vec2>,
    layout: Option<Layout>,
    /// Whether it's for fingers, and how far it's been moved up.
    touch: bool,
    scroll: f32,
    /// The category shown, which stays as it's shut.
    shown: usize,
    /// How far the wheel's gone towards the next.
    turned: f32,
    /// There are other pages (`book.rs`), whose tabs go over it.
    tabs: bool,
}

impl Inventory {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        self.layout = None;
        self.scroll = 0.0;
    }

    /// The layout for a `screen` pixels in size.
    pub fn layout(&mut self, reg: &ShapeRegistry, screen: Vec2) -> &Layout {
        if self.layout.as_ref().is_none_or(|l| l.screen != screen) {
            let over = if self.tabs { book::TOP + 4.0 } else { 0.0 };
            let room = screen - Vec2::Y * over;
            let view = View {
                screen: room,
                touch: self.touch,
                shown: self.shown,
                scroll: self.scroll,
            };
            let mut l = Layout::new(reg, view);
            l.lower(over);
            // (No further than it goes.)
            self.scroll = l.scroll;
            self.layout = Some(l);
        }
        self.layout.as_ref().expect("just made")
    }

    /// The category whose shapes are shown.
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// Show another category.
    pub fn show(&mut self, category: usize) {
        self.shown = category.min(EVERYTHING);
        self.scroll = 0.0;
        self.layout = None;
    }

    /// The same by its name, or how that starts. (For pictures.)
    pub fn show_named(&mut self, name: &str) {
        let is_it = |c: &&str| c.to_lowercase().starts_with(&name.to_lowercase());
        if let Some(k) = CATEGORIES.iter().position(is_it) {
            self.show(k);
        }
    }

    /// Have room for tabs, or not.
    pub fn set_tabs(&mut self, on: bool) {
        if self.tabs != on {
            self.tabs = on;
            self.layout = None;
        }
    }

    /// The tabs over it, if it has any; `keys` open them.
    pub fn tabs(&self, keys: &[(book::Page, String)]) -> Vec<book::Tab> {
        match self.layout.as_ref().filter(|_| self.tabs) {
            Some(l) => book::tabs(l.panel.min + Vec2::new(4.0, -book::TOP), keys),
            None => Vec::new(),
        }
    }

    /// Whether the pointer's on those.
    pub fn on_tabs(&self, keys: &[(book::Page, String)]) -> bool {
        let on = |c| self.tabs(keys).iter().any(|t| t.rect.contains(c));
        self.cursor.is_some_and(on)
    }

    /// Have it be for fingers, or a mouse.
    pub fn set_touch(&mut self, on: bool) {
        if self.touch != on {
            self.touch = on;
            self.scroll = 0.0;
            self.layout = None;
        }
    }

    /// Dragged up by `by`.
    pub fn drag(&mut self, by: f32) {
        self.scroll += by;
        self.layout = None;
    }

    /// The wheel turned so many notches up. Over the list that goes to the
    /// next category, elsewhere it moves the shapes. Whether it does anything:
    /// not if all of them are in sight.
    pub fn wheel(&mut self, by: f32) -> bool {
        if matches!(self.hover(), Some(Target::Category(_))) {
            self.turned += by;
            let steps = self.turned.trunc();
            self.turned -= steps;
            if steps != 0.0 {
                let to = self.shown as f32 - steps;
                self.show(to.clamp(0.0, EVERYTHING as f32) as usize);
            }
            return true;
        }
        let moves = self.layout.as_ref().is_some_and(|l| l.longest > 0.0);
        if moves {
            self.drag(-by * PITCH);
        }
        moves
    }

    /// Whether the pointer's on it at all.
    pub fn holds(&self) -> bool {
        let on = |l: &Layout| {
            // (A tap on its title closes it.)
            let top = l.panel.min.y + TITLE;
            self.cursor
                .is_some_and(|c| l.panel.contains(c) && c.y > top)
        };
        self.layout.as_ref().is_some_and(on)
    }

    /// Where its title is, and how big its letters are.
    pub fn title(&self) -> Option<(Vec2, f32)> {
        let l = self.layout.as_ref()?;
        Some((l.title, l.font_px()))
    }

    /// What the pointer is over.
    pub fn hover(&self) -> Option<Target> {
        let layout = self.layout.as_ref()?;
        layout.hit(self.cursor?)
    }
}
