//! The creative inventory: every shape and every colour on one screen, by
//! category, to put in the hotbar with a click. E opens and closes it
//! (Escape closes it too); while it's open the mouse is free to point.
//!
//! The layout is worked out here in screen pixels (y down) and drawn as
//! flat rectangles (see [`crate::ui`]), with each shape's icon a small
//! 3D brick drawn over its cell the way the hotbar draws its bricks.

use brickstead_common::colour::{self, COLOURS};
use brickstead_common::craft::ready;
use brickstead_common::plumb::{PUMPS, VALVES};
use brickstead_common::shape::{Colour, DOORS, ShapeId, ShapeRegistry, TORCH, TORCH_ON_WALL};
use brickstead_common::survival::bag::HEARTSTONE;
use brickstead_common::survival::gear;
use glam::Vec2;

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
const CATEGORIES: [&str; 13] = [
    "Bricks",
    "Plates",
    "Tiles",
    "Slopes",
    "Arches and wedges",
    "Round",
    "Windows, doors and walls",
    "Nature",
    "Treasure",
    "Electrical",
    "Tools",
    "Other",
    "Vehicles",
];
/// The one that isn't of shapes: what `craft::ready` has.
const VEHICLES: usize = 12;

/// Which of [`CATEGORIES`] a shape is in, by its name; anything new and
/// unknown lands in "Other", so every shape shows somewhere.
fn category(name: &str) -> usize {
    let starts = |p: &[&str]| p.iter().any(|p| name.starts_with(p));
    let has = |p: &[&str]| p.iter().any(|p| name.contains(p));
    if starts(&["round_", "cone_", "dome_", "dish_", "rebar"]) || has(&["_round_", "_quarter_"]) {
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
        "water_",
        "hose_",
    ]) {
        9
    } else if name == TORCH || name.ends_with("trowel") || crate::tools::Tool::of(name).is_some() {
        10
    } else {
        11
    }
}

/// A torch is one piece, wherever it goes, and a door one, open or shut, as
/// are a pump and a valve.
fn is_left_out(name: &str) -> bool {
    [TORCH_ON_WALL, DOORS[1], PUMPS[1], VALVES[1]].contains(&name) || gear::of(name).is_some()
}

/// A shape's or colour's name as shown: words, not identifiers.
pub fn display_name(name: &str) -> String {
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
/// From one colour to the next, where they're beside the shapes.
const SWATCH: f32 = 42.0;
/// Rather than have everything smaller than this, it moves up and down.
const LEAST_SCALE: f32 = 0.85;
/// Where what isn't seen goes.
const AWAY: Vec2 = Vec2::splat(-1e4);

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
    touch: bool,
    /// How far the shapes are moved up, and how far they can be: nought if
    /// there's room for all of them.
    scroll: f32,
    longest: f32,
    /// What moves of the panel.
    window: Rect,
}

