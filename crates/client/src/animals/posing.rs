//! Where an animal's parts are, from how it holds itself, how far through
//! its stride it is, and the time.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use brickstead_common::shape::Colour;

use super::*;
use crate::avatar::Model;
use brickstead_common::fauna::SPIN;

/// How long (seconds) one that's beaten takes to come apart.
const CRUMBLES: f64 = 1.2;
/// How large those in one piece are meshed: a stag wouldn't fit whole.
const WHOLE: f64 = 0.5;

/// How long (seconds) a fairy takes to turn head over heels.
const OVER: f64 = 0.8;

impl Animal {
    /// All of it as one of the `models`, if it's doing what those show.
    pub(super) fn stiff(&self, models: [usize; 2]) -> Option<Placed> {
        let h = &self.held;
        let odd = self.flies() || matches!(self.act, Act::Climb | Act::Dabble | Act::Rear);
        if odd || h.over > 0.1 {
            return None;
        }
        // (Birds sink where they sit.)
        let lies = h.hips < 0.6 || h.side.abs() > 0.5 || (!self.afloat && h.sink > 0.5);
        let grown = (self.age / GROW).clamp(0.05, 1.0);
        let size = self.size() * grown;
        let turn = DQuat::from_rotation_y(self.yaw) * DQuat::from_rotation_x(self.lean);
        let sunk = if self.afloat { h.sink * size } else { 0.0 };
        let at = self.at - DVec3::Y * sunk;
        let size = size / WHOLE;
        let at = at - turn * DVec3::splat(crate::avatar::MIDDLE_AT) * size;
        Some((models[lies as usize], at, size as f32, turn))
    }

    /// How what hangs in the air does, its body `pitch`ed: how far up it is,
    /// its pitch and its roll.
    fn hangs(&self, gait: Gait, mut pitch: f64) -> (f64, f64, f64) {
        let t = self.time;
        if gait == Gait::Hover {
            // Nose down, the faster it goes, and into its turns.
            let mut roll = (0.3 * self.turning).clamp(-0.45, 0.45);
            if self.act == Act::Flinch {
                roll += 0.5 * (t * 30.0).sin();
            }
            return (2.0 * (t * 1.9).sin(), -0.0016 * self.speed.min(200.0), roll);
        }
        if self.act == Act::Roll {
            // Once over, head first.
            pitch -= TAU * smooth((self.acting / OVER).min(1.0));
        }
        let rests = matches!(self.act, Act::Sit | Act::Sleep);
        let up = if rests { 0.0 } else { 3.5 * (t * 2.3).sin() };
        (up, pitch, (0.25 * self.turning).clamp(-0.6, 0.6))
    }

