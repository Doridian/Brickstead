//! Survival from the player's side (docs/survival.md): mining, what
//! building takes, coming to harm and dying. The server decides all of it
//! (`server/src/survival.rs`); this keeps in step with it so nothing waits
//! for an answer.

use std::collections::VecDeque;

use brickstead_common::colour::COLOURS;
use brickstead_common::fauna::Species;
use brickstead_common::power::Key;
use brickstead_common::protocol::{EditOp, WireBrick};
use brickstead_common::shape::{BrickKind, Colour, ShapeId, ShapeRegistry};
use brickstead_common::survival::bag::{Bag, Cost, cost, parts_for, wanted};
use brickstead_common::survival::gear::Kit;
use brickstead_common::survival::health::{self, Harm};
use brickstead_common::survival::material;
use brickstead_common::water::Fluid;
use brickstead_common::world::{Brick, BrickKey};
use glam::DVec3;
use web_time::Instant;
use winit::event::MouseButton;

use super::App;
use crate::build::REACH;
use crate::input::bindings::Act;
use crate::sound::Sound;
use crate::tools::{Tool, show, struck};
use crate::ui::hearts;
use crate::ui::inventory::display_name;

/// As many as the server lets come down at once again.
const JUST_BUILT: usize = 64;
/// Out of breath, or in lava: half hearts, and seconds from one to the next.
const DROWNS: (u8, f32) = (2, 1.0);
const BURNS: (u8, f32) = (4, 0.5);
/// Breath comes back so many times faster than it goes.
const BREATHES: f32 = 6.0;
/// Seconds the view stays red.
const RED: f32 = 0.5;
/// Seconds till one may get up, so as not to click past it unseen.
const LIE: f32 = 1.0;
/// How far one can hit another player (units), and how wide they are.
const ARM: f64 = 170.0;
const WIDE: f64 = 22.0;
/// Seconds till being short of something is said again.
const SAID: f32 = 3.0;
/// Bags left lying are seen from so far (units).
const BAGS_SEEN: f64 = 20_000.0;

/// A brick being mined.
struct Mining {
    brick: Brick,
    /// Seconds spent on it, and it takes; none if it can't be mined.
    spent: f32,
    takes: Option<f32>,
    strokes: u32,
}

/// What goes on besides what the session knows.
pub(super) struct Survive {
    mining: Option<Mining>,
    /// The press of the button did something else: it doesn't mine till
    /// it's let go.
    done: bool,
    built: VecDeque<BrickKey>,
    breath: f32,
    /// Seconds till lava hurts again.
    burnt: f32,
    red: f32,
    dead_for: f32,
    died_of: Option<Harm>,
    /// Till it's said again that there's too little of something.
    quiet: f32,
    /// They're here for the first time, and haven't been told what to do.
    pub(super) newcomer: bool,
    /// The part last asked to be made.
    asked: Option<ShapeId>,
    /// What was carried when last looked at, if it has been.
    bag: Option<Bag>,
    /// They were flying as survival began: that fall does nothing.
    let_down: bool,
}

impl Default for Survive {
    fn default() -> Self {
        Self {
            mining: None,
            done: false,
            built: VecDeque::new(),
            breath: health::BREATH,
            burnt: 0.0,
            red: 0.0,
            dead_for: 0.0,
            died_of: None,
            quiet: 0.0,
            newcomer: false,
            asked: None,
            bag: None,
            let_down: false,
        }
    }
}

/// What a piece takes, in words, as "8 metal and 8 copper".
fn takes(reg: &ShapeRegistry, kind: BrickKind) -> String {
    let named = |(c, n): (Colour, u32)| format!("{n} {}", display_name(COLOURS[c.0 as usize].name));
    let part = |(c, n): (Colour, u32)| match wanted(c) {
        Some(what) => format!("{n} {what}"),
        _ => named((c, n)),
    };
    let shape = reg.get(kind.shape);
    match shape.map(cost) {
        Some(Cost::Own(n)) => named((kind.colour, n)),
        Some(Cost::Recipe(all)) => {
            let parts = parts_for(shape.map_or("", |s| &s.name));
            let parts = parts
                .iter()
                .map(|(p, n)| format!("{n} {}", display_name(p)));
            let all: Vec<_> = all.into_iter().map(part).chain(parts).collect();
            all.join(" and ")
        }
        _ if shape.is_some_and(|s| Tool::of(&s.name) == Some(Tool::Fish)) => {
            "catching: with a net, a rod or by hand".into()
        }
        _ => "finding: it can't be made".into(),
    }
}

