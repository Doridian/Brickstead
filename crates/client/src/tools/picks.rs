//! Ice picks, climbing claws and gecko gloves: hanging on a wall by them,
//! and climbing it hand over hand. They differ in what they hold in
//! ([`Tool::bites`]).
//!
//! The climber keeps a little off the wall, by what's nearest in front of
//! them from their feet to just over their head: so they come out round a
//! lip before their head is under it, and go in again above. The bricks'
//! steps are ridden over smoothly, not felt one by one.

use glam::DVec3;
use superbrick_common::lattice::WorldBox;
use superbrick_common::shape::Colour;

use super::{Body, Gear, Mantle, Struck, Tool, WALKED, Wants, axes, before, ease, made_of, units};
use crate::physics::{self, Aabb};
use crate::sound::Sound;
use crate::terrain::Terrain;

/// How far off the wall the climber's front is kept, how far off it (and
/// out to the side, going round a corner) picks still hold, and how far
/// a lip may stick out over the climber to be got round (units).
const GAP: f64 = 9.0;
const HOLD: f64 = 28.0;
const CORNER: f64 = 13.0;
const LIP: f64 = 64.0;
/// Half the climber's own depth.
const HALF: f64 = 4.0;
/// How near a wall must be to dig into it, from the ground and in the air.
const REACH: f64 = 15.0;
const REACH_AIR: f64 = 22.0;
/// How far to each side the hands get to dig in, and how far over the
/// feet at the lowest.
const SPREAD: f64 = 11.0;
const LOW: f64 = 30.0;
/// And how far over the head at the highest.
const OVER: f64 = 14.0;
/// How far above the head a lip is seen coming, and how far below the feet
/// and out to the side a ledge.
const AHEAD: f64 = 15.0;
/// Climbing up, down and sideways (units a second); Control's faster.
const UP: f64 = 66.0;
const DOWN: f64 = 80.0;
const ACROSS: f64 = 60.0;
const HURRY: f64 = 1.4;
/// Gloves have to be peeled off again each time: of that speed.
const PEELING: f64 = 0.8;
/// Where the picks only slip: how fast one slides down, and how much of
/// the usual speed sideways there is.
const SLIP: f64 = 24.0;
const SLIPPING: f64 = 0.4;
/// Seconds from one hand's reach to the other's.
const REACHES: f64 = 0.34;
/// Of a fall that's caught: how hard it's slowed, at least, and in how
/// many units it's to be over, at most.
const BRAKE: f64 = 900.0;
const BRAKED_IN: f64 = 300.0;
/// Slower than this it's not a fall to be caught.
const FALLING: f64 = 60.0;
/// How far back from the wall the view is, to see the picks.
const BACK: f64 = 11.0;
/// Jumping off: away from the wall, and up.
const LEAP: f64 = 190.0;
const LEAP_UP: f64 = 250.0;
/// The picks don't dig in again for this long after (seconds).
const REST: f64 = 0.4;

pub struct Climb {
    tool: Tool,
    /// Into the wall: level, along an axis.
    pub into: DVec3,
    velocity: DVec3,
    /// How fast they go nearer the wall.
    inward: f64,
    /// How long they've hung still (seconds).
    idle: f64,
    /// How far they've come since a hand last struck.
    gone: f64,
    /// How far through this reach they are (0 to 1), and with which hand.
    phase: f64,
    pub hand: usize,
    /// Still falling, this fast, the picks scraping down the wall; and how
    /// far since they last sounded.
    slide: f64,
    scraped: f64,
    /// Where each pick's tip is in the wall.
    pub tips: [DVec3; 2],
}

/// What's before the climber.
#[derive(Clone, Copy)]
struct Wall {
    /// How far off it is, at its nearest: less than nothing for a lip that
    /// sticks out over them.
    gap: f64,
    /// Its colour where the hands are.
    colour: Colour,
    made: Option<Struck>,
}

