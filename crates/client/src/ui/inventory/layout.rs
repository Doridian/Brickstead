//! Where everything in the inventory goes, for a screen of some size. The
//! panel's as big whatever's shown, so that nothing jumps about: from left to
//! right the categories, the shapes and the colours, or from the top down
//! where it's higher than wide. Only the shapes move, if there are too many.

use brickstead_common::colour::{self, COLOURS};
use brickstead_common::craft::ready;
use brickstead_common::shape::{Colour, ShapeId, ShapeRegistry};
use glam::Vec2;

use super::{
    CATEGORIES, Cell, EVERYTHING, PICTURES, Rect, Target, VEHICLES, category, is_left_out,
};
use crate::ui;

// In pixels at full size.
pub(super) const PAD: f32 = 18.0;
pub(super) const TILE: f32 = 64.0;
pub(super) const GAP: f32 = 6.0;
pub(super) const PITCH: f32 = TILE + GAP;
/// Between the categories, the shapes and the colours.
const APART: f32 = 22.0;
/// A category's heading, above its cells.
const HEADING: f32 = 24.0;
pub(super) const TITLE: f32 = 38.0;
const FOOTER: f32 = 34.0;
/// Screen kept clear below the panel, for the hotbar.
pub(super) const HOTBAR_CLEARANCE: f32 = 84.0;
const SCREEN_MARGIN: f32 = 12.0;
/// From one colour to the next.
const SWATCH: f32 = 40.0;
/// The panel's no bigger than this for a mouse, however big the screen.
const MOST: Vec2 = Vec2::new(1280.0, 800.0);
/// On a screen smaller than this it's all smaller.
const FULL: Vec2 = Vec2::new(1180.0, 700.0);
/// The same where it's from the top down.
const FULL_NARROW: Vec2 = Vec2::new(560.0, 800.0);
const LEAST_SCALE: f32 = 0.5;
/// A category's row in the list: at most, and at least for a mouse and for
/// fingers. With less room there are two side by side.
const ROW: f32 = 44.0;
const LEAST_ROW: [f32; 2] = [24.0, 40.0];
/// Where what isn't seen goes.
pub(super) const AWAY: Vec2 = Vec2::splat(-1e4);

/// What it's laid out for.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub screen: Vec2,
    /// For fingers: always at full size.
    pub touch: bool,
    /// The category chosen.
    pub shown: usize,
    /// How far the shapes are moved up.
    pub scroll: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub screen: Vec2,
    pub panel: Rect,
    /// Size of everything relative to full size (small screens shrink it).
    pub scale: f32,
    pub title: Vec2,
    /// Names of the categories shown and where they're written.
    pub headings: Vec<(Vec2, &'static str)>,
    pub palette_heading: Vec2,
    /// Every category's cell, every colour's, then those of the shapes shown.
    pub cells: Vec<Cell>,
    /// Where the line naming what's pointed at starts.
    pub footer: Vec2,
    pub shown: usize,
    /// The shape each category and ready vehicle is shown as.
    pictures: Vec<Option<ShapeId>>,
    ready: Vec<ShapeId>,
    pub(super) touch: bool,
    /// How far the shapes are moved up, and how far they can be: nought if
    /// there's room for all of them.
    pub(super) scroll: f32,
    pub(super) longest: f32,
    /// Where the shapes are.
    pub(super) window: Rect,
}

/// Where the list, the shapes and the colours go, from the panel's corner at
/// full size.
struct Parts {
    list: Vec<Rect>,
    shapes: Rect,
    colours: Vec2,
    /// Colours side by side.
    across: usize,
}

/// `size` at `min`.
fn rect(min: Vec2, size: Vec2) -> Rect {
    Rect { min, size }
}

/// How wide a category's name and picture are in a row so `high`, with
/// letters of `px` at `scale`.
fn wide(name: &str, high: f32, px: f32, scale: f32) -> f32 {
    ui::text_width(name, px) / scale + high + 20.0
}