    /// Where its parts are now, added to `out`.
    pub(super) fn pose(&self, rig: &Rig, out: &mut Vec<Placed>) {
        let x = DQuat::from_rotation_x;
        let y = DQuat::from_rotation_y;
        let z = DQuat::from_rotation_z;
        let h = &self.held;
        let grown = (self.age / GROW).min(1.0);
        let size = rig.size * self.size() * (grown * (2.0 - grown)).max(0.05);
        let t = self.time;
        let step = |off: f64| self.stepped(off);
        let flies = self.flies();

        // The whole of it: which way it faces, and its body about its hips.
        let spun = if self.act == Act::Spin {
            // (Whole turns, so it's back where it was.)
            3.0 * TAU * (self.acting / SPIN).min(1.0)
        } else {
            0.0
        };
        let mut root = y(self.yaw + spun) * x(self.lean) * y(FRAC_PI_2 * h.edge);
        // On a slope its legs stay nearly upright, unless it's lying down.
        // Its feet would be off the ground so: it's that much lower.
        let upright = 0.75 * self.lean * ((h.hips - 0.4) / 0.5).clamp(0.0, 1.0);
        let upright = upright * (1.0 - h.side.abs());
        let mut aside = 0.0;
        let mut lift = -h.sink;
        let (mut pitch, mut roll, mut sway) = (h.pitch, 0.0, 0.0);
        let hips = turns_about(rig);
        match rig.gait {
            Gait::Beast => {
                lift += rig.leg * (h.hips - 1.0);
                lift -= rig.leg * (1.0 - upright.cos());
                let g = self.gallop * self.stride;
                // Up and down with its steps; rocking at a gallop.
                lift += self.stride * rig.leg * (0.03 * step(0.0).abs() + 0.16 * g * step(0.1));
                pitch += 0.16 * g * step(0.35);
                roll += 0.025 * self.stride * (1.0 - g) * step(0.0);
                if matches!(self.info.species, Species::Scarecrow | Species::Snowman) {
                    // On one leg, or none.
                    let hop = if self.act == Act::Crumble { 0.0 } else { 5.0 };
                    lift += hop * self.stride * step(0.0).abs();
                    roll += 0.09 * self.stride * step(0.0);
                }
                if self.info.species == Species::Rabbit {
                    lift += 0.9 * rig.leg * self.stride * step(0.0).abs();
                    if self.act == Act::Hide {
                        lift -= 5.0 * rig.leg * (self.acting / 0.35).min(1.0);
                    }
                }
                if self.act == Act::Pounce {
                    let p = (self.acting / LEAP).clamp(0.0, 1.0);
                    lift += 4.0 * p * (1.0 - p) * 1.6 * rig.leg;
                }
                if self.act == Act::Climb {
                    root = root * z(PI * self.down) * x(FRAC_PI_2);
                }
                // Over on its back, from side to side; lower, being only
                // as high as it's thick.
                roll += h.over * (PI + 0.35 * (t * 5.0).sin());
                lift -= h.over * (1.8 * rig.leg - rig.back);
                // On its side it's as high as it's wide, its legs out over
                // the ground, and all of it about where it stood.
                roll += h.side * FRAC_PI_2;
                let thick = self.info.species.body(Act::Idle, false);
                let thick = thick.map_or(0.3 * rig.leg, |b| b.half / rig.size);
                lift -= h.side.abs() * (rig.leg - thick);
                aside -= (rig.leg - 0.5 * rig.back) * h.side;
                if self.act == Act::Hop {
                    lift += 0.9 * rig.leg * self.hops();
                    roll += 0.2 * self.hops() * (t * 3.0).sin();
                }
                if self.act == Act::Shake {
                    roll += 0.22 * (t * 34.0).sin();
                }
                // Breathing, asleep above all.
                lift += 0.012 * rig.leg * (t * 1.6).sin();
            }
            Gait::Bird => {
                if flies {
                    roll = (0.35 * self.turning).clamp(-0.7, 0.7);
                    lift += 0.4 * (t * self.flaps() * TAU).cos();
                } else if self.info.species.swims() {
                    // A waddle, or a paddle.
                    let wide = match self.info.species {
                        _ if self.afloat => 0.03,
                        Species::Gull => 0.05,
                        _ => 0.14,
                    };
                    roll = wide * self.stride * step(0.0);
                    sway = 0.5 * roll;
                    if self.afloat {
                        pitch += 0.02 * (t * 1.3).sin();
                    }
                } else {
                    // Hops.
                    lift += 1.6 * self.stride * step(0.0).abs() * rig.leg * 0.5;
                }
            }
            Gait::Bug => {
                pitch = -0.1;
                if self.act == Act::Fly {
                    lift += 1.4 / size * (t * 5.0).sin();
                    roll = (0.2 * self.turning).clamp(-0.5, 0.5);
                }
            }
            Gait::Hover | Gait::Sprite => {
                let up;
                (up, pitch, roll) = self.hangs(rig.gait, pitch);
                lift += up;
            }
            Gait::Ball => {
                (pitch, roll) = self.rolls();
                if self.act == Act::Warn {
                    lift += 2.0 * (t * 21.0).sin().abs();
                }
            }
            // (A beehive hangs there, and a bath duck rolls on the water.)
            Gait::Still => roll = h.side,
        }
        let body = root * y(sway) * x(pitch) * z(roll);
        let place = |p: DVec3| {
            let turned = body * (p - hips);
            self.at + (root * (hips + DVec3::new(aside, lift, 0.0)) + turned) * size
        };

        out.extend(rig.parts.iter().enumerate().map(|(i, &(role, joint))| {
            // What goes round a cinder does so, further out as it winds up.
            let ring = matches!((rig.gait, role), (Gait::Hover, Role::Leg(_)));
            let round = y(t * (0.9 + 2.2 * h.open.max(0.0)));
            let joint = if ring {
                let d = joint - rig.parts[0].1;
                rig.parts[0].1 + round * (d * (1.0 + 0.7 * h.open))
            } else {
                joint
            };
            let mut at = place(joint);
            let mut scale = size;
            if rig.gait == Gait::Hover && i == 0 && rig.parts.len() > 3 {
                // (And it burns the brighter, or low.)
                scale *= 1.0 + 0.45 * h.open + 0.05 * (t * 23.0).sin();
            }
            let turn = match role {
                Role::Body => body,
                Role::Head => {
                    if self.info.young && rig.gait == Gait::Beast {
                        // Big heads, being little.
                        scale *= 1.32;
                    }
                    // It nods with its steps.
                    let nod = 0.05 * self.stride * step(0.25);
                    let shake = if self.act == Act::Shake {
                        z(0.35 * (t * 34.0 + 1.2).sin())
                    } else {
                        DQuat::IDENTITY
                    };
                    // Nearer level than its back is, on a slope: more
                    // so going down, when the ground's out of its way,
                    // and not when it's down to the ground.
                    let level = if self.lean > 0.0 { 0.4 } else { 0.7 };
                    let level = level * (1.0 + 2.0 * h.head).clamp(0.0, 1.0) * self.lean;
                    body * y(h.turn) * x(h.head + nod - level) * shake
                }
                Role::Leg(k) if ring => body * round * x(0.5 * k as f64 + 0.7 * t),
                Role::Leg(k) => self.leg(rig, k, (&root, &body), upright),
                Role::Tail => match rig.gait {
                    Gait::Bird => {
                        let fan = if flies { 0.0 } else { 0.25 * h.pitch };
                        body * y(0.1 * step(0.0) * self.stride) * x(fan)
                    }
                    _ => {
                        let wag = self.wags();
                        // (Level, whatever its body does, but for
                        // squirrels', which stand up from it.)
                        let level = if self.info.species == Species::Squirrel {
                            0.0
                        } else {
                            pitch
                        };
                        body * y(wag + h.wrap) * x(-h.tail - level)
                    }
                },
                Role::Wing(right) => body * self.wing(rig, right),
                Role::Claw(right) => body * self.claw(rig, right),
            };
            let mut turn = turn;
            if self.act == Act::Crumble {
                self.falls_apart(rig, &mut at, &mut turn, &mut scale);
            }
            // Meshed about their joints, in the middle of the mesh.
            at -= turn * DVec3::splat(crate::avatar::MIDDLE_AT) * scale;
            (rig.first + i, at, scale as f32, turn)
        }));
    }

