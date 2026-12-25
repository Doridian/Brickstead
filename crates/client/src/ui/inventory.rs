//! The creative inventory: every shape and every colour on one screen, by
//! category, to put in the hotbar with a click. E opens and closes it
//! (Escape closes it too); while it's open the mouse is free to point.
//!
//! The layout is worked out here in screen pixels (y down) and drawn as
//! flat rectangles (see [`crate::ui`]), with each shape's icon a small
//! 3D brick drawn over its cell the way the hotbar draws its bricks.

use glam::Vec2;
use superbrick_common::colour::{self, COLOURS};
use superbrick_common::craft::ready;
use superbrick_common::shape::{BrickShape, Colour, ShapeId, ShapeRegistry, TORCH, TORCH_ON_WALL};
use superbrick_common::survival::gear;

use crate::ui::{self, UiRect, book};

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
const CATEGORIES: [&str; 11] = [
    "Bricks",
    "Plates",
    "Tiles",
    "Slopes",
    "Round",
    "Nature",
    "Treasure",
    "Electrical",
    "Tools",
    "Other",
    "Vehicles",
];
/// The one that isn't of shapes: what `craft::ready` has.
const VEHICLES: usize = 10;

/// Which of [`CATEGORIES`] a shape is in, by its name; anything new and
/// unknown lands in "Other", so every shape shows somewhere.
fn category(name: &str) -> usize {
    let starts = |p: &[&str]| p.iter().any(|p| name.starts_with(p));
    if starts(&["brick_"]) {
        0
    } else if starts(&["plate_"]) {
        1
    } else if starts(&["tile_"]) {
        2
    } else if starts(&["slope_"]) {
        3
    } else if starts(&["round_", "cone_", "dome_", "dish_", "rebar"]) {
        4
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
        5
    } else if starts(&["coin", "gold_"]) {
        6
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
        "jet_",
        "turntable",
    ]) {
        7
    } else if name == TORCH || name.ends_with("trowel") || crate::tools::Tool::of(name).is_some() {
        8
    } else {
        9
    }
}

/// A shape's or colour's name as shown: words, not identifiers.
pub fn display_name(name: &str) -> String {
    name.replace('_', " ")
}

// Layout, in pixels at full size.
const PAD: f32 = 18.0;
const TILE: f32 = 52.0;
const GAP: f32 = 6.0;
const PITCH: f32 = TILE + GAP;
const COLS: usize = 16;
/// Between categories sharing a row.
const BLOCK_GAP: f32 = 26.0;
/// A category's heading, above its cells.
const HEADING: f32 = 24.0;
const TITLE: f32 = 34.0;
const SWATCHES_PER_ROW: usize = 20;
const FOOTER: f32 = 34.0;
/// Screen kept clear below the panel, for the hotbar.
const HOTBAR_CLEARANCE: f32 = 84.0;
const SCREEN_MARGIN: f32 = 12.0;

/// Where everything goes, for one screen size.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub screen: Vec2,
    pub panel: Rect,
    /// Size of everything relative to full size (small screens shrink it).
    pub scale: f32,
    pub title: Vec2,
    /// Category names and where they're written.
    pub headings: Vec<(Vec2, &'static str)>,
    pub palette_heading: Vec2,
    /// Every shape's cell, then every colour's.
    pub cells: Vec<Cell>,
    /// Where the line naming what's pointed at starts.
    pub footer: Vec2,
    /// The shape each ready vehicle is shown as.
    ready: Vec<ShapeId>,
    /// For fingers: how far it's moved up.
    touch: Option<f32>,
}

impl Layout {
    pub fn new(reg: &ShapeRegistry, screen: Vec2) -> Self {
        Self::columns(reg, screen, COLS)
    }

