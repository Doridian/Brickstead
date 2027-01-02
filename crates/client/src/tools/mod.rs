//! Tools: things held to get about with. Each is a piece of its own in the
//! registry, like the cable spools, so it sits in the hotbar and the
//! inventory with the bricks and is kept with them; it's never built.
//!
//! [`Gear`] is the tool in hand and whatever it's doing. While it has hold
//! of something it moves the player instead of their legs
//! ([`Gear::carry`]), through the same sweeps against bricks that walking
//! uses, so nothing it does can take them through a wall.

pub(crate) mod blaster;
mod compass;
mod fishing;
mod glider;
mod hook;
pub mod kit;
pub mod light;
mod picks;
pub(crate) mod rifle;
pub mod show;

use brickstead_common::colour::{self, Finish};
use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::lattice::WorldBox;
use brickstead_common::protocol::{HandLight, Holding, RifleSkin};
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::Colour;
use brickstead_common::survival::{material, trowel};
use brickstead_common::world::Brick;
use glam::DVec3;

use crate::input::bindings::{Act, Bindings};
use crate::physics::{self, Aabb};
use crate::sound::Sound;
use crate::terrain::Terrain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// To climb with, each of them more than the one before: what nature
    /// has, bricks too, and anything at all.
    Picks,
    Claws,
    Gloves,
    Hook,
    Glider,
    /// Which way they face, and how high up they are.
    Compass,
    Rifle(RifleSkin),
    /// Right click switches it on and off ([`light`]).
    Flashlight,
    /// What much is built at once with (`survival/trowel.rs`): it does that
    /// from the bag, too.
    Trowel,
    SteelTrowel,
    GoldenTrowel,
    /// To catch fish with (`app/angling.rs`).
    Net,
    Rod,
    /// One that's been caught: any of them, by what piece it is.
    Fish,
    /// The packs' thing of that number.
    Given(u8),
}

impl Tool {
    pub const ALL: [Self; 15] = [
        Self::Picks,
        Self::Claws,
        Self::Gloves,
        Self::Hook,
        Self::Glider,
        Self::Compass,
        Self::Rifle(RifleSkin::Superbrick),
        Self::Rifle(RifleSkin::BrickedUp),
        Self::Flashlight,
        Self::Trowel,
        Self::SteelTrowel,
        Self::GoldenTrowel,
        Self::Net,
        Self::Rod,
        Self::Fish,
    ];