/// What's carried of a piece, for the inventory's last line.
pub(super) fn told(reg: &ShapeRegistry, bag: &Bag, kind: BrickKind) -> String {
    format!(
        "takes {}; enough for {}",
        takes(reg, kind),
        bag.enough_for(reg, kind)
    )
}

impl App {
    /// The gear they have, in survival.
    pub(super) fn kit(&self) -> Kit {
        match self.session.survival() {
            true => Kit::of(self.session.bag()),
            false => Kit::default(),
        }
    }

    /// Whether they lie dead.
    pub(super) fn is_dead(&self) -> bool {
        self.session.survival() && self.session.halves() == 0
    }

    /// Get up again, once they've seen that they died.
    pub(super) fn get_up(&mut self) {
        if self.survive.dead_for > LIE {
            self.survive.dead_for = 0.0;
            self.session.rise();
        }
    }

    /// A frame of it: harm, breath, and what's new in the bag.
    pub(super) fn survive(&mut self, dt: f32) {
        let survival = self.session.survival();
        self.look_on();
        self.fly.grounded = survival;
        self.fly.walking |= survival;
        self.touch.grounded = survival;
        let landed = self.fly.take_landed();
        if let Some(at) = self.session.take_put() {
            self.camera.pos = at;
            self.fly.settle();
        }
        let harms = self.session.take_harms();
        self.survive.quiet -= dt;
        self.take_back();
        self.hear_goals(dt);
        if !survival {
            self.survive.let_down = self.session.terrain().is_some() && !self.fly.walking;
            // (Should it come back, the server knows of nothing just built.)
            self.survive.built.clear();
            return;
        }
        let s = &mut self.survive;
        s.red = (s.red - dt / RED).max(0.0);
        if let Some(&harm) = harms.last() {
            s.red = 1.0;
            s.died_of = Some(harm);
            self.audio.play(Sound::Land, 1.0);
        }
        if self.is_dead() {
            if self.survive.dead_for == 0.0 {
                self.fall_dead();
            }
            self.survive.dead_for += dt;
            // (By gamepad too: it's how they'd jump.)
            let pad = self.pads.on_foot().keys;
            let was = std::mem::replace(&mut self.pad_keys, pad);
            if pad & !was & Key::PAD_A.bit() != 0 && !self.menu.is_open() {
                self.get_up();
            }
            return;
        }
        self.survive.dead_for = 0.0;
        self.welcome();
        self.sort_bag();
        if self.session.riding().is_some() {
            self.survive.breath = health::BREATH;
            return;
        }
        let fall = health::fall(landed);
        let lands = landed > 0.0 || self.fly.is_down();
        if !(lands && std::mem::take(&mut self.survive.let_down)) && fall > 0 {
            self.session.hurt(Harm::Fall, fall);
        }
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let under = crate::water::under(terrain, self.camera.pos) == Some(Fluid::Water);
        let body = self.fly.body(&self.camera);
        let lava = body.and_then(|b| crate::physics::fluid(terrain, b)) == Some(Fluid::Lava);
        let s = &mut self.survive;
        s.breath = if under {
            s.breath - dt
        } else {
            (s.breath.max(0.0) + BREATHES * dt).min(health::BREATH)
        };
        if s.breath < 0.0 {
            s.breath += DROWNS.1;
            self.session.hurt(Harm::Drowning, DROWNS.0);
        }
        s.burnt -= dt;
        if lava && s.burnt <= 0.0 {
            s.burnt = BURNS.1;
            self.session.hurt(Harm::Heat, BURNS.0);
        }
    }

    /// Whoever only looks on flies, with nothing in hand or open.
    fn look_on(&mut self) {
        let looks_on = self.session.looks_on();
        let began = looks_on && !self.fly.only_flies;
        self.fly.only_flies = looks_on;
        self.touch.looks_on = looks_on;
        if !looks_on {
            return;
        }
        self.fly.walking = false;
        if began {
            self.let_go_of_all();
            self.chat.push(
                "only looking on: nobody who plays sees you. /gamemode world to play on where you were"
                    .into(),
            );
        }
    }