impl Parts {
    /// Side by side in a panel of `size`.
    fn beside(size: Vec2, colours: usize, touch: bool, (px, scale): (f32, f32)) -> Self {
        let top = PAD + TITLE;
        let tall = size.y - top - FOOTER;
        let n = CATEGORIES.len();
        let least = LEAST_ROW[touch as usize];
        let columns = if tall / n as f32 >= least { 1 } else { 2 };
        let rows = n.div_ceil(columns);
        let high = (tall / rows as f32).min(ROW);
        let w = (CATEGORIES.iter())
            .map(|c| wide(c, high, px, scale))
            .fold(0.0, f32::max);
        let list = (0..n)
            .map(|k| {
                let at = Vec2::new((k / rows) as f32 * w, (k % rows) as f32 * high);
                rect(Vec2::new(PAD, top) + at, Vec2::new(w, high - 2.0))
            })
            .collect();
        let rows = (((tall - HEADING) / SWATCH) as usize).max(1);
        let across = colours.div_ceil(rows).max(6);
        let left = size.x - PAD - across as f32 * SWATCH + GAP;
        let from = PAD + columns as f32 * w + APART;
        Self {
            list,
            shapes: rect(Vec2::new(from, top), Vec2::new(left - APART - from, tall)),
            colours: Vec2::new(left, top),
            across,
        }
    }

    /// One under the other.
    fn under(size: Vec2, colours: usize, touch: bool, (px, scale): (f32, f32)) -> Self {
        let room = size.x - 2.0 * PAD;
        let high = if touch { ROW } else { 32.0 };
        let mut at = Vec2::new(PAD, PAD + TITLE);
        let mut list = Vec::new();
        for name in CATEGORIES {
            let w = wide(name, high, px, scale).min(room);
            if at.x + w > PAD + room + 0.5 {
                at = Vec2::new(PAD, at.y + high);
            }
            list.push(rect(at, Vec2::new(w - 2.0, high - 2.0)));
            at.x += w;
        }
        let top = at.y + high + 10.0;
        let end = size.y - FOOTER;
        let across = ((room + GAP) / SWATCH) as usize;
        // (Smaller, if there'd be too little left for the shapes.)
        let most = 0.45 * (end - top);
        let high = |across: usize| {
            HEADING + colours.div_ceil(across) as f32 * (room + GAP) / across as f32
        };
        let across = (across.max(1)..colours.max(2))
            .find(|&n| high(n) <= most)
            .unwrap_or(colours.max(1));
        let palette = end - high(across);
        Self {
            list,
            shapes: rect(Vec2::new(PAD, top), Vec2::new(room, palette - 8.0 - top)),
            colours: Vec2::new(PAD, palette),
            across,
        }
    }
}

/// The shapes there are to choose, by category, each in registry order, and
/// the ready vehicles'.
fn groups(reg: &ShapeRegistry) -> (Vec<Vec<Target>>, Vec<ShapeId>) {
    let mut groups: Vec<Vec<Target>> = vec![Vec::new(); EVERYTHING];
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
    (groups, ready)
}

impl Layout {
    pub fn new(reg: &ShapeRegistry, view: View) -> Self {
        let screen = view.screen;
        let beside = screen.x > 1.25 * screen.y;
        let full = if beside { FULL } else { FULL_NARROW };
        let scale = match view.touch {
            true => 1.0,
            false => (screen / full).min_element().clamp(LEAST_SCALE, 1.0),
        };
        let px = font_px(scale);
        let most = if view.touch {
            Vec2::INFINITY
        } else {
            MOST * scale
        };
        let outer = Vec2::new(
            screen.x - 2.0 * SCREEN_MARGIN,
            screen.y - HOTBAR_CLEARANCE - 2.0 * SCREEN_MARGIN,
        )
        .min(most);
        let origin = Vec2::new(
            (screen.x - outer.x) / 2.0,
            ((screen.y - HOTBAR_CLEARANCE - outer.y) / 2.0).max(SCREEN_MARGIN),
        )
        .round();
        let size = outer / scale;
        let buildable: Vec<u16> = (0..COLOURS.len() as u16)
            .filter(|&c| colour::is_buildable(Colour(c)))
            .collect();
        let how = (px, scale);
        let parts = match beside {
            true => Parts::beside(size, buildable.len(), view.touch, how),
            false => Parts::under(size, buildable.len(), view.touch, how),
        };
        let place = |r: Rect| rect(origin + r.min * scale, r.size * scale);

        let mut cells: Vec<Cell> = (parts.list.iter().enumerate())
            .map(|(k, &r)| Cell {
                rect: place(r),
                target: Target::Category(k),
            })
            .collect();
        let pitch = match beside {
            true => SWATCH,
            false => (parts.shapes.size.x + GAP) / parts.across as f32,
        };
        cells.extend(buildable.iter().enumerate().map(|(k, &c)| {
            let at = Vec2::new((k % parts.across) as f32, (k / parts.across) as f32);
            let min = parts.colours + Vec2::Y * HEADING + at * pitch;
            Cell {
                rect: place(rect(min, Vec2::splat(pitch - GAP))),
                target: Target::Colour(c),
            }
        }));

        let (groups, ready) = groups(reg);
        let pictures = (PICTURES.iter().enumerate())
            .map(|(k, name)| {
                reg.by_name(name).or_else(|| match groups.get(k)?.first()? {
                    Target::Shape(s) => Some(*s),
                    Target::Ready(n) => ready.get(*n).copied(),
                    _ => None,
                })
            })
            .collect();
        let window = place(parts.shapes);
        let mut l = Self {
            screen,
            panel: rect(origin, outer),
            scale,
            title: origin + Vec2::new(PAD, PAD - 4.0) * scale,
            headings: Vec::new(),
            palette_heading: origin + parts.colours * scale,
            cells,
            footer: origin + Vec2::new(PAD, size.y - FOOTER + 8.0) * scale,
            shown: view.shown,
            pictures,
            ready,
            touch: view.touch,
            scroll: 0.0,
            longest: 0.0,
            window,
        };
        l.put_shapes(&groups, view.scroll);
        l
    }