/// How far off the front of `body`, along `into`, `b` starts and ends.
fn span(body: &Aabb, into: DVec3, b: WorldBox) -> (f64, f64) {
    let (ahead, back) = (into.max(DVec3::ZERO), into.min(DVec3::ZERO));
    let front = body.max.dot(ahead) + body.min.dot(back);
    let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
    (
        min.dot(ahead) + max.dot(back) - front,
        max.dot(ahead) + min.dot(back) - front,
    )
}

/// The wall in `zone`, which is before `body` along `into`.
fn wall(t: &Terrain, body: &Aabb, into: DVec3, zone: &Aabb) -> Option<Wall> {
    let hands = (body.min + body.max) / 2.0;
    let hands = hands.with_y(body.min.y + crate::camera::EYE) + into * 12.0;
    let mut found: Option<(f64, f64, (Colour, Option<Struck>))> = None;
    t.solid_bricks(units(zone), |brick, b| {
        if !zone.intersects(b) {
            return;
        }
        let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
        let (gap, end) = span(body, into, b);
        if gap < -LIP || end <= -2.0 * HALF {
            // A roof or a floor, going on behind; or it's all behind them,
            // and in nobody's way.
            return;
        }
        let off = hands.distance_squared(hands.clamp(min, max));
        let (g, f, c) = found.unwrap_or((f64::MAX, f64::MAX, (brick.kind.colour, made_of(brick))));
        found = Some(if off < f {
            (g.min(gap), off, (brick.kind.colour, made_of(brick)))
        } else {
            (g.min(gap), f, c)
        });
    });
    found.map(|(gap, _, (colour, made))| Wall { gap, colour, made })
}

/// Whether picks reach something from `body`, along `into` or just past
/// the wall's end or top.
fn holds(t: &Terrain, body: &Aabb, into: DVec3) -> bool {
    let zone = before(body, into, -LIP, HOLD, CORNER, 0.0, 12.0);
    let mut any = false;
    t.solid_bricks(units(&zone), |_, b| {
        // (Not by what's all behind them, nor a roof.)
        let (near, far) = span(body, into, b);
        any |= zone.intersects(b) && near >= -LIP && far > 0.0;
    });
    any
}

/// Whether `body` can get by what's in its way along `ahead` (up or down)
/// by going out a little first.
fn passable(t: &Terrain, body: &Aabb, out: DVec3, ahead: DVec3) -> bool {
    (0..=(LIP / 4.0) as i32).any(|k| {
        let aside = out * k as f64 * 4.0;
        let (moved, _) = physics::sweep(t, *body, aside);
        let (on, _) = physics::sweep(t, body.translate(moved), ahead);
        moved.distance(aside) < 1e-6 && on.distance(ahead) < 1e-6
    })
}

/// The wall that picks would dig into, looking along `look` (level): into
/// it, if there's one that can't just be walked up.
pub fn reach(t: &Terrain, body: &Body, look: DVec3) -> Option<DVec3> {
    let far = if body.on_ground { REACH } else { REACH_AIR };
    axes(look).into_iter().find(|into| {
        let mut zone = before(&body.at, *into, 0.0, far, 2.0, 0.0, 6.0);
        zone.min.y += WALKED;
        // (In front of them, not the end of what's over their head.)
        let mut ahead = false;
        t.solid_bricks(units(&zone), |_, b| {
            ahead |= zone.intersects(b) && span(&body.at, *into, b).0 > -1.0;
        });
        look.dot(*into) > 0.35 && ahead
    })
}

/// The colour of what's before `body` along `into`, if `tool` doesn't hold
/// in it: nor in anything else either hand gets to, like a pane's frame.
pub fn slippery(t: &Terrain, body: &Aabb, into: DVec3, tool: Tool) -> Option<Colour> {
    let zone = before(body, into, -LIP, HOLD, 0.0, 0.0, 0.0);
    let facing = wall(t, body, into, &zone)?;
    (!good(t, body, into, facing.made, tool)).then_some(facing.colour)
}