    /// Whatever they were at, they aren't any more.
    fn let_go_of_all(&mut self) {
        self.stop_mining();
        self.held = None;
        self.cable_start = None;
        self.turning = None;
        if self.panel.is_some() {
            self.open_panel(None);
        }
        self.set_inventory(false);
        self.open_book(None);
        self.fly.release_all();
        self.fly.settle();
    }

    /// What the server's refused was never built, or is still there.
    fn take_back(&mut self) {
        for op in self.session.take_refused() {
            self.history.forget(op);
            let key = match (op, self.session.terrain()) {
                (EditOp::Place(w), Some(t)) => w.key(t.registry()),
                _ => None,
            };
            if key.is_some() {
                self.survive.built.retain(|k| Some(*k) != key);
            }
        }
    }

    fn fall_dead(&mut self) {
        self.survive.breath = health::BREATH;
        self.let_go_of_all();
    }

    /// A colour there wasn't any of goes to a slot that's no use as it is,
    /// so that what's just been mined is there to build with.
    fn sort_bag(&mut self) {
        let Some(bag) = self.session.bag_told() else {
            return;
        };
        if self.survive.bag.as_ref() == Some(bag) {
            return;
        }
        // (What they come with isn't new: their hotbar's as they left it.)
        if let (Some(t), Some(was)) = (self.session.terrain(), &self.survive.bag) {
            let reg = t.registry();
            for &c in bag.stuff.keys() {
                if !was.stuff.contains_key(&c) {
                    self.builder.offer(c, |shape, colour| {
                        let own = matches!(reg.get(shape).map(cost), Some(Cost::Own(_)));
                        let colour = Colour(colour);
                        own && bag.enough_for(reg, BrickKind { shape, colour }) == 0
                    });
                }
            }
        }
        self.survive.bag = Some(bag.clone());
    }

    /// Tell who's new what to do, once they see something.
    fn welcome(&mut self) {
        if !self.session.is_loaded() || !std::mem::take(&mut self.survive.newcomer) {
            return;
        }
        let lines = match self.touch.on {
            true => [
                "hold Break to mine, and build with Place".to_string(),
                "Bricks shows what you carry, and what you can build with it".into(),
            ],
            false => {
                let keys = self.keys();
                let (mine, build) = (keys.held(Act::Break), keys.held(Act::Place));
                let (bag, chat) = (keys.name(Act::Inventory), keys.name(Act::Chat));
                [
                    format!("hold {mine} to mine, and build with {build}"),
                    format!(
                        "{bag} shows what you carry, and what you can build with it; {chat} is \
                         for chatting"
                    ),
                ]
            }
        };
        for line in lines {
            self.chat.push(line);
        }
    }

    /// Say why `b` can't be built where it's shown, if it can't.
    pub(super) fn say_if_unfit(&mut self, b: &Brick) {
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let word = if self.inside_player(terrain, b) {
            "you're in the way of that: step back".into()
        } else if terrain.can_place(b) {
            return;
        } else if self.touch.on {
            "that doesn't fit there: try elsewhere, or Turn it".into()
        } else {
            let (turn, tip) = (self.keys().name(Act::Turn), self.keys().name(Act::Tip));
            format!("that doesn't fit there: try elsewhere, or turn it with {turn} or {tip}")
        };
        if self.survive.quiet <= 0.0 {
            self.survive.quiet = SAID;
            self.chat.push(word);
        }
    }

    /// Whether there's what it takes for `op`; if not, that's said.
    pub(super) fn can_do(&mut self, op: EditOp) -> bool {
        if !self.session.survival() {
            return true;
        }
        let Some(reg) = self.session.terrain().map(|t| t.registry()) else {
            return false;
        };
        let word = match op {
            EditOp::Place(w) => w.brick(reg).and_then(|b| {
                let short = self.session.bag().enough_for(reg, b.kind) == 0;
                short.then(|| {
                    format!(
                        "you're short of something: that takes {}",
                        takes(reg, b.kind)
                    )
                })
            }),
            EditOp::Remove(w) => {
                (!self.just_built(&w)).then(|| "that can't be undone any more: mine it".to_string())
            }
            _ => None,
        };
        let Some(word) = word else {
            return true;
        };
        if self.survive.quiet <= 0.0 {
            self.survive.quiet = SAID;
            self.chat.push(word);
        }
        false
    }

