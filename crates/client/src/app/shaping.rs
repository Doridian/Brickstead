//! Rows, walls and rooms pulled out of one piece, and brushes for colour and
//! kind (docs/building.md §3): the button held and let go, what's shown till
//! then, and the job that comes of it. What it makes is `shaping.rs`'s.

use glam::{DVec3, I64Vec3, Vec2};
use superbrick_common::colour::{self, COLOURS};
use superbrick_common::craft::around;
use superbrick_common::lattice::WorldBox;
use superbrick_common::plan::Bill;
use superbrick_common::protocol::WireBrick;
use superbrick_common::protocol::works::Task;
use superbrick_common::section::BrickFlags;
use superbrick_common::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use superbrick_common::survival::trowel;
use superbrick_common::world::{Brick, World};
use winit::keyboard::KeyCode;

use super::App;
use crate::build::REACH;
use crate::input::bindings::Act;
use crate::physics::Aabb;
use crate::plans::later::Later;
use crate::plans::model::Model;
use crate::plans::{shapes, trowel_for};
use crate::shaping::{self, Aim, Fit, Mirror, Way};
use crate::sound::Sound;
use crate::ui::UiRect;
use crate::ui::bar::{BAD, Bar, PLAIN};
use crate::ui::inventory::display_name;
use crate::ui::library::{count, pieces_of};
use crate::ui::ways::{self, Choice, Picker};

/// The most pieces of one pull or brush, and how far off they may be in
/// creative (units).
const MOST: usize = 4096;
const FAR: f64 = 3000.0;
/// The most layers more either way.
const LAYERS: i64 = 64;
/// How wide and high the frame is that shows where the mirror stands.
const MIRROR: (i64, i64) = (1200, 480);
/// So far (as a cosine) one has to look away from where the button went down
/// for it to be pulling: a click with a shaky hand is a click.
const STILL: f64 = 0.9998;

/// The button's down.
struct Pull {
    /// The piece it began with; none with a brush.
    first: Option<Brick>,
    /// Which way they looked then.
    from: DVec3,
    more: i64,
    /// What it makes besides, or has gone over: how it's to be, and for a
    /// brush how it is.
    made: Vec<Brick>,
    were: Vec<Brick>,
    /// More than may be.
    cut: bool,
    look: Look,
}

/// What's shown of it, worked out by another thread whenever it's changed.
#[derive(Default)]
struct Look {
    /// What it's of, that's shown or on its way.
    of: Vec<Brick>,
    coming: Option<Later<Seen>>,
    /// Of what's shown: which fit, and what those take.
    fits: Vec<Fit>,
    bill: Bill,
}

struct Seen {
    fits: Vec<Fit>,
    bill: Bill,
    corner: DVec3,
    all: Model,
    bad: Model,
}

#[derive(Default)]
pub(super) struct Shaping {
    pub way: Way,
    pub mirror: Option<Mirror>,
    /// Where it was set up.
    stands: I64Vec3,
    pub picker: Picker,
    /// The piece last put there, till it's asked for.
    pub put: Option<WireBrick>,
    pull: Option<Pull>,
    /// The mirror's image of the piece that would go down next, as shown.
    image: Option<Brick>,
    /// What that's the image of, and in which mirror.
    imaged: Option<(Mirror, Brick)>,
}

impl Shaping {
    /// Forget what's of the world being left.
    pub fn leave(&mut self) {
        (self.mirror, self.put, self.pull) = (None, None, None);
        self.picker = Picker::default();
        (self.image, self.imaged) = (None, None);
    }

    pub fn is_pulling(&self) -> bool {
        self.pull.is_some()
    }

    /// Whether it's all shown as it is.
    pub fn is_busy(&self) -> bool {
        (self.pull.as_ref()).is_some_and(|p| p.look.coming.is_some() || p.look.of != p.made)
    }

    /// The box to show the mirror by, if there's one.
    pub fn frame(&self) -> Option<WorldBox> {
        let m = self.mirror?;
        let half = I64Vec3::new(MIRROR.0, MIRROR.1, MIRROR.0) / 2;
        let (mut min, mut max) = (self.stands - half, self.stands + half);
        (min[m.axis], max[m.axis]) = (m.twice.div_euclid(2), m.twice.div_euclid(2) + 1);
        Some(WorldBox { min, max })
    }

