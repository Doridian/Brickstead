//! The page of what can be made by hand: gear, what's held, and parts, with
//! what each takes, what of that there is, and where to look for the rest.

use brickstead_common::colour::{self, COLOURS, *};
use brickstead_common::shape::{Colour, ShapeId, ShapeRegistry, TORCH_ON_WALL};
use brickstead_common::survival::bag::{
    Bag, Cost, HEARTSTONE, cost, makes_once, parts_for, wanted,
};
use brickstead_common::survival::gear;
use brickstead_common::survival::material::Material;
use glam::Vec2;

use super::UiRect;
use super::book::{self, Book, Cell, DIM, Frame, GREEN, Laid, Pen, RED, WHITE};
use super::inventory::{Rect, display_name};
use super::outline;

/// A cell's size at most, and the gap to the next.
const TILE: f32 = 58.0;
const GAP: f32 = 8.0;
const HEADING: f32 = 26.0;

const GROUPS: [&str; 3] = ["Gear", "To have in hand", "Parts"];

/// Everything there is to make, with its group, in the order it's shown.
pub struct Makes(Vec<(usize, ShapeId)>);

impl Makes {
    pub fn new(reg: &ShapeRegistry) -> Self {
        let shape = |name: &str| reg.by_name(name);
        let gear = gear::PIECES.into_iter().flat_map(|p| {
            (1..=gear::GRADES)
                .filter_map(move |g| gear::name(p, g))
                .filter_map(shape)
        });
        let mut all: Vec<_> = gear.map(|s| (0, s)).collect();
        let rest = (0..reg.len() as u16).map(ShapeId).filter_map(|id| {
            let s = reg.get(id)?;
            let made = matches!(cost(s), Cost::Recipe(_)) && gear::of(&s.name).is_none();
            // (What's the same part by another name is there once.)
            let twice =
                matches!(s.name.as_str(), "switch_on" | "breaker_off") || s.name == TORCH_ON_WALL;
            (made && !twice).then_some((if makes_once(&s.name) { 1 } else { 2 }, id))
        });
        let mut rest: Vec<_> = rest.collect();
        rest.sort_by_key(|r| r.0);
        all.extend(rest);
        Self(all)
    }

    pub fn shape(&self, k: usize) -> Option<ShapeId> {
        self.0.get(k).map(|m| m.1)
    }

    pub fn shapes(&self) -> impl Iterator<Item = ShapeId> + '_ {
        self.0.iter().map(|m| m.1)
    }

    /// The list as wide as `frame` has it: gear a row to each kind, its
    /// grades side by side.
    pub fn lay(&self, frame: &Frame) -> Laid {
        let wide = frame.list.size.x - 10.0;
        let mut laid = Laid::default();
        let mut y = 0.0;
        for group in 0..GROUPS.len() {
            y += HEADING;
            let of = self.0.iter().enumerate().filter(|(_, m)| m.0 == group);
            let columns = match group {
                0 => gear::GRADES as usize,
                _ => ((wide + GAP) / (TILE + GAP)) as usize,
            }
            .max(1);
            let mut rows = 0;
            for (k, (of, _)) in of.enumerate() {
                let at = Vec2::new((k % columns) as f32, (k / columns) as f32);
                rows = k / columns + 1;
                laid.cells.push(Cell {
                    of,
                    rect: Rect {
                        min: Vec2::Y * y + at * (TILE + GAP),
                        size: Vec2::splat(TILE),
                    },
                });
            }
            y += rows as f32 * (TILE + GAP) + 6.0;
        }
        laid.long = y;
        laid
    }

    /// Where the headings go, down the list.
    fn headings(&self, laid: &Laid) -> impl Iterator<Item = (&'static str, f32)> {
        let first = |group| self.0.iter().position(|m| m.0 == group);
        let top = |k: usize| laid.cells.get(k).map(|c| c.rect.min.y - HEADING);
        let all = GROUPS.iter().enumerate();
        let all: Vec<_> = all
            .filter_map(|(g, name)| Some((*name, top(first(g)?)?)))
            .collect();
        all.into_iter()
    }
}