    /// An edit's been sent: what was built comes down again at once.
    pub(super) fn settle_up(&mut self, op: EditOp) {
        let Some(reg) = (self.session.terrain()).filter(|_| self.session.survival()) else {
            return;
        };
        let reg = reg.registry();
        let built = &mut self.survive.built;
        match op {
            EditOp::Place(w) => {
                let Some(b) = w.brick(reg) else {
                    return;
                };
                let bed = reg.get(b.kind.shape).is_some_and(|s| s.is_bed());
                built.push_back(b.key());
                if built.len() > JUST_BUILT {
                    built.pop_front();
                }
                if bed {
                    let how = match self.touch.on {
                        true => "tap Use".into(),
                        false => format!("press {}", self.keys().name(Act::Use)),
                    };
                    let line = format!("look at the bed and {how}, to get up by it if you die");
                    self.chat.push(line);
                }
            }
            EditOp::Remove(w) => {
                let key = w.key(reg);
                built.retain(|k| Some(*k) != key);
            }
            _ => {}
        }
    }

    /// Whether they built it so lately that it comes down at once.
    pub(super) fn just_built(&self, w: &WireBrick) -> bool {
        let key = self.session.terrain().and_then(|t| w.key(t.registry()));
        key.is_some_and(|k| self.survive.built.contains(&k))
    }

    /// Hit the foe in front, whatever's in hand. True if there's one.
    pub(super) fn hit_foe(&mut self) -> bool {
        if !self.session.rules().foes() || self.animals.is_empty() {
            return false;
        }
        let Some(terrain) = self.session.terrain() else {
            return false;
        };
        let (eye, dir) = self.aim();
        let far = terrain.raycast(eye, dir, ARM).map_or(ARM, |h| h.2);
        let Some(id) = self.animals.foe(eye, dir, far) else {
            return false;
        };
        self.session.hit_foe(id);
        self.fly.gear.strikes();
        self.audio.play(Sound::Swing, 1.0);
        true
    }

    /// Hit whoever's in front. True if anyone is.
    pub(super) fn hit_player(&mut self) -> bool {
        if !self.session.survival() || !self.session.rules().fighting {
            return false;
        }
        let Some(terrain) = self.session.terrain() else {
            return false;
        };
        let (eye, dir) = self.aim();
        let far = terrain.raycast(eye, dir, ARM).map_or(ARM, |h| h.2);
        let hit = (self.session.players()).find(|(_, p)| {
            // Nearest the line of sight, somewhere from their head to feet.
            let along = (p.eye - eye).with_y(0.0).dot(dir.with_y(0.0));
            let level = dir.with_y(0.0).length_squared().max(1e-6);
            let t = (along / level).clamp(0.0, far);
            let at = eye + dir * t;
            let height = at.y - (p.eye.y - p.posture.eye());
            (at - p.eye).with_y(0.0).length() < WIDE
                && (0.0..p.posture.eye() + 15.0).contains(&height)
        });
        let Some((id, _)) = hit else {
            return false;
        };
        self.session.hit(id);
        self.fly.gear.strikes();
        self.audio.play(Sound::Swing, 1.0);
        true
    }

    /// The button's done something other than mining, till it's let go.
    pub(super) fn spent_press(&mut self) {
        self.survive.done = true;
    }

    pub(super) fn stop_mining(&mut self) {
        if self.survive.mining.take().is_some() {
            self.session.mine(None);
        }
        self.fly.gear.mining = None;
    }

    /// The left button's held, or not: mine what's in front.
    pub(super) fn mine_on(&mut self, dt: f32) {
        let held = self.held.is_some_and(|h| h.0 == MouseButton::Left);
        if !held {
            self.survive.done = false;
        }
        let mines = held
            && !self.survive.done
            && self.session.survival()
            && !self.is_dead()
            && self.fly.gear.held().is_none()
            && self.session.riding().is_none()
            && self.aimed_construct().is_none();
        let (eye, dir) = self.aim();
        let aimed = (self.session.terrain())
            .filter(|_| mines)
            .and_then(|t| t.raycast(eye, dir, REACH));
        let Some((brick, _, far)) = aimed else {
            self.stop_mining();
            return;
        };
        let at = eye + dir * far;
        let same = |m: &Mining| m.brick.key() == brick.key();
        if !self.survive.mining.as_ref().is_some_and(same) {
            self.start_mining(brick);
        }
        self.strike(at, dt);
    }

