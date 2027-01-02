//! How an animal holds itself, doing what it does.

use std::f64::consts::{PI, TAU};

use super::kinds::Ways;

use super::*;
use crate::sound::BARK_EVERY;
use brickstead_common::fauna::SPIN;

/// How long (seconds) one that strikes is about it, and from one of a crow's
/// caws to the next.
const BLOW: f64 = 0.6;
const CAW_EVERY: f64 = 0.45;

pub(super) trait Gaited {
    /// It moves in its own way in this, whatever its speed.
    fn has_its_own_gait(self) -> bool;
}

impl Gaited for Act {
    fn has_its_own_gait(self) -> bool {
        use Act::*;
        matches!(
            self,
            Pounce | Warn | Climb | Stalk | Roll | Bow | Shake | Strike | Stamp | Spray | Curl
        ) || matches!(self, Cast | Smash | Flinch | Crumble | Spar | Spin | Hop)
    }
}

/// How an animal holds itself: angles in radians, up and forward positive.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Held {
    /// How high its hips are, of standing.
    pub hips: f64,
    /// Its body, head and tail.
    pub pitch: f64,
    pub head: f64,
    pub turn: f64,
    pub tail: f64,
    /// Its front and back legs, from straight down.
    pub front: f64,
    pub back: f64,
    /// Its wings spread, or claws up, 0 to 1.
    pub open: f64,
    /// How far (units) it's sunk into the ground or the water.
    pub sink: f64,
    /// How far over on its back it is, 0 to 1.
    pub over: f64,
    /// And on its side: -1 to 1, its left up or its right.
    pub side: f64,
    /// How far its tail's wrapped round it, to one side.
    pub wrap: f64,
    /// How far it's turned edge on, if it's flat: 0 to 1.
    pub edge: f64,
}

impl Held {
    pub fn ease(&mut self, to: Held, k: f64) {
        for (v, to) in [
            (&mut self.hips, to.hips),
            (&mut self.pitch, to.pitch),
            (&mut self.head, to.head),
            (&mut self.turn, to.turn),
            (&mut self.tail, to.tail),
            (&mut self.front, to.front),
            (&mut self.back, to.back),
            (&mut self.open, to.open),
            (&mut self.sink, to.sink),
            (&mut self.over, to.over),
            (&mut self.side, to.side),
            (&mut self.wrap, to.wrap),
            (&mut self.edge, to.edge),
        ] {
            *v += (to - *v) * k;
        }
    }
}

/// How one lies asleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Nap {
    Belly,
    /// Its nose to its flank and its tail round it.
    Curled,
    Side,
}

/// How long (seconds) a hop takes, and how many there are to a time.
const HOP: f64 = 0.5;
const HOPS: f64 = 3.0;

impl Animal {
    /// How it lies this time, and to which side (1 or -1): each has its own
    /// ways, and not the same every night.
    pub(super) fn nap(&self) -> (Nap, f64) {
        use Species::*;
        let drawn =
            (self.info.id as u32 ^ self.naps.wrapping_mul(0x9e37)).wrapping_mul(0x9e37_79b1);
        let way = if drawn >> 30 & 1 == 0 { 1.0 } else { -1.0 };
        let species = self.info.species;
        let nap = match (species, drawn >> 16 & 7) {
            (Rabbit | Squirrel, _) => Nap::Belly,
            // (Up again in no time, if need be.)
            (_, k) if species.hoofed() => [Nap::Belly, Nap::Curled][usize::from(k > 3)],
            (Bear, 0..=4) | (_, 0..=2) => Nap::Side,
            (_, 3..=5) if !species.big_cat() => Nap::Curled,
            _ => Nap::Belly,
        };
        (nap, way)
    }

    /// How far off the ground it is, hopping, 0 to 1.
    pub(super) fn hops(&self) -> f64 {
        let k = self.acting / HOP;
        if k > HOPS {
            return 0.0;
        }
        let p = k.fract();
        4.0 * p * (1.0 - p)
    }

