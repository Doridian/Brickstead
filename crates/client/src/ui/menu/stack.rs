//! The main menu and the pause menu: a stack of bricks, each of them
//! something to do. The one pointed at, or gone to with the arrow keys,
//! slides out.
//!
//! They're seen from straight ahead but a little turned and tipped, without
//! perspective, so a brick's front is a parallelogram. What can be clicked is
//! kept as upright rectangles, and the pointer is put where it would be on
//! those (`Slant`). They're where the bricks rest: one that slides out
//! doesn't slip from under the pointer.

use brickstead_common::colour::{BLUE, DARK_GREY, GREEN, ORANGE, PURPLE, RED, TEAL, YELLOW};
use brickstead_common::shape::Colour;
use glam::{Quat, Vec2, Vec3};
use web_time::Instant;

use super::bricks::{self, GROUND_DEEP, GROUND_OUT, Standing, What, ink_on};
use super::running::ways_in;
use super::{Button, Hit, Menu, Screen};
use crate::input::bindings::Act;
use crate::ui::inventory::Rect;
use crate::ui::{self, UiRect};

/// How long the stacks are, in studs: on a window that's wide, and on one
/// that's higher than that, where shorter ones are bigger.
const MAIN: [i32; 2] = [12, 10];
const PAUSE: [i32; 2] = [16, 12];
/// How they're turned and tipped, in degrees.
const TURN: f32 = -14.0;
const TIP: f32 = 17.0;
/// How far out the picked one slides (units; much further, and it's in front
/// of the words under it), and how long that takes (seconds).
const OUT: f32 = 5.0;
const SLIDE: f32 = 0.07;
const COURSE: f32 = 12.0;

/// How what's drawn leans: so many pixels down for each to the right of `from`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Slant {
    from: f32,
    down: f32,
}

impl Slant {
    /// Where `at` is on what would be upright.
    pub(super) fn upright(self, at: Vec2) -> Vec2 {
        at - Vec2::new(0.0, self.down * (at.x - self.from))
    }

    /// And the other way about.
    #[cfg(test)]
    pub(super) fn seen(self, at: Vec2) -> Vec2 {
        at + Vec2::new(0.0, self.down * (at.x - self.from))
    }
}

/// What's picked of a stack, and how far out its bricks are.
#[derive(Default)]
pub(super) struct Picked {
    /// None for the first choice there is.
    on: Option<Button>,
    /// Where the pointer last was: only when it moves does it pick.
    pointer: Option<Vec2>,
    out: Vec<(Button, f32)>,
    drawn: Option<Instant>,
}

/// A stack, from the top down: what's side by side in each course, and how
/// many studs of it each has.
pub(super) struct Stack {
    courses: Vec<Vec<(Button, i32)>>,
    studs: i32,
    /// How far the ground goes on beside it.
    out: i32,
    /// What's spelt over it.
    name: (&'static str, Option<Colour>),
}

/// A stack laid out.
pub(super) struct Laid {
    pub(super) stands: Vec<Standing>,
    pub(super) hits: Vec<(Rect, Hit)>,
    pub(super) slant: Slant,
    /// Under it.
    pub(super) bottom: f32,
}

fn colour(b: Button) -> Colour {
    match b {
        Button::Singleplayer | Button::Resume => GREEN,
        Button::Settings => YELLOW,
        Button::MainMenu | Button::Quit => DARK_GREY,
        Button::Report => RED,
        Button::Plans => TEAL,
        Button::Running(_) => PURPLE,
        Button::Download => ORANGE,
        #[cfg(not(target_arch = "wasm32"))]
        Button::Update => ORANGE,
        _ => BLUE,
    }
}

/// How many studs it takes to have so many letters on a brick.
fn studs_for(letters: usize) -> i32 {
    (letters as i32 * 6 + 4 + 9) / 10
}

/// Put what has so many letters each side by side on courses of `studs`, as
/// many as have room for their words, and each as long as the others if it
/// can be.
fn share(all: &[(Button, usize)], studs: i32) -> Vec<Vec<(Button, i32)>> {
    let mut out: Vec<Vec<(Button, i32)>> = Vec::new();
    let long = |c: &Vec<(Button, i32)>| c.iter().map(|b| b.1).sum::<i32>();
    for &(b, letters) in all {
        let need = studs_for(letters).min(studs);
        match out.last_mut() {
            Some(c) if long(c) + need <= studs => c.push((b, need)),
            _ => out.push(vec![(b, need)]),
        }
    }
    for c in &mut out {
        for _ in long(c)..studs {
            if let Some(shortest) = c.iter_mut().min_by_key(|b| b.1) {
                shortest.1 += 1;
            }
        }
    }
    out
}

impl Stack {
    fn buttons(&self) -> impl Iterator<Item = Button> {
        self.courses.iter().flatten().map(|b| b.0)
    }

