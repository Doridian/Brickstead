use std::collections::HashSet;

use brickstead_common::colour::{self, COLOURS};
use brickstead_common::shape::Colour;

use super::layout::{AWAY, HOTBAR_CLEARANCE};
use super::*;

fn view(x: f32, y: f32, shown: usize) -> View {
    View {
        screen: Vec2::new(x, y),
        touch: false,
        shown,
        scroll: 0.0,
    }
}

fn seen(l: &Layout) -> impl Iterator<Item = &Cell> {
    l.cells.iter().filter(|c| c.rect.min != AWAY)
}

fn key(target: Target) -> (u8, usize) {
    match target {
        Target::Shape(s) => (0, s.0 as usize),
        Target::Colour(c) => (1, c as usize),
        Target::Ready(k) => (2, k),
        Target::Category(k) => (3, k),
    }
}

/// Every size of screen it's looked at on, and whether by touch.
const SCREENS: [(f32, f32, bool); 9] = [
    (3840.0, 2160.0, false),
    (1920.0, 1080.0, false),
    (1280.0, 720.0, false),
    (800.0, 600.0, false),
    (844.0, 390.0, false),
    (700.0, 900.0, false),
    (600.0, 1298.0, true),
    (1385.0, 640.0, true),
    (900.0, 1200.0, true),
];

#[test]
fn nothing_overlaps_and_all_of_it_is_in_the_panel_whatever_is_shown() {
    let reg = ShapeRegistry::builtin();
    for (x, y, touch) in SCREENS {
        let mut panel = None;
        for shown in 0..=EVERYTHING {
            let l = Layout::new(
                &reg,
                View {
                    touch,
                    ..view(x, y, shown)
                },
            );
            assert_eq!(*panel.get_or_insert(l.panel), l.panel, "it doesn't jump");
            let end = l.panel.min + l.panel.size;
            assert!(l.panel.min.cmpge(Vec2::ZERO).all());
            assert!(end.y <= y - HOTBAR_CLEARANCE + 1.0 && end.x <= x);
            let cells: Vec<&Cell> = seen(&l).collect();
            let shapes = cells
                .iter()
                .filter(|c| key(c.target).0.is_multiple_of(2))
                .count();
            assert!(shapes >= 2, "{shapes} of {shown} at {x} {y}");
            for (i, a) in cells.iter().enumerate() {
                let far = a.rect.min + a.rect.size;
                assert!(a.rect.min.cmpge(l.panel.min).all(), "{a:?} at {x} {y}");
                assert!(far.cmple(end).all(), "{a:?} at {x} {y}");
                for b in &cells[i + 1..] {
                    let apart = far.cmple(b.rect.min + 0.01).any()
                        || (b.rect.min + b.rect.size).cmple(a.rect.min + 0.01).any();
                    assert!(apart, "{a:?} overlaps {b:?} at {x} {y}");
                }
            }
        }
    }
}

#[test]
fn wheel_and_fingers_reach_every_shape_and_the_rest_stays() {
    let reg = ShapeRegistry::builtin();
    for ((x, y, touch), tabs) in SCREENS.into_iter().flat_map(|s| [(s, false), (s, true)]) {
        let mut inv = Inventory::default();
        inv.set_touch(touch);
        inv.set_tabs(tabs);
        inv.set_open(true);
        inv.show(EVERYTHING);
        let screen = Vec2::new(x, y);
        let first = inv.layout(&reg, screen).clone();
        let mut found = HashSet::new();
        for _ in 0..200 {
            let l = inv.layout(&reg, screen);
            for (was, c) in first.cells.iter().zip(&l.cells) {
                if matches!(c.target, Target::Colour(_) | Target::Category(_)) {
                    assert_eq!(was, c);
                }
                if c.rect.min != AWAY {
                    found.insert(key(c.target));
                }
            }
            match touch {
                true => inv.drag(80.0),
                false => assert!(inv.wheel(-1.0)),
            }
        }
        assert_eq!(found.len(), first.cells.len(), "{screen}");
        inv.drag(-1e6);
        assert_eq!(inv.layout(&reg, screen).cells, first.cells);
    }
}