    /// Its piece (one of them, of fish).
    pub fn name(self) -> &'static str {
        match self {
            Tool::Picks => "ice_picks",
            Tool::Claws => "climbing_claws",
            Tool::Gloves => "gecko_gloves",
            Tool::Hook => "grappling_hook",
            Tool::Glider => "glider",
            Tool::Compass => "compass",
            Tool::Rifle(skin) => skin.name(),
            Tool::Flashlight => "flashlight",
            Tool::Trowel => "trowel",
            Tool::SteelTrowel => "steel_trowel",
            Tool::GoldenTrowel => "golden_trowel",
            Tool::Net => "fishing_net",
            Tool::Rod => "fishing_rod",
            Tool::Fish => "fish_herring",
            // (Those have names of their own.)
            Tool::Given(_) => "",
        }
    }

    /// The tool that piece `name` is, if it's one.
    pub fn of(name: &str) -> Option<Self> {
        if Kind::of_piece(name).is_some() {
            return Some(Self::Fish);
        }
        Self::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The tool that `shape` is, if it's one.
    pub fn in_shape(shape: &brickstead_common::shape::BrickShape) -> Option<Self> {
        match &shape.given {
            Some(g) => Some(Self::Given(g.thing)),
            None => Self::of(&shape.name),
        }
    }

    /// What to do with it, for who hasn't held one before.
    pub fn hint(self, keys: &Bindings, touch: bool) -> String {
        let (grip, ways) = (keys.grip(), keys.ways());
        let (first, second, uses) = match touch {
            true => ("Place".into(), "Break".into(), "Use".into()),
            false => (
                keys.click(Act::Place),
                keys.click(Act::Break),
                keys.name(Act::Use),
            ),
        };
        let up = keys.name(Act::Up);
        match self {
            Tool::Rifle(_) => format!(
                "rifle: {second} fires, hold {first} to aim, scroll for 2x or 4x. {} reloads, {} turns the selector: semi, automatic, safe",
                keys.name(Act::Turn),
                keys.name(Act::Tip)
            ),
            Tool::Picks => format!(
                "ice picks: face a wall and hold {grip} to dig in. {ways} climb, {up} jumps \
                 off, letting go falls. For ice, snow, rock, soil and wood: buildings take \
                 climbing claws"
            ),
            Tool::Claws => format!(
                "climbing claws: hold {grip} at a wall to hang on, {ways} climb, {up} jumps \
                 off. They hold in bricks too, but slip on glass and metal"
            ),
            Tool::Gloves => format!(
                "gecko gloves: hold {grip} at a wall to hang on, {ways} climb, {up} jumps \
                 off. They stick to anything, if a little slower"
            ),
            Tool::Hook => format!(
                "grappling hook: {first} throws it. Once it's caught, hold {first} to be \
                 pulled in, {second} to let out rope, {ways} to swing; {up} lets go"
            ),
            Tool::Glider => format!(
                "glider: {first} in the air spreads it (jump off something high). It turns \
                 after where you look, in a bank that costs speed; look down to go faster, \
                 up to climb and slow; {first} or {up} folds it"
            ),
            Tool::Compass => "compass: the letter at the red mark on top is the way you face \
                 (N, E, S or W). The number is how high you are over the sea, in metres"
                .into(),
            Tool::Flashlight => format!(
                "flashlight: {first} switches it on and off, and so does {} whatever you \
                 hold. It stays on while you build and mine",
                keys.name(Act::Flashlight)
            ),
            Tool::Net => format!(
                "fishing net: swim up to a fish and {first} to catch it. Feed them first ({uses} \
                 with an empty hand) and they come to you"
            ),
            Tool::Rod => format!(
                "fishing rod: {first} at water casts the line. When the float goes under, \
                 {first} again, quickly"
            ),
            Tool::Fish => format!(
                "{first} at water lets it go, and it lives there: in the sea, a pond or a \
                 tank. {second} eats it, if it's one to eat and you're hurt"
            ),
            Tool::Given(_) => format!("{second} fires, hold {first} to aim"),
            Tool::Trowel | Tool::SteelTrowel | Tool::GoldenTrowel => {
                let t = trowel::TROWELS.iter().find(|t| t.name == Some(self.name()));
                format!(
                    "a trowel in your bag is enough: with a piece in hand, hold {first} and \
                     pull to build a row. {} picks walls, stairs and more. This one does {} \
                     pieces at once, {:.0} metres off",
                    keys.name(Act::Ways),
                    t.map_or(0, |t| t.most),
                    t.map_or(0.0, |t| t.reach / 100.0)
                )
            }
        }
    }

    /// Whether it's a trowel.
    pub fn lays(self) -> bool {
        matches!(self, Tool::Trowel | Tool::SteelTrowel | Tool::GoldenTrowel)
    }

    /// Whether it does its work each time a button's pressed, and that's not
    /// moving about: `app/angling.rs`.
    pub fn angles(self) -> bool {
        matches!(self, Tool::Net | Tool::Rod | Tool::Fish)
    }

    /// Whether it's for climbing walls.
    pub fn climbs(self) -> bool {
        matches!(self, Tool::Picks | Tool::Claws | Tool::Gloves)
    }

    /// Whether it holds in `what` (see [`made_of`]).
    fn bites(self, what: Option<Struck>) -> bool {
        match self {
            Tool::Gloves => true,
            Tool::Picks => what.is_some_and(|s| s != Struck::Brick),
            _ => what.is_some(),
        }
    }

    /// Why it doesn't hold in what's of colour `c`, and what would.
    fn refusal(self, c: Colour) -> String {
        let what = match () {
            _ if struck(c) == Some(Struck::Brick) => "plain bricks",
            _ if colour::is_glass(c) => "glass",
            _ if colour::finish(c) == Finish::Metal => "metal",
            _ => "anything this smooth",
        };
        let better = if struck(c).is_some() {
            Tool::Claws
        } else {
            Tool::Gloves
        };
        let name = |t: Tool| t.name().replace('_', " ");
        format!("{} don't hold in {what}: {} do", name(self), name(better))
    }
}