    fn start_mining(&mut self, brick: Brick) {
        let Some(terrain) = self.session.terrain() else {
            return;
        };
        let Some(shape) = terrain.registry().get(brick.kind.shape) else {
            return;
        };
        let takes = self.kit().seconds(shape, &brick);
        self.fly.gear.mining = Some(material::tool(shape, brick.kind.colour));
        self.session.mine(Some(WireBrick::new(&brick)));
        // (The swing goes on from one brick to the next, but not its sound
        // of the last.)
        self.survive.mining = Some(Mining {
            brick,
            spent: 0.0,
            takes,
            strokes: 0,
        });
        if takes.is_none() && self.survive.quiet <= 0.0 {
            self.survive.quiet = SAID;
            self.chat
                .push("that's bedrock: nothing gets through it".into());
        }
    }

    /// Go on with it for `dt`, at `at`.
    fn strike(&mut self, at: DVec3, dt: f32) {
        let Some(m) = &mut self.survive.mining else {
            return;
        };
        m.spent += dt;
        let colour = m.brick.kind.colour;
        let strokes = (m.spent as f64 * show::STROKES) as u32 + 1;
        if strokes != m.strokes {
            m.strokes = strokes;
            let sound = match struck(colour) {
                Some(what) if m.takes.is_some() => Sound::Pick(what),
                _ => Sound::Glance,
            };
            self.audio.play(sound, 0.6);
            self.particles.chip(at, colour.0);
        }
        if m.takes.is_some_and(|t| m.spent >= t) {
            let brick = m.brick;
            self.survive.mining = None;
            self.burst(&brick);
            self.edit(EditOp::Remove(WireBrick::new(&brick)));
        }
    }

    /// Whether the part in hand may be used: it's made first, if there's
    /// what it takes.
    pub(super) fn has_part(&mut self) -> bool {
        if !self.session.survival() {
            return true;
        }
        let Some(reg) = self.session.terrain().map(|t| t.registry()) else {
            return false;
        };
        let shape = self.builder.shape();
        let Some(name) = reg.get(shape).map(|s| s.name.clone()) else {
            return false;
        };
        let bag = self.session.bag();
        if bag.holds(&name) {
            self.survive.asked = None;
            return true;
        }
        if self.survive.asked == Some(shape) {
            return false;
        }
        let kind = BrickKind {
            shape,
            colour: Colour(self.builder.colour()),
        };
        let (needs, called) = (takes(reg, kind), display_name(&name));
        let word = if bag.enough_for(reg, kind) > 0 {
            self.session.make(shape);
            format!("made: {called}, of {needs}")
        } else if Tool::of(&name) == Some(Tool::Fish) {
            format!("you've no {called}: catch one with a net, a rod or by hand")
        } else {
            format!("{called}: making it takes {needs}")
        };
        self.survive.asked = Some(shape);
        self.chat.push(word);
        false
    }

    /// Something else is in hand: a part they were short of may be asked
    /// for again.
    pub(super) fn no_part(&mut self) {
        self.survive.asked = None;
    }