impl Layout {
    /// For a mouse: all at once if that leaves the cells big enough to see
    /// what's in them, else the shapes go by, moved up by `scroll`, and the
    /// colours stay: beside them, or under them if it isn't wide enough.
    pub fn new(reg: &ShapeRegistry, screen: Vec2, scroll: f32) -> Self {
        let mut l = Self::columns(reg, screen, COLS);
        if l.scale >= LEAST_SCALE {
            return l;
        }
        // Back to full size, from the panel's corner.
        let (from, was) = (l.panel.min, l.scale);
        let whole = |p: Vec2| (p - from) / was;
        let shapes = Vec2::new(l.panel.size.x / was, whole(l.palette_heading).y);
        let colours = l
            .cells
            .iter()
            .filter(|c| matches!(c.target, Target::Colour(_)));
        let n = colours.count();
        let top = PAD + TITLE;
        let tall = screen.y - HOTBAR_CLEARANCE - 2.0 * SCREEN_MARGIN;
        let room = screen.x - 2.0 * SCREEN_MARGIN;
        let beside = screen.x > 1.5 * screen.y;
        // How many colours side by side, how big that has all of it, and
        // how high the colours are then.
        let fit = |across: usize| {
            let wide = match beside {
                true => shapes.x + across as f32 * SWATCH + PAD,
                false => shapes.x,
            };
            let scale = (room / wide).min(LEAST_SCALE);
            let pitch = match beside {
                true => SWATCH,
                false => (shapes.x - 2.0 * PAD + GAP) / across as f32,
            };
            let high = HEADING + n.div_ceil(across) as f32 * pitch;
            (across, wide, scale, pitch, high)
        };
        let fits = |f: &(usize, f32, f32, f32, f32)| {
            let part = if beside { 1.0 } else { 0.4 };
            (top + f.4 + FOOTER) * f.2 <= tall * part
        };
        let least = if beside { 6 } else { SWATCHES_PER_ROW };
        let (across, wide, scale, pitch, high) = (least..n.max(least))
            .map(fit)
            .find(fits)
            .unwrap_or_else(|| fit(n.max(least)));
        let panel = Rect {
            min: Vec2::new((screen.x - wide * scale) / 2.0, SCREEN_MARGIN).round(),
            size: Vec2::new(wide * scale, tall),
        };
        let place = |p: Vec2| panel.min + p * scale;
        let footer = tall / scale - FOOTER;
        let palette = match beside {
            true => Vec2::new(shapes.x, top),
            false => Vec2::new(PAD, footer - high),
        };
        let bottom = if beside { footer } else { palette.y };
        l.window = Rect {
            min: place(Vec2::Y * top),
            size: Vec2::new(shapes.x, bottom - top) * scale,
        };
        l.longest = ((shapes.y - bottom) * scale).max(0.0);
        l.scroll = scroll.clamp(0.0, l.longest);
        let mut k = 0;
        for c in &mut l.cells {
            if let Target::Colour(_) = c.target {
                let at = Vec2::new((k % across) as f32, (k / across) as f32) * pitch;
                c.rect.min = place(palette + Vec2::Y * HEADING + at);
                c.rect.size = Vec2::splat((pitch - GAP) * scale);
                k += 1;
                continue;
            }
            c.rect.min = place(whole(c.rect.min)) - Vec2::Y * l.scroll;
            c.rect.size *= scale / was;
            if !l.window.spans(c.rect.min.y, c.rect.size.y) {
                c.rect.min = AWAY;
            }
        }
        for (p, _) in &mut l.headings {
            *p = place(whole(*p)) - Vec2::Y * l.scroll;
            // (Not one by itself, with nothing seen under it.)
            if !l.window.spans(p.y, (HEADING + TILE) * scale) {
                *p = AWAY;
            }
        }
        l.title = place(whole(l.title));
        l.palette_heading = place(palette);
        l.footer = place(Vec2::new(PAD, footer + 6.0));
        l.panel = panel;
        l.scale = scale;
        l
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
        let within = Rect {
            min: Vec2::new(window.min.x, SCREEN_MARGIN + TITLE),
            size: Vec2::new(window.size.x, window.size.y - TITLE),
        };
        for c in &mut l.cells {
            c.rect.min = place(c.rect.min);
            c.rect.size /= scale;
            if !within.spans(c.rect.min.y, c.rect.size.y) {
                c.rect.min = AWAY;
            }
        }
        let texts = (l.headings.iter_mut().map(|h| &mut h.0))
            .chain([&mut l.palette_heading, &mut l.footer]);
        for p in texts {
            *p = place(*p);
            if !within.spans(p.y, HEADING * 0.8) {
                *p = AWAY;
            }
        }
        l.title = window.min + Vec2::new(PAD, PAD - 6.0);
        l.panel = window;
        l.touch = true;
        l.scroll = up;
        l.longest = length - window.size.y;
        l.window = within;
        l.scale = 1.0;
        l
    }