    /// More layers, or fewer. False if nothing's pulled.
    pub fn layers(&mut self, by: i64) -> bool {
        let Some(p) = self.pull.as_mut().filter(|p| p.first.is_some()) else {
            return false;
        };
        p.more = (p.more + by).clamp(-LAYERS, LAYERS);
        true
    }
}

/// How `bricks` look in the world with `first`, and which of them fit there
/// and not in `body`; with a brush they all do.
fn see(world: &World, first: Option<&Brick>, bricks: &[Brick], body: Option<Aabb>) -> Seen {
    let reg = shapes();
    let mut fits = match first {
        Some(_) => shaping::fitting(reg, world, first, bricks),
        None => vec![Fit::Yes; bricks.len()],
    };
    if let Some(body) = body.filter(|_| first.is_some()) {
        for (fits, b) in fits.iter_mut().zip(bricks) {
            if in_body(reg, &body, b) {
                *fits = Fit::Blocked;
            }
        }
    }
    let round = around(reg, bricks);
    let corner = round.map_or(I64Vec3::ZERO, |b| b.min);
    let size = round.map_or(I64Vec3::ZERO, |b| b.max - b.min);
    let part = |which: &dyn Fn(Fit) -> bool| -> Vec<Brick> {
        (bricks.iter().zip(&fits))
            .filter(|(_, f)| which(**f))
            .map(|(b, _)| Brick {
                pos: b.pos - corner,
                ..*b
            })
            .collect()
    };
    let good: Vec<WireBrick> = (part(&|f| f == Fit::Yes).iter())
        .map(WireBrick::new)
        .collect();
    let mut bad = Model::in_colour(reg, &part(&|f| f == Fit::Blocked), colour::RED);
    let hangs = Model::in_colour(reg, &part(&|f| f == Fit::Hangs), colour::ORANGE);
    bad.parts.extend(hangs.parts);
    Seen {
        bill: Bill::of(reg, &good),
        all: Model::of(reg, &part(&|_| true), &[], size),
        bad,
        corner: corner.as_dvec3(),
        fits,
    }
}

fn in_body(reg: &ShapeRegistry, body: &Aabb, b: &Brick) -> bool {
    reg.get(b.kind.shape).is_some_and(|s| {
        !s.is_soft() && (s.placed_boxes(b.orient)).any(|part| body.intersects(part.to_world(b.pos)))
    })
}

impl App {
    /// How many pieces they may have in one go, and how far off.
    fn shaping_limits(&self) -> (usize, f64) {
        if !self.session.survival() {
            return (MOST, FAR);
        }
        let t = trowel::best(self.session.bag());
        (t.most.min(MOST), t.reach.min(FAR))
    }

    /// The button that places went down. False if it's to build one by one.
    pub(super) fn begin_pull(&mut self) -> bool {
        let way = self.shaping.way;
        if way == Way::One || self.spool().is_some() {
            return false;
        }
        let from = self.aim().1;
        let mut pull = Pull {
            first: None,
            from,
            more: 0,
            made: Vec::new(),
            were: Vec::new(),
            cut: false,
            look: Look::default(),
        };
        if way.brushes() {
            if self.is_dead() || self.session.looks_on() || self.builder.empty() {
                return true;
            }
            self.shaping.pull = Some(pull);
            self.brush(true);
            return true;
        }
        self.shaping.put = None;
        self.click(winit::event::MouseButton::Right);
        let put = self.shaping.put.take();
        if let Some(b) = put.and_then(|w| w.brick(shapes())) {
            pull.first = Some(b);
            self.shaping.pull = Some(pull);
        }
        true
    }

