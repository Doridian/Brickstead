use glam::Vec2;
use winit::keyboard::{Key, NamedKey};

use super::print::Rgb;
use super::*;

const SIZES: [(f32, f32); 11] = [
    (640.0, 480.0),
    (800.0, 600.0),
    (1280.0, 720.0),
    (1366.0, 768.0),
    (1920.0, 1080.0),
    (2560.0, 1080.0),
    (3840.0, 1528.0),
    (3840.0, 2160.0),
    (642.0, 1390.0),
    (1390.0, 642.0),
    (1170.0, 2532.0),
];

fn open(chapter: Chapter, touch: bool) -> Menu {
    let mut m = Menu::new();
    m.touch = touch;
    m.hdr = Some("HDR: off");
    m.show(chapter.screen(Box::new(Screen::Main)));
    m
}

/// All there is to press in a chapter, leafing through it at `size`.
fn all_hits(m: &mut Menu, size: Vec2) -> Vec<Vec<(Rect, Hit)>> {
    let chapter = Chapter::of(m.screen());
    let mut out = Vec::new();
    while Chapter::of(m.screen()) == chapter {
        m.leaf.turned = None;
        m.draw(size, false);
        out.push(m.hits.clone());
        if !m.turn_page(true) {
            break;
        }
    }
    out
}

fn every_way(mut f: impl FnMut(Chapter, &mut Menu, Vec2)) {
    for (w, h) in SIZES {
        for touch in [false, true] {
            for chapter in Chapter::ALL {
                f(chapter, &mut open(chapter, touch), Vec2::new(w, h));
            }
        }
    }
}

#[test]
fn nothing_on_a_page_is_off_it_or_over_another() {
    every_way(|chapter, m, size| {
        for hits in all_hits(m, size) {
            let at = format!("{chapter:?} at {size}, touch {}", m.touch);
            for (k, (r, hit)) in hits.iter().enumerate() {
                let end = r.min + r.size;
                let on = r.min.cmpge(Vec2::ZERO).all() && end.cmple(size).all();
                assert!(on, "{hit:?} of {at}: {r:?}");
                for (other, what) in &hits[..k] {
                    let apart = other.min.cmpge(end - 0.1).any()
                        || r.min.cmpge(other.min + other.size - 0.1).any();
                    assert!(apart, "{hit:?} is over {what:?}, {at}");
                }
            }
        }
    });
}

/// What's printed stays on its page: nothing's cut by the window's edge, and
/// names don't run over it.
#[test]
fn what_is_printed_stays_on_the_paper() {
    every_way(|chapter, m, size| {
        let sheets = Sheets::new(size, m.touch);
        let (left, right) = (sheets.pages[0], sheets.pages[sheets.pages.len() - 1]);
        let edge = 4.0 * sheets.px;
        while Chapter::of(m.screen()) == Some(chapter) {
            m.leaf.turned = None;
            let p = m.draw_booklet(size).unwrap();
            for r in &p.out {
                let [x, y, w, h] = r.rect;
                let ok = x >= left.min.x - edge
                    && x + w <= right.min.x + right.size.x + edge
                    && y >= left.min.y - TAB * p.px - edge
                    && y + h <= left.min.y + left.size.y + 6.0 * p.px;
                assert!(ok, "{chapter:?} at {size}: {:?}", r.rect);
            }
            if !m.turn_page(true) {
                break;
            }
        }
    });
}

/// What's said of a setting isn't under what it's set with.
#[test]
fn words_and_controls_have_room_of_their_own() {
    let grey = UiRect::srgb(Vec2::ZERO, Vec2::ONE, GREY, 1.0).colour;
    every_way(|chapter, m, size| {
        if chapter == Chapter::Keys {
            return;
        }
        while Chapter::of(m.screen()) == Some(chapter) {
            m.leaf.turned = None;
            let p = m.draw_booklet(size).unwrap();
            for r in p.out.iter().filter(|r| r.colour == grey) {
                let at = Vec2::new(r.rect[0], r.rect[1]) + 0.1;
                let under = p.hits.iter().find(|h| h.0.contains(at));
                assert!(under.is_none(), "{chapter:?} at {size}: {under:?}");
            }
            if !m.turn_page(true) {
                break;
            }
        }
    });
}