    /// How long the brick of `b` is.
    fn studs_of(&self, b: Button) -> i32 {
        let mut all = self.courses.iter().flatten();
        all.find(|o| o.0 == b).map_or(self.studs, |o| o.1)
    }

    /// The one that Enter goes by if nothing's picked: what one's most likely
    /// come for.
    fn first(&self) -> Option<Button> {
        self.buttons()
            .find(|b| matches!(b, Button::Singleplayer | Button::Resume))
    }

    /// Lay it out on a window `size` big, `words` on its bricks, with what
    /// slides `out`.
    fn lay(
        &self,
        size: Vec2,
        words: impl Fn(Button) -> String,
        picked: Option<Button>,
        out: impl Fn(Button) -> f32,
    ) -> Laid {
        let rot =
            Quat::from_rotation_x(TIP.to_radians()) * Quat::from_rotation_y(TURN.to_radians());
        let [along, up, near] = [Vec3::X, Vec3::Y, Vec3::Z].map(|v| rot * v);
        // All of it at a pixel a unit: how wide, and how high over and under
        // the middle of its foot.
        let high = self.courses.len() as f32 * COURSE;
        let half = (self.studs / 2 + self.out) as f32 * 10.0;
        let front = GROUND_DEEP as f32 * 10.0 / 2.0 - 10.0;
        let wide = 2.0 * half * along.x + GROUND_DEEP as f32 * 10.0 * near.x.abs();
        let over = high * up.y + half * along.y.abs() + 20.0 * near.y.abs();
        let under = front * near.y.abs() + half * along.y.abs() + 4.0;
        // The name over it is a part of what's across, and of what's down.
        let letters = bricks::letters_size(self.name.0);
        let all = Vec2::new(
            letters.x * along.x,
            letters.y * up.y + letters.x * along.y.abs(),
        );
        let (w, h) = (size.x * 0.94, size.y * 0.94 - 8.0);
        let share = if self.name.1.is_none() { 0.24 } else { 0.13 };
        let name = (w * 0.92 / all.x).min(h * share / all.y);
        let gap = h * 0.035;
        let room = h - all.y * name - gap;
        let scale = (w / wide).min(room / (over + under)).min(size.y / 145.0);
        // What's left over is half over it and half under it, a little less.
        let spare = (h - all.y * name - gap - (over + under) * scale).max(0.0);
        let top = size.y * 0.03 + spare * 0.4;
        let foot = top + all.y * name + gap + over * scale;
        let base = Vec2::new(size.x / 2.0, foot);
        let slant = Slant {
            from: base.x,
            down: -along.y / along.x,
        };
        let mut stands = Vec::new();
        let (text, paint) = self.name;
        stands.push(Standing {
            what: What::Letters(text, paint),
            base: Vec2::new(size.x / 2.0, top + all.y * name / 2.0),
            pos: Vec3::new(-letters.x / 2.0, -letters.y / 2.0, -5.0),
            scale: name,
            rot,
        });
        let stand = |what, pos| Standing {
            what,
            base,
            pos,
            scale,
            rot,
        };
        stands.push(stand(
            What::Ground(self.studs, self.out),
            Vec3::new(-half, -4.0, front - GROUND_DEEP as f32 * 10.0),
        ));
        let mut hits = Vec::new();
        for (k, course) in self.courses.iter().enumerate() {
            let y = high - (k + 1) as f32 * COURSE;
            let mut x = -self.studs as f32 * 5.0;
            for &(b, studs) in course {
                let on = picked == Some(b);
                let colour = colour(b);
                let what = What::Worded {
                    studs,
                    colour,
                    words: words(b),
                    ink: ink_on(colour, on),
                    top: k == 0,
                };
                stands.push(stand(what, Vec3::new(x, y, -20.0 + OUT * out(b))));
                let min = base + Vec2::new(x * along.x, -(y + COURSE) * up.y) * scale;
                let size = Vec2::new(studs as f32 * 10.0 * along.x, COURSE * up.y) * scale;
                hits.push((Rect { min, size }, Hit::Button(b)));
                x += studs as f32 * 10.0;
            }
        }
        Laid {
            stands,
            hits,
            slant,
            bottom: foot + under * scale,
        }
    }
}

impl Menu {
    /// The stack this screen is, if it's one.
    pub(super) fn stack(&self) -> Option<Stack> {
        match self.screen {
            Some(Screen::Main) => Some(self.main_stack()),
            Some(Screen::Pause) => Some(self.pause_stack()),
            _ => None,
        }
    }