    /// How a wing's turned from its body.
    fn wing(&self, rig: &Rig, right: bool) -> DQuat {
        let side = if right { 1.0 } else { -1.0 };
        let (beat, open) = (self.beat(), self.held.open);
        match rig.gait {
            // Together behind its back, and out.
            Gait::Sprite => DQuat::from_rotation_y(-side * beat),
            Gait::Bug => DQuat::from_rotation_z(side * beat),
            // Folded, it lies back along its side.
            _ => {
                let spread = DQuat::from_rotation_z(side * beat * open);
                folded(side).slerp(spread, open.clamp(0.0, 1.0))
            }
        }
    }

    /// How a claw is, or an arm.
    fn claw(&self, rig: &Rig, right: bool) -> DQuat {
        let x = DQuat::from_rotation_x;
        let y = DQuat::from_rotation_y;
        let z = DQuat::from_rotation_z;
        let (h, t) = (&self.held, self.time);
        let side = if right { 1.0 } else { -1.0 };
        match rig.gait {
            Gait::Hover => self.wand(),
            // The slabs over its heart.
            _ if self.info.species == Species::Colossus => y(-1.9 * side * h.open.clamp(0.0, 1.0)),
            // Out to its sides and up, in the sheet it's cut from; and one of
            // them folded down at somebody.
            _ if self.info.species == Species::Papercut => {
                let up = 0.1 + 0.03 * (t * 1.9 + side).sin() + 2.0 * h.open.max(0.0);
                let cut = if right { 1.5 } else { 0.3 };
                x(-cut * h.open.min(0.0)) * z(side * up)
            }
            // The halves of its lid.
            _ if self.info.species == Species::Snatchbox => z(-side * h.open),
            // They hang, reach for one, and come down from over its head.
            _ if self.info.species == Species::Wireman => {
                let sway = 0.06 * (t * 1.7 + side).sin();
                let up = if h.open > 0.0 { 2.1 } else { -0.4 };
                x(up * h.open + sway) * z(0.06 * side)
            }
            // Its arms are out for good: its rake goes back, and down.
            Gait::Beast => {
                let sway = 0.05 * (t * 1.3 + side).sin();
                z(sway) * y(side * -0.5 * h.open.min(0.0)) * x(h.open)
            }
            // Its arms, out to the sides.
            Gait::Sprite => {
                let wave = 0.12 * (t * 3.1 + side).sin() * h.front.min(1.0);
                z(side * (h.front + wave))
            }
            _ => {
                let snap = 0.12 * h.open * (t * 7.0 + side).sin();
                x(0.95 * h.open + snap) * y(side * 0.35 * h.open)
            }
        }
    }