/// What the player's box is doing, for a tool to move.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub at: Aabb,
    /// How fast it goes up (units a second).
    pub fall: f64,
    pub on_ground: bool,
}

impl Body {
    pub fn eye(&self) -> DVec3 {
        let mid = (self.at.min + self.at.max) / 2.0;
        mid.with_y(self.at.min.y + crate::camera::EYE)
    }
}

/// What the player wants this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wants {
    /// Forward and to the right, -1 to 1.
    pub ahead: f64,
    pub side: f64,
    /// Space, pressed just now.
    pub jump: bool,
    pub sprint: bool,
    /// Which way they look.
    pub look: DVec3,
}

impl Wants {
    /// Which way they look, level.
    fn level(&self) -> DVec3 {
        self.look.with_y(0.0).normalize_or(DVec3::NEG_Z)
    }

    /// Which way over the ground they want to go, at most 1 long.
    fn way(&self) -> DVec3 {
        let f = self.level();
        (f * self.ahead + f.cross(DVec3::Y) * self.side).clamp_length_max(1.0)
    }
}

/// What a pick strikes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Struck {
    Ice,
    Rock,
    Snow,
    Soil,
    Wood,
    /// Plain bricks.
    Brick,
}

/// What picks dig into where it's this colour; none where they only slip.
pub fn struck(c: Colour) -> Option<Struck> {
    match colour::finish(c) {
        Finish::Metal => None,
        Finish::Snow => Some(Struck::Snow),
        Finish::Stone | Finish::Ore => Some(Struck::Rock),
        Finish::Grainy if c == colour::ASPHALT => Some(Struck::Rock),
        Finish::Grainy | Finish::Turf | Finish::Carpet => Some(Struck::Soil),
        Finish::Bark | Finish::Birch | Finish::Wood | Finish::Leaf | Finish::Cactus => {
            Some(Struck::Wood)
        }
        // (Many a tree's crown; and what's brown is wood, as
        // it is underfoot.)
        Finish::Gloss | Finish::Plaster
            if [
                colour::GREEN,
                colour::DARK_GREEN,
                colour::BROWN,
                colour::REDDISH_BROWN,
            ]
            .contains(&c) =>
        {
            Some(Struck::Wood)
        }
        _ if c == colour::ICE => Some(Struck::Ice),
        _ if c == colour::OBSIDIAN
            || c == colour::LAMP_OFF
            || colour::is_glass(c)
            || colour::glows(c) =>
        {
            None
        }
        _ => Some(Struck::Brick),
    }
}

/// The same for `brick`: the ground is rock whatever its colour, as the
/// badlands' bands are.
fn made_of(brick: &Brick) -> Option<Struck> {
    match struck(brick.kind.colour) {
        Some(Struck::Brick) if brick.flags.contains(BrickFlags::NATURAL) => Some(Struck::Rock),
        what => what,
    }
}

/// Being pulled up over an edge: up, then in over it.
#[derive(Clone, Copy, Debug)]
struct Mantle {
    from: DVec3,
    rise: f64,
    over: DVec3,
    done: f64,
    secs: f64,
    /// How fast they were going up already.
    speed: f64,
}