    /// Where bags lie about that can be seen.
    pub(super) fn bags_lying(&self) -> impl Iterator<Item = DVec3> + '_ {
        let near = |at: &DVec3| at.distance(self.camera.pos) < BAGS_SEEN;
        let all = self.session.dropped().iter().copied().filter(near);
        all.filter(|_| self.session.survival())
    }

    /// What survival adds to the screen: nothing in a creative world.
    pub(super) fn survival_ui(&self, size: glam::Vec2) -> Vec<crate::ui::UiRect> {
        let Some(terrain) = self.session.terrain().filter(|_| self.session.survival()) else {
            return Vec::new();
        };
        let (reg, bag, s) = (terrain.registry(), self.session.bag(), &self.survive);
        let count = |(shape, colour): crate::build::Slot| {
            let colour = Colour(colour);
            let ready = reg.get(shape).is_some_and(|s| bag.holds(&s.name));
            let once = Self::is_held(reg, shape);
            (!(ready && once)).then(|| bag.enough_for(reg, BrickKind { shape, colour }))
        };
        let mut counts: Vec<_> = self.builder.showing().into_iter().map(count).collect();
        // (The empty hand's.)
        counts.push(None);
        let shown = hearts::Shown {
            halves: self.session.halves(),
            breath: (s.breath < health::BREATH).then_some(s.breath / health::BREATH),
            mined: (s.mining.as_ref()).and_then(|m| Some(m.spent / m.takes?)),
            counts,
            danger: self.wilds.here.unwrap_or(0),
            red: s.red,
            up: match self.touch.on {
                true => "Tap to get up".into(),
                false => format!("Click or press {} to get up", self.keys().name(Act::Up)),
            },
            dropped: self.session.rules().death == brickstead_common::rules::Death::Drop,
            dead: self.is_dead().then(|| s.died_of.map_or("", how)),
        };
        hearts::draw(&shown, size)
    }

    /// Whether a piece is for holding rather than building with.
    fn is_held(reg: &ShapeRegistry, shape: ShapeId) -> bool {
        reg.get(shape).is_some_and(|s| {
            crate::tools::Tool::of(&s.name).is_some() || s.name.ends_with("_spool")
        })
    }

    /// What's heard and seen of things hitting others hard.
    pub(super) fn crashes(&mut self) {
        for c in self.session.take_crashes() {
            let at = DVec3::from_array(c.at);
            let loud = (c.lost / 4.0).sqrt().clamp(0.1, 1.2) as f64;
            // (Quieter is as if further off.)
            let sound = match c.bits {
                Some(_) => Sound::Break { size: 1.0 },
                None => Sound::Place { size: 1.0 },
            };
            let ear = self.camera.pos;
            let heard = ear + (at - ear) / loud;
            self.audio.play_at(sound, heard);
            if let Some(colour) = c.bits {
                let round = DVec3::splat(20.0);
                self.particles.burst(at - round, at + round, colour);
            }
        }
    }

    /// Bits of a brick coming off.
    pub(super) fn burst(&mut self, brick: &Brick) {
        let shape = (self.session.terrain()).and_then(|t| t.registry().get(brick.kind.shape));
        if let Some(shape) = shape {
            let b = shape.placed_bounds(brick.orient).to_world(brick.pos);
            let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
            self.particles.burst(min, max, brick.kind.colour.0);
        }
    }

    /// Seconds since the game started, for what turns by itself.
    pub(super) fn going(&self) -> f64 {
        (Instant::now() - self.started).as_secs_f64()
    }
}

/// What the dead are told.
fn how(harm: Harm) -> &'static str {
    match harm {
        Harm::Fall => "You fell too far",
        Harm::Drowning => "You ran out of air",
        Harm::Heat => "You got too hot",
        Harm::Crash => "You crashed",
        Harm::Animal => "You got too close to the wildlife",
        Harm::Storm => "The storm took you",
        Harm::Eruption => "A volcano got you",
        Harm::Player => "You lost a fight",
        Harm::Foe(Species::RustHound) => "The rust hounds got you",
        Harm::Foe(Species::Cinder) => "You were burnt to a cinder",
        Harm::Foe(Species::Wrecker) => "The wrecker flattened you",
        Harm::Foe(Species::Witch) => "You were spirited away",
        Harm::Foe(Species::Bramble) => "You were rolled over by a bush",
        Harm::Foe(Species::Scarecrow) => "You looked away",
        Harm::Foe(Species::Snowman) => "You lost a snowball fight",
        Harm::Foe(Species::Colossus) => "A hill got up and stepped on you",
        Harm::Foe(Species::Grin) => "It was smiling at you",
        Harm::Foe(Species::Wireman) => "It heard you",
        Harm::Foe(Species::Snatchbox) => "You were packed up",
        Harm::Foe(Species::BathDuck) => "You shared a bath with a duck",
        Harm::Foe(Species::Papercut) => "You died of a paper cut",
        Harm::Foe(_) => "Something got you",
    }
}

#[cfg(test)]
mod crossed;
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_piece_takes_is_said_in_words() {
        let reg = ShapeRegistry::builtin();
        let kind = |name| BrickKind {
            shape: reg.by_name(name).unwrap(),
            colour: brickstead_common::colour::ROCK,
        };
        assert_eq!(takes(&reg, kind("brick_2x4")), "24 rock");
        assert_eq!(takes(&reg, kind("motor")), "8 metal and 8 copper");
        assert!(takes(&reg, kind("coin")).contains("can't be made"));
    }
}