    /// How it should hold itself, doing what it does.
    pub(super) fn hold(&self, rig: &Rig) -> Held {
        let t = self.time;
        // Looking about: a glance now one way, now the other.
        let glance = (0.9 * (t * 0.7).sin() + 0.5 * (t * 1.9).sin()).clamp(-0.8, 0.8);
        let glance = if glance.abs() < 0.45 { 0.0 } else { glance };
        let stand = Held {
            hips: 1.0,
            turn: 0.35 * glance * (1.0 - self.stride),
            ..Held::default()
        };
        match rig.gait {
            Gait::Beast => {
                let Ways { reach, tail, .. } = self.info.species.ways();
                let edge = self.is_edge_on() as u8 as f64;
                let stand = Held {
                    tail,
                    edge,
                    ..stand
                };
                Beast {
                    a: self,
                    rig,
                    stand,
                    glance,
                    reach,
                    at_ease: tail,
                }
                .held()
            }
            Gait::Bird => self.hold_bird(rig, stand, glance),
            Gait::Sprite => self.hold_fairy(rig, stand, glance),
            // (How far out what goes round it is, or how high its wand.)
            Gait::Hover => Held {
                open: match self.act {
                    Act::Cast => 1.0,
                    Act::Huddle => -0.45,
                    _ => 0.0,
                },
                sink: if self.act == Act::Huddle { 6.0 } else { 0.0 },
                ..stand
            },
            _ if self.info.species == Species::BathDuck => self.hold_bath_duck(stand),
            _ => stand,
        }
    }

    /// It rides high, looking straight before it; tips over, its tail up;
    /// leaps; and rolls about, dizzy.
    fn hold_bath_duck(&self, stand: Held) -> Held {
        let slow = |every: f64| self.slow(every);
        let float = Held {
            turn: 0.0,
            pitch: 0.03 * slow(3.1),
            side: 0.04 * slow(4.3),
            sink: 7.0 - 0.6 * slow(3.7),
            ..stand
        };
        match self.act {
            Act::Dabble => Held {
                pitch: -1.15,
                head: -0.3,
                ..float
            },
            // (It looks up at one, its eyes just out.)
            Act::Hide => Held {
                head: 0.25,
                ..float
            },
            Act::Pounce => Held {
                pitch: 0.55,
                head: -0.2,
                sink: -26.0,
                ..float
            },
            Act::Huddle => Held {
                pitch: 0.16 * slow(0.9),
                side: 0.3 * slow(1.3),
                head: 0.2 * slow(0.7),
                ..float
            },
            Act::Flinch => Held {
                pitch: 0.35,
                side: 0.25 * slow(0.2),
                ..float
            },
            _ => float,
        }
    }

    /// Whether it's flat, and keeps its edge to whoever it goes for: all but
    /// when it's at them, or struck.
    fn is_edge_on(&self) -> bool {
        use Act::{Crumble, Flinch, Huddle, Strike, Warn};
        self.info.species == Species::Papercut
            && !matches!(self.act, Warn | Strike | Huddle | Flinch | Crumble)
    }

    /// To and fro, once in `every` seconds.
    fn slow(&self, every: f64) -> f64 {
        (self.time * TAU / every).sin()
    }