#[test]
fn every_shape_and_buildable_colour_appears_once() {
    let reg = ShapeRegistry::builtin();
    let shapes = |shown| -> Vec<u16> {
        let l = Layout::new(&reg, view(1920.0, 1080.0, shown));
        let shape = |c: &Cell| match c.target {
            Target::Shape(s) => Some(s.0),
            _ => None,
        };
        l.cells.iter().filter_map(shape).collect()
    };
    let offered: Vec<u16> = (0..reg.len() as u16)
        .filter(|&s| !is_left_out(&reg.get(ShapeId(s)).unwrap().name))
        .collect();
    let all = shapes(EVERYTHING);
    let one_by_one: Vec<u16> = (0..EVERYTHING).flat_map(shapes).collect();
    assert_eq!(all, one_by_one, "in the order of the list");
    let mut sorted = all;
    sorted.sort_unstable();
    assert_eq!(sorted, offered);
    let l = Layout::new(&reg, view(1920.0, 1080.0, 0));
    let colour = |c: &Cell| match c.target {
        Target::Colour(c) => Some(c),
        _ => None,
    };
    let colours: Vec<u16> = l.cells.iter().filter_map(colour).collect();
    let buildable: Vec<u16> = (0..COLOURS.len() as u16)
        .filter(|&c| colour::is_buildable(Colour(c)))
        .collect();
    assert_eq!(colours, buildable);
}

#[test]
fn every_category_has_something_and_a_picture_and_nothing_known_is_other() {
    let reg = ShapeRegistry::builtin();
    for (shown, name) in CATEGORIES.iter().enumerate() {
        let l = Layout::new(&reg, view(1920.0, 1080.0, shown));
        assert!(l.headings.iter().any(|h| h.1 == *name) || shown == EVERYTHING);
        let pictured = |c: &(ShapeId, Rect, Target)| matches!(c.2, Target::Category(_));
        assert_eq!(l.icon_cells().filter(pictured).count(), CATEGORIES.len());
        // (All but the vehicles' is one of its own.)
        if shown < VEHICLES {
            let is_it = |c: &(ShapeId, Rect, Target)| c.2 == Target::Category(shown);
            let picture = l.icon_cells().find(is_it).unwrap().0;
            let name = &reg.get(picture).unwrap().name;
            assert_eq!(category(name), shown, "{name}");
            assert_eq!(PICTURES[shown], name);
        }
    }
    for i in 0..reg.len() as u16 {
        let name = &reg.get(ShapeId(i)).unwrap().name;
        if !is_left_out(name) && CATEGORIES[category(name)] == "Other" {
            assert!(["seat_2x2", "bed_2x6"].contains(&name.as_str()), "{name}");
        }
    }
}

#[test]
fn hit_finds_the_cell_under_the_pointer() {
    let reg = ShapeRegistry::builtin();
    let l = Layout::new(&reg, view(1920.0, 1080.0, 0));
    for cell in seen(&l) {
        assert_eq!(l.hit(cell.rect.centre()), Some(cell.target));
        assert_eq!(l.hit(cell.rect.min), Some(cell.target));
    }
    assert_eq!(l.hit(Vec2::new(1.0, 1.0)), None);
    let brick = Target::Shape(reg.by_name("brick_2x4").unwrap());
    let r = seen(&l).find(|c| c.target == brick).unwrap().rect;
    // The gap beside it.
    assert_eq!(l.hit(r.min + Vec2::X * (r.size.x + 1.0)), None);
}

#[test]
fn the_category_chosen_stays_and_the_wheel_over_the_list_goes_to_the_next() {
    let reg = ShapeRegistry::builtin();
    let mut inv = Inventory::default();
    let screen = Vec2::new(1920.0, 1080.0);
    inv.set_open(true);
    // All of the bricks are in sight, so the wheel is the hotbar's.
    inv.layout(&reg, screen);
    assert!(!inv.wheel(-1.0));
    inv.show(3);
    inv.set_open(false);
    inv.set_open(true);
    let l = inv.layout(&reg, screen);
    assert_eq!(l.headings[0].1, "Slopes");
    let list = l.cells.iter().find(|c| c.target == Target::Category(0));
    inv.cursor = Some(list.unwrap().rect.centre());
    assert!(inv.wheel(-1.0));
    assert_eq!(inv.shown(), 4);
    inv.layout(&reg, screen);
    assert!(inv.wheel(9.0));
    assert_eq!(inv.shown(), 0);
}

#[test]
fn what_a_piece_takes_is_told_within_the_panel() {
    let reg = ShapeRegistry::builtin();
    let l = Layout::new(&reg, view(1920.0, 1080.0, 3));
    let carried = Carried {
        full: 0,
        of: &|_| 0,
        told: &|_| "takes 8 glass, 4 copper, 1 gold; enough for 0".into(),
    };
    let shape = reg.by_name("slope_inverted_2x2").unwrap();
    let all = l.draw(&reg, None, (shape, 0), 0, Some(carried), "I");
    let end = l.panel.min.x + l.panel.size.x;
    let over = all.iter().find(|r| r.rect[0] + r.rect[2] > end + 1.0);
    assert!(over.is_none(), "{over:?}, {end}");
}
