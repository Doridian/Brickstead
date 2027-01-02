//! The beams lamps throw (`beam` in common), wherever they are: the seed's
//! lighthouses but for what the server says is otherwise, lamps players have
//! built, and those of constructs. What's far off comes from the same list as
//! what's near, so nothing changes on the way there.

use brickstead_common::beam::{self, Beam};
use brickstead_common::protocol::{BeamOf, Shining};
use brickstead_common::quick::Map;
use brickstead_worldgen::lighthouses::{self, Lighthouse};
use glam::{DVec3, I64Vec3, IVec2};

use super::Terrain;
use crate::sight::Whose;

/// One as it is now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thrown {
    pub whose: Whose,
    pub at: DVec3,
    pub along: DVec3,
    /// Which way it goes in a moment ([`SOON`]).
    pub soon: DVec3,
    /// How fast it turns (radians a second).
    pub speed: f64,
    pub reach: f64,
    pub mirror: bool,
}

/// Seconds ahead that what a beam falls on is looked for.
const SOON: f64 = 0.25;

#[derive(Default)]
pub(super) struct Beams {
    /// The seed's, by square, and the square that's being looked in.
    seeded: Map<IVec2, Vec<Lighthouse>>,
    asked: Option<IVec2>,
    /// What the server says is otherwise.
    told: Map<BeamOf, Shining>,
    /// Both together, those side by side as one.
    all: Vec<Beam>,
}

impl Beams {
    /// How many the server's said something of.
    pub fn len(&self) -> usize {
        self.told.len()
    }

    pub fn told(&mut self, news: Vec<(BeamOf, Shining)>) {
        for (of, shows) in news {
            match shows {
                Shining::AsSeeded => {
                    self.told.remove(&of);
                }
                Shining::Beam(b) if !b.sane() => log::error!("no beam: {b:?}"),
                _ => {
                    self.told.insert(of, shows);
                }
            }
        }
        self.put_together();
    }

    /// `all` are the seed's in square `at`.
    pub fn seeded(&mut self, at: IVec2, all: Vec<Lighthouse>) {
        self.asked = None;
        self.seeded.insert(at, all);
        self.put_together();
    }

    /// The next square whose lighthouses somebody at `eye` may see and that
    /// aren't known, one at a time.
    pub fn want(&mut self, eye: DVec3) -> Option<IVec2> {
        if self.asked.is_some() {
            return None;
        }
        let home = lighthouses::square(eye.x as i64, eye.z as i64);
        self.asked = lighthouses::squares_round(home).find(|at| !self.seeded.contains_key(at));
        if self.asked.is_some() {
            let near = |at: &IVec2| (*at - home).abs().max_element() <= 2 * lighthouses::ROUND;
            self.seeded.retain(|at, _| near(at));
        }
        self.asked
    }

    fn put_together(&mut self) {
        let as_seeded = (self.seeded.values().flatten())
            .filter(|l| !self.told.contains_key(&BeamOf::Lamp(l.lamp.to_array())))
            .map(|l| l.beam);
        let told = self.told.values().filter_map(|s| match s {
            Shining::Beam(b) => Some(*b),
            _ => None,
        });
        self.all = beam::merged(as_seeded.chain(told));
    }
}

impl Terrain {
    /// All beams there are, as they are at `secs` on the weather's clock.
    pub fn beams(&self, secs: f64) -> impl Iterator<Item = Thrown> {
        let stand = self.beams.all.iter().map(move |b| Thrown {
            whose: Whose::Beam(b.at().as_i64vec3()),
            at: b.at(),
            along: b.along(secs),
            soon: b.along(secs + SOON),
            speed: b.turn.map_or(0.0, |t| t.speed as f64),
            reach: b.reach as f64,
            mirror: b.mirror,
        });
        let loose = self.constructs.iter().flat_map(|(&id, c)| {
            c.beams.iter().enumerate().map(move |(i, b)| {
                let along = c.rot * b.along(0.0);
                Thrown {
                    whose: Whose::Headlamp(id, i),
                    at: c.centre + c.offset + c.rot * (b.at() - c.centre),
                    along,
                    soon: along,
                    speed: 0.0,
                    reach: b.reach as f64,
                    mirror: b.mirror,
                }
            })
        });
        stand.chain(loose)
    }
}