    /// (`front` is how far out its arms are, `back` how far forward its
    /// legs.)
    fn hold_fairy(&self, rig: &Rig, stand: Held, glance: f64) -> Held {
        let fast = (self.speed / 150.0).min(1.0);
        let up = (self.climb / 160.0).clamp(-0.5, 0.5);
        let stand = Held {
            turn: 0.6 * glance,
            front: 0.45,
            back: 0.1,
            open: 1.0,
            ..stand
        };
        match self.act {
            Act::Fly | Act::Flee => Held {
                // Leaning into it, its legs trailing, and looking ahead.
                pitch: -1.05 * fast + 0.3 * up,
                head: 0.8 * fast,
                turn: 0.4 * glance * (1.0 - fast),
                front: 0.7 + 0.7 * fast + up.max(0.0),
                back: -0.25 * fast,
                ..stand
            },
            Act::Sit => Held {
                // On the edge of a flower, dangling its legs.
                sink: rig.leg * 0.36,
                front: 0.3,
                back: 1.2 + 0.15 * self.slow(1.6),
                open: 0.0,
                ..stand
            },
            Act::Sleep => Held {
                sink: rig.leg * 0.36,
                pitch: -0.12,
                head: -0.45 + 0.03 * self.slow(4.0),
                turn: 0.25,
                front: 0.1,
                back: 1.35,
                open: 0.0,
                ..stand
            },
            // A curtsy, in the air.
            Act::Bow => {
                let k = (self.acting / 1.1).min(1.0) * PI;
                Held {
                    pitch: -0.55 * k.sin(),
                    head: -0.2 * k.sin(),
                    turn: 0.0,
                    front: 0.45 + 0.9 * k.sin(),
                    back: 0.45 * k.sin(),
                    ..stand
                }
            }
            Act::Roll => Held {
                front: 2.2,
                back: 0.6,
                turn: 0.0,
                ..stand
            },
            // Its head on one side.
            Act::Alert => Held {
                head: -0.1,
                turn: 0.35 * self.slow(3.7),
                front: 0.35,
                ..stand
            },
            _ => stand,
        }
    }

    fn hold_bird(&self, rig: &Rig, stand: Held, glance: f64) -> Held {
        let slow = |every: f64| self.slow(every);
        let ways = self.info.species.ways();
        let up = ways.upright;
        let stand = Held {
            pitch: up,
            head: -up,
            turn: 0.9 * glance * (1.0 - self.stride),
            ..stand
        };
        let float = if self.afloat { ways.draught } else { 0.0 };
        let held = match self.act {
            // Down after a fish, wings half shut.
            Act::Pounce => Held {
                pitch: -0.85,
                head: 0.25,
                turn: 0.0,
                open: 0.45,
                front: -1.3,
                back: -1.3,
                ..stand
            },
            // Off with what I've found! Or with you.
            Act::Warn => Held {
                pitch: up - 0.2,
                head: 0.15,
                turn: 0.0,
                open: 0.6,
                ..stand
            },
            // Treading, and watching what comes up.
            Act::Stamp => Held {
                pitch: up - 0.2,
                head: -0.45,
                turn: 0.0,
                ..stand
            },
            Act::Fly | Act::Flee => Held {
                pitch: 0.08,
                head: -0.05,
                turn: 0.0,
                open: 1.0,
                front: -1.3,
                back: -1.3,
                ..stand
            },
            Act::Forage | Act::Eat => {
                // A few pecks, then up for a look.
                let peck = (self.time * 1.1).fract();
                let k = if peck < 0.65 {
                    0.75 + 0.25 * slow(0.28)
                } else {
                    0.0
                };
                Held {
                    pitch: up - (0.55 + up) * k,
                    head: -up - 0.6 * k,
                    turn: 0.0,
                    ..stand
                }
            }
            // Up on end, only the tail showing.
            Act::Dabble => Held {
                pitch: -1.35 + 0.08 * slow(0.9),
                head: -0.3,
                turn: 0.0,
                sink: 1.5,
                ..stand
            },
            Act::Wash => Held {
                head: -up - 0.45 + 0.15 * slow(0.5),
                turn: 2.0,
                open: 0.12 + 0.08 * slow(0.5),
                ..stand
            },
            Act::Sleep => Held {
                // Beak in its feathers.
                turn: 2.5,
                head: -up - 0.35,
                sink: if self.afloat { 0.0 } else { 0.6 * rig.leg },
                ..stand
            },
            Act::Sit => Held {
                sink: if self.afloat { 0.0 } else { 0.75 * rig.leg },
                ..stand
            },
            Act::Huddle => Held {
                // Its head in its shoulders, all puffed up.
                sink: 0.6 * rig.leg,
                head: -up - 0.5,
                turn: 0.0,
                open: 0.1,
                ..stand
            },
            Act::Shake => Held {
                open: 0.3 + 0.2 * slow(0.12),
                ..stand
            },
            Act::Bark => {
                // Bowing with every caw, its wings a little out.
                let k = (self.acting / CAW_EVERY).fract();
                let caw = if self.acting < 3.0 * CAW_EVERY {
                    (1.0 - k / 0.75).max(0.0)
                } else {
                    0.0
                };
                Held {
                    pitch: up - 0.6 * caw,
                    head: -up + 0.75 * caw,
                    turn: 0.0,
                    open: 0.22 * caw,
                    ..stand
                }
            }
            Act::Alert => Held {
                pitch: up + 0.12,
                ..stand
            },
            _ => stand,
        };
        Held {
            sink: held.sink + float,
            ..held
        }
    }
}