    /// The shapes chosen, in their window, moved up by `scroll` as far as
    /// that goes.
    fn put_shapes(&mut self, groups: &[Vec<Target>], scroll: f32) {
        let (scale, window) = (self.scale, self.window);
        // (The bar that says how far down it is has the last few pixels.)
        let room = window.size.x / scale - 10.0;
        let columns = (((room + GAP) / PITCH) as usize).max(1);
        let mut y = 0.0;
        let (mut cells, mut headings) = (Vec::new(), Vec::new());
        for (k, group) in groups.iter().enumerate() {
            if group.is_empty() || (self.shown != EVERYTHING && self.shown != k) {
                continue;
            }
            headings.push((Vec2::new(0.0, y), CATEGORIES[k]));
            y += HEADING;
            for (n, &target) in group.iter().enumerate() {
                let at = Vec2::new((n % columns) as f32, (n / columns) as f32) * PITCH;
                let min = Vec2::new(0.0, y) + at;
                cells.push((rect(min, Vec2::splat(TILE)), target));
            }
            y += group.len().div_ceil(columns) as f32 * PITCH + GAP;
        }
        let long = (y - 2.0 * GAP) * scale;
        self.longest = (long - window.size.y).max(0.0);
        self.scroll = scroll.clamp(0.0, self.longest);
        let place = |p: Vec2| window.min + p * scale - Vec2::Y * self.scroll;
        // What isn't all in the window is put out of the way.
        for (r, target) in cells {
            let mut r = rect(place(r.min), r.size * scale);
            if !window.spans(r.min.y, r.size.y) {
                r.min = AWAY;
            }
            self.cells.push(Cell { rect: r, target });
        }
        for (p, name) in headings {
            let mut p = place(p);
            // (Not one by itself, with nothing seen under it.)
            if !window.spans(p.y, (HEADING + TILE) * scale) {
                p = AWAY;
            }
            self.headings.push((p, name));
        }
    }

    /// All of it `by` further down, on a screen as much higher.
    pub(super) fn lower(&mut self, by: f32) {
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

    /// The middle of a category's picture, whose row is `r`.
    pub(super) fn picture_of(&self, r: Rect) -> Vec2 {
        r.min + Vec2::new(6.0 * self.scale + r.size.y / 2.0, r.size.y / 2.0)
    }

    /// The cells with an icon: the shape in each, its cell, and what it's of.
    pub fn icon_cells(&self) -> impl Iterator<Item = (ShapeId, Rect, Target)> + '_ {
        let icon = |c: &Cell| match c.target {
            Target::Shape(s) => Some((s, c.rect, c.target)),
            Target::Ready(k) => Some((*self.ready.get(k)?, c.rect, c.target)),
            Target::Category(k) => {
                let size = Vec2::splat(c.rect.size.y);
                let min = self.picture_of(c.rect) - size / 2.0;
                Some(((*self.pictures.get(k)?)?, rect(min, size), c.target))
            }
            Target::Colour(_) => None,
        };
        self.cells.iter().filter_map(icon)
    }

    /// Screen pixels per font pixel.
    pub(super) fn font_px(&self) -> f32 {
        font_px(self.scale)
    }
}

fn font_px(scale: f32) -> f32 {
    (2.0 * scale).round().max(1.0)
}