/// Whether `tool` holds from `body`, facing something made of `what`.
fn good(t: &Terrain, body: &Aabb, into: DVec3, what: Option<Struck>, tool: Tool) -> bool {
    tool.bites(what) || {
        let mut by = before(body, into, -LIP, HOLD, SPREAD - 4.0, 0.0, OVER);
        by.min.y += LOW;
        super::grips(t, &by, tool)
    }
}

impl Climb {
    fn new(t: &Terrain, body: &Body, into: DVec3, tool: Tool) -> Self {
        let mut c = Self {
            tool,
            into,
            velocity: DVec3::ZERO,
            inward: 0.0,
            gone: 0.0,
            idle: 0.0,
            phase: 0.0,
            hand: 0,
            slide: if body.fall < -FALLING {
                -body.fall
            } else {
                0.0
            },
            scraped: 0.0,
            tips: [DVec3::ZERO; 2],
        };
        c.tips = [0, 1].map(|k| c.dig(t, &body.at, k));
        c
    }

    /// To the climber's right along the wall.
    pub fn right(&self) -> DVec3 {
        self.into.cross(DVec3::Y)
    }

    /// Whether they hang there, going nowhere.
    pub fn still(&self) -> bool {
        self.slide == 0.0 && self.velocity.length_squared() < 100.0
    }

    /// Where they've got hold, for others to see.
    pub fn hold(&self) -> DVec3 {
        (self.tips[0] + self.tips[1]) / 2.0
    }

    /// Where hand `k` (right, left) digs its pick in next.
    fn dig(&self, t: &Terrain, body: &Aabb, k: usize) -> DVec3 {
        let mid = (body.min + body.max) / 2.0;
        let along = self.velocity - self.into * self.velocity.dot(self.into);
        let from =
            mid.with_y(body.min.y + crate::camera::EYE) + along.clamp_length_max(100.0) * 0.28;
        let sign = if k == 0 { 1.0 } else { -1.0 };
        // Level with the eyes, or as near to it as there's anything; past
        // glass and the like if there's something better.
        let mut slippery = None;
        for y in [5.0, -2.0, 12.0, -10.0, -18.0, -26.0, -36.0] {
            for side in [7.0, SPREAD, 3.0] {
                let from = from + self.right() * side * sign + DVec3::Y * y;
                if let Some((brick, face, far)) = t.raycast_firm(from, self.into, HOLD + 8.0)
                    && face.vec().as_dvec3().dot(self.into) < -0.5
                {
                    let tip = from + self.into * (far + 0.6);
                    if self.tool.bites(made_of(&brick)) {
                        return tip;
                    }
                    slippery.get_or_insert(tip);
                }
            }
        }
        // Under a lip there may only be that to dig into, overhead.
        let over = from + self.right() * 7.0 * sign + self.into * 3.0;
        slippery
            .or_else(|| {
                let (.., far) = t.raycast_firm(over, DVec3::Y, 24.0)?;
                Some(over + DVec3::Y * (far + 0.6))
            })
            .unwrap_or(from + self.right() * 7.0 * sign + self.into * (GAP + 4.0))
    }
}

