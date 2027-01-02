//! Settings, graphics and keys as a printed booklet: three chapters, each
//! setting a numbered step with a picture of bricks (`pictures.rs`). What goes
//! on a page follows from the window, so nothing scrolls: one leafs through
//! it, two pages at a time where there's room.

use std::ops::Range;

use glam::{Quat, Vec2, Vec3};
use web_time::Instant;

mod keys;
pub mod pictures;
mod print;
mod words;

use super::bricks::{Standing, What};
use super::draw::wrap;
use super::{Action, Button, Hit, Menu, Screen};
use crate::input::bindings::Act;
use crate::ui::inventory::Rect;
use crate::ui::options::{GRAPHICS, ITEMS, Item, Options};
use crate::ui::{self, CELL, UiRect};
use pictures::{Of, ROOM};
use print::{FAINT, GREY, INK, MARKER, PAPER, Print, WASH};

/// How long a page takes to turn (seconds). What's pressed meanwhile is
/// pressed on the new one.
const TURNS: f32 = 0.16;

/// All below is in font pixels. A page is no wider and higher than this, and
/// two go side by side if each is as wide as the second.
const PAGE: Vec2 = Vec2::new(330.0, 470.0);
const NARROW: f32 = 242.0;
/// On a window this high (pixels) and wider than that, a booklet of two pages
/// is printed smaller and no higher than this, so that what's round it shows
/// how the graphics are set. Its print is still as big as on a small window.
const LARGE: f32 = 1000.0;
const LARGE_DOWN: f32 = 372.0;
/// What a page has at least, or it's all drawn smaller: across, and down with
/// a mouse and with fingers, which want it bigger.
const ACROSS: f32 = 242.0;
const DOWN: f32 = 330.0;
const DOWN_TOUCH: f32 = 200.0;
const MARGIN: f32 = 10.0;
const TAB: f32 = 15.0;
const HEAD: f32 = 30.0;
const RUNNING_HEAD: f32 = 14.0;
const BUTTON: f32 = 16.0;
/// A step's picture, and what's between it and the words.
const PICTURE: Vec2 = Vec2::new(68.0, 48.0);
/// How far to the right of its middle the bricks are, for a number of one
/// digit, and of two.
const ASIDE: [f32; 2] = [4.0, 10.0];
/// Where the number is in it, and how big its font pixels are.
const NUMBER: Vec2 = Vec2::new(3.0, 0.0);
const NUMBER_PX: f32 = 2.0;
const BESIDE: f32 = 7.0;
/// A switch or a ruler, and room over it.
const CONTROL: f32 = 14.0;
const OVER_CONTROL: f32 = 3.0;
const BETWEEN: f32 = 4.0;
/// What buttons and controls are higher by for fingers, and room over the
/// foot of a page.
const THICK: f32 = 5.0;
const OVER_FOOT: f32 = 3.0;
/// The most that's added between steps to fill a page.
const SPREAD: f32 = 30.0;
/// Room for a slider's value.
const VALUE: f32 = 42.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chapter {
    Game,
    Graphics,
    Keys,
}

impl Chapter {
    const ALL: [Self; 3] = [Self::Game, Self::Graphics, Self::Keys];

    fn of(screen: Option<&Screen>) -> Option<Self> {
        match screen {
            Some(Screen::Settings(_)) => Some(Self::Game),
            Some(Screen::Graphics(_)) => Some(Self::Graphics),
            Some(Screen::Keys(_)) => Some(Self::Keys),
            _ => None,
        }
    }

    fn screen(self, then: Box<Screen>) -> Screen {
        match self {
            Self::Game => Screen::Settings(then),
            Self::Graphics => Screen::Graphics(then),
            Self::Keys => Screen::Keys(then),
        }
    }

    fn name(self) -> &'static str {
        ["Game", "Graphics", "Keys"][self as usize]
    }

    fn button(self) -> Button {
        [Button::Settings, Button::Graphics, Button::Keys][self as usize]
    }

    fn colour(self) -> print::Rgb {
        [[0.7, 0.13, 0.08], [0.05, 0.32, 0.62], [0.1, 0.42, 0.22]][self as usize]
    }
}

/// Where the booklet is.
#[derive(Default)]
pub(super) struct Leaf {
    /// The left one of the pages open, or the only one.
    page: usize,
    /// How many there are, and how many are open at once, as last drawn.
    pages: usize,
    open: usize,
    /// When the last was turned, and whether on or back.
    turned: Option<(Instant, bool)>,
    /// Wheel or finger turned but not yet a page.
    wheel: f32,
    /// This touch has turned its page.
    swiped: bool,
    /// The page with what's picked on it is to be opened.
    pub(super) reveal: bool,
}