impl Thrown {
    /// What it lights, if it's to: one going round too fast isn't followed.
    pub fn light(&self) -> Option<crate::sight::Light> {
        use crate::tools::light::{Shines, Source};
        if self.speed.abs() > FASTEST {
            return None;
        }
        // (From before the hood and the lamp room's posts: they'd hide it
        // from all that's behind them, in steps.)
        let at = match self.speed != 0.0 {
            true => self.at + self.soon * 45.0,
            false => self.at + self.along,
        };
        Some(crate::sight::Light {
            whose: self.whose,
            shines: Shines {
                what: Source::Beam {
                    reach: self.reach as f32,
                    mirror: self.mirror,
                    turns: self.speed != 0.0,
                },
                at: self.at,
                dir: self.along,
            },
            soon: self.soon,
            by: at,
        })
    }
}

/// The fastest one may turn and still light what it falls on (radians a
/// second): what's in its way is known this side of `SOON`.
const FASTEST: f64 = 0.85;

/// The lamps of `drawn`, a construct with its lamps lit, that throw a beam,
/// and the beams.
pub(super) fn of_construct(
    reg: &brickstead_common::shape::ShapeRegistry,
    drawn: &brickstead_common::world::World,
) -> (Vec<I64Vec3>, Vec<Beam>) {
    let (mut lamps, mut all) = (Vec::new(), Vec::new());
    for (pos, s) in drawn.sections() {
        for (_, b) in s.iter() {
            if b.kind.colour != brickstead_common::colour::LAMP {
                continue;
            }
            let brick = brickstead_common::world::Brick {
                kind: b.kind,
                pos: pos.origin() + b.pos.get().as_i64vec3(),
                orient: b.orient,
                flags: b.flags,
                state: b.state,
            };
            if let Some((beam, _)) = beam::thrown(reg, drawn, &brick) {
                lamps.push(brick.pos);
                all.push(Beam { turn: None, ..beam });
            }
        }
    }
    (lamps, beam::merged(all))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lighthouse(x: i64) -> Lighthouse {
        let at = I64Vec3::new(x, 200, 300);
        Lighthouse {
            lamp: at,
            beam: Beam {
                at: at.as_dvec3().to_array(),
                along: [0.0, 0.0, 1.0],
                reach: 9000,
                mirror: true,
                turn: None,
            },
        }
    }

    #[test]
    fn a_lighthouse_that_is_out_is_dark_however_far_off_and_shines_again() {
        let mut b = Beams::default();
        let (one, other) = (lighthouse(9000), lighthouse(29_000));
        b.seeded(IVec2::ZERO, vec![one]);
        b.seeded(IVec2::new(2, 0), vec![other]);
        assert_eq!(b.all.len(), 2);
        let of = BeamOf::Lamp(other.lamp.to_array());
        b.told(vec![(of, Shining::Dark)]);
        assert_eq!(b.all, [one.beam]);
        b.told(vec![(of, Shining::AsSeeded)]);
        assert_eq!(b.all.len(), 2);
    }

    /// Before the seed's are even known.
    #[test]
    fn what_players_built_shines_whether_or_not_the_seed_has_any() {
        let mut b = Beams::default();
        let built = lighthouse(-20_000).beam;
        b.told(vec![(
            BeamOf::Lamp([-20_000, 200, 300]),
            Shining::Beam(built),
        )]);
        assert_eq!(b.all, [built]);
        b.told(vec![(BeamOf::Lamp([-20_000, 200, 300]), Shining::AsSeeded)]);
        assert!(b.all.is_empty());
    }
}