/// A beast, to be held somehow.
struct Beast<'a> {
    a: &'a Animal,
    rig: &'a Rig,
    /// How it stands, where it looks, and its ways.
    stand: Held,
    glance: f64,
    reach: f64,
    at_ease: f64,
}

impl Beast<'_> {
    fn held(&self) -> Held {
        let a = self.a;
        if a.info.species.hostile()
            && let Some(held) = self.fighting()
        {
            return held;
        }
        if a.stride > 0.5 && !a.act.has_its_own_gait() {
            return self.running();
        }
        (self.resting())
            .or_else(|| self.feeding())
            .or_else(|| self.playing())
            .or_else(|| self.roused())
            .unwrap_or(self.stand)
    }

    /// How a foe shows what's coming, and takes what comes.
    fn fighting(&self) -> Option<Held> {
        let Self { stand, .. } = *self;
        let a = self.a;
        let species = a.info.species;
        let hulk = matches!(species, Species::Wrecker | Species::Colossus);
        let raking = matches!(species, Species::Scarecrow | Species::Wireman);
        Some(match a.act {
            // Up on its toes, its rake behind it; and down with it.
            Act::Warn if raking => Held {
                pitch: 0.16,
                head: 0.1 + 0.05 * a.slow(0.13),
                turn: 0.0,
                open: 1.25,
                ..stand
            },
            Act::Strike if raking => Held {
                pitch: -0.4,
                head: 0.2,
                turn: 0.0,
                open: -1.5,
                ..stand
            },
            Act::Stalk if raking => Held {
                pitch: -0.12,
                turn: 0.0,
                open: 0.35,
                ..stand
            },
            // What it throws, up over its head; and off with it.
            Act::Cast => Held {
                pitch: 0.18,
                front: 2.6,
                head: 0.1,
                turn: 0.0,
                ..stand
            },
            Act::Strike if matches!(species, Species::Snowman | Species::Colossus) => Held {
                pitch: -0.28,
                front: 1.1,
                turn: 0.0,
                ..stand
            },
            Act::Huddle if species == Species::Colossus => Held {
                hips: 0.86,
                pitch: 0.12,
                front: -0.35,
                back: 0.25,
                head: -0.45 + 0.05 * a.slow(1.4),
                turn: 0.0,
                open: 1.0,
                ..stand
            },
            // Turned from the light, its head down.
            Act::Huddle if species == Species::Grin => Held {
                pitch: -0.34 + 0.03 * a.slow(0.23),
                head: -0.7 + 0.05 * a.slow(0.17),
                turn: 0.5,
                ..stand
            },
            // Bent down for more snow.
            Act::Huddle if species == Species::Snowman => Held {
                pitch: -0.42 + 0.06 * a.slow(0.8),
                front: 0.9 + 0.3 * a.slow(0.8),
                head: -0.3,
                turn: 0.0,
                sink: 1.0,
                ..stand
            },
            // Down on its forelegs, shaking, before it leaps.
            Act::Warn if !hulk => Held {
                hips: 0.8,
                pitch: -0.3,
                front: 0.95,
                back: 0.5,
                head: 0.45 + 0.06 * a.slow(0.11),
                turn: 0.0,
                tail: 1.0,
                ..stand
            },
            Act::Smash => {
                // Both arms up over its head; and down.
                let down = a.arms_up();
                let up = (a.acting / (0.75 * down)).min(1.0);
                if a.acting < down {
                    Held {
                        pitch: 0.55 * up,
                        front: 2.7 * up,
                        head: 0.3 * up,
                        turn: 0.0,
                        ..stand
                    }
                } else {
                    Held {
                        hips: 0.85,
                        pitch: -0.35,
                        front: 0.75,
                        head: -0.4,
                        turn: 0.0,
                        ..stand
                    }
                }
            }
            _ if species == Species::Snatchbox => return self.boxed(),
            // Unfolded, both arms up; down with one; and folding up again.
            Act::Warn if species == Species::Papercut => Held {
                head: 0.05 * a.slow(0.09),
                turn: 0.0,
                open: 1.0,
                ..stand
            },
            Act::Strike if species == Species::Papercut => Held {
                pitch: -0.35,
                turn: 0.0,
                open: -1.0,
                ..stand
            },
            Act::Huddle if species == Species::Papercut => Held {
                pitch: -0.25 + 0.05 * a.slow(0.5),
                head: -0.5,
                turn: 0.0,
                ..stand
            },
            Act::Flinch => Held {
                pitch: 0.35,
                head: 0.5,
                turn: 0.5,
                front: 0.6,
                back: -0.3,
                ..stand
            },
            Act::Crumble => Held {
                hips: 0.4,
                front: 1.2,
                back: -1.2,
                head: -0.6,
                ..stand
            },
            _ => return None,
        })
    }

    /// How a snatchbox is: shut, its legs in; its lid rattling; wide open;
    /// or panting, with what it's got sticking out of it.
    fn boxed(&self) -> Option<Held> {
        let Self { a, stand, .. } = *self;
        let ajar = 0.75 * f64::from(a.info.variant);
        let stand = Held {
            open: ajar + 0.12 * a.stride * a.slow(0.16).abs(),
            turn: 0.0,
            ..stand
        };
        Some(match a.act {
            Act::Curl => Held {
                hips: 0.0,
                open: ajar,
                ..stand
            },
            Act::Warn => Held {
                hips: 0.55,
                pitch: 0.12,
                open: ajar.max(0.3) + 0.28 * a.slow(0.12),
                ..stand
            },
            Act::Strike => Held {
                pitch: -0.45,
                open: 2.0,
                ..stand
            },
            Act::Huddle => Held {
                hips: 0.35,
                open: ajar.max(0.3) + 0.25 * a.slow(0.45),
                ..stand
            },
            Act::Flinch | Act::Crumble => return None,
            Act::Stalk => Held {
                hips: 0.85,
                ..stand
            },
            _ => stand,
        })
    }

    /// Between its front and its back legs.
    fn between(&self) -> f64 {
        (self.rig.hips.1 - self.rig.hips.0).max(1.0)
    }

    /// Its hips down to `low` of standing, and its front feet still on the
    /// ground.
    fn sat(&self, low: f64) -> Held {
        let leg = self.rig.leg;
        Held {
            hips: low,
            pitch: ((1.0 - low) * leg / self.between()).clamp(-1.0, 1.0).asin(),
            back: low.clamp(0.0, 1.0).acos(),
            // (Its legs lie on the ground, not half in it.)
            sink: -0.12 * leg,
            tail: match self.a.info.species {
                Species::Squirrel => 0.45,
                _ => 0.1 - 0.2 * low,
            },
            ..self.stand
        }
    }

    /// Stretched out, tail behind.
    fn running(&self) -> Held {
        let Self {
            a, stand, at_ease, ..
        } = *self;
        let species = a.info.species;
        Held {
            head: match species {
                // Antlers first.
                Species::Deer | Species::Unicorn if a.act == Act::Charge => -0.95,
                Species::Deer | Species::Unicorn => -0.35 * a.gallop - 0.1,
                _ if a.act == Act::Charge => -0.3,
                _ => -0.1,
            },
            turn: 0.0,
            tail: match (a.act, species) {
                // A deer's white flag goes up: danger! Others tuck
                // theirs in.
                (Act::Flee, Species::Deer) => 1.1,
                // (A cheetah steers with its.)
                // And a unicorn's streams behind it.
                (_, Species::Unicorn) => -0.8 + 0.75 * a.gallop + 0.08 * a.slow(0.5),
                (_, Species::Cheetah) => -0.1 + 0.25 * a.slow(0.6),
                (Act::Flee, _) => at_ease - 0.35,
                _ => at_ease * (1.0 - 0.8 * a.gallop),
            },
            ..stand
        }
    }

    /// Lying, sitting or asleep.
    fn resting(&self) -> Option<Held> {
        let Self {
            stand,
            reach,
            at_ease,
            ..
        } = *self;
        let (a, rig, glance) = (self.a, self.rig, self.glance);
        let species = a.info.species;
        let slow = |every: f64| a.slow(every);
        let sit = |low: f64| self.sat(low);
        let ball = Held {
            // Down on its belly, its head tucked right in: only spines to be
            // seen.
            hips: 0.12,
            front: 1.45,
            back: 1.45,
            head: -3.0,
            sink: -0.15 * rig.leg,
            turn: 0.0,
            tail: 0.0,
            ..stand
        };
        Some(match a.act {
            Act::Curl => ball,
            Act::Sleep if species == Species::Hedgehog => ball,
            Act::Sleep => {
                let low = Held {
                    hips: if species.hoofed() { 0.32 } else { 0.4 },
                    front: 1.3,
                    back: 1.25,
                    head: 0.55 * reach.max(-1.1) + 0.03 * slow(4.0),
                    turn: 0.75,
                    tail: at_ease * 0.5,
                    ..stand
                };
                let (nap, way) = a.nap();
                match nap {
                    Nap::Belly => low,
                    Nap::Curled => Held {
                        turn: 2.2 * way,
                        wrap: -2.0 * way,
                        ..low
                    },
                    Nap::Side => Held {
                        // (A paw goes now and then: it dreams.)
                        front: 0.5 + 0.08 * slow(0.4) * slow(7.0).max(0.0),
                        back: -0.4,
                        head: -0.1 + 0.02 * slow(4.0),
                        turn: 0.15 * way,
                        tail: 0.0,
                        side: way,
                        ..stand
                    },
                }
            }
            Act::Sit if species == Species::Squirrel => Held {
                // Upright, with something between its paws.
                pitch: 0.95,
                front: 1.35 + 0.1 * slow(0.3),
                head: -0.75 + 0.06 * slow(0.3),
                back: 1.2,
                hips: 0.5,
                tail: 0.75,
                ..stand
            },
            Act::Sit if species.hoofed() => Held {
                hips: 0.34,
                front: 1.25,
                back: 1.2,
                turn: 0.5 * glance,
                ..stand
            },
            Act::Sit if species == Species::Rabbit => Held {
                // A loaf of it, on all fours.
                hips: 0.75,
                front: 0.7,
                back: 0.7,
                sink: -0.3 * rig.leg,
                turn: 0.5 * glance,
                ..stand
            },
            Act::Sit => Held {
                head: -0.35,
                turn: 0.6 * glance,
                ..sit(0.3)
            },
            Act::Wash => match species {
                Species::Raccoon => Held {
                    // Its paws in the water.
                    head: -0.55,
                    front: 0.35 + 0.3 * slow(0.5),
                    pitch: -0.12,
                    ..stand
                },
                // Licking a side.
                _ => Held {
                    head: -0.75 + 0.18 * slow(0.6),
                    turn: 0.95,
                    ..sit(0.3)
                },
            },
            Act::Huddle if species.hoofed() => Held {
                hips: 0.34,
                front: 1.25,
                back: 1.2,
                head: -0.75 + 0.02 * slow(2.2),
                turn: 0.0,
                tail: -1.0,
                ..stand
            },
            Act::Huddle => Held {
                // Hunched up, nose to its chest.
                head: -0.7 + 0.02 * slow(0.25),
                turn: 0.0,
                tail: -0.1,
                ..sit(0.42)
            },
            Act::Howl => Held {
                head: 0.62 + 0.05 * slow(1.7),
                turn: 0.0,
                ..sit(0.3)
            },
            Act::Bark => {
                // Its head thrown up at each of three yaps (`Sound::Bark`), or
                // held up for one scream.
                let k = (a.acting / BARK_EVERY).fract();
                let yap = if a.screams {
                    (3.0 * (1.0 - a.acting / SCREAM)).clamp(0.0, 1.0)
                } else if a.acting < 3.0 * BARK_EVERY {
                    (1.0 - k / 0.7).max(0.0)
                } else {
                    0.0
                };
                Held {
                    head: -0.3 + 0.42 * yap,
                    turn: 0.0,
                    ..sit(0.3)
                }
            }
            _ => return None,
        })
    }

    /// Busy with its food, or after it.
    fn feeding(&self) -> Option<Held> {
        let Self {
            stand,
            reach,
            at_ease,
            ..
        } = *self;
        let a = self.a;
        let species = a.info.species;
        let slow = |every: f64| a.slow(every);
        let sit = |low: f64| self.sat(low);
        Some(match a.act {
            Act::Forage => Held {
                // Down, nibbling, and now and then along the ground.
                head: reach + 0.07 * slow(0.55),
                turn: 0.25 * slow(4.7),
                pitch: if species.hoofed() { -0.06 } else { 0.0 },
                ..stand
            },
            Act::Eat => Held {
                head: 0.35 * reach + 0.1 * slow(0.4),
                turn: 0.0,
                tail: at_ease + 0.3 + 0.12 * slow(0.6),
                ..stand
            },
            Act::Drink => Held {
                // Down to the water, and hardly moving but for its tongue.
                head: 1.12 * reach + 0.025 * slow(0.35),
                pitch: if species.hoofed() { -0.14 } else { -0.1 },
                front: 0.12,
                turn: 0.0,
                ..stand
            },
            Act::Stalk => Held {
                // Flat to the ground, eyes ahead, its tail straight out.
                hips: 0.6,
                front: 0.95,
                back: 0.95,
                head: -0.12,
                tail: -0.2 + 0.1 * slow(0.8),
                turn: 0.0,
                ..stand
            },
            Act::Swat if species == Species::Bear => Held {
                // Up to its wrists in the river, eyes on the fish.
                pitch: -0.14,
                head: -0.5 + 0.08 * slow(1.1),
                turn: 0.2 * slow(1.7),
                ..stand
            },
            Act::Swat => Held {
                head: -0.45 + 0.1 * slow(0.6),
                turn: -0.15,
                tail: 0.3 * slow(0.9),
                ..sit(0.6)
            },
            Act::Pounce => {
                let p = (a.acting / LEAP).clamp(0.0, 1.0);
                Held {
                    pitch: 0.75 * (1.0 - 2.0 * p),
                    head: -0.5 * p,
                    front: 0.9,
                    back: -0.9 + 1.4 * p,
                    tail: 0.3,
                    ..stand
                }
            }
            _ => return None,
        })
    }

    /// At ease, or at play.
    fn playing(&self) -> Option<Held> {
        let Self { stand, at_ease, .. } = *self;
        let (a, rig) = (self.a, self.rig);
        let slow = |every: f64| a.slow(every);
        Some(match a.act {
            Act::Idle => Held {
                head: 0.04 * slow(3.0),
                ..stand
            },
            Act::Bow => {
                // Its chest down on its front legs, its rump up.
                let pitch: f64 = -0.42;
                let low = rig.leg + self.between() * pitch.sin();
                Held {
                    pitch,
                    front: (low / rig.leg).clamp(0.1, 1.0).acos(),
                    back: -0.12,
                    head: 0.55,
                    turn: 0.0,
                    tail: 0.75,
                    ..stand
                }
            }
            Act::Roll => Held {
                over: 1.0,
                front: 0.55,
                back: -0.45,
                // (Chin to its chest, off the ground.)
                head: -0.95 + 0.15 * slow(0.9),
                turn: 0.4 * slow(1.3),
                tail: 0.0,
                ..stand
            },
            Act::Spar => Held {
                pitch: 1.05 + 0.06 * slow(0.7),
                front: 0.95,
                head: -0.75,
                turn: 0.12 * slow(0.9),
                back: 0.12,
                tail: at_ease + 0.3,
                ..stand
            },
            // Its nose after its tail, and its tail just out of reach.
            Act::Spin if a.acting < SPIN => Held {
                turn: 1.4,
                wrap: -1.3,
                head: -0.15,
                tail: 0.1,
                ..stand
            },
            Act::Spin => stand,
            Act::Hop => {
                let up = a.hops();
                Held {
                    front: 0.7 * up,
                    back: -0.6 * up,
                    head: 0.25 * up,
                    turn: 0.0,
                    tail: at_ease + 0.9 * up,
                    ..stand
                }
            }
            Act::Shake => Held {
                head: -0.25,
                tail: at_ease + 0.4,
                ..stand
            },
            Act::Climb => Held {
                front: 0.35,
                back: -0.35,
                hips: 0.75,
                tail: 0.0,
                turn: 0.0,
                ..stand
            },
            _ => return None,
        })
    }

    /// Wary, or worse.
    fn roused(&self) -> Option<Held> {
        let Self { stand, at_ease, .. } = *self;
        let (a, glance) = (self.a, self.glance);
        let species = a.info.species;
        let slow = |every: f64| a.slow(every);
        Some(match a.act {
            Act::Alert => Held {
                head: 0.18,
                turn: 0.5 * glance,
                tail: at_ease + 0.25,
                ..stand
            },
            Act::Rear => Held {
                pitch: 1.18 + 0.03 * slow(2.5),
                front: 0.55,
                head: -0.95,
                turn: 0.5 * glance,
                back: 0.12,
                ..stand
            },
            Act::Flee => Held {
                tail: match species {
                    Species::Deer => 1.1,
                    _ => -1.0,
                },
                ..stand
            },
            Act::Warn => Held {
                head: if species == Species::Bear {
                    -0.25
                } else {
                    -0.4
                } + 0.07 * slow(0.5),
                pitch: -0.07,
                tail: at_ease + 0.7,
                turn: 0.12 * slow(1.1),
                ..stand
            },
            Act::Charge => Held {
                head: -0.3,
                turn: 0.0,
                tail: at_ease + 0.5,
                ..stand
            },
            Act::Strike => {
                // Up, and down on them with a paw; or a toss of the head.
                let p = (a.acting / BLOW).clamp(0.0, 1.0);
                let k = (p * PI).sin();
                if species.hoofed() {
                    Held {
                        head: -1.2 + 1.5 * p,
                        turn: 0.3 * k,
                        ..stand
                    }
                } else {
                    Held {
                        pitch: 0.75 * k,
                        front: 1.5 * k - 0.4 * p,
                        head: -0.3 - 0.3 * k,
                        turn: 0.0,
                        tail: at_ease + 0.5,
                        ..stand
                    }
                }
            }
            Act::Stamp => {
                let up = slow(0.33).max(0.0);
                let hind = species == Species::Rabbit;
                Held {
                    front: if hind { 0.0 } else { 0.55 * up },
                    back: if hind { 0.6 * up } else { 0.0 },
                    head: 0.12,
                    turn: 0.0,
                    tail: at_ease + 0.7,
                    ..stand
                }
            }
            Act::Spray => Held {
                // Tail straight up, looking round at them.
                pitch: -0.12,
                front: 0.7,
                head: 0.1,
                turn: 0.9,
                tail: 1.45,
                ..stand
            },
            _ => return None,
        })
    }
}