    /// Go over the piece in front, and what's joined to it if the brush does
    /// that. `pressed`: it's the first, and they're told why not.
    fn brush(&mut self, pressed: bool) {
        let way = self.shaping.way;
        let (most, _) = self.shaping_limits();
        let (eye, dir) = self.aim();
        let loose = self.aimed_construct().is_some();
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let (reg, world) = (terrain.registry(), terrain.world());
        let kind = BrickKind {
            shape: self.builder.shape(),
            colour: Colour(self.builder.colour()),
        };
        let orient = self.builder.orient();
        let as_new = |b: &Brick| -> Option<Brick> {
            if b.flags.contains(BrickFlags::NATURAL) {
                // (What's built stands on it.)
                None
            } else if way.swaps() {
                shaping::instead(reg, b, kind, orient).filter(|n| n.kind != b.kind)
            } else {
                let mut new = *b;
                new.kind.colour = kind.colour;
                Some(new).filter(|n| n.kind != b.kind)
            }
        };
        let Some(p) = &mut self.shaping.pull else {
            return;
        };
        if way.floods() && !pressed {
            return;
        }
        let aimed = terrain.raycast(eye, dir, REACH).filter(|_| !loose);
        let mut word = None;
        if let Some((b, ..)) = aimed
            && !p.were.iter().any(|w| w.key() == b.key())
        {
            let (all, whole) = match way.floods() {
                true => shaping::alike(reg, world, b, way.swaps(), most),
                false => (vec![b], true),
            };
            p.cut |= !whole;
            if b.flags.contains(BrickFlags::NATURAL) {
                word = Some("the land stays as it is: brushes are for what's built");
            } else if as_new(&b).is_none() && way.swaps() && b.kind != kind {
                word = Some("that's another size than the piece in your hand");
            }
            for b in all {
                if p.were.len() >= most {
                    p.cut = true;
                    break;
                }
                if let Some(new) = as_new(&b) {
                    p.were.push(b);
                    p.made.push(new);
                }
            }
        }
        if let Some(word) = word.filter(|_| pressed) {
            self.chat.push(word.into());
        }
    }

    /// Whatever's pulled follows where they look; each frame.
    pub(super) fn update_pull(&mut self) {
        let playing = self.pointer_locked() || self.dev.picture.is_some();
        let lost = !playing
            || self.busy()
            || self.is_dead()
            || self.plans.placing.is_some()
            || self.plans.marking.is_some();
        if self.shaping.pull.is_none() {
            return;
        }
        if lost || self.session.terrain().is_none() {
            self.leave_pull();
            return;
        }
        if self.shaping.way.brushes() {
            self.brush(false);
        } else {
            self.stretch();
        }
        self.show_pull();
    }

    /// Work out what's pulled.
    fn stretch(&mut self) {
        let (most, far) = self.shaping_limits();
        let (eye, dir) = self.aim();
        let (way, mirror) = (self.shaping.way, self.shaping.mirror);
        let Some(p) = &mut self.shaping.pull else {
            return;
        };
        let Some(first) = p.first else {
            return;
        };
        let reg = shapes();
        // (With a mirror there's as much again, and the first one's image.)
        let room = match mirror {
            Some(_) => most.saturating_sub(1) / 2,
            None => most,
        };
        let aim = Aim { eye, dir, far };
        let mut pulled = shaping::Pulled::default();
        if dir.dot(p.from) < STILL || !p.made.is_empty() {
            pulled = shaping::pull(reg, way, &first, &aim, p.more, room);
        }
        if let Some(m) = mirror {
            pulled.bricks.push(first);
            m.both(reg, &mut pulled.bricks);
            pulled.bricks.retain(|b| b.key() != first.key());
        }
        (p.made, p.cut) = (pulled.bricks, pulled.cut);
    }