impl Gear {
    /// One step with the picks: hanging or climbing, or digging in if the
    /// button's held and there's a wall.
    pub(super) fn climb_step(
        &mut self,
        t: &Terrain,
        body: &mut Body,
        wants: &Wants,
        tool: Tool,
        dt: f64,
    ) -> bool {
        let gripping = self.right || self.left || self.latched;
        if self.climb.is_none() && self.take_hold(t, body, wants, tool).is_none() {
            return false;
        }
        let Some(mut c) = self.climb.take() else {
            return false;
        };
        if !gripping {
            // (What was still a fall goes on.)
            body.fall = -c.slide;
            body.on_ground = false;
            return false;
        }
        if wants.jump {
            let out = wants.level();
            let out = if out.dot(c.into) < -0.2 { out } else { -c.into };
            self.momentum = out * LEAP;
            self.rest = REST;
            body.fall = LEAP_UP;
            body.on_ground = false;
            return false;
        }

        // Left and right as they see it, also looking out from the wall.
        let turned = wants.look.dot(c.into) < -0.3;
        let mut side = if turned { -wants.side } else { wants.side };
        let mut up = wants.ahead;
        let right = c.right();
        let margin = |on: bool| if on { AHEAD } else { 0.0 };
        let mut zone = before(
            &body.at,
            c.into,
            -LIP,
            HOLD,
            0.0,
            margin(up < 0.0 || c.slide > 0.0),
            margin(up > 0.0),
        );
        let reach = right * side * AHEAD;
        zone.min += reach.min(DVec3::ZERO);
        zone.max += reach.max(DVec3::ZERO);
        let mut facing = wall(t, &body.at, c.into, &zone);
        // What sticks out over them (or under) too far to be got round is
        // a roof (or the ground), and nothing to come out for.
        let ahead = DVec3::Y * AHEAD * up.signum();
        if up != 0.0
            && facing.is_some_and(|w| w.gap < 0.0)
            && !passable(t, &body.at, -c.into, ahead)
        {
            zone.min.y = zone.min.y.max(body.at.min.y);
            zone.max.y = zone.max.y.min(body.at.max.y);
            facing = wall(t, &body.at, c.into, &zone);
        }

        // Up past the end of what they hang by there's nothing: they go
        // back before it as they climb.
        if up > 0.0 && side == 0.0 && facing.is_none() {
            let there = |k: &f64| {
                let aside = body.at.translate(right * *k * CORNER);
                let zone = before(&aside, c.into, -LIP, HOLD, 0.0, 0.0, 12.0);
                wall(t, &aside, c.into, &zone).is_some()
            };
            side = [1.0, -1.0].into_iter().find(there).unwrap_or(0.0) * 0.8;
        }

        // Over the top, if that's where they've got to.
        if up > 0.0
            && c.slide == 0.0
            && let Some(w) = facing
            && let Some((rise, over)) =
                super::over_the_top(t, &body.at, c.into, w.gap.min(HOLD), 44.0, tool)
        {
            self.mantle = Some(Mantle::new(body, rise, over, c.velocity.y));
            return true;
        }

        // (By a pane's frame, too, if either hand gets to it.)
        let bad = facing.filter(|w| !good(t, &body.at, c.into, w.made, tool));
        let good = bad.is_none();
        if let Some(w) = bad {
            self.explain(tool, w.colour);
        }
        if c.slide > 0.0 {
            // Catching a fall: the picks scrape down till they hold.
            (side, up) = (0.0, 0.0);
            let brake = BRAKE.max(c.slide * c.slide / (2.0 * BRAKED_IN));
            let brake = if good { brake } else { brake * 0.35 };
            c.slide = (c.slide - brake * dt).max(0.0);
            if c.slide < SLIP {
                c.slide = 0.0;
                c.tips = [0, 1].map(|k| c.dig(t, &body.at, k));
                (0..2).for_each(|k| self.hands.strike(k));
                self.bite(t, c.tips[0], c.into, 0.8);
            }
        }
        let want = right * side * ACROSS + DVec3::Y * up * if up > 0.0 { UP } else { DOWN };
        // Diagonally isn't faster.
        let mut want = want / side.hypot(up).max(1.0);
        if wants.sprint {
            want *= HURRY;
        }
        if tool == Tool::Gloves {
            want *= PEELING;
        }
        if !good {
            want = want.with_y(want.y.min(0.0)) * SLIPPING - DVec3::Y * SLIP;
        }
        let moving = side != 0.0 || up != 0.0;
        let pull = self.hand_over_hand(t, &body.at, &mut c, (moving, good, wants.sprint), dt);
        want *= 0.45 + 1.1 * pull;
        ease(&mut c.velocity, want, 18.0, dt);
        if !moving && good && c.velocity.length_squared() < 0.25 {
            c.velocity = DVec3::ZERO;
        }
        // Off the wall by the usual gap, going gently in and quicker out.
        let near = facing.map_or(0.0, |w| w.gap - GAP);
        let inward = (near * 8.0).clamp(-130.0, 90.0);
        ease(&mut c.inward, inward, 36.0, dt);
        if near.abs() < 0.02 && c.inward.abs() < 0.2 {
            c.inward = 0.0;
        }
        let fall = DVec3::Y * -c.slide;
        let along = c.velocity + fall;

        // Only where the picks still hold: past the wall's end or its top
        // there's no going on.
        let parts = [along, along.with_y(0.0), DVec3::Y * along.y, DVec3::ZERO];
        let mut stopped = [false; 3];
        let mut gone = DVec3::ZERO;
        let mut held = false;
        for go in parts {
            let step = (go + c.into * c.inward) * dt;
            let (moved, blocked) = physics::sweep(t, body.at, step);
            if holds(t, &body.at.translate(moved), c.into) {
                (gone, stopped, held) = (moved, blocked, true);
                break;
            }
            if c.slide > 0.0 {
                // Slid off the bottom of it.
                break;
            }
        }
        if !held && (c.slide > 0.0 || !holds(t, &body.at, c.into)) {
            // Nothing there any more (it's been taken away, perhaps).
            body.fall = -c.slide;
            body.on_ground = false;
            return false;
        }
        body.at = body.at.translate(gone);
        c.gone += gone.length();
        c.scraped += c.slide * dt + if good { 0.0 } else { SLIP * dt };
        if c.scraped > 26.0 {
            c.scraped = 0.0;
            self.sounds.push(if tool == Tool::Gloves {
                (Sound::Peel, 0.6)
            } else {
                (Sound::Scrape, 0.8)
            });
            if let Some(w) = facing.filter(|_| c.slide > 0.0 && tool != Tool::Gloves) {
                self.chips.push((c.hold(), w.colour));
            }
        }
        if c.slide > 0.0 || !good {
            // Scraping down with them.
            for tip in &mut c.tips {
                tip.y += gone.y;
            }
        }

        if side != 0.0 && c.slide == 0.0 && gone.dot(right * side) < side.abs() * ACROSS * dt * 0.02
        {
            self.round_corner(t, &body.at, &mut c, wants, side, stopped);
        }

        // Down on the ground again: standing on it.
        if (up < 0.0 || !good) && stopped[1] && gone.y > along.y * dt * 0.5 {
            body.fall = 0.0;
            body.on_ground = true;
            self.rest = REST;
            return false;
        }

        let lean = leaning(right, c.hand, moving, pull);
        ease(&mut self.sway, lean - c.into * BACK, 9.0, dt);
        (body.fall, body.on_ground) = (0.0, false);
        self.climb = Some(c);
        true
    }