    /// For fingers: cells of a size to tap, as many side by side as there's
    /// room for, and as long as that gets, moved up by `scroll`.
    pub fn for_touch(reg: &ShapeRegistry, screen: Vec2, scroll: f32) -> Self {
        let room = screen.x - 2.0 * (SCREEN_MARGIN + PAD) + GAP;
        let mut l = Self::columns(reg, screen, ((room / PITCH) as usize).clamp(4, COLS));
        // (Back to full size, about the middle.)
        let (middle, scale) = (screen.x / 2.0, l.scale);
        let top = l.panel.min.y;
        let length = l.panel.size.y / scale;
        let window = Rect {
            min: Vec2::new(middle + (l.panel.min.x - middle) / scale, SCREEN_MARGIN),
            size: Vec2::new(
                l.panel.size.x / scale,
                length.min(screen.y - HOTBAR_CLEARANCE - SCREEN_MARGIN),
            ),
        };
        let up = scroll.clamp(0.0, length - window.size.y);
        let place = |p: Vec2| {
            let at = (p - Vec2::new(middle, top)) / scale;
            Vec2::new(middle + at.x, SCREEN_MARGIN + at.y - up)
        };
        // Between the title and the panel's end, which stay; what doesn't
        // fit there is put out of the way.
        let from = SCREEN_MARGIN + TITLE;
        let shown = |y: f32, h: f32| y >= from && y + h <= window.min.y + window.size.y;
        let away = Vec2::splat(-1e4);
        for c in &mut l.cells {
            c.rect.min = place(c.rect.min);
            c.rect.size /= scale;
            if !shown(c.rect.min.y, c.rect.size.y) {
                c.rect.min = away;
            }
        }
        let texts = (l.headings.iter_mut().map(|h| &mut h.0))
            .chain([&mut l.palette_heading, &mut l.footer]);
        for p in texts {
            *p = place(*p);
            if !shown(p.y, HEADING * 0.8) {
                *p = away;
            }
        }
        l.title = window.min + Vec2::new(PAD, PAD - 6.0);
        l.panel = window;
        l.touch = Some(up);
        l.scale = 1.0;
        l
    }

    fn columns(reg: &ShapeRegistry, screen: Vec2, columns: usize) -> Self {
        // Shapes by category, each in registry order.
        let mut groups: Vec<Vec<Target>> = vec![Vec::new(); CATEGORIES.len()];
        for i in 0..reg.len() {
            let id = ShapeId(i as u16);
            // (A torch is one piece, wherever it goes; and gear is used by
            // itself, never built with.)
            let shown = |s: &&BrickShape| s.name != TORCH_ON_WALL && gear::of(&s.name).is_none();
            if let Some(shape) = reg.get(id).filter(shown) {
                groups[category(&shape.name)].push(Target::Shape(id));
            }
        }
        let ready: Vec<ShapeId> = (ready::SHOWN.iter())
            .filter_map(|name| reg.by_name(name))
            .collect();
        groups[VEHICLES] = (0..ready.len()).map(Target::Ready).collect();
        // Lay out at full size from the panel's corner, then fit it to the
        // screen.
        let width = columns as f32 * PITCH - GAP;
        let mut cells = Vec::new();
        let mut headings = Vec::new();
        let top = PAD + TITLE;
        let (mut x, mut y, mut row_h) = (0.0f32, top, 0.0f32);
        for (cat, ids) in groups.iter().enumerate().filter(|(_, g)| !g.is_empty()) {
            let cols = ids.len().min(columns);
            let rows = ids.len().div_ceil(columns);
            let w = cols as f32 * PITCH - GAP;
            if x > 0.0 && x + BLOCK_GAP + w > width {
                y += row_h;
                x = 0.0;
                row_h = 0.0;
            } else if x > 0.0 {
                x += BLOCK_GAP;
            }
            headings.push((Vec2::new(PAD + x, y), CATEGORIES[cat]));
            for (k, &target) in ids.iter().enumerate() {
                let at = Vec2::new(
                    PAD + x + (k % columns) as f32 * PITCH,
                    y + HEADING + (k / columns) as f32 * PITCH,
                );
                cells.push(Cell {
                    rect: Rect {
                        min: at,
                        size: Vec2::splat(TILE),
                    },
                    target,
                });
            }
            x += w;
            row_h = row_h.max(HEADING + rows as f32 * PITCH + GAP);
        }
        y += row_h;
        // The palette: the buildable colours, filling the width.
        let palette_heading = Vec2::new(PAD, y);
        y += HEADING;
        let per_row = (SWATCHES_PER_ROW * columns).div_ceil(COLS);
        let pitch = (width + GAP) / per_row as f32;
        let buildable = (0..COLOURS.len() as u16).filter(|&c| colour::is_buildable(Colour(c)));
        let mut rows = 0;
        for (k, c) in buildable.enumerate() {
            rows = k / per_row + 1;
            cells.push(Cell {
                rect: Rect {
                    min: Vec2::new(
                        PAD + (k % per_row) as f32 * pitch,
                        y + (k / per_row) as f32 * pitch,
                    ),
                    size: Vec2::splat(pitch - GAP),
                },
                target: Target::Colour(c),
            });
        }
        y += rows as f32 * pitch;
        let footer = Vec2::new(PAD, y + 4.0);
        let size = Vec2::new(width + 2.0 * PAD, y + FOOTER + PAD / 2.0);

        let room = Vec2::new(
            screen.x - 2.0 * SCREEN_MARGIN,
            screen.y - HOTBAR_CLEARANCE - SCREEN_MARGIN,
        );
        let scale = (room / size).min_element().clamp(0.25, 1.0);
        let origin = Vec2::new(
            (screen.x - size.x * scale) / 2.0,
            ((screen.y - HOTBAR_CLEARANCE - size.y * scale) / 2.0).max(SCREEN_MARGIN),
        )
        .round();
        let place = |p: Vec2| origin + p * scale;
        for c in &mut cells {
            c.rect.min = place(c.rect.min);
            c.rect.size *= scale;
        }
        for (p, _) in &mut headings {
            *p = place(*p);
        }
        Self {
            screen,
            panel: Rect {
                min: origin,
                size: size * scale,
            },
            scale,
            ready,
            touch: None,
            title: place(Vec2::new(PAD, PAD - 2.0)),
            headings,
            palette_heading: place(palette_heading),
            cells,
            footer: place(footer),
        }
    }