    /// Have what's pulled be shown.
    fn show_pull(&mut self) {
        let body = self.fly.body(&self.camera);
        let world = self.session.terrain().map(|t| t.world());
        let (Some(p), Some(world)) = (&mut self.shaping.pull, world) else {
            return;
        };
        let (look, r) = (&mut p.look, &mut self.renderer);
        if let Some(later) = &look.coming {
            if let Some(seen) = later.take() {
                if let Some(r) = r {
                    r.set_plan_ghost(Some(&seen.all));
                    r.set_blocked(
                        seen.fits
                            .iter()
                            .any(|f| *f != Fit::Yes)
                            .then_some(&seen.bad),
                    );
                    r.move_plan_ghost(seen.corner);
                }
                (look.fits, look.bill, look.coming) = (seen.fits, seen.bill, None);
            } else if later.is_over() {
                look.coming = None;
            }
        }
        if look.coming.is_some() || look.of == p.made {
            return;
        }
        look.of.clone_from(&p.made);
        if look.of.is_empty() {
            look.fits.clear();
            if let Some(r) = r {
                r.set_plan_ghost(None);
            }
            return;
        }
        let (world, first, of) = (world.clone(), p.first, look.of.clone());
        let look_at = move || see(&world, first.as_ref(), &of, body);
        look.coming = Some(Later::of("pull", look_at));
    }

    /// Nothing's pulled any more, and nothing comes of it.
    pub(super) fn leave_pull(&mut self) -> bool {
        let had = self.shaping.pull.take().is_some();
        if had {
            if let Some(r) = &mut self.renderer {
                r.set_plan_ghost(None);
            }
            self.show_jobs_again();
        }
        had
    }

    /// The button's let go: what's shown is to be built.
    pub(super) fn end_pull(&mut self) {
        // (Where they look now, not a frame ago.)
        if self
            .shaping
            .pull
            .as_ref()
            .is_some_and(|p| p.first.is_some())
        {
            self.stretch();
        }
        let Some(p) = self.shaping.pull.take() else {
            return;
        };
        if let Some(r) = &mut self.renderer {
            r.set_plan_ghost(None);
        }
        self.show_jobs_again();
        let known =
            p.look.coming.is_none() && p.look.of == p.made && p.look.fits.len() == p.made.len();
        let wire: Vec<WireBrick> = (p.made.iter().enumerate())
            .filter(|(k, _)| !known || p.look.fits[*k] == Fit::Yes)
            .map(|(_, b)| WireBrick::new(b))
            .collect();
        let task = match (p.first, self.shaping.way.swaps()) {
            (Some(_), _) => Task::Lay,
            (None, true) => Task::Swap,
            (None, false) => Task::Paint,
        };
        self.build_shape(p.first.map(|b| WireBrick::new(&b)), task, &wire);
    }

    /// Have `bricks` be built, with `first` there already.
    fn build_shape(&mut self, first: Option<WireBrick>, task: Task, bricks: &[WireBrick]) {
        if bricks.is_empty() {
            return;
        }
        let Some(job) = self.session.work_with(first, task, bricks, &[]) else {
            return;
        };
        self.history.go_on(first, job);
        let size = (bricks.len() as f32).log2() / 10.0;
        self.audio.play(
            Sound::Place {
                size: size.clamp(0.2, 1.0),
            },
            0.8,
        );
    }

    /// A piece was put there by itself: with a mirror there's another.
    pub(super) fn mirror_one(&mut self) {
        let Some(w) = self.shaping.put.take() else {
            return;
        };
        let other =
            (self.shaping.mirror.zip(w.brick(shapes()))).and_then(|(m, b)| m.image(shapes(), &b));
        if let Some(other) = other {
            self.build_shape(Some(w), Task::Lay, &[WireBrick::new(&other)]);
        }
    }

    /// Set up a mirror where they look, or take it away.
    pub(super) fn set_mirror(&mut self) {
        if self.shaping.mirror.take().is_some() {
            self.chat.push("the mirror's gone".into());
        } else {
            let (eye, dir) = self.aim();
            let hit = (self.session.terrain()).and_then(|t| t.raycast_firm(eye, dir, REACH));
            let Some((_, _, far)) = hit else {
                self.chat
                    .push("look at where the mirror's to stand, and try again".into());
                return;
            };
            let along = self.camera.forward().as_dvec3();
            let at = eye + dir * far;
            self.shaping.mirror = Some(Mirror::at(at, along));
            self.shaping.stands = at.as_i64vec3();
            let key = self.keys().name(Act::Mirror);
            self.chat.push(match self.touch.on {
                true => "what you build on one side of the mirror is built on the other".into(),
                false => format!(
                    "what you build on one side of the mirror is built on the other: {key} \
                     takes it away"
                ),
            });
        }
        self.show_frame(None);
        self.tick();
    }