/// Every setting and every key is on some page, once.
#[test]
fn all_there_is_to_set_is_in_the_booklet() {
    every_way(|chapter, m, size| {
        let count = match chapter {
            Chapter::Keys => crate::input::bindings::all().count(),
            _ => m.items().len(),
        };
        let hits: Vec<Hit> = all_hits(m, size).concat().iter().map(|h| h.1).collect();
        for k in 0..count {
            let of_it = |h: &&Hit| match h {
                Hit::Setting(n) | Hit::Choice(n, _) | Hit::Key(n) => *n == k,
                _ => false,
            };
            assert!(hits.iter().any(|h| of_it(&h)), "{chapter:?} {k} at {size}");
        }
        let hdr = hits.contains(&Hit::Button(Button::Hdr));
        assert_eq!(hdr, chapter == Chapter::Graphics);
    });
}

#[test]
fn steps_are_shared_out_evenly() {
    let on = |n: usize, down: f32| -> Vec<usize> {
        let pages = paginate(&vec![48.0; n], down);
        assert_eq!(pages.iter().flat_map(Range::clone).count(), n);
        pages.iter().map(Range::len).collect()
    };
    assert_eq!(on(11, 303.0), [4, 4, 3]);
    assert_eq!(on(10, 303.0), [5, 5]);
    // The first has its name over it, so the last can have more.
    assert_eq!(on(11, 330.0), [5, 6]);
    // One that's higher than the page is there all the same.
    assert_eq!(on(3, 20.0), [1, 1, 1]);
    for (w, h) in SIZES {
        let size = Vec2::new(w, h);
        let sheets = Sheets::new(size, false);
        let inner = sheets.inner(0).size;
        let down = inner.y - (BUTTON + OVER_FOOT) * sheets.px;
        let pages = open(Chapter::Graphics, false).step_pages(inner.x, sheets.px, down);
        let counts = pages.iter().map(Range::len);
        let (least, most) = (counts.clone().min().unwrap(), counts.max().unwrap());
        assert!(most - least <= 1, "{size}: {pages:?}");
    }
}

/// On a large window there's a good deal of the world round it, in print as
/// big as a small one's.
#[test]
fn a_large_window_shows_the_world_round_the_booklet() {
    let small = Sheets::new(Vec2::new(1280.0, 720.0), false);
    for (w, h) in SIZES {
        let size = Vec2::new(w, h);
        let sheets = Sheets::new(size, false);
        if h < LARGE || w < h {
            continue;
        }
        assert!(sheets.px >= small.px, "{size}");
        let page = sheets.pages[0].size;
        let share = page.x * sheets.pages.len() as f32 * page.y / (w * h);
        assert!(share < 0.6, "{size}: {share}");
    }
}

/// A step's number isn't over its bricks, where it has two digits.
#[test]
fn numbers_of_two_digits_have_room() {
    let digits = Vec2::new(2.0 * CELL.x - 1.0, 7.0) * NUMBER_PX;
    let end = NUMBER + digits;
    let o = Options::default();
    for (all, hdr) in [(ITEMS, false), (GRAPHICS, true)] {
        let all = all.iter().map(|&i| Of::Item(i));
        for of in all.chain(hdr.then_some(Of::Hdr)).skip(9) {
            for set in 0..7 {
                let middle = PICTURE / 2.0 + Vec2::new(aside(9), 1.0);
                let s = stand(of, pictures::set(of, &o, false), middle, 0.6);
                for b in pictures::build(of, set).bricks() {
                    let shape = crate::plans::shapes().get(b.kind.shape).unwrap();
                    let big = shape.placed_bounds(b.orient).size().as_vec3();
                    let at = s.pos + b.pos.as_vec3();
                    let corner = |k: i32| {
                        let k = Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
                        let p = s.rot * (at + k * big) * s.scale;
                        s.base + Vec2::new(p.x, -p.y)
                    };
                    let all = (0..8).map(corner);
                    let low = all.clone().reduce(Vec2::min).unwrap();
                    let high = all.reduce(Vec2::max).unwrap();
                    assert!(low.x >= end.x || low.y >= end.y, "{of:?} {set}: {low}");
                    assert!(high.x <= PICTURE.x, "{of:?} {set}: {high}");
                }
            }
        }
    }
}