/// The booklet on a window: its pages, and how big a font pixel is.
struct Sheets {
    px: f32,
    pages: Vec<Rect>,
}

impl Sheets {
    fn new(size: Vec2, touch: bool) -> Self {
        let room = |px: f32| size / px - Vec2::new(8.0, 6.0 + TAB + 5.0);
        let down = if touch { DOWN_TOUCH } else { DOWN };
        let fits = |px: &f32| room(*px).x >= ACROSS && room(*px).y >= down;
        let most = (1..=12).rev().map(|n| n as f32).find(fits).unwrap_or(1.0);
        // Never so small it can't be read, if what's most needed fits so.
        let px = match most < 2.0 && room(2.0).x >= ACROSS && room(2.0).y >= DOWN_TOUCH {
            true => 2.0,
            false => most,
        };
        let large = !touch && size.y >= LARGE && size.x > size.y;
        let px = match large && room(px).x >= 2.0 * NARROW {
            true => (px * 0.7).round().max(2.0),
            false => px,
        };
        let most = if large { PAGE.with_y(LARGE_DOWN) } else { PAGE };
        let room = room(px);
        let two = room.x >= 2.0 * NARROW;
        let n = if two { 2.0 } else { 1.0 };
        let page = (Vec2::new(room.x / n, room.y).min(most) / 2.0).floor() * 2.0;
        // (Not wider than it's high by much, which no booklet is.)
        let page = page.with_x(page.x.min((page.y * 1.1).max(NARROW).round()));
        let page = page * px;
        let left = ((size.x - page.x * n) / 2.0).floor();
        let spare = size.y - page.y - (6.0 + TAB + 5.0) * px;
        let top = ((6.0 + TAB) * px + spare / 2.0).floor();
        let pages = (0..n as usize).map(|k| Rect {
            min: Vec2::new(left + k as f32 * page.x, top),
            size: page,
        });
        Self {
            px,
            pages: pages.collect(),
        }
    }

    /// What's printed on, of a page.
    fn inner(&self, k: usize) -> Rect {
        let r = self.pages[k];
        let edge = Vec2::new(MARGIN, 8.0) * self.px;
        Rect {
            min: r.min + edge,
            size: r.size - Vec2::new(2.0 * edge.x, edge.y + 4.0 * self.px),
        }
    }
}

/// A setting as a step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Item(Item),
    Hdr,
}

/// Room for what a page is about, of `down` font pixels, on the `n`th.
fn room_of(n: usize, down: f32) -> f32 {
    down - if n == 0 { HEAD } else { RUNNING_HEAD }
}

/// Put things `high` each on pages `down` high (font pixels): which go on
/// each. They're on no more pages than it takes, as many on one as on the
/// next, or with more on those before.
fn paginate(high: &[f32], down: f32) -> Vec<Range<usize>> {
    let n = high.len();
    let fits = |page: usize, r: Range<usize>| {
        let gaps = (r.len() as f32 - 1.0) * BETWEEN;
        // (What's higher than a page has one of its own.)
        r.len() == 1 || high[r].iter().sum::<f32>() + gaps <= room_of(page, down)
    };
    // By how many of them are done, the best way there is on the pages so
    // far: how uneven it is (the squares of how many are on each, summed), and
    // where each page ends.
    let mut ways: Vec<Option<(usize, Vec<usize>)>> = vec![None; n + 1];
    ways[0] = Some((0, Vec::new()));
    for page in 0..n {
        let mut next: Vec<Option<(usize, Vec<usize>)>> = vec![None; n + 1];
        for (to, best) in next.iter_mut().enumerate().skip(1) {
            // (From the last page that's shortest: of two as even, the one
            // with more on the pages before.)
            for from in (0..to).rev().filter(|&from| fits(page, from..to)) {
                let Some((uneven, ends)) = &ways[from] else {
                    continue;
                };
                let uneven = uneven + (to - from).pow(2);
                if best.as_ref().is_none_or(|b| uneven < b.0) {
                    *best = Some((uneven, [&ends[..], &[to]].concat()));
                }
            }
        }
        ways = next;
        if let Some((_, ends)) = &ways[n] {
            let starts = [0].into_iter().chain(ends.iter().copied());
            return starts
                .zip(ends.iter().copied())
                .map(|(a, b)| a..b)
                .collect();
        }
    }
    std::iter::once(0..n).collect()
}