    /// Open the choice of ways to build, or shut it.
    pub(super) fn set_picker(&mut self, open: bool) {
        if open && (self.session.looks_on() || self.is_dead()) {
            return;
        }
        self.leave_pull();
        self.shaping.picker.set_open(open);
        self.held = None;
        self.fly.release_all();
        self.set_grab(!open);
        self.tick();
    }

    /// Take what's pointed at in the picker.
    pub(super) fn picker_click(&mut self) {
        let Some(size) = self.renderer.as_ref().map(|r| r.size()) else {
            return;
        };
        match self.shaping.picker.hover(size) {
            Some(Choice::Way(way)) => self.pick_way(way),
            Some(Choice::Mirror) => {
                self.set_picker(false);
                self.set_mirror();
            }
            None => self.set_picker(false),
        }
    }

    pub(super) fn pick_way(&mut self, way: Way) {
        self.shaping.way = way;
        self.set_picker(false);
    }

    /// A key pressed while the choice is open.
    pub(super) fn picker_key(&mut self, code: KeyCode, act: Option<Act>) {
        match act {
            Some(Act::Mirror) => {
                self.set_picker(false);
                self.set_mirror();
            }
            Some(Act::Ways) => self.set_picker(false),
            _ if code == KeyCode::Escape => self.set_picker(false),
            _ => {
                const DIGITS: [KeyCode; 10] = [
                    KeyCode::Digit1,
                    KeyCode::Digit2,
                    KeyCode::Digit3,
                    KeyCode::Digit4,
                    KeyCode::Digit5,
                    KeyCode::Digit6,
                    KeyCode::Digit7,
                    KeyCode::Digit8,
                    KeyCode::Digit9,
                    KeyCode::Digit0,
                ];
                if let Some(k) = DIGITS.iter().position(|d| *d == code) {
                    self.pick_way(Way::ALL[k]);
                }
            }
        }
    }

    /// The keys for all this. False if `act` isn't one of them, or not now.
    pub(super) fn shaping_act(&mut self, act: Act) -> bool {
        let pulls = self.shaping.is_pulling();
        match act {
            Act::Ways => self.set_picker(true),
            Act::Mirror => self.set_mirror(),
            Act::Break if pulls => {
                self.leave_pull();
            }
            Act::NudgeUp => return self.shaping.layers(1),
            Act::NudgeDown => return self.shaping.layers(-1),
            // (The rest waits till it's let go.)
            Act::Undo | Act::Redo | Act::Turn | Act::Tip if pulls => {}
            _ => return false,
        }
        true
    }

    /// What there is to say of what's pulled, and what it takes.
    pub(super) fn pulling_bar(&self) -> Option<Bar> {
        let p = self.shaping.pull.as_ref()?;
        if p.look.fits.is_empty() {
            return None;
        }
        let with = |fit: Fit| p.look.fits.iter().filter(|f| **f == fit).count();
        let n = with(Fit::Yes) + p.first.is_some() as usize;
        let survival = self.session.survival();
        let mut lines = Vec::new();
        for (fit, what) in [
            (Fit::Blocked, "no room"),
            (Fit::Hangs, "nothing to hold on to"),
        ] {
            let n = with(fit);
            if n > 0 {
                let have = if n == 1 { "has" } else { "have" };
                lines.push((format!("{} {have} {what}", pieces_of(n)), BAD));
            }
        }
        if survival {
            lines.extend(self.bill(&p.look.bill, !self.shaping.way.brushes()));
        }
        if p.cut {
            let better = Some(self.shaping_limits().0 + 1).filter(|n| survival && *n < MOST);
            let why = match better.and_then(|n| trowel_for(self.session.bag(), n)) {
                Some(trowel) => format!("That's the most at once without a {trowel}"),
                None => "That's the most at once".into(),
            };
            lines.push((why, BAD));
        }
        let mut ways = Vec::new();
        if p.first.is_some() {
            if self.touch.on {
                ways.push(self.way(&[Act::NudgeUp], "More layers"));
                ways.push(self.way(&[Act::NudgeDown], "Fewer"));
            } else {
                let mut layers = self.way(&[Act::NudgeUp, Act::NudgeDown], "Layers");
                layers.keys = "Wheel".into();
                ways.push(layers);
            }
        }
        ways.push(self.way(&[Act::Break], "Leave it"));
        Some(Bar {
            title: format!("{}: {}", self.shaping.way.name(), pieces_of(n)),
            lines,
            along: None,
            ways,
        })
    }