    /// How a ball's turned, nose down and to the side: over and over as it
    /// goes for somebody, and swaying, dizzy, after it.
    fn rolls(&self) -> (f64, f64) {
        let t = self.time;
        match self.act {
            Act::Charge => (-self.phase * TAU, 0.0),
            Act::Warn => (0.12 * (t * 37.0).sin(), 0.2 * (t * 31.0).sin()),
            Act::Huddle => (0.25 * (t * 4.0).sin(), 0.35 * (t * 5.3).sin()),
            Act::Flinch => (0.5, 0.4 * (t * 30.0).sin()),
            _ => (
                0.25 * self.stride * self.stepped(0.0),
                0.03 * (t * 1.1).sin(),
            ),
        }
    }

    /// A part of one that's beaten, on its way off and down.
    fn falls_apart(&self, rig: &Rig, at: &mut DVec3, turn: &mut DQuat, scale: &mut f64) {
        let p = (self.acting / CRUMBLES).min(1.0);
        let out = (*at - self.at - DVec3::Y * 0.4 * rig.top).normalize_or(DVec3::Y);
        *at += (out.with_y(0.0) * 45.0 + DVec3::Y * 30.0) * p;
        at.y = (at.y - 110.0 * p * p).max(self.at.y + 2.0).min(at.y);
        *turn = DQuat::from_axis_angle(out.any_orthonormal_vector(), 2.6 * p) * *turn;
        *scale *= (1.0 - p * p).max(0.05);
    }

    /// The hand with the wand: up, round, and down at whoever it's for.
    fn wand(&self) -> DQuat {
        let up = self.held.open.max(0.0);
        let (s, c) = (self.time * 12.0).sin_cos();
        let round = 0.35 * up;
        DQuat::from_rotation_y(round * s) * DQuat::from_rotation_x(1.5 * up + round * c)
    }

    /// How far to one side a beast's tail is.
    fn wags(&self) -> f64 {
        let t = self.time;
        let species = self.info.species;
        match self.act {
            Act::Eat | Act::Bow | Act::Spar => 0.4 * (t * 9.0).sin(),
            Act::Stalk if species == Species::Cat || species.big_cat() => 0.4 * (t * 4.0).sin(),
            Act::Sleep | Act::Spray => 0.0,
            _ => 0.14 * (t * 1.7).sin() + 0.1 * self.stride * self.stepped(0.0),
        }
    }

    /// How far forward (1) or back a foot is that's `off` through a stride
    /// from the first.
    pub(super) fn stepped(&self, off: f64) -> f64 {
        ((self.phase + off) * TAU).sin()
    }