    fn columns(reg: &ShapeRegistry, screen: Vec2, columns: usize) -> Self {
        // Shapes by category, each in registry order.
        let mut groups: Vec<Vec<Target>> = vec![Vec::new(); CATEGORIES.len()];
        for i in 0..reg.len() {
            let id = ShapeId(i as u16);
            if let Some(shape) = reg.get(id).filter(|s| !is_left_out(&s.name)) {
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
            touch: false,
            scroll: 0.0,
            longest: 0.0,
            window: Rect {
                min: origin,
                size: size * scale,
            },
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
            &mut self.window.min,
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
            true => "Tap here to close".into(),
            false => format!("{key} or Esc to close"),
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
        // How far down it is, if there's more than is seen.
        if self.longest > 0.0 {
            let w = self.window;
            let part = w.size.y / (w.size.y + self.longest);
            let at = (w.size.y * (1.0 - part)) * self.scroll / self.longest;
            let min = Vec2::new(w.min.x + w.size.x - 9.0 * s, w.min.y);
            let wide = 5.0 * s;
            out.push(UiRect::srgb(min, Vec2::new(wide, w.size.y), [1.0; 3], 0.06));
            let (bar, tall) = (min + Vec2::Y * at, w.size.y * part);
            out.push(UiRect::srgb(bar, Vec2::new(wide, tall), DIM, 0.8));
        }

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
            Some(Target::Shape(id)) if reg.by_name("lamp_hood") == Some(id) => {
                let how = "on a motor, it turns the beam of the lamp in it";
                (format!("{}: {how}", shape_name(id)), WHITE)
            }
            Some(Target::Shape(id)) => (shape_name(id), WHITE),
            Some(Target::Colour(c)) if c == colour::LAMP.0 => {
                let how = "with bricks on all sides but one, it throws a beam";
                (format!("{}: {how}", colour_name(c)), WHITE)
            }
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
    /// Whether it's for fingers, and how far it's been moved up.
    touch: bool,
    scroll: f32,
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
            let mut l = match self.touch {
                true => Layout::for_touch(reg, room, self.scroll),
                false => Layout::new(reg, room, self.scroll),
            };
            l.lower(over);
            // (No further than it goes.)
            self.scroll = l.scroll;
            self.layout = Some(l);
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

    /// The wheel turned so many notches up. Whether that moves anything:
    /// not if all of it is in sight.
    pub fn wheel(&mut self, by: f32) -> bool {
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
            let off = (first.rect.size - Vec2::splat(TILE)).abs();
            assert!(off.max_element() < 0.001, "{off}");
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
    fn the_wheel_reaches_every_shape_and_the_colours_stay() {
        let reg = ShapeRegistry::builtin();
        let screens = [Vec2::new(1280.0, 720.0), Vec2::new(844.0, 390.0)];
        for (screen, tabs) in screens.into_iter().flat_map(|s| [(s, false), (s, true)]) {
            let mut inv = Inventory::default();
            inv.set_tabs(tabs);
            inv.set_open(true);
            let mut seen = std::collections::HashSet::new();
            let first = inv.layout(&reg, screen);
            let all = first.cells.len();
            assert!(first.headings[0].0.y > 0.0, "{screen}");
            for _ in 0..80 {
                let l = inv.layout(&reg, screen);
                assert!(l.scale >= 0.5, "{screen}: {}", l.scale);
                for (k, c) in l.cells.iter().enumerate() {
                    if c.rect.min.y > 0.0 {
                        // In the panel, and under the title.
                        let end = l.panel.min + l.panel.size;
                        assert!(c.rect.min.y >= l.title.y && c.rect.min.x >= l.panel.min.x);
                        assert!((c.rect.min + c.rect.size).cmple(end).all(), "{screen}");
                        seen.insert(k);
                    } else {
                        assert!(!matches!(c.target, Target::Colour(_)));
                    }
                }
                assert!(inv.wheel(-1.0));
            }
            assert_eq!(seen.len(), all, "{screen}");
        }
        // Where there's room for all of it, the wheel is the hotbar's.
        let mut inv = Inventory::default();
        inv.layout(&reg, Vec2::new(3840.0, 2160.0));
        assert!(!inv.wheel(-1.0));
    }

    #[test]
    fn every_shape_and_buildable_colour_appears_once() {
        let reg = ShapeRegistry::builtin();
        for screen in [Vec2::new(1920.0, 1080.0), Vec2::new(800.0, 600.0)] {
            let layout = Layout::new(&reg, screen, 0.0);
            let mut shapes: Vec<u16> = layout.shape_cells().map(|(s, _)| s.0).collect();
            shapes.sort_unstable();
            let offered: Vec<u16> = (0..reg.len() as u16)
                .filter(|&s| !is_left_out(&reg.get(ShapeId(s)).unwrap().name))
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
        let layout = Layout::new(&reg, Vec2::new(1920.0, 1080.0), 0.0);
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
            if category(name) == 11 {
                assert!(["seat_2x2", "bed_2x6"].contains(&name.as_str()), "{name}");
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
            let mut l = Layout::new(&reg, screen, 0.0);
            l.cells.retain(|c| c.rect.min != AWAY);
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
        let l = Layout::new(&reg, Vec2::new(1920.0, 1080.0), 0.0);
        for cell in l.cells.iter().filter(|c| c.rect.min != AWAY) {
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
        let l = Layout::new(&reg, Vec2::new(1920.0, 1080.0), 0.0);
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