impl Menu {
    fn steps(&self) -> Vec<Step> {
        let mut all: Vec<Step> = self.items().iter().copied().map(Step::Item).collect();
        let graphics = matches!(self.screen, Some(Screen::Graphics(_)));
        if graphics && self.hdr.is_some() {
            all.push(Step::Hdr);
        }
        all
    }

    fn hdr_on(&self) -> bool {
        self.hdr.is_some_and(|h| !h.ends_with("off"))
    }

    /// All the pictures there are, as things are set.
    pub(super) fn pictures(&self) -> Vec<What> {
        let items = ITEMS.iter().chain(GRAPHICS).map(|&i| Of::Item(i));
        let set = |of| pictures::set(of, &self.options, self.hdr_on());
        let all = items.chain([Of::Hdr]).map(|of| What::Picture(of, set(of)));
        let heads = Chapter::ALL.map(|c| What::Picture(Of::Chapter(c as u8), 0));
        all.chain(heads).collect()
    }

    /// How much higher what's pressed is than it's drawn for a mouse.
    fn thick(&self) -> f32 {
        if self.touch { THICK } else { 0.0 }
    }

    pub fn is_booklet(&self) -> bool {
        Chapter::of(self.screen.as_ref()).is_some()
    }

    /// Open the chapter `to`, from whatever's showing.
    pub(super) fn open_chapter(&mut self, to: Button, now: Screen) {
        let chapter = Chapter::ALL.into_iter().find(|c| c.button() == to);
        let from = Chapter::of(Some(&now));
        // (It's shut from any chapter to where it was opened.)
        let then = match now {
            Screen::Settings(then) | Screen::Graphics(then) | Screen::Keys(then) => then,
            other => Box::new(other),
        };
        let Some(chapter) = chapter.filter(|c| from != Some(*c)) else {
            return;
        };
        self.show(chapter.screen(then));
        if let Some(from) = from {
            self.leaf.turned = Some((Instant::now(), chapter as u8 > from as u8));
        }
    }

    /// Turn a page on or back, into the next chapter too. False at the ends.
    pub(super) fn turn_page(&mut self, on: bool) -> bool {
        let Some(chapter) = Chapter::of(self.screen.as_ref()) else {
            return false;
        };
        let (open, page) = (self.leaf.open.max(1), self.leaf.page);
        let now = Some((Instant::now(), on));
        if on && page + open < self.leaf.pages || !on && page >= open {
            self.leaf.page = if on { page + open } else { page - open };
            self.leaf.turned = now;
            self.stop_asking();
            return true;
        }
        let to = if on {
            Chapter::ALL.get(chapter as usize + 1)
        } else {
            (chapter as usize).checked_sub(1).map(|k| &Chapter::ALL[k])
        };
        let (Some(to), Some(screen)) = (to, self.screen.clone()) else {
            return false;
        };
        self.open_chapter(to.button(), screen);
        if !on {
            self.leaf.page = usize::MAX;
        }
        true
    }

    /// The wheel, or a finger, went `lines` up the page (down below 0).
    pub(super) fn wheel_pages(&mut self, lines: f32) {
        // (A finger moves many rows, and a touchpad many times.)
        let most = if self.touch { 3.0 } else { 1.0 };
        let turning = (self.leaf.turned).is_some_and(|(at, _)| at.elapsed().as_secs_f32() < TURNS);
        if turning || self.leaf.swiped {
            return;
        }
        if self.leaf.wheel * lines < 0.0 {
            self.leaf.wheel = 0.0;
        }
        self.leaf.wheel += lines;
        if self.leaf.wheel.abs() >= most {
            self.turn_page(self.leaf.wheel < 0.0);
            (self.leaf.wheel, self.leaf.swiped) = (0.0, self.touch);
        }
    }

    /// A finger's put down, which can turn a page.
    pub fn begin_swipe(&mut self) {
        (self.leaf.wheel, self.leaf.swiped) = (0.0, false);
    }

    /// Go from step to step: `by` on, round the ends. After the last setting
    /// comes putting them all back.
    pub(super) fn step_on(&mut self, by: i32) {
        let n = self.steps().len() as i32 + 1;
        self.field = (self.field as i32 + by).rem_euclid(n) as usize;
        self.leaf.reveal = true;
    }

    /// Set what's picked a step up or down.
    pub(super) fn step_picked(&mut self, up: bool) -> Option<Action> {
        match self.steps().get(self.field) {
            Some(Step::Item(item)) => {
                self.options.step(*item, up);
                self.options.save();
                None
            }
            Some(Step::Hdr) => Some(Action::Hdr),
            None if up => self.press(Button::Defaults),
            None => None,
        }
    }