/// What one can do about what's chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Make,
    /// Put it in the hotbar.
    Hold,
}

/// One thing a recipe asks for.
struct Need {
    name: String,
    /// Its colour, if it's material.
    swatch: Option<Colour>,
    has: u32,
    wants: u32,
    /// Where it's to be had.
    where_: &'static str,
}

fn needs(reg: &ShapeRegistry, bag: &Bag, shape: ShapeId) -> Vec<Need> {
    let Some(shape) = reg.get(shape) else {
        return Vec::new();
    };
    let Cost::Recipe(stuff) = cost(shape) else {
        return Vec::new();
    };
    let of = |(c, n): (Colour, u32)| Need {
        name: wanted(c).map_or_else(|| display_name(COLOURS[c.0 as usize].name), str::to_string),
        swatch: Some(c),
        has: bag.has_like(c),
        wants: n,
        where_: found(c),
    };
    let part = |&(name, n): &(&str, u32)| Need {
        name: display_name(name) + if n > 1 { "s" } else { "" },
        swatch: None,
        has: bag.count(name),
        wants: n,
        where_: if name == HEARTSTONE {
            "big foes, far goals"
        } else {
            "made by hand"
        },
    };
    let parts = parts_for(&shape.name).iter().map(part);
    stuff.into_iter().map(of).chain(parts).collect()
}

/// Where to look for a material.
fn found(c: Colour) -> &'static str {
    match c {
        METAL | COPPER => "iron ore, in caves",
        GOLD => "gold ore, in caves",
        OBSIDIAN | MAGMA => "volcanoes and hell",
        GLASS => "windows in towns and cities",
        LEAF => "trees and bushes",
        BLACK => "streets and roofs in cities",
        _ if colour::is_crystal(c) => "deep caves, magic woods",
        _ if Material::of(c) == Material::Wood => "trees",
        _ => "somewhere out there",
    }
}

/// What's chosen, and what can be done about it.
pub struct Chosen {
    pub shape: ShapeId,
    pub dos: Vec<(Do, bool)>,
}

impl Chosen {
    pub fn new(reg: &ShapeRegistry, bag: &Bag, shape: ShapeId) -> Option<Self> {
        let of = reg.get(shape)?;
        let is_gear = gear::of(&of.name).is_some();
        let had = makes_once(&of.name) && bag.holds(&of.name);
        let enough = needs(reg, bag, shape).iter().all(|n| n.has >= n.wants);
        let mut dos = vec![(Do::Make, enough && !had)];
        if !is_gear {
            dos.push((Do::Hold, true));
        }
        Some(Self { shape, dos })
    }

    pub fn buttons(&self, frame: &Frame) -> Vec<Rect> {
        book::buttons(frame.detail, self.dos.len())
    }