/// `t` (0 to 1) going gently off and gently in.
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far (0 to 1, to the left; -1 to the right) someone on a wall turns
/// their upper body, that arm coming off the wall, when they look `off`
/// (radians, to the left) from it. `was` is how far they had: they don't
/// change arms looking straight out behind.
pub(crate) fn turned_aside(off: f64, was: f64) -> f64 {
    let behind = off.abs() > 2.4 && off * was < 0.0 && was.abs() > 0.3;
    let off = if behind { -off } else { off };
    smooth((off.abs() - 0.3) / 0.8) * off.signum()
}

/// `x` going to `to`, `rate` times nearer (by e) each second.
fn ease<T>(x: &mut T, to: T, rate: f64, dt: f64)
where
    T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<f64, Output = T> + std::ops::AddAssign,
{
    *x += (to - *x) * (1.0 - (-dt * rate).exp());
}

/// Moving with tools is worked out in steps no longer than this (seconds),
/// so that it goes the same whatever the frame rate.
const STEP: f64 = 1.0 / 120.0;
/// Sideways speed let go of with fades this fast (a second): on the
/// ground, and in the air.
const GRIP: f64 = 9.0;
const AIR: f64 = 0.25;

#[derive(Default)]
pub struct Gear {
    held: Option<Tool>,
    /// The mouse's buttons (or a gamepad's triggers), and which were
    /// pressed since last looked.
    right: bool,
    left: bool,
    pressed: [bool; 2],
    /// Hanging on though the button's no longer held: a menu or the chat
    /// was opened, and that's no reason to fall.
    latched: bool,
    /// Sideways speed kept after letting go (units a second).
    pub momentum: DVec3,
    /// How the air there moves (units a second).
    pub air: DVec3,
    climb: Option<picks::Climb>,
    mantle: Option<Mantle>,
    hook: Option<hook::Hook>,
    glide: Option<glider::Glide>,
    /// Till the picks may dig in again (seconds).
    rest: f64,
    /// How far the view is still to turn, going round a corner.
    turn: f64,
    /// Where the view sways to, off the eye, and how much of that there's
    /// room for.
    sway: DVec3,
    swayed: DVec3,
    /// How far the view tips over with the glider (radians, to the left).
    roll: f64,
    /// What to tell the player about the wall they're at, what that was
    /// the last time, and till it's worth saying again (seconds).
    word: Option<String>,
    said: String,
    quiet: f64,
    sounds: Vec<(Sound, f32)>,
    /// Chips struck off: where, and of what colour.
    chips: Vec<(DVec3, Colour)>,
    hands: show::Hands,
    pub(crate) rifle: rifle::Rifle,
    pub(crate) blaster: blaster::Blaster,
    /// What's mined with, while they do.
    pub mining: Option<material::Tool>,
    /// Seconds the sword's still out, having struck.
    pub(super) fights: f64,
    /// What lights the way, and whether the flashlight's switched on.
    light: HandLight,
    flashlight: bool,
    /// Where the float of their line is, and whether something's on it.
    pub float: Option<(DVec3, bool)>,
}

impl Gear {
    /// `tool` is in hand now. Returns whether it wasn't before.
    pub fn hold(&mut self, tool: Option<Tool>) -> bool {
        if tool == self.held {
            return false;
        }
        self.let_go();
        (self.right, self.left, self.pressed) = (false, false, [false; 2]);
        self.rifle.reset();
        self.blaster.reset();
        if let Some(Tool::Rifle(skin)) = tool {
            self.rifle.skin = skin;
        }
        self.held = tool;
        self.hands = Default::default();
        tool.is_some()
    }

    pub fn held(&self) -> Option<Tool> {
        self.held
    }

    /// A button for the tool goes down or up: the first or the second
    /// (the right and left of a mouse).
    pub fn button(&mut self, second: bool, down: bool) {
        let b = if second {
            &mut self.left
        } else {
            &mut self.right
        };
        let pressed = down && !*b;
        if pressed {
            self.pressed[second as usize] = true;
        }
        if *b != down {
            self.latched = false;
        }
        *b = down;
        if pressed && !second && self.held == Some(Tool::Flashlight) {
            self.flick();
        }
    }