    /// Strike the wall and hang by it, if there's one in reach that takes
    /// `tool`.
    fn take_hold(&mut self, t: &Terrain, body: &mut Body, wants: &Wants, tool: Tool) -> Option<()> {
        let gripping = self.right || self.left || self.latched;
        let pressed = self.pressed != [false; 2];
        let into = (gripping && self.rest == 0.0)
            .then(|| reach(t, body, wants.level()))
            .flatten();
        let Some(into) = into else {
            if pressed {
                // At the air.
                self.hands.strike(0);
                self.hands.strike(1);
                self.sounds.push((Sound::Swing, 0.5));
            }
            return None;
        };
        if body.on_ground
            && let Some(c) = slippery(t, &body.at, into, tool)
        {
            // It only glances off. They stay standing.
            if pressed {
                (0..2).for_each(|k| self.hands.strike(k));
                self.sounds.push((Sound::Glance, 0.8));
                self.explain(tool, c);
            }
            return None;
        }
        let c = Climb::new(t, body, into, tool);
        for k in 0..2 {
            self.hands.strike(k);
            self.bite(t, c.tips[k], c.into, 1.0);
        }
        self.climb = Some(c);
        self.momentum = DVec3::ZERO;
        body.fall = 0.0;
        Some(())
    }

    /// Hand over hand: a pull, then a moment while the other reaches. How
    /// much of a pull it is now.
    fn hand_over_hand(
        &mut self,
        t: &Terrain,
        at: &Aabb,
        c: &mut Climb,
        (moving, good, sprint): (bool, bool, bool),
        dt: f64,
    ) -> f64 {
        let rate = if sprint { HURRY } else { 1.0 } / REACHES;
        if moving || c.phase > 0.0 {
            c.phase += dt * rate;
        }
        let pull = (std::f64::consts::PI * c.phase.min(1.0)).sin().powi(2);
        if c.phase >= 1.0 {
            c.phase = if moving { c.phase - 1.0 } else { 0.0 };
            // (Not where there's no getting any further.)
            if moving && c.gone > 5.0 {
                c.gone = 0.0;
                c.hand = 1 - c.hand;
                c.tips[c.hand] = c.dig(t, at, c.hand);
                self.hands.strike(c.hand);
                self.bite(t, c.tips[c.hand], c.into, 0.7);
            }
        }
        // Resting, they get both picks up level again, one after the other.
        c.idle = if moving || c.slide > 0.0 {
            0.0
        } else {
            c.idle + dt
        };
        if c.idle > REACHES && good {
            c.idle = 0.0;
            let low = |c: &Climb, k: usize| c.dig(t, at, k).distance(c.tips[k]) > 8.0;
            if let Some(k) = [1 - c.hand, c.hand].into_iter().find(|&k| low(c, k)) {
                c.hand = k;
                c.tips[k] = c.dig(t, at, k);
                self.hands.strike(k);
                self.bite(t, c.tips[k], c.into, 0.5);
            }
        }
        pull
    }

