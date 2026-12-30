//! A grappling hook: thrown, it catches on what it hits, and its rope then
//! holds whoever's on it: pulled in, let out, or to swing by.
//!
//! The rope is a straight line from the hand to the hook, as long as it is
//! (it doesn't bend round what's between them). On the ground it pays out
//! by itself; off it, it keeps its length.

use brickstead_common::protocol::Holding;
use glam::DVec3;

use super::{Body, Gear, Mantle, Tool, Wants, axes, before, ease};
use crate::physics::{self, Aabb};
use crate::sound::Sound;
use crate::terrain::Terrain;

/// How far it goes, how fast it's thrown (units, a second) and how much it
/// falls on the way.
pub const FAR: f64 = Holding::ROPE;
const THROW: f64 = 1700.0;
const DROP: f64 = 260.0;
/// How long it takes to come back (seconds).
const BACK: f64 = 0.25;
/// The hand on the rope, under the eye.
const HAND: f64 = 8.0;
/// How fast rope's pulled in and let out (units a second), and the least
/// there is.
const REEL: f64 = 230.0;
const PAY: f64 = 260.0;
const SHORT: f64 = 6.0;
/// Swinging: gravity as for a jump, what kicking the legs adds, and how
/// much of the speed the air takes (a second).
const GRAVITY: f64 = crate::camera::GRAVITY;
const KICK: f64 = 300.0;
const DRAG: f64 = 0.12;
const WATER: f64 = 2.5;
/// Letting go near the hook, one jumps up from it.
const HOP: f64 = 260.0;
/// How far under the hook a ledge may be to step up on to: standing there,
/// the hand's about level with it. (Lower ones are only passed on the way.)
const NEARLY: f64 = 44.0;
/// Fastest anyone swings.
const MOST: f64 = 1500.0;

#[derive(Clone, Copy)]
enum State {
    Flying { at: DVec3, velocity: DVec3 },
    Caught { at: DVec3, along: DVec3 },
    Back { from: DVec3, done: f64 },
}

pub struct Hook {
    state: State,
    /// How much rope is out, once it's caught.
    length: f64,
    /// How its player swings; none while they stand.
    swing: Option<DVec3>,
    /// Rope reeled since it last creaked.
    reeled: f64,
}

/// Where the rope's held.
pub fn hand(eye: DVec3) -> DVec3 {
    eye - DVec3::Y * HAND
}

impl Hook {
    pub fn thrown(eye: DVec3, look: DVec3) -> Self {
        Self {
            state: State::Flying {
                at: eye,
                // (Up a little, so that it hits what's aimed at.)
                velocity: look * THROW + DVec3::Y * 40.0,
            },
            length: 0.0,
            swing: None,
            reeled: 0.0,
        }
    }

    pub fn caught(&self) -> Option<DVec3> {
        match self.state {
            State::Caught { at, .. } => Some(at),
            _ => None,
        }
    }

    pub fn is_back(&self) -> bool {
        matches!(self.state, State::Back { done, .. } if done >= 1.0)
    }

    /// Where it is, which way it points, and how much rope is out, for a
    /// hand at `hand`.
    pub fn shown(&self, hand: DVec3) -> (DVec3, DVec3, f64) {
        match self.state {
            State::Flying { at, velocity } => (at, velocity.normalize_or(DVec3::NEG_Z), 0.0),
            State::Caught { at, along } => (at, along, self.length),
            State::Back { from, done } => {
                let at = from.lerp(hand, done.min(1.0));
                (at, (from - hand).normalize_or(DVec3::NEG_Z), 0.0)
            }
        }
    }

    fn come_back(&mut self) {
        if let State::Flying { at, .. } | State::Caught { at, .. } = self.state {
            self.state = State::Back {
                from: at,
                done: 0.0,
            };
            self.swing = None;
        }
    }

    /// On through the air for `dt`, thrown by who's at `eye`.
    pub fn fly(&mut self, t: &Terrain, eye: DVec3, dt: f64, sounds: &mut Vec<(Sound, f32)>) {
        match &mut self.state {
            State::Flying { at, velocity } => {
                velocity.y -= DROP * dt;
                let go = *velocity * dt;
                let (far, way) = (go.length(), go.normalize_or(DVec3::NEG_Z));
                let hit = t.raycast_firm(*at, way, far).map(|h| h.2);
                let near = hit.unwrap_or(far);
                if t.raycast_constructs(*at, way, near).is_some() {
                    // It only holds on to what stays where it is.
                    sounds.push((Sound::Glance, 1.0));
                    self.come_back();
                } else if let Some(near) = hit {
                    let at = *at + way * near;
                    self.state = State::Caught { at, along: way };
                    self.length = at.distance(hand(eye)).max(SHORT);
                    sounds.push((Sound::Catch, 1.0));
                } else {
                    *at += go;
                    if at.distance(eye) > FAR {
                        self.come_back();
                    }
                }
            }
            State::Caught { at, along } => {
                // What it's caught on may be taken away.
                let from = *at - *along * 2.0;
                if t.raycast_firm(from, *along, 6.0).is_none() || at.distance(eye) > FAR * 1.2 {
                    self.come_back();
                }
            }
            State::Back { done, .. } => *done += dt / BACK,
        }
    }
}