    /// Dev aid: press a button that's up, or let go of it.
    pub fn toggle_button(&mut self, second: bool) {
        let down = if second { self.left } else { self.right };
        self.button(second, !down);
    }

    /// The buttons can't be heard any more (a menu's open, say). What's
    /// hung on to is kept hold of.
    pub fn unhand(&mut self) {
        self.latched |= self.climb.is_some();
        self.rifle.reset();
        self.blaster.reset();
        (self.right, self.left, self.pressed) = (false, false, [false; 2]);
    }

    /// Let go of everything.
    pub fn let_go(&mut self) {
        self.climb = None;
        self.mantle = None;
        self.hook = None;
        self.glide = None;
        self.latched = false;
        self.momentum = DVec3::ZERO;
        self.turn = 0.0;
        (self.sway, self.swayed) = (DVec3::ZERO, DVec3::ZERO);
    }

    /// Whether it wants its player on foot: a tool in use can't be flown
    /// about with.
    pub fn grounds(&self, t: &Terrain, body: &Body, wants: &Wants) -> bool {
        match self.held {
            Some(tool) if tool.climbs() => {
                (self.right || self.left)
                    && picks::reach(t, body, wants.level())
                        .is_some_and(|into| picks::slippery(t, &body.at, into, tool).is_none())
            }
            Some(Tool::Hook) => self.hook.as_ref().is_some_and(|h| h.caught().is_some()),
            Some(Tool::Glider) => self.pressed[0],
            _ => false,
        }
    }

    /// Whether it's in use, or about to be: nobody crouches with it then.
    pub fn busy(&self) -> bool {
        let idle = |t| {
            matches!(
                t,
                Tool::Compass | Tool::Flashlight | Tool::Rifle(_) | Tool::Given(_)
            ) || t.lays()
                || t.angles()
        };
        (self.right || self.left) && self.held.is_some_and(|t| !idle(t))
            || self.climb.is_some()
            || self.mantle.is_some()
            || self.hook.is_some()
            || self.glide.is_some()
    }

    /// There's no room to use it.
    pub fn wait(&mut self) {
        self.pressed = [false; 2];
    }

    /// Tell the player why `tool` doesn't hold in `c`: once in a while.
    fn explain(&mut self, tool: Tool, c: Colour) {
        let why = tool.refusal(c);
        if self.quiet > 0.0 && why == self.said {
            return;
        }
        self.quiet = 20.0;
        self.said.clone_from(&why);
        self.word = Some(why);
    }

    /// What there is to tell the player, if anything.
    pub fn take_word(&mut self) -> Option<String> {
        self.word.take()
    }

    /// How far the view tips over to the left (radians).
    pub fn roll(&self) -> f32 {
        self.roll as f32
    }

    /// The hook flies on while its player flies about; nothing else goes
    /// on.
    pub fn aloft(&mut self, t: &Terrain, eye: DVec3, wants: &Wants, dt: f64) {
        self.throw(t, eye, wants, dt);
        self.pressed = [false; 2];
    }

    fn throw(&mut self, t: &Terrain, eye: DVec3, wants: &Wants, dt: f64) {
        if self.held != Some(Tool::Hook) {
            return;
        }
        if self.hook.is_none() && self.pressed[0] {
            self.hook = Some(hook::Hook::thrown(eye, wants.look));
            self.sounds.push((Sound::Throw, 1.0));
            self.hands.strike(0);
        }
        if let Some(h) = &mut self.hook {
            h.fly(t, eye, dt, &mut self.sounds);
            if h.is_back() {
                self.hook = None;
            }
        }
    }