    /// The booklet, open where it is.
    pub(super) fn draw_booklet(&mut self, size: Vec2) -> Option<Print> {
        let chapter = Chapter::of(self.screen.as_ref())?;
        let sheets = Sheets::new(size, self.touch);
        let mut p = Print {
            out: Vec::new(),
            over: Vec::new(),
            hits: Vec::new(),
            stands: Vec::new(),
            px: sheets.px,
            hover: self.cursor,
            accent: chapter.colour(),
        };
        let px = p.px;
        self.leaf.open = sheets.pages.len();
        self.tabs(&mut p, &sheets, chapter);
        paper(&mut p, &sheets);
        let foot = self.foot_rows(&p, sheets.inner(0).size.x);
        let foot_high = (BUTTON + self.thick() + OVER_FOOT) * px;
        let down = sheets.inner(0).size.y - foot as f32 * foot_high;
        let pages = match chapter {
            Chapter::Keys => self.key_pages(px, down),
            _ => self.step_pages(sheets.inner(0).size.x, px, down),
        };
        self.leaf.pages = pages.len();
        let open = self.leaf.open;
        let picked = self.page_of_picked(&pages);
        if let Some(at) = picked.filter(|_| self.leaf.reveal || self.is_asking()) {
            self.leaf.page = at;
        }
        self.leaf.reveal = false;
        self.leaf.page = self.leaf.page.min(pages.len() - 1) / open * open;
        // What's picked is always to be seen: leafed away from, it's the
        // first on the page.
        if picked.is_some_and(|at| at / open * open != self.leaf.page) {
            self.pick_first(pages[self.leaf.page].start);
        }
        for k in 0..open {
            let (n, inner) = (self.leaf.page + k, sheets.inner(k));
            self.foot(&mut p, &sheets, k, foot);
            let Some(which) = pages.get(n) else {
                blank(&mut p, chapter, inner);
                continue;
            };
            let top = self.head(&mut p, chapter, inner, n);
            let room = Rect {
                min: Vec2::new(inner.min.x, top),
                size: Vec2::new(inner.size.x, inner.min.y + down - top),
            };
            match chapter {
                Chapter::Keys => self.keys_page(&mut p, room, which.clone(), k == 0),
                _ => self.steps_page(&mut p, room, which.clone()),
            }
        }
        self.flap(&mut p, &sheets);
        Some(p)
    }

    fn page_of_picked(&self, pages: &[Range<usize>]) -> Option<usize> {
        let at = match self.screen {
            Some(Screen::Keys(_)) => self.line_of_picked(),
            // (Putting all back is on every page.)
            _ if self.field >= self.steps().len() => return None,
            _ => self.field,
        };
        pages.iter().position(|p| p.contains(&at))
    }

    /// Pick the step that's the `k`th thing, or the key that's that line.
    fn pick_first(&mut self, k: usize) {
        self.field = match self.screen {
            Some(Screen::Keys(_)) => {
                let next = keys::lines().into_iter().skip(k);
                let key = next.filter_map(|l| match l {
                    keys::Line::Key(n, _) => Some(n),
                    keys::Line::Group(_) => None,
                });
                key.min().unwrap_or(0)
            }
            _ => k,
        };
    }

    /// Index tabs, over the page's edge. The open one's joined to it.
    fn tabs(&self, p: &mut Print, sheets: &Sheets, open: Chapter) {
        let px = p.px;
        let mut at = sheets.pages[0].min + Vec2::new(MARGIN, -TAB) * px;
        for c in Chapter::ALL {
            let size = Vec2::new(p.width(c.name()) + 16.0 * px, (TAB + 1.0) * px);
            let r = Rect { min: at, size };
            let (on, over) = (c == open, p.is_over(r));
            let r = match on || over {
                true => r,
                // (Pushed in a little.)
                false => Rect {
                    min: r.min + Vec2::new(0.0, 2.0 * px),
                    size: r.size - Vec2::new(0.0, 2.0 * px),
                },
            };
            p.fill(r, c.colour());
            p.centred(r, c.name(), PAPER);
            if on {
                let line = Vec2::new(size.x - 12.0 * px, px);
                let min = at + Vec2::new(6.0, TAB - 3.0) * px;
                p.fill(Rect { min, size: line }, PAPER);
            }
            p.hits.push((r, Hit::Button(c.button())));
            at.x += size.x + 3.0 * px;
        }
    }