impl Gear {
    /// One step with the hook caught: pulled along by its rope, or kept
    /// from going further than that lets one.
    pub(super) fn swing_step(
        &mut self,
        t: &Terrain,
        body: &mut Body,
        wants: &Wants,
        went: DVec3,
        dt: f64,
    ) -> bool {
        let Some(h) = &mut self.hook else {
            return false;
        };
        let Some(at) = h.caught() else {
            return false;
        };
        let off = at - hand(body.eye());
        if body.on_ground && h.swing.is_none() {
            if self.pressed[1] || off.length() > FAR {
                h.come_back();
                return false;
            }
            h.length = off.length().max(SHORT);
            if !self.right {
                return false;
            }
        }
        if wants.jump {
            let v = h.swing.unwrap_or(went + DVec3::Y * body.fall);
            self.momentum = v.with_y(0.0);
            body.fall = if h.length < 40.0 {
                v.y.max(0.0) + HOP
            } else {
                v.y
            };
            body.on_ground = false;
            h.come_back();
            return false;
        }

        let mut v = (h.swing).unwrap_or(went.with_y(0.0) + DVec3::Y * body.fall);
        let wet = physics::fluid(t, body.at).is_some();
        let weight = crate::camera::weight(body.at.min.y);
        v.y -= GRAVITY * weight * if wet { 0.2 } else { 1.0 } * dt;
        v += wants.way() * KICK * dt;
        v *= (-dt * if wet { WATER } else { DRAG }).exp();
        v = v.clamp_length_max(MOST);
        let mut reeling = 0.0;
        if self.right {
            // (Rope that's slack is taken in at once.)
            let to = (h.length.min(off.length()) - REEL * dt).max(SHORT);
            reeling = h.length - to;
            h.length = to;
        } else if self.left {
            let to = (h.length + PAY * dt).min(FAR);
            reeling = to - h.length;
            h.length = to;
        }
        h.reeled += reeling;
        if h.reeled > 210.0 {
            h.reeled = 0.0;
            self.sounds.push((Sound::Reel, 0.7));
        }

        // Where it'd go, but no further from the hook than the rope lets
        // it: pulled straight back in, and no faster outwards.
        let from = hand(body.eye());
        let mut to = from + v * dt;
        let out = to - at;
        if out.length() > h.length {
            let way = out.normalize();
            to = at + way * h.length;
            v -= way * v.dot(way).max(0.0);
            if self.right && h.length > SHORT {
                let inward = -v.dot(way);
                v -= way * (REEL - inward).max(0.0);
            }
        }
        let want = to - from;
        let (moved, blocked) = physics::sweep(t, body.at, want);
        body.at = body.at.translate(moved);

        // Up against something. Under a lip: out round it. At the top:
        // over it.
        let toward = axes(off.with_y(0.0));
        if self.right && (blocked != [false; 3] || h.length < 60.0) {
            for into in toward {
                let near = before(&body.at, into, 0.0, 20.0, 0.0, 0.0, 0.0);
                let gap = gap_before(t, &body.at, into, 20.0);
                if super::solid(t, &near)
                    && let Some((rise, over)) =
                        super::over_the_top(t, &body.at, into, gap, 56.0, Tool::Hook)
                    && body.at.min.y + rise > at.y - NEARLY
                {
                    self.mantle = Some(Mantle::new(body, rise, over, v.y));
                    h.come_back();
                    return true;
                }
            }
        }
        if blocked[1]
            && want.y > 0.0
            && let Some(way) = round_lip(t, &body.at)
        {
            let (aside, _) = physics::sweep(t, body.at, way * 120.0 * dt);
            body.at = body.at.translate(aside);
        }
        for a in 0..3 {
            if blocked[a] {
                v[a] = 0.0;
            }
        }
        body.fall = v.y;
        body.on_ground = blocked[1] && want.y < 0.0;
        if body.on_ground {
            // Down: on foot again.
            self.momentum = v.with_y(0.0);
            h.swing = None;
        } else {
            h.swing = Some(v);
        }
        ease(&mut self.sway, DVec3::ZERO, 8.0, dt);
        true
    }
}

/// How far `body` can go along `into` before something's in the way.
fn gap_before(t: &Terrain, body: &Aabb, into: DVec3, far: f64) -> f64 {
    physics::sweep(t, *body, into * far).0.length()
}

/// Which way out from under what's over `body` is nearest, if it's not
/// far.
fn round_lip(t: &Terrain, body: &Aabb) -> Option<DVec3> {
    let mut best: Option<(f64, DVec3)> = None;
    for way in [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z] {
        for k in 1..=6 {
            let out = k as f64 * 4.0;
            if best.is_some_and(|b| b.0 <= out) {
                break;
            }
            let (aside, hit) = physics::sweep(t, *body, way * out);
            if hit != [false; 3] {
                break;
            }
            let (up, _) = physics::sweep(t, body.translate(aside), DVec3::Y * 2.0);
            if up.y > 1.9 {
                best = Some((out, way));
                break;
            }
        }
    }
    best.map(|b| b.1)
}