    /// Move `body` for `dt`, if the tool has it; otherwise returns false,
    /// and it walks. `went` is how it walked last (units a second).
    pub fn carry(
        &mut self,
        t: &Terrain,
        body: &mut Body,
        wants: &Wants,
        went: DVec3,
        dt: f64,
    ) -> bool {
        self.rest = (self.rest - dt).max(0.0);
        self.quiet = (self.quiet - dt).max(0.0);
        if self.held.is_none() && self.mantle.is_none() {
            return false;
        }
        self.throw(t, body.eye(), wants, dt);
        let steps = (dt / STEP).ceil().max(1.0);
        let mut wants = *wants;
        let mut had = false;
        for _ in 0..steps as usize {
            let has = self.carry_step(t, body, &wants, went, dt / steps);
            // (Pressed once is once.)
            wants.jump &= !has;
            self.pressed = [false; 2];
            if had && !has {
                // Let go part way through: the rest of the frame's too
                // short to miss.
                return true;
            }
            had = has;
            if !has {
                break;
            }
        }
        had
    }

    fn carry_step(
        &mut self,
        t: &Terrain,
        body: &mut Body,
        wants: &Wants,
        went: DVec3,
        dt: f64,
    ) -> bool {
        if let Some(m) = &mut self.mantle {
            let going = m.step(t, body, dt);
            ease(&mut self.sway, DVec3::Y * -1.2, 8.0, dt);
            if !going {
                self.mantle = None;
                // (Settling onto what's underfoot, not falling.)
                body.fall = 0.0;
                body.on_ground = true;
            }
            return true;
        }
        match self.held {
            Some(tool @ (Tool::Picks | Tool::Claws | Tool::Gloves)) => {
                self.climb_step(t, body, wants, tool, dt)
            }
            Some(Tool::Hook) => self.swing_step(t, body, wants, went, dt),
            Some(Tool::Glider) => self.glide_step(t, body, wants, went, dt),
            _ => false,
        }
    }

    /// The sideways speed kept fades: `ground` underfoot, or in the air; the
    /// less one weighs (`weight`, 0 to 1), the slower.
    pub fn fade(&mut self, ground: bool, weight: f64, dt: f64) {
        self.momentum *= (-dt * weight * if ground { GRIP } else { AIR }).exp();
        if self.momentum.length_squared() < 25.0 {
            self.momentum = DVec3::ZERO;
        }
        if self.climb.is_none() && self.mantle.is_none() {
            ease(&mut self.sway, DVec3::ZERO, 10.0, dt);
        }
    }

    /// How far the view, looking along `yaw` and `pitch`, turns by itself in
    /// `dt` (to the left, and up): following the wall round a corner, and
    /// back before the glider's nose.
    pub fn take_turn(&mut self, yaw: f32, pitch: f32, dt: f64) -> (f64, f64) {
        let bank = self.glide.as_ref().map_or(0.0, |g| g.bank);
        ease(&mut self.roll, bank * glider::ROLL, 5.0, dt);
        if self.glide.is_none() && self.roll.abs() < 1e-3 {
            self.roll = 0.0;
        }
        let part = self.turn * (1.0 - (-dt * 7.0).exp());
        self.turn -= part;
        let (left, up) = (self.glide.as_ref()).map_or((0.0, 0.0), |g| g.draws(yaw, pitch, dt));
        (part + left, up)
    }

    /// How far the view does turn, asked to go `left` and `up` (radians)
    /// from `yaw` and `pitch`: under a glider it's heavy, and gets only so
    /// far ahead of the nose.
    pub fn dampened(&self, yaw: f32, pitch: f32, left: f32, up: f32) -> (f32, f32) {
        match &self.glide {
            Some(g) => g.dampened(yaw, pitch, left, up),
            None => (left / self.rifle.zoom(), up / self.rifle.zoom()),
        }
    }

    /// Sway the view from the eye, now at `eye`, as far as there's room.
    pub fn sway_from(&mut self, t: &Terrain, eye: DVec3) {
        self.swayed = if self.sway.length_squared() < 1e-4 {
            DVec3::ZERO
        } else {
            let head = Aabb {
                min: eye - 3.0,
                max: eye + 3.0,
            };
            physics::sweep(t, head, self.sway).0
        };
    }

    /// How far off the eye the view is: towards the hand that reaches, and
    /// back from the wall, to see what one's doing.
    pub fn swayed(&self) -> DVec3 {
        self.swayed
    }