    /// All of it `by` further down, on a screen as much higher.
    fn lower(&mut self, by: f32) {
        let texts = (self.headings.iter_mut().map(|h| &mut h.0)).chain([
            &mut self.palette_heading,
            &mut self.footer,
            &mut self.title,
            &mut self.panel.min,
            &mut self.screen,
        ]);
        (texts.chain(self.cells.iter_mut().map(|c| &mut c.rect.min))).for_each(|p| p.y += by);
    }

    /// What's under the pointer at `p`.
    pub fn hit(&self, p: Vec2) -> Option<Target> {
        self.cells
            .iter()
            .find(|c| c.rect.contains(p))
            .map(|c| c.target)
    }

    /// The shape cells: each shape and the middle and size of its cell, for
    /// its icon.
    #[cfg(test)]
    fn shape_cells(&self) -> impl Iterator<Item = (ShapeId, Rect)> + '_ {
        self.cells.iter().filter_map(|c| match c.target {
            Target::Shape(s) => Some((s, c.rect)),
            Target::Colour(_) | Target::Ready(_) => None,
        })
    }

    /// The cells with an icon: the shape in each, its cell, and what it's of.
    pub fn icon_cells(&self) -> impl Iterator<Item = (ShapeId, Rect, Target)> + '_ {
        let icon = |c: &Cell| match c.target {
            Target::Shape(s) => Some((s, c.rect, c.target)),
            Target::Ready(k) => Some((*self.ready.get(k)?, c.rect, c.target)),
            Target::Colour(_) => None,
        };
        self.cells.iter().filter_map(icon)
    }

    /// Screen pixels per font pixel.
    fn font_px(&self) -> f32 {
        (2.0 * self.scale).round().max(1.0)
    }

    /// Everything but the icons, as rectangles: the panel, its headings,
    /// cells (the hovered one lit, the selected shape and colour marked),
    /// swatches, and the name of what's pointed at. `key` shuts it.
    pub fn draw(
        &self,
        reg: &ShapeRegistry,
        hover: Option<Target>,
        selected: (ShapeId, u16),
        slot: usize,
        carried: Option<Carried>,
        key: &str,
    ) -> Vec<UiRect> {
        const WHITE: [f32; 3] = [0.95, 0.95, 0.95];
        const GOLD: [f32; 3] = [1.0, 0.82, 0.35];
        const DIM: [f32; 3] = [0.65, 0.68, 0.74];
        let mut out = Vec::new();
        let s = self.scale;
        let px = self.font_px();
        let line = |rect: Rect, w: f32, rgb, a, out: &mut Vec<UiRect>| {
            ui::outline(out, rect.min, rect.size, (w * s).max(1.0), rgb, a)
        };

        // The panel: dark and see-through, with a faint rim.
        let p = self.panel;
        out.push(UiRect::srgb(p.min, p.size, [0.04, 0.05, 0.07], 0.93));
        line(p, 2.0, [1.0, 1.0, 1.0], 0.14, &mut out);

        let title = match carried {
            Some(c) => format!("Your bag, {}% full", c.full),
            None => "Creative inventory".into(),
        };
        ui::text(&mut out, self.title, &title, px, WHITE);
        let hint = match self.touch {
            Some(_) => "Tap here to close".into(),
            None => format!("{key} or Esc to close"),
        };
        let hint_at = Vec2::new(
            p.min.x + p.size.x - PAD * s - ui::text_width(&hint, px),
            self.title.y,
        );
        // (On a narrow one there's no room for both.)
        if hint_at.x > self.title.x + ui::text_width(&title, px) {
            ui::text(&mut out, hint_at, &hint, px, DIM);
        }
        for &(at, name) in &self.headings {
            ui::text(&mut out, at, name, px, GOLD);
        }
        ui::text(&mut out, self.palette_heading, "Colours", px, GOLD);

        for cell in &self.cells {
            let r = cell.rect;
            let hovered = hover == Some(cell.target);
            match cell.target {
                Target::Shape(_) | Target::Ready(_) => {
                    let chosen = cell.target == Target::Shape(selected.0);
                    let a = if hovered {
                        0.22
                    } else if chosen {
                        0.14
                    } else {
                        0.06
                    };
                    out.push(UiRect::srgb(r.min, r.size, [1.0; 3], a));
                    if hovered {
                        line(r, 2.0, GOLD, 0.95, &mut out);
                    } else if chosen {
                        line(r, 2.0, WHITE, 0.85, &mut out);
                    }
                }
                Target::Colour(c) => {
                    let def = &COLOURS[c as usize];
                    let rgb = def.rgb.map(|v| v as f32 / 255.0);
                    if colour::is_clear(Colour(c)) {
                        // See-through: over a checker, half covering it.
                        let half = r.size / 2.0;
                        for (i, shade) in [0.8, 0.35, 0.35, 0.8].into_iter().enumerate() {
                            let at = r.min + half * Vec2::new((i % 2) as f32, (i / 2) as f32);
                            out.push(UiRect::srgb(at, half, [shade; 3], 1.0));
                        }
                        out.push(UiRect::srgb(r.min, r.size, rgb, 0.6));
                    } else {
                        out.push(UiRect::srgb(r.min, r.size, rgb, 1.0));
                    }
                    let n = carried.map_or(0, |b| (b.of)(c));
                    if n > 0 {
                        let label = ui::hearts::short(n);
                        let wide = Vec2::new(ui::text_width(&label, 1.0), 10.0);
                        let at = (r.centre() - wide / 2.0).floor();
                        ui::text(&mut out, at, &label, 1.0, WHITE);
                    }
                    if hovered {
                        line(r, 3.0, GOLD, 1.0, &mut out);
                    } else if c == selected.1 {
                        line(r, 3.0, WHITE, 1.0, &mut out);
                        let inner = Rect {
                            min: r.min + 3.0 * s,
                            size: r.size - 6.0 * s,
                        };
                        line(inner, 1.0, [0.0; 3], 0.8, &mut out);
                    } else {
                        line(r, 1.0, [0.0; 3], 0.5, &mut out);
                    }
                }
            }
        }

        // What's pointed at, else what's selected.
        let colour_name = |c: u16| display_name(COLOURS[c as usize].name);
        let shape_name = |id| reg.get(id).map_or(String::new(), |s| display_name(&s.name));
        let (text, rgb) = match hover {
            Some(Target::Shape(id)) => (shape_name(id), WHITE),
            Some(Target::Colour(c)) => (colour_name(c), WHITE),
            Some(Target::Ready(k)) => (
                format!("a {}, ready to go: sets one down", ready::NAMES[k]),
                WHITE,
            ),
            None => (
                format!(
                    "slot {}: {} in {}",
                    slot + 1,
                    shape_name(selected.0),
                    colour_name(selected.1)
                ),
                DIM,
            ),
        };
        if let Some(c) = carried {
            let shape = match hover {
                Some(Target::Shape(id)) => id,
                _ => selected.0,
            };
            // (Of what's pointed at in the colours, just how much there is.)
            let what = match hover {
                Some(Target::Colour(c2)) => format!("{} in it", (c.of)(c2)),
                _ => (c.told)(shape),
            };
            // Smaller if there's much to say.
            let wide = |px| ui::text_width(&text, px) + 3.0 * px * 6.0;
            let room = p.size.x - 2.0 * PAD * s;
            let fits = |px: &f32| wide(*px) + ui::text_width(&what, *px) <= room;
            let px = [px, px - 1.0]
                .into_iter()
                .find(fits)
                .unwrap_or(1.0)
                .max(1.0);
            ui::text(&mut out, self.footer, &text, px, rgb);
            ui::text(&mut out, self.footer + Vec2::X * wide(px), &what, px, DIM);
        } else {
            ui::text(&mut out, self.footer, &text, px, rgb);
        }
        out
    }
}