    /// What's told of it, down the pane beside the list.
    fn draw(
        &self,
        out: &mut Vec<UiRect>,
        book: &Book,
        frame: &Frame,
        reg: &ShapeRegistry,
        bag: &Bag,
    ) {
        let Some(shape) = reg.get(self.shape) else {
            return;
        };
        let buttons = self.buttons(frame);
        let end = buttons.first().map_or(f32::MAX, |b| b.min.y - 4.0);
        let mut pen = Pen::new(frame.detail, end);
        pen.write(out, &display_name(&shape.name), book::GOLD);
        let has = bag.count(&shape.name);
        let once = makes_once(&shape.name);
        match gear::of(&shape.name) {
            Some((piece, grade)) => {
                pen.write(out, &gear::does(piece, grade), WHITE);
                let best = gear::Kit::of(bag).grade(piece);
                if has > 0 && best > grade {
                    pen.write(out, "you have a better one", GREEN);
                } else if has > 0 {
                    pen.write(out, "yours, and in use", GREEN);
                }
            }
            None if has > 0 && once => pen.write(out, "you have one", GREEN),
            None if has > 0 => pen.write(out, &format!("{has} in your bag"), GREEN),
            None => {}
        }
        if has == 0 || !once {
            pen.skip(4.0);
            for n in needs(reg, bag, self.shape) {
                let enough = n.has >= n.wants;
                let Some(at) = pen.next() else {
                    break;
                };
                if let Some(c) = n.swatch {
                    let rgb = COLOURS[c.0 as usize].rgb.map(|v| v as f32 / 255.0);
                    let r = (at + Vec2::new(0.0, 3.0), Vec2::splat(14.0));
                    out.push(UiRect::srgb(r.0, r.1, rgb, 1.0));
                    outline(out, r.0, r.1, 1.0, [0.0; 3], 0.6);
                }
                let has = super::hearts::short(n.has);
                let line = format!("{has}/{} {}", n.wants, n.name);
                pen.write_in(out, &line, if enough { GREEN } else { RED }, 20.0);
                if !enough {
                    pen.write_in(out, n.where_, DIM, 20.0);
                }
            }
        }
        for ((what, live), r) in self.dos.iter().zip(buttons) {
            let label = match what {
                Do::Make if once && has > 0 => "Made",
                Do::Make => "Make",
                Do::Hold => "Take",
            };
            book::button(out, r, label, (false, book.over(r), *live));
        }
    }
}

/// The page, all but its icons.
pub fn draw(
    makes: &Makes,
    book: &Book,
    (frame, laid): (&Frame, &Laid),
    reg: &ShapeRegistry,
    bag: &Bag,
    keys: &[(book::Page, String)],
) -> Vec<UiRect> {
    let mut out = book.draw(frame, laid, keys);
    for (name, y) in makes.headings(laid) {
        let r = Rect {
            min: Vec2::Y * y,
            size: Vec2::new(10.0, HEADING - 4.0),
        };
        if let Some(r) = book.place(frame, r) {
            super::text(&mut out, r.min, name, book::PX, book::GOLD);
        }
    }
    let chosen = book.chosen();
    for c in &laid.cells {
        let Some(r) = book.place(frame, c.rect) else {
            continue;
        };
        let name = makes.shape(c.of).and_then(|s| reg.get(s)).map(|s| &s.name);
        let has = name.map_or(0, |n| bag.count(n));
        let hot = book.over(r);
        let a = if hot || chosen == Some(c.of) {
            0.2
        } else {
            0.06
        };
        out.push(UiRect::srgb(r.min, r.size, [1.0; 3], a));
        if hot || chosen == Some(c.of) {
            outline(
                &mut out,
                r.min,
                r.size,
                2.0,
                if hot { book::GOLD } else { WHITE },
                0.9,
            );
        } else if has > 0 {
            outline(&mut out, r.min, r.size, 2.0, GREEN, 0.7);
        }
        if has > 1 {
            let n = super::hearts::short(has);
            let at = r.min + r.size - Vec2::new(super::text_width(&n, 1.0) + 4.0, 13.0);
            super::text(&mut out, at, &n, 1.0, WHITE);
        }
    }
    let of = (chosen.and_then(|k| makes.shape(k))).and_then(|s| Chosen::new(reg, bag, s));
    if let Some(of) = of {
        of.draw(&mut out, book, frame, reg, bag);
    } else {
        let mut pen = Pen::new(frame.detail, f32::MAX);
        pen.write(&mut out, "Choose something to see what it takes.", DIM);
    }
    out
}