    /// What `bill` takes against what's in the bag. (What only changes gives
    /// back what it was, so there it's just what's needed.)
    fn bill(&self, bill: &Bill, of_bag: bool) -> Vec<(String, [f32; 3])> {
        let bag = self.session.bag();
        let line = |n: u32, has: u32, name: &str| {
            let rgb = if has < n { BAD } else { PLAIN };
            let (n, has) = (count(n as usize), count(has as usize));
            let name = display_name(name);
            match of_bag {
                true => (format!("{n} {name} of {has}"), rgb),
                false => (format!("{n} {name}, {has} in your bag"), PLAIN),
            }
        };
        let stuff = bill.stuff.iter().map(|(&c, &n)| {
            let name = COLOURS.get(c as usize).map_or("", |c| c.name);
            line(n, bag.has(Colour(c)), name)
        });
        let found = bill.found.iter().map(|(&shape, &n)| {
            let name = shapes().get(ShapeId(shape)).map_or("", |s| &s.name);
            line(n, bag.parts.get(name).copied().unwrap_or(0), name)
        });
        stuff.chain(found).collect()
    }

    pub(super) fn picker_ui(&self, size: Vec2) -> Vec<UiRect> {
        let s = &self.shaping;
        let keys = [Act::Ways, Act::Mirror].map(|a| match self.touch.on {
            true => String::new(),
            false => self.keys().name(a),
        });
        s.picker
            .draw(size, (s.way, s.mirror.is_some()), (&keys[0], &keys[1]))
    }

    /// How it's built, by the hotbar. (By touch its button says so.)
    pub(super) fn ways_chip(&self, size: Vec2) -> Vec<UiRect> {
        let reg = self.session.terrain().map(|t| t.registry());
        let builds = !self.is_dead()
            && !self.session.looks_on()
            && !self.builder.empty()
            && self.spool().is_none()
            && reg.is_some_and(|r| self.builder.tool(r).is_none());
        if !builds || self.touch.on {
            return Vec::new();
        }
        let (ways, mirror) = (self.keys().name(Act::Ways), self.keys().name(Act::Mirror));
        let slots = self.builder.showing().len() + 1;
        let mirror = self.shaping.mirror.map(|_| mirror.as_str());
        ways::chip(size, slots, (&ways, self.shaping.way), mirror)
    }

    /// Show the mirror's image of `of`, the piece that would go down next.
    pub(super) fn show_image(&mut self, of: Option<Brick>) {
        // (Someone else's ghost isn't in its way.)
        let other = self.plans.placing.is_some() || self.has_job_ghost();
        if self.shaping.is_pulling() || other {
            (self.shaping.image, self.shaping.imaged) = (None, None);
            return;
        }
        let of = self.shaping.mirror.zip(of);
        if of == self.shaping.imaged {
            return;
        }
        self.shaping.imaged = of;
        let image = of.and_then(|(m, b)| m.image(shapes(), &b));
        if image == self.shaping.image {
            return;
        }
        self.shaping.image = image;
        let Some(r) = &mut self.renderer else {
            return;
        };
        let round = image.and_then(|b| Some((around(shapes(), &[b])?, b)));
        let Some((round, b)) = round else {
            r.set_plan_ghost(None);
            return;
        };
        let at = Brick {
            pos: b.pos - round.min,
            ..b
        };
        let model = Model::of(shapes(), &[at], &[], round.max - round.min);
        r.set_plan_ghost(Some(&model));
        r.move_plan_ghost(round.min.as_dvec3());
    }
}