    /// What's over the `n`th page's text: how far down that starts.
    fn head(&self, p: &mut Print, chapter: Chapter, inner: Rect, n: usize) -> f32 {
        let px = p.px;
        if n > 0 {
            let name = chapter.name();
            p.text(inner.min, name, p.accent);
            let min = inner.min + Vec2::new(0.0, 10.0 * px);
            let size = Vec2::new(inner.size.x, px);
            p.fill(Rect { min, size }, FAINT);
            return inner.min.y + RUNNING_HEAD * px;
        }
        p.sized(inner.min, chapter.name(), 2.0, p.accent);
        // How many there are, as a manual lists its parts.
        let count = match chapter {
            Chapter::Keys => crate::input::bindings::all().count(),
            _ => self.steps().len(),
        };
        let words = format!("{count}x");
        let size = Vec2::new(p.width(&words) + 40.0 * px, 22.0 * px);
        let min = Vec2::new(inner.min.x + inner.size.x - size.x, inner.min.y);
        let r = Rect { min, size };
        p.fill(r, WASH);
        p.outline(r, INK);
        p.text(min + Vec2::new(5.0, 7.0) * px, &words, INK);
        let centre = min + Vec2::new(size.x - 18.0 * px, 11.0 * px);
        p.stands
            .push(stand(Of::Chapter(chapter as u8), 0, centre, 0.56 * px));
        inner.min.y + HEAD * px
    }

    /// What's at the foot of a page.
    fn foot_buttons(&self) -> Vec<(Button, bool)> {
        let mut all = vec![(Button::Back, true)];
        if matches!(self.screen, Some(Screen::Keys(_))) {
            let picked = super::keys::act(self.field);
            let changed = picked.is_some_and(|a| !self.options.keys.is_first(a));
            all.push((Button::AddKey, picked.is_some()));
            all.push((Button::Reset, changed));
        }
        all.push((Button::Defaults, true));
        all
    }

    /// How many rows that takes: all of it has to go on a page if only one's
    /// open.
    fn foot_rows(&self, p: &Print, across: f32) -> usize {
        let buttons = self.foot_buttons();
        let wide = buttons
            .iter()
            .map(|b| p.button_width(b.0.label()) + 4.0 * p.px);
        let turning = if self.leaf.open == 1 {
            86.0 * p.px
        } else {
            0.0
        };
        1 + (wide.sum::<f32>() + turning > across) as usize
    }

    fn foot(&self, p: &mut Print, sheets: &Sheets, k: usize, rows: usize) {
        let (px, inner) = (p.px, sheets.inner(k));
        let last = k + 1 == self.leaf.open;
        let high = (BUTTON + self.thick()) * px;
        let bottom = inner.min.y + inner.size.y - high;
        if k == 0 {
            let up = if rows > 1 { high + OVER_FOOT * px } else { 0.0 };
            let mut at = Vec2::new(inner.min.x, bottom - up);
            for (b, on) in self.foot_buttons() {
                if self.field == self.steps().len() && b == Button::Defaults && !self.touch {
                    let min = at - 2.0 * px;
                    let size = Vec2::new(p.button_width(b.label()), high) + 4.0 * px;
                    p.fill(Rect { min, size }, MARKER);
                }
                at.x += p.button(at, high, b, b.label(), on) + 4.0 * px;
            }
        }
        if last {
            let of = self.leaf.pages;
            let (from, open) = (self.leaf.page, self.leaf.open);
            let words = match open {
                2 if from + 1 < of => format!("{}-{} of {of}", from + 1, from + 2),
                _ => format!("{} of {of}", from + 1),
            };
            let chapter = Chapter::of(self.screen.as_ref());
            let more = from + open < of || chapter != Some(Chapter::Keys);
            let less = from > 0 || chapter != Some(Chapter::Game);
            let wide = p.button_width(">");
            let right = inner.min.x + inner.size.x;
            p.button(
                Vec2::new(right - wide, bottom),
                high,
                Button::Turn(true),
                ">",
                more,
            );
            let middle = p.width(&words) + 8.0 * px;
            let at = Vec2::new(
                right - wide - middle + 4.0 * px,
                bottom + high / 2.0 - 5.0 * px,
            );
            p.text(at, &words, GREY);
            let at = Vec2::new(right - 2.0 * wide - middle, bottom);
            p.button(at, high, Button::Turn(false), "<", less);
        }
    }