    /// Round a corner: into the one that's in the way, or out round the end
    /// of the wall. Where right and left go on the same way.
    fn round_corner(
        &mut self,
        t: &Terrain,
        at: &Aabb,
        c: &mut Climb,
        wants: &Wants,
        side: f64,
        stopped: [bool; 3],
    ) {
        let right = c.right();
        let axis = if right.x != 0.0 { 0 } else { 2 };
        let way = right * side.signum();
        let next = if stopped[axis] { way } else { -way };
        let zone = before(at, next, -LIP, HOLD, CORNER, 0.0, 0.0);
        if c.velocity.dot(way) > ACROSS * 0.2 && wall(t, at, next, &zone).is_some() {
            if wants.look.dot(c.into) > 0.5 {
                // To the right is less yaw.
                self.turn = c.into.cross(next).y * std::f64::consts::FRAC_PI_2;
            }
            c.velocity = c.into * if stopped[axis] { 0.0 } else { ACROSS * 0.3 };
            c.into = next;
            (c.phase, c.inward) = (0.0, 0.0);
        }
    }

    /// A pick strikes the wall at `tip`: its sound, and what flies off.
    fn bite(&mut self, t: &Terrain, tip: DVec3, into: DVec3, volume: f32) {
        let colour = t
            .raycast_firm(tip - into * 4.0, into, 10.0)
            .map(|(b, ..)| (b.kind.colour, made_of(&b)));
        if self.held == Some(Tool::Gloves) {
            // A pat, and it sticks.
            if colour.is_some() {
                self.sounds.push((Sound::Pat, volume));
            }
            return;
        }
        let tool = self.held.unwrap_or(Tool::Picks);
        let what = colour.map(|(_, what)| what.filter(|_| tool.bites(what)));
        let sound = match what {
            Some(Some(what)) => Sound::Pick(what),
            Some(None) => Sound::Glance,
            None => return,
        };
        self.sounds.push((sound, volume));
        if let (Some(Some(what)), Some((colour, _))) = (what, colour)
            && what != Struck::Brick
        {
            self.chips.push((tip - into, colour));
        }
    }
}

/// How far the view leans to the hand that reaches, `pull` of the way;
/// `right` is along the wall.
fn leaning(right: DVec3, hand: usize, moving: bool, pull: f64) -> DVec3 {
    if moving {
        let k = if hand == 0 { 1.0 } else { -1.0 };
        right * k * 1.2 * pull - DVec3::Y * 0.8 * (1.0 - pull)
    } else {
        DVec3::ZERO
    }
}