    /// Whether a glider's spread.
    pub fn glides(&self) -> bool {
        self.glide.is_some()
    }

    /// What a glider hears of the air: it going by, and going up under it,
    /// which is how rising air is found.
    pub fn ambience(&self, mix: &mut crate::sound::Mix) {
        use crate::sound::Ambience;
        let wind = &mut mix[Ambience::Wind as usize];
        *wind = wind.max(0.9 * self.rush());
        mix[Ambience::Breeze as usize] += self.glide.as_ref().map_or(0.0, |g| g.lifted());
    }

    /// How loud the air is that a wing goes through, 0 to 1.
    pub fn rush(&self) -> f32 {
        self.glide.as_ref().map_or(0.0, |g| g.rush())
    }

    /// The sounds made since last asked, with their volumes.
    pub fn take_sounds(&mut self) -> Vec<(Sound, f32)> {
        std::mem::take(&mut self.sounds)
    }

    /// The chips struck off since last asked.
    pub fn take_chips(&mut self) -> Vec<(DVec3, Colour)> {
        std::mem::take(&mut self.chips)
    }

    /// The hand that holds it swings.
    pub fn swing(&mut self) {
        self.hands.strike(0);
    }

    /// Where the right hand is as last drawn, and how it's turned.
    pub fn hand(&self) -> Option<(DVec3, glam::DQuat)> {
        self.hands.now[0]
    }

    /// They strike somebody: what they strike with is out for a moment.
    pub fn strikes(&mut self) {
        self.fights = kit::OUT;
    }

    /// What others see in the player's hand.
    pub fn holding(&self) -> Holding {
        if let (None, Some(tool)) = (self.held, self.mining) {
            return Holding::Tool(tool);
        }
        if self.held.is_none() && self.fights > 0.0 {
            return Holding::Sword;
        }
        match self.held {
            None | Some(Tool::Flashlight) => Holding::Nothing,
            Some(Tool::Trowel | Tool::SteelTrowel | Tool::GoldenTrowel) => Holding::Nothing,
            Some(Tool::Picks) => Holding::Picks(self.climb.as_ref().map(|c| c.hold())),
            Some(Tool::Claws) => Holding::Claws(self.climb.as_ref().map(|c| c.hold())),
            Some(Tool::Gloves) => Holding::Gloves(self.climb.as_ref().map(|c| c.hold())),
            Some(Tool::Hook) => Holding::Hook(self.hook.as_ref().and_then(|h| h.caught())),
            Some(Tool::Glider) => Holding::Glider(self.glide.is_some()),
            Some(Tool::Compass) => Holding::Compass,
            Some(Tool::Net) => Holding::Net,
            Some(Tool::Rod) => Holding::Rod,
            Some(Tool::Fish) => Holding::Nothing,
            Some(Tool::Given(thing)) => Holding::Given {
                thing,
                aiming: self.blaster.aiming(),
            },
            Some(Tool::Rifle(skin)) => Holding::Rifle {
                skin,
                aiming: self.rifle.aiming(),
                reloading: self.rifle.reloading(),
            },
        }
    }
}

impl Mantle {
    /// Up by `rise` and then by `over`.
    fn new(body: &Body, rise: f64, over: DVec3, speed: f64) -> Self {
        Self {
            from: body.at.min,
            rise,
            over,
            done: 0.0,
            secs: 0.3 + rise / 110.0,
            // (No faster than what stops it short of the top.)
            speed: speed.clamp(0.0, rise * 3.0),
        }
    }

    /// Further; whether there's more to go.
    fn step(&mut self, t: &Terrain, body: &mut Body, dt: f64) -> bool {
        self.done += dt / self.secs;
        // Up from the speed they had, to a stop at the top.
        let u = (self.done / 0.6).min(1.0);
        let on = self.speed * 0.6 * self.secs * u * (1.0 - u) * (1.0 - u);
        let up = self.rise * smooth(u) + on;
        let over = smooth((self.done - 0.5) / 0.5);
        let to = self.from + DVec3::Y * up + self.over * over;
        let (moved, _) = physics::sweep(t, body.at, to - body.at.min);
        body.at = body.at.translate(moved);
        (body.fall, body.on_ground) = (0.0, false);
        // Something's got in the way: enough of that.
        let short = (to - body.at.min).length();
        self.done < 1.0 && short < 12.0
    }
}