/// By the arrow keys one gets to each, and sees it.
#[test]
fn the_page_turns_to_the_step_picked() {
    every_way(|chapter, m, size| {
        if chapter == Chapter::Keys {
            return;
        }
        for k in 0..m.items().len() {
            m.draw(size, false);
            let it = |h: &(Rect, Hit)| matches!(h.1, Hit::Setting(n) | Hit::Choice(n, _) if n == k);
            assert!(
                m.field == k && m.hits.iter().any(it),
                "{chapter:?} {k} at {size}"
            );
            m.key(&Key::Named(NamedKey::ArrowDown), None);
        }
    });
    // Past the last setting and HDR there's putting them back.
    let mut m = open(Chapter::Graphics, false);
    m.options.graphics.shadows = 0;
    m.key(&Key::Named(NamedKey::ArrowUp), None);
    m.key(&Key::Named(NamedKey::Enter), None);
    assert_eq!(m.options, Options::default());
    m.key(&Key::Named(NamedKey::ArrowUp), None);
    let enter = Key::Named(NamedKey::Enter);
    assert_eq!(m.key(&enter, None), Some(Action::Hdr));
}

#[test]
fn leafing_goes_through_the_chapters_and_back() {
    let mut m = open(Chapter::Game, false);
    let size = Vec2::new(1280.0, 720.0);
    let mut seen = Vec::new();
    for on in [true, false] {
        loop {
            m.draw(size, false);
            seen.push((Chapter::of(m.screen()).unwrap(), m.leaf.page));
            // What's picked is on the page that's open.
            assert!(m.page_shows_picked(size), "{seen:?}");
            if !m.turn_page(on) {
                break;
            }
        }
    }
    let n = seen.len() / 2;
    let back: Vec<_> = seen[n..].iter().rev().copied().collect();
    assert_eq!(seen[..n], back[..]);
    assert!(n > 3 && seen[n - 1].0 == Chapter::Keys);
    // Escape shuts it from anywhere.
    m.key(&Key::Named(NamedKey::Escape), None);
    assert_eq!(m.screen(), Some(&Screen::Main));
}

impl Menu {
    fn page_shows_picked(&mut self, size: Vec2) -> bool {
        self.draw(size, false);
        self.hits.iter().any(|h| match h.1 {
            Hit::Setting(k) | Hit::Choice(k, _) | Hit::Key(k) => k == self.field,
            _ => false,
        })
    }
}

/// However far a finger goes, it turns one page.
#[test]
fn a_swipe_turns_one_page() {
    let mut m = open(Chapter::Keys, true);
    let size = Vec2::new(642.0, 1390.0);
    for page in [1, 2] {
        m.draw(size, false);
        m.begin_swipe();
        for _ in 0..20 {
            m.leaf.turned = None;
            m.scroll(-1.0);
            m.draw(size, false);
        }
        assert_eq!(m.leaf.page, page);
    }
}

/// A page that's turning holds nobody up.
#[test]
fn a_page_still_turning_can_be_pressed() {
    let mut m = open(Chapter::Game, false);
    let size = Vec2::new(1280.0, 720.0);
    m.draw(size, false);
    m.press(Button::Graphics);
    let drawn = m.draw(size, false);
    let flat = |r: &UiRect| r.rect[3] == Sheets::new(size, false).pages[0].size.y;
    assert!(drawn.over.iter().any(flat));
    let low = |h: &&(Rect, Hit)| h.1 == Hit::Choice(0, 0);
    let (r, _) = *m.hits.iter().find(low).unwrap();
    m.cursor = Some(r.centre());
    m.click();
    assert_eq!(m.options.graphics, crate::graphics::Graphics::LIGHT);
}

#[test]
fn print_can_be_read_on_its_ground() {
    let light = |c: Rgb| {
        let [r, g, b] = UiRect::srgb(Vec2::ZERO, Vec2::ONE, c, 1.0).colour[..3]
            .try_into()
            .unwrap();
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05_f32
    };
    let accents = Chapter::ALL.map(Chapter::colour);
    let inks = [INK, GREY, print::WARN].into_iter().chain(accents);
    for ink in inks {
        for ground in [PAPER, WASH, MARKER] {
            // (Nothing but ink goes on a marker's stroke, or what's wrong.)
            if ground == MARKER && ink != INK && ink != print::WARN {
                continue;
            }
            let contrast = light(ground) / light(ink);
            assert!(contrast >= 4.5, "{ink:?} on {ground:?}: {contrast}");
        }
    }
}