    /// How its leg `k` is turned, of one whose whole and whose body are
    /// turned so.
    pub(super) fn leg(
        &self,
        rig: &Rig,
        k: u8,
        (root, body): (&DQuat, &DQuat),
        upright: f64,
    ) -> DQuat {
        let h = &self.held;
        let step = |off: f64| self.stepped(off);
        let x = DQuat::from_rotation_x;
        let front = k < 2;
        match rig.gait {
            Gait::Sprite => {
                // A little kick, now one, now the other.
                let kick = 0.12 * (self.time * 3.4 + k as f64 * PI).sin();
                *body * x(h.back + kick * h.open)
            }
            Gait::Bird => {
                let off = if k == 2 { 0.0 } else { 0.5 };
                let paddle = if self.afloat { 0.9 } else { 0.55 };
                let hops = !self.info.species.swims();
                let swing = if hops { 0.0 } else { step(off) };
                if self.act == Act::Stamp {
                    let tread = (self.time * 11.0 + if k == 2 { 0.0 } else { PI }).sin();
                    *root * x(0.4 * tread)
                } else if self.flies() {
                    *body * x(h.back)
                } else {
                    *root * x(paddle * self.stride * swing + h.back)
                }
            }
            _ => {
                // Corner to corner at a walk; front and back at a gallop.
                let walk = step(if k == 0 || k == 3 { 0.0 } else { 0.5 });
                let run = step(match k {
                    0 => 0.0,
                    1 => 0.09,
                    2 => 0.5,
                    _ => 0.58,
                });
                let g = self.gallop;
                let wide = (0.42 + 0.33 * g) * self.stride;
                let swing = wide * (walk * (1.0 - g) + run * g);
                let own = if front { h.front } else { h.back };
                if self.info.species == Species::Papercut {
                    // (It doesn't bend but in its sheet.)
                    return *root * DQuat::from_rotation_z(0.7 * swing);
                }
                if self.act == Act::Climb {
                    return *body * x(own + 1.2 * swing);
                }
                if h.over > 0.5 {
                    // In the air, every one for itself.
                    return *body * x(own + 0.45 * (self.time * 8.0 + 1.9 * k as f64).sin());
                }
                if h.side.abs() > 0.5 {
                    return *body * x(own + 0.12 * (k % 2) as f64);
                }
                if self.act == Act::Spar && front {
                    let jab = (self.time * 11.0 + k as f64 * PI).sin();
                    return *root * x(own + 0.55 * jab - upright);
                }
                if self.act == Act::Spin && self.acting < SPIN {
                    let trots = (self.time * 16.0 + k as f64 * FRAC_PI_2 * 3.0).sin();
                    return *root * x(0.4 * trots - upright);
                }
                if self.act == Act::Swat && k == 0 {
                    // Out, and back.
                    let out = (self.time * 5.5).sin().max(-0.3);
                    return *root * x(0.75 + 0.75 * out - upright);
                }
                // From straight down, however its body's tilted; sideways
                // it goes with that. On a slope they're nearer upright.
                *root * x(own + swing - upright)
            }
        }
    }

    /// A bird in the air. (Beasts that pounce or flee aren't.)
    pub(super) fn flies(&self) -> bool {
        matches!(self.act, Act::Fly | Act::Flee | Act::Pounce)
    }

    /// Wingbeats a second.
    pub(super) fn flaps(&self) -> f64 {
        // (A gull in a hurry.)
        if self.info.species == Species::Gull && self.act == Act::Flee {
            return 4.0;
        }
        self.info.species.ways().flaps
    }