/// How far a step up is walked, not climbed.
const WALKED: f64 = 13.0;

/// The part of the world in front of `body` along `into` (level and along
/// an axis), from `near` to `far` off its front, `aside` wider than it to
/// both sides, and from `below` under its feet to `above` over its head.
fn before(
    body: &Aabb,
    into: DVec3,
    near: f64,
    far: f64,
    aside: f64,
    below: f64,
    above: f64,
) -> Aabb {
    let side = into.cross(DVec3::Y).abs();
    let mid = (body.min + body.max) / 2.0;
    let half = (body.max - body.min) / 2.0;
    let front = mid + into * half.dot(into.abs());
    let (a, b) = (front + into * near, front + into * far);
    let flat = side * (half.dot(side) + aside);
    Aabb {
        min: (a.min(b) - flat).with_y(body.min.y - below),
        max: (a.max(b) + flat).with_y(body.max.y + above),
    }
}

/// The whole units `b` touches.
fn units(b: &Aabb) -> WorldBox {
    WorldBox {
        min: b.min.floor().as_i64vec3(),
        max: b.max.ceil().as_i64vec3(),
    }
}

/// Whether there's anything solid in `b`.
fn solid(t: &Terrain, b: &Aabb) -> bool {
    let mut any = false;
    t.solid_boxes(units(b), |o| any |= b.intersects(o));
    any
}

/// Whether there's anything in `b` that `tool` digs into.
fn grips(t: &Terrain, b: &Aabb, tool: Tool) -> bool {
    let mut any = false;
    t.solid_bricks(units(b), |brick, o| {
        any |= b.intersects(o) && tool.bites(made_of(brick));
    });
    any
}

/// The way over the top of what's before `body` (`gap` away, along
/// `into`), if its edge is at most `most` over the feet, there's somewhere
/// to stand past it, and it doesn't just go on up from there (so that
/// `tool` can climb it): how far up, and over.
fn over_the_top(
    t: &Terrain,
    body: &Aabb,
    into: DVec3,
    gap: f64,
    most: f64,
    tool: Tool,
) -> Option<(f64, DVec3)> {
    let over = into * (gap.max(0.0) + 10.0);
    let mut rise = 0.0;
    while rise < most {
        rise += 4.0;
        let (up, _) = physics::sweep(t, *body, DVec3::Y * rise);
        if up.y < rise - 1e-6 {
            return None;
        }
        let up = body.translate(up);
        let (across, _) = physics::sweep(t, up, over);
        if across.distance(over) > 1e-6 {
            continue;
        }
        let there = up.translate(across);
        let (down, hit) = physics::sweep(t, there, DVec3::Y * -(rise + WALKED));
        if !hit[1] {
            // Nothing to stand on: only air over there. (What's level with
            // the feet, or a step down, will do: they may have climbed up
            // just past it.)
            return None;
        }
        let stood = there.translate(down);
        // (Only what it can still reach from where they are.)
        let mut next = before(&stood, into, 0.0, 8.0, -1.0, 0.0, 0.0);
        next.min.y += WALKED;
        if grips(t, &next, tool) {
            return None;
        }
        // Clear of the edge by a little.
        return Some(((rise + down.y).max(0.0) + 0.5, over));
    }
    None
}

/// The two axes nearest to `dir` (level), nearest first.
fn axes(dir: DVec3) -> [DVec3; 2] {
    let (x, z) = (DVec3::X * dir.x.signum(), DVec3::Z * dir.z.signum());
    if dir.x.abs() > dir.z.abs() {
        [x, z]
    } else {
        [z, x]
    }
}

#[cfg(test)]
mod tests;