    /// How high a step is on a page so wide (pixels).
    fn step_high(&self, step: Step, across: f32, px: f32) -> f32 {
        let lines = about(step, across, px).len() as f32;
        let words = CELL.y * (1.0 + lines) + OVER_CONTROL + CONTROL + self.thick();
        words.max(PICTURE.y) * px
    }

    fn step_pages(&self, across: f32, px: f32, down: f32) -> Vec<Range<usize>> {
        let high: Vec<f32> = (self.steps().iter())
            .map(|&s| self.step_high(s, across, px) / px)
            .collect();
        paginate(&high, down / px)
    }

    fn steps_page(&self, p: &mut Print, room: Rect, which: Range<usize>) {
        let px = p.px;
        let steps = self.steps();
        let high = |k: usize| self.step_high(steps[k], room.size.x, px);
        let n = which.len() as f32;
        let all: f32 = which.clone().map(high).sum::<f32>() + (n - 1.0) * BETWEEN * px;
        // A little apart, if there's room left.
        let more = ((room.size.y - all) / n).clamp(0.0, SPREAD * px);
        let more = (more / px).floor() * px;
        let mut y = room.min.y;
        for k in which {
            let r = Rect {
                min: Vec2::new(room.min.x, y),
                size: Vec2::new(room.size.x, high(k)),
            };
            self.step(p, r, k, steps[k]);
            y += r.size.y + BETWEEN * px + more;
        }
    }

    fn step(&self, p: &mut Print, r: Rect, k: usize, step: Step) {
        let px = p.px;
        let of = match step {
            Step::Item(item) => Of::Item(item),
            Step::Hdr => Of::Hdr,
        };
        let hdr = self.hdr_on();
        let set = pictures::set(of, &self.options, hdr);
        // The picture, with the step's number in its corner.
        let pic = Rect {
            min: r.min,
            size: PICTURE * px,
        };
        p.fill(pic, WASH);
        let middle = pic.centre() + Vec2::new(aside(k) * px, 0.0);
        pictures::marks(p, (of, set), &self.options, (pic, middle));
        let scale = 0.6 * px;
        p.stands
            .push(stand(of, set, middle + Vec2::new(0.0, px), scale));
        let at = pic.min + NUMBER * px;
        // (Over the bricks.)
        let number = (k + 1).to_string();
        ui::plain_text(&mut p.over, at, &number, NUMBER_PX * px, p.accent);

        let left = r.min.x + (PICTURE.x + BESIDE) * px;
        let across = r.min.x + r.size.x - left;
        let name = match step {
            Step::Item(Item::Fullscreen) if !self.touch => {
                let key = self.options.keys.name(Act::Fullscreen);
                format!("{} ({key})", Item::Fullscreen.label())
            }
            Step::Item(item) => item.label().into(),
            Step::Hdr => "HDR".into(),
        };
        if self.field == k && !self.touch {
            let min = Vec2::new(left - 2.0 * px, r.min.y);
            let size = Vec2::new(p.width(&name) + 4.0 * px, CELL.y * px);
            p.fill(Rect { min, size }, MARKER);
        }
        p.text(Vec2::new(left, r.min.y), &name, INK);
        let lines = about(step, r.size.x, px);
        let at = Vec2::new(left, r.min.y + CELL.y * px);
        p.paragraph(at, &lines, GREY);
        let control = Rect {
            min: Vec2::new(left, r.min.y + r.size.y - (CONTROL + self.thick()) * px),
            size: Vec2::new(across, (CONTROL + self.thick()) * px),
        };
        match step {
            Step::Item(item) => self.control(p, control, k, item),
            Step::Hdr => {
                let set = self.hdr.unwrap_or_default();
                let set = set.strip_prefix("HDR: ").unwrap_or(set);
                let size = Vec2::new(p.button_width(set), control.size.y);
                let r = Rect { size, ..control };
                p.boxed(r, set, hdr);
                p.outline(r, INK);
                p.hits.push((r, Hit::Button(Button::Hdr)));
            }
        }
    }