    /// How far up its wings are now.
    pub(super) fn beat(&self) -> f64 {
        let t = self.time;
        let s = (t * self.flaps() * TAU).sin();
        match self.info.species {
            Species::Bee if self.act == Act::Fly => 0.35 + 0.75 * s,
            Species::Bee => -0.1,
            // Together over its back, and slowly open and shut, at rest.
            Species::Butterfly if self.act != Act::Fly => 0.9 + 0.55 * (t * 1.4).sin(),
            Species::Butterfly => 0.35 + 0.95 * s,
            Species::Moth if self.act != Act::Fly => 0.12 + 0.1 * (t * 1.1).sin(),
            Species::Moth => 0.25 + 0.85 * s,
            Species::Fairy => match self.act {
                Act::Sleep => 1.25,
                Act::Sit => 0.75 + 0.4 * (t * 1.3).sin(),
                _ => 0.45 + 0.5 * s,
            },
            // A bout of beating, then a glide.
            Species::Crow if (t * 0.35).fract() > 0.8 => 0.1,
            Species::Parrot if (t * 0.45).fract() > 0.7 => 0.12,
            // On stiff wings most of the way, a few slow beats between.
            Species::Gull if self.act == Act::Fly => {
                let k = (t * 0.17).fract();
                let beats = (8.0 * k).min(8.0 * (0.36 - k)).clamp(0.0, 1.0);
                0.14 + 0.03 * (t * 0.9).sin() + 0.6 * beats * s
            }
            Species::Gull if self.act == Act::Pounce => 0.35,
            Species::Songbird if (t * 1.3).fract() > 0.72 => 0.0,
            _ => 0.12 + 0.75 * s,
        }
    }
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// How a folded wing lies: along the body, its flat to the side, front edge
/// up.
fn folded(side: f64) -> DQuat {
    // What points out goes back, what points ahead goes up.
    let m = glam::DMat3::from_cols(DVec3::Z * side, DVec3::NEG_X * side, DVec3::NEG_Y);
    let q = DQuat::from_mat3(&m);
    // Its tip a little up and in.
    DQuat::from_rotation_y(side * 0.12) * q
}

/// Models of all of one of `species`, standing and lying down, of its parts'
/// meshes; without what's too small to be seen from as far off as they're
/// for. None for those that always move.
pub(super) fn in_one_piece(
    species: Species,
    rig: &Rig,
    parts: &[SectionMesh],
) -> Option<[SectionMesh; 2]> {
    // (Nor of one that wouldn't fit even so: there's never more than one.)
    if rig.top > 100.0 {
        return None;
    }
    let lies = match rig.gait {
        Gait::Beast => Act::Sleep,
        Gait::Bird => Act::Sit,
        _ => return None,
    };
    Some([Act::Idle, lies].map(|act| {
        let info = Info {
            id: 0,
            species,
            variant: 0,
            young: false,
            bond: Bond::Wild,
            grade: 0,
            name: None,
        };
        let mut a = Animal::new(info, 0, &Place::new(DVec3::ZERO, 0.0, 0.0, act, false));
        a.age = 2.0 * GROW;
        a.held = a.hold(rig);
        let mut placed = Vec::new();
        a.pose(rig, &mut placed);
        let mut all = Model::default();
        for (part, at, size, turn) in placed {
            for q in &parts[part - rig.first].free {
                let corners = q.corners.map(|c| {
                    let c = [c, c >> 10, c >> 20].map(|c| (c & 1023) as f64);
                    let c = DVec3::from_array(c) * (size * crate::avatar::SCALE) as f64;
                    ((at + turn * c) * WHOLE).as_vec3()
                });
                let (lo, hi) = (corners.into_iter())
                    .fold((corners[0], corners[0]), |(lo, hi), c| {
                        (lo.min(c), hi.max(c))
                    });
                if (hi - lo).max_element() as f64 > 0.05 * WHOLE * rig.top {
                    all.quad(corners, Colour(q.colour_edges as _));
                }
            }
        }
        all.0
    }))
}

/// What a body turns and tips about.
fn turns_about(rig: &Rig) -> DVec3 {
    match rig.gait {
        Gait::Beast => DVec3::new(0.0, rig.leg, rig.hips.1),
        Gait::Bird => DVec3::new(0.0, rig.leg + 3.0, 0.0),
        Gait::Ball => DVec3::new(0.0, rig.leg, 0.0),
        Gait::Sprite => DVec3::new(0.0, rig.leg, 0.0),
        _ => DVec3::ZERO,
    }
}
