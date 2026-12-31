use brickstead_common::craft::ready;
use brickstead_common::plan::Plan;
use glam::I64Vec3;

use super::*;
use crate::plans::pictures::Which;
use crate::plans::shapes;

const SIZES: [[f32; 2]; 5] = [
    [1280.0, 720.0],
    [844.0, 390.0],
    [390.0, 844.0],
    [600.0, 1298.0],
    [2560.0, 1440.0],
];

/// The ready ones, and `more` that nobody has a file of.
fn library(more: usize) -> Library {
    let (_, bricks, cables, _) = ready::vehicles(shapes(), I64Vec3::ZERO).swap_remove(2);
    let mut all = Library::default();
    let plans = (0..more).map(|k| {
        let name = format!("Cart {k}");
        Plan::of(shapes(), &name, true, &bricks, &cables)
    });
    all.fill(plans.collect());
    all
}

/// Press where `hit` is.
fn press(shelf: &mut Shelf, all: &Library, hit: Hit) -> Option<Ask> {
    let at = shelf.hits.iter().find(|h| h.1 == hit);
    let at = at.unwrap_or_else(|| panic!("no {hit:?}")).0;
    shelf.point(at.centre());
    let ask = shelf.press(all, false);
    shelf.release();
    ask
}

#[test]
fn all_of_it_is_in_the_window_and_the_buttons_lie_apart() {
    let all = library(40);
    for size in SIZES.map(Vec2::from_array) {
        for inside in [false, true] {
            let mut shelf = Shelf::default();
            shelf.open(inside.then(|| all.all()[0].id));
            let drawn = shelf.draw(shapes(), &all, Some(&Bag::default()), size);
            for r in &drawn.rects {
                let [x, y, w, h] = r.rect;
                assert!(x >= 0.0 && y >= 0.0, "{size}: {r:?}");
                assert!(x + w <= size.x && y + h <= size.y, "{size}: {r:?}");
            }
            for p in &drawn.pictures {
                assert!(p.room.cmpgt(Vec2::splat(20.0)).all(), "{size}: {}", p.room);
            }
            for (k, (a, _)) in shelf.hits.iter().enumerate() {
                for (b, _) in &shelf.hits[k + 1..] {
                    let apart = a.min.cmpge(b.min + b.size) | b.min.cmpge(a.min + a.size);
                    assert!(apart.any(), "{size}: {a:?} {b:?}");
                }
            }
        }
    }
}

#[test]
fn every_plan_goes_by_and_the_one_pressed_is_shown_big() {
    let all = library(40);
    for size in SIZES.map(Vec2::from_array) {
        let mut shelf = Shelf::default();
        shelf.open(None);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..60 {
            let drawn = shelf.draw(shapes(), &all, None, size);
            seen.extend(drawn.looked_at.iter().filter_map(|l| match l.0 {
                Which::Small(id) => Some(id),
                Which::Big(_) => None,
            }));
            shelf.cursor = None;
            shelf.scroll(-1.0);
        }
        assert_eq!(seen.len(), all.all().len(), "{size}");
        let last = all.all().last().unwrap().id;
        assert_eq!(press(&mut shelf, &all, Hit::Plan(last)), None);
        let drawn = shelf.draw(shapes(), &all, None, size);
        assert_eq!(drawn.looked_at[0].0, Which::Big(last));
        let ask = press(&mut shelf, &all, Hit::Press(Press::Place));
        assert_eq!(ask, Some(Ask::Place(last)));
    }
}

#[test]
fn a_plan_is_only_deleted_once_one_is_sure() {
    let all = library(2);
    let id = all.all()[1].id;
    let mut shelf = Shelf::default();
    shelf.open(Some(id));
    let size = Vec2::new(1280.0, 720.0);
    let draw = |shelf: &mut Shelf| drop(shelf.draw(shapes(), &all, None, size));
    draw(&mut shelf);
    let (sure, no) = (Hit::Press(Press::Really), Hit::Press(Press::No));
    let delete = Hit::Press(Press::Delete);
    assert_eq!(press(&mut shelf, &all, delete), None);
    draw(&mut shelf);
    assert_eq!(press(&mut shelf, &all, no), None);
    draw(&mut shelf);
    assert_eq!(press(&mut shelf, &all, delete), None);
    draw(&mut shelf);
    assert_eq!(press(&mut shelf, &all, sure), Some(Ask::Delete(id)));
}

#[test]
fn it_is_searched_and_named_by_typing() {
    let all = library(12);
    let size = Vec2::new(1280.0, 720.0);
    let mut shelf = Shelf::default();
    shelf.open(None);
    let type_in = |shelf: &mut Shelf, text: &str| {
        for c in text.chars() {
            // (The key that shuts it is a letter like any here.)
            let ask = shelf.key(
                Some(KeyCode::KeyP),
                (Some(&c.to_string()), Mods::default()),
                true,
                &all,
            );
            assert_eq!(ask, None);
        }
    };
    shelf.draw(shapes(), &all, None, size);
    press(&mut shelf, &all, Hit::Search);
    type_in(&mut shelf, "11 cart");
    let found = shelf.matching(&all);
    assert_eq!(found.len(), 1);
    let plan = found[0].clone();
    shelf.key(Some(KeyCode::Escape), (None, Mods::default()), false, &all);
    shelf.name(&plan);
    type_in(&mut shelf, "Castle");
    let enter = shelf.key(Some(KeyCode::Enter), (None, Mods::default()), false, &all);
    assert_eq!(enter, Some(Ask::Rename(plan.id, "Castle".into())));
    assert!(!shelf.is_typing());
    let shut = shelf.key(
        Some(KeyCode::KeyP),
        (Some("p"), Mods::default()),
        true,
        &all,
    );
    assert_eq!(shut, Some(Ask::Close));
}

#[test]
fn a_plan_is_saved_as_ours_or_as_other_programs_read_it() {
    let all = library(2);
    let id = all.all()[1].id;
    for size in SIZES.map(Vec2::from_array) {
        for form in [Form::Plan, Form::Ldraw] {
            let mut shelf = Shelf::default();
            shelf.open(Some(id));
            shelf.draw(shapes(), &all, None, size);
            assert_eq!(press(&mut shelf, &all, Hit::Press(Press::Export)), None);
            shelf.draw(shapes(), &all, None, size);
            let ask = press(&mut shelf, &all, Hit::Press(Press::As(form)));
            assert_eq!(ask, Some(Ask::Export(id, form)));
        }
    }
}