/// Where each icon goes, its size and turn: small if it can't be made and
/// there's none, away if it's out of sight, turning if it's pointed at.
pub fn icons(
    makes: &Makes,
    book: &Book,
    (frame, laid): (&Frame, &Laid),
    reg: &ShapeRegistry,
    bag: &Bag,
    spin: f32,
) -> Vec<(Vec2, f32, f32)> {
    let place = |c: &Cell| {
        let Some(r) = book.place(frame, c.rect) else {
            return (Vec2::splat(-1e4), 1.0, 0.0);
        };
        let shape = makes.shape(c.of);
        let had = shape
            .and_then(|s| reg.get(s))
            .is_some_and(|s| bag.holds(&s.name));
        let can = |s| needs(reg, bag, s).iter().all(|n| n.has >= n.wants);
        let some = had || shape.is_some_and(can);
        let turn = if book.over(r) || book.chosen() == Some(c.of) {
            spin
        } else {
            0.0
        };
        (r.centre(), TILE * if some { 1.0 } else { 0.6 }, turn)
    };
    laid.cells.iter().map(place).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::book::{Hit, Page, SCREENS};

    #[test]
    fn everything_made_by_hand_is_there_once_and_can_be_got_at() {
        let reg = ShapeRegistry::builtin();
        let makes = Makes::new(&reg);
        let mut shapes: Vec<_> = makes.shapes().collect();
        shapes.sort();
        shapes.dedup();
        assert_eq!(shapes.len(), makes.0.len());
        for name in [
            "iron_tools",
            "motor",
            "torch",
            "glider",
            "wheel",
            "gate_and",
        ] {
            assert!(shapes.contains(&reg.by_name(name).unwrap()), "{name}");
        }
        assert!(!shapes.contains(&reg.by_name("coin").unwrap()));
        for screen in SCREENS {
            let (frame, mut book) = (Frame::new(screen), Book::default());
            book.open(Some(Page::Make));
            let laid = makes.lay(&frame);
            assert_eq!(laid.cells.len(), makes.0.len());
            for c in &laid.cells {
                assert!(c.rect.min.x + c.rect.size.x <= frame.list.size.x);
                book.show(c.of, &frame, &laid);
                book.cursor = book.place(&frame, c.rect).map(|r| r.centre());
                assert_eq!(
                    book.hit(&frame, &laid, &[], &[]),
                    Hit::Choose(c.of),
                    "{screen}"
                );
            }
        }
    }

    #[test]
    fn it_is_made_only_with_all_it_takes_and_gear_only_once() {
        let reg = ShapeRegistry::builtin();
        let mut bag = Bag::default();
        let of = |bag: &Bag, name| {
            let shape = reg.by_name(name).unwrap();
            Chosen::new(&reg, bag, shape).unwrap().dos[0]
        };
        assert_eq!(of(&bag, "iron_sword"), (Do::Make, false));
        bag.stuff.extend([(METAL.0, 100), (BARK.0, 100)]);
        assert_eq!(of(&bag, "iron_sword"), (Do::Make, true));
        bag.parts.insert("iron_sword".into(), 1);
        assert_eq!(of(&bag, "iron_sword"), (Do::Make, false));
        bag.parts.insert("axle_1".into(), 1);
        assert_eq!(
            of(&bag, "axle_1"),
            (Do::Make, true),
            "parts as many as one likes"
        );
    }

    /// What's told of it all fits beside the list, but on the smallest.
    #[test]
    fn what_the_best_gear_takes_can_be_read() {
        let reg = ShapeRegistry::builtin();
        let bag = Bag::default();
        for screen in SCREENS {
            let frame = Frame::new(screen);
            let shape = reg.by_name("obsidian_armour").unwrap();
            let needs = needs(&reg, &bag, shape).len();
            let end = Chosen::new(&reg, &bag, shape).unwrap().buttons(&frame)[0]
                .min
                .y;
            let lines = ((end - frame.detail.min.y - 8.0) / book::LINE) as usize;
            assert!(lines >= 3 + needs, "{screen}: {lines} lines");
        }
    }
}