    /// What a setting is set with: all it can be side by side, or a ruler.
    fn control(&self, p: &mut Print, r: Rect, k: usize, item: Item) {
        let px = p.px;
        if let Some(all) = Options::choices(item) {
            let wide = |w: &String| (w.chars().count() as f32 * 6.0 + 9.0) * px;
            let whole: f32 = all.iter().map(wide).sum();
            if whole <= r.size.x {
                let now = self.options.chosen(item);
                let mut x = r.min.x;
                for (n, word) in all.iter().enumerate() {
                    let cell = Rect {
                        min: Vec2::new(x, r.min.y),
                        size: Vec2::new(wide(word), r.size.y),
                    };
                    p.boxed(cell, word, now == Some(n));
                    // (A switch goes over wherever it's pressed.)
                    if all.len() > 2 {
                        p.hits.push((cell, Hit::Choice(k, n)));
                    }
                    if n > 0 {
                        let line = Vec2::new(px, r.size.y);
                        let min = cell.min;
                        p.fill(Rect { min, size: line }, INK);
                    }
                    x += cell.size.x;
                }
                let size = Vec2::new(whole, r.size.y);
                let whole = Rect { size, ..r };
                p.outline(whole, INK);
                if all.len() == 2 {
                    p.hits.push((whole, Hit::Setting(k)));
                }
                if now.is_none() {
                    let at = Vec2::new(
                        r.min.x + size.x + 4.0 * px,
                        r.min.y + r.size.y / 2.0 - 5.0 * px,
                    );
                    p.text(at, &self.options.shown(item), GREY);
                }
                return;
            }
        }
        let value = self.options.shown(item);
        let wide = (p.width(&value) + 8.0 * px).max(VALUE * px);
        let size = Vec2::new(r.size.x - wide - 4.0 * px, r.size.y);
        self.ruler(p, Rect { size, ..r }, k, item);
        let min = Vec2::new(r.min.x + r.size.x - wide, r.min.y);
        let size = Vec2::new(wide, r.size.y);
        p.outline(Rect { min, size }, INK);
        p.centred(Rect { min, size }, &value, INK);
    }

    /// A ruler with a mark for each tenth, filled as far as it's set, and a
    /// brick to push along it.
    fn ruler(&self, p: &mut Print, r: Rect, k: usize, item: Item) {
        let px = p.px;
        let along = self.options.along(item).unwrap_or(0.0);
        let hot = p.is_over(r) || self.sliding == Some(k);
        // (In the middle of what's pressed.)
        let over = ((r.size.y / px - CONTROL) / 2.0).floor();
        let line = |x: f32, y: f32, w: f32, h: f32| Rect {
            min: r.min + Vec2::new(x, (y + over) * px),
            size: Vec2::new(w, h * px),
        };
        let whole = r.size.x;
        for n in 0..=10 {
            let x = ((whole - px) * n as f32 / 10.0 / px).round() * px;
            let high = if n % 5 == 0 { 4.0 } else { 2.0 };
            p.fill(line(x, 9.0, px, high), INK);
        }
        p.fill(line(0.0, 5.0, whole, 4.0), FAINT);
        p.fill(line(0.0, 5.0, whole * along, 4.0), p.accent);
        // The brick: a side with two studs.
        let wide = 11.0 * px;
        let x = (((whole - wide) * along) / px).round() * px;
        let fill = if hot { MARKER } else { PAPER };
        for stud in [2.0, 6.0] {
            p.fill(line(x + stud * px, 0.0, 3.0 * px, 2.0), INK);
        }
        p.fill(line(x, 2.0, wide, 10.0), INK);
        p.fill(line(x + px, 3.0, wide - 2.0 * px, 8.0), fill);
        p.fill(line(x + 4.0 * px, 5.0, px, 4.0), INK);
        p.fill(line(x + 6.0 * px, 5.0, px, 4.0), INK);
        p.hits.push((r, Hit::Setting(k)));
    }

    /// The page that's turning, on its way over the new ones.
    fn flap(&mut self, p: &mut Print, sheets: &Sheets) {
        let Some((at, on)) = self.leaf.turned else {
            return;
        };
        let t = at.elapsed().as_secs_f32() / TURNS;
        if t >= 1.0 {
            self.leaf.turned = None;
            return;
        }
        // From over the page it leaves to over the one it comes to lie on.
        let first = sheets.pages[0];
        let (left, size) = (first.min.x, first.size);
        let (from, to) = match sheets.pages.len() {
            2 => {
                let fold = left + size.x;
                let reach = size.x * (std::f32::consts::PI * if on { t } else { 1.0 - t }).cos();
                (fold.min(fold + reach), fold.max(fold + reach))
            }
            _ if on => (left, left + size.x * (1.0 - t)),
            _ => (left + size.x * t, left + size.x),
        };
        let rect = |x0: f32, x1: f32, rgb, a| {
            let min = Vec2::new(x0, first.min.y);
            UiRect::srgb(min, Vec2::new((x1 - x0).max(0.0), size.y), rgb, a)
        };
        let dark = 0.9 + 0.08 * (2.0 * t - 1.0).abs();
        p.over.push(rect(from, to, PAPER.map(|c| c * dark), 1.0));
        let soft = 5.0 * p.px;
        p.over.push(rect(from - soft, from, INK, 0.12));
        p.over.push(rect(to, to + soft, INK, 0.12));
    }
}