    fn ground_out(&self) -> i32 {
        if self.tall { 0 } else { GROUND_OUT }
    }

    fn main_stack(&self) -> Stack {
        let mut all = vec![Button::Singleplayer, Button::Multiplayer, Button::Settings];
        #[cfg(not(target_arch = "wasm32"))]
        if self.newer.is_some() {
            all.insert(0, Button::Update);
        }
        if cfg!(not(target_arch = "wasm32")) {
            all.push(Button::Quit);
        } else if crate::RELEASE.is_some() && !self.touch {
            all.push(Button::Download);
        }
        let studs = MAIN[self.tall as usize];
        Stack {
            courses: all.into_iter().map(|b| vec![(b, studs)]).collect(),
            studs,
            out: self.ground_out(),
            name: (brickstead_common::GAME_NAME, None),
        }
    }

    fn pause_stack(&self) -> Stack {
        let studs = PAUSE[self.tall as usize];
        let whole = |b| vec![(b, studs)];
        let mut courses = vec![whole(Button::Resume)];
        if self.fill.is_some() {
            courses.push(whole(Button::Fullscreen));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.newer.is_some() {
            courses.push(whole(Button::Update));
        }
        if self.lan.is_some() {
            courses.push(whole(Button::Share));
        }
        courses.push(whole(Button::Plans));
        let running = ways_in(&self.running).into_iter();
        let running: Vec<_> = running
            .map(|(b, _)| (b, self.label(b).chars().count()))
            .collect();
        courses.extend(share(&running, studs));
        courses.extend([Button::Settings, Button::Report, Button::MainMenu].map(whole));
        if cfg!(not(target_arch = "wasm32")) {
            courses.push(whole(Button::Quit));
        }
        Stack {
            courses,
            studs,
            out: self.ground_out(),
            name: ("Paused", Some(YELLOW)),
        }
    }

    /// What's on the brick of `b`: what its button says, if there's room.
    fn words(&self, b: Button, studs: i32) -> String {
        let most = (studs * 10 - 4) / 6;
        let all = match b {
            #[cfg(not(target_arch = "wasm32"))]
            Button::Update => match &self.newer {
                Some(n) if n.ready => format!("Restart for {}", n.version),
                _ => self.label(b),
            },
            _ => self.label(b),
        };
        if all.chars().count() as i32 <= most {
            return all;
        }
        // Without the key for it or its port, or else cut.
        let short = all.split([',', '(']).next().unwrap_or_default().trim_end();
        short.chars().take(most.max(0) as usize).collect()
    }

    /// Lay out the stack, its picked brick on its way out.
    pub(super) fn draw_stack(&mut self, size: Vec2, out: &mut Vec<UiRect>) -> Vec<Standing> {
        self.tall = size.x < size.y;
        let Some(stack) = self.stack() else {
            return Vec::new();
        };
        let now = Instant::now();
        // The pointer picks by where things were last; it's the same place.
        if self.cursor != self.pick.pointer {
            self.pick.pointer = self.cursor;
            if let Some(Hit::Button(b)) = self.cursor.and_then(|c| self.under(c)) {
                self.pick.on = Some(b);
            }
        }
        let picked = self.picked_of(&stack);
        // (By touch nothing is till it's touched.)
        let shown = picked.filter(|_| !self.touch || self.cursor.is_some());
        let since = (self.pick.drawn).map(|at| (now - at).as_secs_f32() / SLIDE);
        let was = std::mem::take(&mut self.pick.out);
        self.pick.drawn = Some(now);
        self.pick.out = stack
            .buttons()
            .map(|b| {
                let to = if shown == Some(b) { 1.0 } else { 0.0 };
                let at = match (was.iter().find(|w| w.0 == b), since) {
                    // (In place from the first: nothing moves as it opens.)
                    (Some(&(_, at)), Some(by)) if at < to => (at + by).min(to),
                    (Some(&(_, at)), Some(by)) => (at - by).max(to),
                    _ => to,
                };
                (b, at)
            })
            .collect();
        let eased = |b| {
            let at = self.pick.out.iter().find(|w| w.0 == b).map_or(0.0, |w| w.1);
            at * (2.0 - at)
        };
        let laid = stack.lay(size, |b| self.words(b, stack.studs_of(b)), shown, eased);
        (self.hits, self.slant) = (laid.hits, laid.slant);
        if self.screen == Some(Screen::Pause) {
            self.pause_note(size, laid.bottom, out);
        }
        laid.stands
    }

    /// Why one might want the whole screen, in a browser.
    fn pause_note(&self, size: Vec2, top: f32, out: &mut Vec<UiRect>) {
        // (With another key for it there's nothing to look out for.)
        let control = self.options.keys.name(Act::Sprint) == "Control";
        if !control || self.fill != Some(true) || self.options.fullscreen || self.touch {
            return;
        }
        let forward = self.options.keys.name(Act::Forward);
        let why = format!("In fullscreen, Control {forward} sprints and doesn't close the tab.");
        let px = (size.x * 0.96 / ui::text_width(&why, 1.0))
            .floor()
            .clamp(1.0, 2.0);
        let at = Vec2::new((size.x - ui::text_width(&why, px)) / 2.0, top);
        let at = at
            .min(size - Vec2::new(0.0, ui::CELL.y * px))
            .max(Vec2::ZERO);
        ui::text(out, at.floor(), &why, px, [0.8, 0.85, 0.9]);
    }

    fn picked_of(&self, stack: &Stack) -> Option<Button> {
        let on = self.pick.on.filter(|&b| stack.buttons().any(|o| o == b));
        on.or(stack.first())
    }

    /// The button Enter presses on a stack.
    pub(super) fn stack_enter(&self) -> Option<Button> {
        self.picked_of(&self.stack()?)
    }

    /// Go a brick up or down the stack, round its ends, or to one beside.
    pub(super) fn stack_step(&mut self, (across, down): (i32, i32)) {
        let Some(stack) = self.stack() else { return };
        let at = self.picked_of(&stack);
        let place = |b: Button| {
            let row = stack
                .courses
                .iter()
                .position(|c| c.iter().any(|o| o.0 == b))?;
            let col = stack.courses[row].iter().position(|o| o.0 == b)?;
            Some((row, col))
        };
        let Some((row, col)) = at.and_then(place) else {
            return;
        };
        let n = stack.courses.len() as i32;
        let row = (row as i32 + down).rem_euclid(n) as usize;
        let course = &stack.courses[row];
        let col = (col as i32 + across).clamp(0, course.len() as i32 - 1) as usize;
        self.pick.on = Some(course[col].0);
    }

    /// A stack opens with its first choice picked.
    pub(super) fn forget_pick(&mut self) {
        self.pick = Picked {
            pointer: self.cursor,
            ..Picked::default()
        };
    }

    /// What the stacks have on them, and the booklet's pictures as it's all
    /// set: to be made before they're wanted, on a window `size` big.
    pub fn builds(&mut self, size: Vec2) -> Vec<What> {
        self.tall = size.x < size.y;
        let all = [self.main_stack(), self.pause_stack()];
        let mut out = self.pictures();
        for stack in all {
            // (Each in the ink it has when it's picked, too.)
            let picked = stack.buttons().map(Some);
            for on in picked.chain([None]) {
                let laid = stack.lay(size, |b| self.words(b, stack.studs_of(b)), on, |_| 0.0);
                for s in laid.stands {
                    if !out.contains(&s.what) {
                        out.push(s.what);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use winit::keyboard::{Key, NamedKey};

    use super::*;
    use crate::ui::menu::Action;
    use crate::ui::menu::open::Open;
    use crate::ui::menu::running::Press;

    const SIZES: [(f32, f32); 9] = [
        (640.0, 480.0),
        (800.0, 600.0),
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (3840.0, 1528.0),
        (3840.0, 2160.0),
        (642.0, 1390.0),
        (1390.0, 642.0),
        (390.0, 844.0),
    ];

    /// The pause menu with all it can have.
    fn full() -> Menu {
        let mut m = Menu::closed();
        m.show(Screen::Pause);
        m.fill = Some(true);
        m.lan = Some(Open {
            port: Some(65535),
            ..Open::default()
        });
        m
    }

    /// Each corner of each brick, out as far as it goes, is in the window,
    /// and under the name.
    #[test]
    fn stacks_fit_the_window() {
        for (w, h) in SIZES {
            for mut m in [Menu::new(), full()] {
                let stands = m.draw(Vec2::new(w, h), false).bricks;
                let seen = |s: &Standing, at: Vec3| {
                    let p = s.rot * ((s.pos + at) * s.scale);
                    s.base + Vec2::new(p.x, -p.y)
                };
                let mut name = 0.0_f32;
                for s in &stands {
                    let size = match &s.what {
                        What::Worded { studs, .. } => Vec3::new(*studs as f32 * 10.0, 16.0, 31.0),
                        What::Ground(studs, out) => {
                            let long = (studs + 2 * out) as f32 * 10.0;
                            Vec3::new(long, 4.0, GROUND_DEEP as f32 * 10.0)
                        }
                        What::Letters(text, _) => bricks::letters_size(text).extend(10.0),
                        What::Picture(..) => panic!("none here"),
                    };
                    for k in 0..8 {
                        let corner =
                            Vec3::new((k & 1) as f32, (k >> 1 & 1) as f32, (k >> 2) as f32);
                        let at = seen(s, corner * size);
                        let on = at.cmpge(Vec2::ZERO).all() && at.x <= w && at.y <= h;
                        assert!(on, "{:?} at {w}x{h}: {at}", s.what);
                        if matches!(s.what, What::Letters(..)) {
                            name = name.max(at.y);
                        }
                    }
                }
                let top = m.hits.iter().map(|h| h.0.min.y).fold(h, f32::min);
                assert!(name < top + h * 0.1, "{w}x{h}: {name} {top}");
            }
        }
    }

    /// The words are on their bricks whole, and say what's done.
    #[test]
    fn words_fit_their_bricks() {
        for (w, h) in SIZES {
            for mut m in [Menu::new(), full()] {
                for what in m.builds(Vec2::new(w, h)) {
                    if let What::Worded { studs, words, .. } = what {
                        assert!(bricks::width(&words) <= studs * 10 - 4, "{words}");
                    }
                }
            }
        }
        let said = PAUSE.map(|studs| full().words(Button::Share, studs));
        assert_eq!(said, ["Open to others, port 65535", "Open to others"]);
    }

    /// What's to do with running a world is named in full, side by side
    /// where that fits.
    #[test]
    fn bricks_are_as_long_as_their_words_need() {
        let all = [Press::Mode, Press::Players, Press::Rules].map(Button::Running);
        let all = all.map(|b| (b, b.label().chars().count()));
        let long = |all: &[_], studs| -> Vec<Vec<i32>> {
            let courses = share(all, studs);
            let long = |c: &Vec<(Button, i32)>| c.iter().map(|b| b.1).collect();
            courses.iter().map(long).collect()
        };
        assert_eq!(long(&all, PAUSE[0]), [vec![8, 8], vec![16]]);
        assert_eq!(long(&all, PAUSE[1]), [vec![6, 6], vec![12]]);
        assert_eq!(long(&[all[0], all[2]], PAUSE[0]), [[8, 8]]);
        assert_eq!(long(&[all[0], all[2]], PAUSE[1]), [[12], [12]]);
        // Each is a single piece, so that its words are in the middle of it.
        for studs in PAUSE.into_iter().chain(MAIN).chain([8, 6]) {
            assert!(bricks::is_one_piece(studs), "{studs}");
        }
    }

    /// Whichever's picked, no brick is before the words of another.
    #[test]
    fn words_are_seen_whole() {
        for (w, h) in SIZES {
            for m in [Menu::new(), full()] {
                let stack = m.stack().unwrap();
                for on in stack.buttons() {
                    let out = |b| if b == on { 1.0 } else { 0.0 };
                    let words = |b| m.words(b, stack.studs_of(b));
                    let laid = stack.lay(Vec2::new(w, h), words, Some(on), out);
                    // How high a place on its front is seen, without the lean.
                    let seen = |s: &Standing, y: f32| {
                        let p = s.rot * (s.pos + Vec3::new(0.0, y, 20.0));
                        p.y + laid.slant.down * p.x
                    };
                    let bricks = laid.stands.iter().filter_map(|s| match &s.what {
                        What::Worded { top, .. } => Some((s, *top)),
                        _ => None,
                    });
                    let bricks: Vec<_> = bricks.collect();
                    let (picked, _) = *bricks
                        .iter()
                        .find(|(s, _)| s.pos.z > -20.0)
                        .expect("one is out");
                    let (foot, head) = (seen(picked, 0.0), seen(picked, COURSE));
                    for (s, top) in bricks {
                        assert_eq!(top, s.pos.y == (stack.courses.len() - 1) as f32 * COURSE);
                        if s.pos.y == picked.pos.y {
                            continue;
                        }
                        let [low, high] = bricks::WORDS.map(|y| seen(s, y));
                        assert!(low > head || high < foot, "{on:?} hides {:?}", s.what);
                    }
                }
            }
        }
    }

    /// Where a brick's front is seen is where it's pressed.
    #[test]
    fn a_brick_is_pressed_where_it_is_seen() {
        let mut m = full();
        let drawn = m.draw(Vec2::new(1280.0, 720.0), true);
        let quit = drawn.bricks.last().unwrap();
        // Both ends of the lowest brick: they're not as far down.
        let end = |x: f32| {
            let p = quit.rot * ((quit.pos + Vec3::new(x, 6.0, 20.0)) * quit.scale);
            quit.base + Vec2::new(p.x, -p.y)
        };
        let ends = [end(4.0), end(156.0)];
        assert!((ends[0].y - ends[1].y).abs() > 20.0);
        for at in ends {
            m.cursor = Some(at);
            assert_eq!(m.click(), Some(Action::Quit));
        }
    }

    #[test]
    fn a_stack_is_gone_through_by_keys() {
        let mut m = full();
        let all: Vec<Button> = m.pause_stack().buttons().collect();
        let mut seen = Vec::new();
        for _ in &all {
            seen.extend(m.stack_enter());
            m.key(&Key::Named(NamedKey::ArrowRight), None);
            seen.extend(m.stack_enter());
            m.key(&Key::Named(NamedKey::ArrowDown), None);
        }
        assert!(all.iter().all(|b| seen.contains(b)), "{all:?} {seen:?}");
        // Enter goes on with the game, as long as nothing else was picked.
        m.show(Screen::Pause);
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(m.key(&enter, None), Some(Action::Resume));
        m.key(&Key::Named(NamedKey::ArrowUp), None);
        assert_eq!(m.key(&enter, None), Some(Action::Quit));
    }
}