/// Whether the inventory is open, where the pointer is over it, and its
/// layout for the current screen.
#[derive(Default)]
pub struct Inventory {
    open: bool,
    /// The pointer, in window pixels.
    pub cursor: Option<Vec2>,
    layout: Option<Layout>,
    /// How far it's been moved up, if it's for fingers.
    scroll: Option<f32>,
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
        self.scroll = self.scroll.map(|_| 0.0);
    }

    /// The layout for a `screen` pixels in size.
    pub fn layout(&mut self, reg: &ShapeRegistry, screen: Vec2) -> &Layout {
        if self.layout.as_ref().is_none_or(|l| l.screen != screen) {
            let over = if self.tabs { book::TOP + 4.0 } else { 0.0 };
            let room = screen - Vec2::Y * over;
            let mut l = match self.scroll {
                Some(up) => Layout::for_touch(reg, room, up),
                None => Layout::new(reg, room),
            };
            l.lower(over);
            self.layout = Some(l);
            // (No further than it goes.)
            self.scroll = self.layout.as_ref().and_then(|l| l.touch);
        }
        self.layout.as_ref().expect("just made")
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
        if self.scroll.is_some() != on {
            self.scroll = on.then_some(0.0);
            self.layout = None;
        }
    }

    /// Dragged up by `by`.
    pub fn drag(&mut self, by: f32) {
        if let Some(up) = &mut self.scroll {
            *up += by;
            self.layout = None;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingers_reach_all_of_it() {
        let reg = ShapeRegistry::builtin();
        for screen in [Vec2::new(600.0, 1298.0), Vec2::new(1385.0, 640.0)] {
            let mut inv = Inventory::default();
            inv.set_touch(true);
            inv.set_open(true);
            let mut seen = std::collections::HashSet::new();
            let first = inv.layout(&reg, screen).cells[0];
            assert_eq!(first.rect.size, Vec2::splat(TILE));
            let all = inv.layout(&reg, screen).cells.len();
            for _ in 0..40 {
                let l = inv.layout(&reg, screen);
                for (k, c) in l.cells.iter().enumerate() {
                    let far = c.rect.min + c.rect.size;
                    if c.rect.min.x > 0.0 {
                        assert!(c.rect.min.y >= SCREEN_MARGIN + TITLE && far.x < screen.x);
                        assert!(far.y <= screen.y - HOTBAR_CLEARANCE);
                        seen.insert(k);
                    }
                }
                inv.drag(80.0);
            }
            assert_eq!(seen.len(), all, "all of it goes by");
            inv.drag(-1e6);
            assert_eq!(inv.layout(&reg, screen).cells[0], first);
        }
    }

    #[test]
    fn every_shape_and_buildable_colour_appears_once() {
        let reg = ShapeRegistry::builtin();
        for screen in [Vec2::new(1920.0, 1080.0), Vec2::new(800.0, 600.0)] {
            let layout = Layout::new(&reg, screen);
            let mut shapes: Vec<u16> = layout.shape_cells().map(|(s, _)| s.0).collect();
            shapes.sort_unstable();
            let on_wall = reg.by_name(TORCH_ON_WALL).unwrap().0;
            let offered: Vec<u16> = (0..reg.len() as u16)
                .filter(|&s| s != on_wall)
                .filter(|&s| gear::of(&reg.get(ShapeId(s)).unwrap().name).is_none())
                .collect();
            assert_eq!(shapes, offered);
            let colours: Vec<u16> = layout
                .cells
                .iter()
                .filter_map(|c| match c.target {
                    Target::Colour(c) => Some(c),
                    Target::Shape(_) | Target::Ready(_) => None,
                })
                .collect();
            let buildable: Vec<u16> = (0..COLOURS.len() as u16)
                .filter(|&c| colour::is_buildable(Colour(c)))
                .collect();
            assert_eq!(colours, buildable);
        }
    }

    #[test]
    fn categories_come_in_order_and_nothing_known_is_other() {
        let reg = ShapeRegistry::builtin();
        let layout = Layout::new(&reg, Vec2::new(1920.0, 1080.0));
        let order: Vec<usize> = layout
            .shape_cells()
            .map(|(s, _)| category(&reg.get(s).unwrap().name))
            .collect();
        assert!(order.is_sorted(), "{order:?}");
        let names: Vec<&str> = layout.headings.iter().map(|h| h.1).collect();
        assert_eq!(&names[..4], ["Bricks", "Plates", "Tiles", "Slopes"]);
        assert!(names.contains(&"Electrical") && names.contains(&"Nature"));
        for (s, _) in layout.shape_cells() {
            let name = &reg.get(s).unwrap().name;
            if category(name) == 9 {
                assert!(
                    ["seat_2x2", "fence_1x4", "bed_2x6"].contains(&name.as_str()),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn cells_fit_the_panel_and_do_not_overlap() {
        let reg = ShapeRegistry::builtin();
        for screen in [
            Vec2::new(1920.0, 1080.0),
            Vec2::new(1280.0, 720.0),
            Vec2::new(800.0, 600.0),
        ] {
            let l = Layout::new(&reg, screen);
            assert!(l.panel.min.cmpge(Vec2::ZERO).all());
            assert!(l.panel.min.y + l.panel.size.y <= screen.y - HOTBAR_CLEARANCE + 1.0);
            assert!(l.panel.min.x + l.panel.size.x <= screen.x);
            let end = l.panel.min + l.panel.size;
            for (i, a) in l.cells.iter().enumerate() {
                assert!(a.rect.min.cmpge(l.panel.min).all());
                assert!((a.rect.min + a.rect.size).cmple(end).all());
                for b in &l.cells[i + 1..] {
                    let apart = (a.rect.min + a.rect.size).cmple(b.rect.min).any()
                        || (b.rect.min + b.rect.size).cmple(a.rect.min).any();
                    assert!(apart, "{a:?} overlaps {b:?}");
                }
            }
        }
    }

    #[test]
    fn hit_finds_the_cell_under_the_pointer() {
        let reg = ShapeRegistry::builtin();
        let l = Layout::new(&reg, Vec2::new(1920.0, 1080.0));
        for cell in &l.cells {
            assert_eq!(l.hit(cell.rect.centre()), Some(cell.target));
            assert_eq!(l.hit(cell.rect.min), Some(cell.target));
        }
        // The gap between the first two cells, and outside the panel.
        let a = l.cells[0].rect;
        assert_eq!(
            l.hit(Vec2::new(a.min.x + a.size.x + 1.0, a.centre().y)),
            None
        );
        assert_eq!(l.hit(Vec2::new(1.0, 1.0)), None);
        let brick = reg.by_name("brick_2x4").unwrap();
        let at = l.shape_cells().find(|c| c.0 == brick).unwrap().1.centre();
        assert_eq!(l.hit(at), Some(Target::Shape(brick)));
    }

    #[test]
    fn inventory_remembers_the_layout_per_screen_size() {
        let reg = ShapeRegistry::builtin();
        let mut inv = Inventory::default();
        let first = inv.layout(&reg, Vec2::new(1920.0, 1080.0)).cells[0]
            .rect
            .centre();
        inv.cursor = Some(first);
        assert!(matches!(inv.hover(), Some(Target::Shape(_))));
        let small = inv.layout(&reg, Vec2::new(800.0, 600.0)).scale;
        assert!(small < 1.0);
    }

    #[test]
    fn what_a_piece_takes_is_told_within_the_panel() {
        let reg = ShapeRegistry::builtin();
        let l = Layout::new(&reg, Vec2::new(1920.0, 1080.0));
        let carried = Carried {
            full: 0,
            of: &|_| 0,
            told: &|_| "takes 8 glass, 4 copper, 1 gold; enough for 0".into(),
        };
        let shape = reg.by_name("slope_inverted_2x2").unwrap();
        let all = l.draw(&reg, None, (shape, 0), 0, Some(carried), "E");
        let end = l.panel.min.x + l.panel.size.x;
        let over = all.iter().find(|r| r.rect[0] + r.rect[2] > end + 1.0);
        assert!(over.is_none(), "{over:?}, {end}");
    }
}