/// How far to the right the picture of the `k`th step is.
fn aside(k: usize) -> f32 {
    ASIDE[(k >= 9) as usize]
}

/// What's said of `step` in lines, on a page so wide.
fn about(step: Step, across: f32, px: f32) -> Vec<String> {
    let of = match step {
        Step::Item(item) => Of::Item(item),
        Step::Hdr => Of::Hdr,
    };
    let room = across / px - PICTURE.x - BESIDE;
    wrap(words::about(of), (room / CELL.x) as usize)
}

/// A picture's build, the middle of its room at `centre`, `scale` pixels a
/// unit.
fn stand(of: Of, set: u16, centre: Vec2, scale: f32) -> Standing {
    Standing {
        what: What::Picture(of, set),
        base: centre,
        pos: -Vec3::from_array(ROOM) / 2.0,
        scale,
        rot: Quat::from_rotation_x(28f32.to_radians()) * Quat::from_rotation_y(-35f32.to_radians()),
    }
}

/// The booklet lying there: its cover's edge, its pages, and the fold.
fn paper(p: &mut Print, sheets: &Sheets) {
    let px = p.px;
    let (first, n) = (sheets.pages[0], sheets.pages.len() as f32);
    let whole = Rect {
        min: first.min,
        size: first.size * Vec2::new(n, 1.0),
    };
    let grown = |by: f32, down: f32| Rect {
        min: whole.min - Vec2::new(by, 0.0) * px,
        size: whole.size + Vec2::new(2.0 * by, down) * px,
    };
    p.shade(grown(3.0, 5.0), [0.0; 3], 0.25);
    p.fill(grown(2.0, 3.0), p.accent);
    // The edges of the pages under it.
    p.fill(grown(1.0, 2.0), PAPER.map(|c| c * 0.8));
    p.fill(grown(0.0, 1.0), PAPER.map(|c| c * 0.9));
    p.fill(whole, PAPER);
    if n > 1.0 {
        let fold = first.min.x + first.size.x;
        for (wide, a) in [(14.0, 0.03), (9.0, 0.04), (5.0, 0.05), (2.0, 0.08)] {
            let min = Vec2::new(fold - wide * px, first.min.y);
            let size = Vec2::new(2.0 * wide * px, first.size.y);
            p.shade(Rect { min, size }, INK, a);
        }
        // What holds them.
        for at in [0.22, 0.72] {
            let min = Vec2::new(fold - px / 2.0, first.min.y + first.size.y * at);
            let size = Vec2::new(px, 16.0 * px);
            p.fill(Rect { min, size }, [0.55, 0.57, 0.6]);
        }
    }
}

/// A page there's nothing for has a hint on it.
fn blank(p: &mut Print, chapter: Chapter, inner: Rect) {
    let (heading, lines) = match chapter {
        Chapter::Graphics => (
            "Is it slow?",
            [
                "Start with Resolution: it does the most.",
                "Then Shadows, Clouds and Fine detail.",
                "A shorter Detail distance helps a slow processor.",
            ],
        ),
        _ => (
            "To get about in here",
            [
                "Page Up and Page Down turn pages, and so does the wheel.",
                "The arrow keys go from one to the next, and change it.",
                "Escape puts the booklet away.",
            ],
        ),
    };
    let px = p.px;
    let across = ((inner.size.x / px - 24.0) / CELL.x) as usize;
    let lines = lines.map(|l| wrap(l, across));
    let high = lines.iter().map(|l| l.len() as f32 * CELL.y + 5.0);
    let size = Vec2::new(inner.size.x, (high.sum::<f32>() + 24.0) * px);
    let min = inner.min + Vec2::new(0.0, (RUNNING_HEAD + 6.0) * px);
    let r = Rect { min, size };
    p.fill(r, WASH);
    p.outline(r, INK);
    p.text(min + 6.0 * px, heading, p.accent);
    let mut at = min + Vec2::new(6.0, 20.0) * px;
    for l in &lines {
        let size = Vec2::splat(4.0 * px);
        let min = at + Vec2::new(0.0, 3.0 * px);
        p.fill(Rect { min, size }, p.accent);
        at.y += p.paragraph(at + Vec2::new(10.0 * px, 0.0), l, INK) + 5.0 * px;
    }
}

#[cfg(test)]
mod tests;
