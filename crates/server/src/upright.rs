//! Setting overturned vehicles upright (§6, Vehicles): E on the seat of one
//! that lies on its side or its roof puts it on its wheels where it is,
//! before anyone gets in.
//!
//! It's looked for a place, not pushed over: level, facing the way it did,
//! on what's under it, clear of everything. It never gets further than half
//! its length, nor past anything solid, so it's no way through a wall or up
//! one.

use std::collections::{HashMap, HashSet};

use glam::{DQuat, DVec2, DVec3, I64Vec3, IVec3};
use superbrick_common::cable::{Cable, Mooring};
use superbrick_common::craft::Turned;
use superbrick_common::kinetic::{self, KineticKind};
use superbrick_common::lattice::{UNITS_PER_STUD, WorldBox};
use superbrick_common::orientation::Orientation;
use superbrick_common::protocol::ServerMsg;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::water::Q;
use superbrick_common::world::{Brick, BrickKey, FluidSpan};

use crate::physics::{self, BodyId, Motion};
use crate::players::Client;
use crate::{Server, TICK_HZ};

/// How much of its up still has to point up (the cosine of 60°): more than
/// on any slope wheels hold on (45°), less than lying on its side against
/// something.
const OVER: f64 = 0.5;
/// Longer than this (units) it isn't set upright: all the world round it
/// has to be looked at.
const MOST_LONG: f64 = 1000.0;
/// It has to lie still: no faster than this (metres a second, and radians a
/// second), which is more than waves rock a boat.
const STILL: f32 = 2.0;
/// Things nearer to each other than this (units) only touch.
const TOUCH: f64 = 0.5;
/// How far (units) waves may have what floats from the water's level.
const WAVES: f64 = 100.0;
/// How far round players' middles is left free (units).
const PLAYER: f64 = 8.0;
/// Ticks between looking for places for one player: it takes some
/// milliseconds, and a game can ask as often as it likes.
const AGAIN: u64 = TICK_HZ as u64 / 2;
/// How many boxes are held against each other at most, looking for a place:
/// some milliseconds' worth. Something huge has fewer places tried.
const WORK: usize = 1_000_000;

/// Whether `bricks` go by themselves: they have wheels or propellers.
fn goes(reg: &ShapeRegistry, bricks: &[Brick]) -> bool {
    bricks.iter().any(|b| {
        let part = reg.get(b.kind.shape).and_then(|s| s.kinetic);
        part.is_some_and(|k| matches!(k.kind, KineticKind::Wheel(_) | KineticKind::Propeller(_)))
    })
}

/// How a vehicle is to be turned, as built, to be the right way up. That's
/// not at all, but if it was set into the world (G) overturned: then its
/// seat lies over. (A seat put in sideways on purpose, in something whose
/// wheels roll as it is, doesn't count.)
fn as_meant(reg: &ShapeRegistry, bricks: &[Brick], seat: &Brick) -> Orientation {
    let up = seat.orient.apply(IVec3::Y);
    let ahead = seat.orient.apply(IVec3::NEG_Z);
    let rolls = |b: &Brick| {
        let wheel = (reg.get(b.kind.shape).and_then(|s| s.kinetic))
            .is_some_and(|k| matches!(k.kind, KineticKind::Wheel(_)));
        let axis = kinetic::pivot(reg, b).filter(|_| wheel);
        axis.is_some_and(|(_, a)| a.y.abs() < 0.5 && a.dot(ahead.as_dvec3()).abs() < 0.5)
    };
    if up == IVec3::Y || up.y == 0 && ahead.y == 0 && bricks.iter().any(rolls) {
        return Orientation::IDENTITY;
    }
    Orientation::all()
        .find(|t| t.apply(up) == IVec3::Y)
        .unwrap_or(Orientation::IDENTITY)
}

/// How vehicle `bricks` with that `seat`, turned by `rot`, is to be turned
/// as built to be the right way up; none if it isn't overturned.
fn lies_over(
    reg: &ShapeRegistry,
    bricks: &[Brick],
    seat: &Brick,
    rot: DQuat,
) -> Option<Orientation> {
    if !goes(reg, bricks) {
        return None;
    }
    let turn = as_meant(reg, bricks, seat);
    let up = rot * turn.inverse().quat() * DVec3::Y;
    (up.y < OVER).then_some(turn)
}

/// Turned by this, what's turned by `rot` stands level and heads where it
/// did, going by the way it faces (`ahead`, its own frame), or, nose up or
/// down, by its sides.
fn levelled(rot: DQuat, ahead: DVec3) -> DQuat {
    let ahead = if ahead.y.abs() < 0.5 {
        ahead
    } else {
        DVec3::NEG_Z
    };
    let along = if (rot * ahead).y.abs() < 0.71 {
        ahead
    } else {
        DVec3::Y.cross(ahead)
    };
    let angle = |v: DVec3| (-v.z).atan2(v.x);
    DQuat::from_rotation_y(angle(rot * along) - angle(along))
}

/// A box of a vehicle standing level: its middle across the ground (from the
/// vehicle's) and half its size, along its own sides (`along` and square to that); and its
/// bottom and top.
struct Part {
    mid: DVec2,
    half: DVec2,
    along: DVec2,
    low: f64,
    high: f64,
}

impl Part {
    /// Box `b` (its own frame, from its centre), turned by `rot`.
    fn new((min, max): (DVec3, DVec3), rot: DQuat) -> Self {
        let mid = rot * ((min + max) / 2.0);
        let half = (max - min) / 2.0;
        let along = rot * DVec3::X;
        Self {
            mid: DVec2::new(mid.x, mid.z),
            half: DVec2::new(half.x, half.z),
            along: DVec2::new(along.x, along.z),
            low: min.y,
            high: max.y,
        }
    }

    /// Whether it's over, in or under `b`, with the vehicle's middle at `at`.
    fn over(&self, b: &Block, at: DVec2) -> bool {
        let (min, max) = (DVec2::new(b.min.x, b.min.z), DVec2::new(b.max.x, b.max.z));
        let apart = (min + max) / 2.0 - self.mid - at;
        let other = (max - min) / 2.0;
        let (u, v) = (self.along, self.along.perp());
        let mine = |axis: DVec2| self.half.x * u.dot(axis).abs() + self.half.y * v.dot(axis).abs();
        let theirs = |axis: DVec2| other.dot(axis.abs());
        [DVec2::X, DVec2::Y, u, v]
            .iter()
            .all(|&a| apart.dot(a).abs() < mine(a) + theirs(a) - TOUCH)
    }
}

/// Something in the way (units).
struct Block {
    min: DVec3,
    max: DVec3,
    /// A player: nothing's put on them.
    player: bool,
}

impl Block {
    /// Whether the line from `a` to `b` goes through it.
    fn crosses(&self, a: DVec3, b: DVec3) -> bool {
        let (min, max) = (self.min + TOUCH, self.max - TOUCH);
        let (mut from, mut to) = (0.0f64, 1.0f64);
        for k in 0..3 {
            let (start, way) = (a[k], b[k] - a[k]);
            if way.abs() < 1e-9 {
                if start <= min[k] || start >= max[k] {
                    return false;
                }
                continue;
            }
            let (s, t) = ((min[k] - start) / way, (max[k] - start) / way);
            from = from.max(s.min(t));
            to = to.min(s.max(t));
        }
        from < to
    }
}

/// Something overturned, as it lies.
struct Lying {
    /// Its bricks, the way up they're meant to be, and the middle of them.
    bricks: Vec<Brick>,
    centre: I64Vec3,
    /// Where that is, and how they're turned.
    at: DVec3,
    rot: DQuat,
    /// How it's to be turned.
    to: DQuat,
    bounds: WorldBox,
    ropes: Vec<Mooring>,
}

/// All that has a say in where it can go.
struct Site<'a> {
    lying: &'a Lying,
    parts: Vec<Part>,
    blocks: Vec<Block>,
    /// How far it may go, across the ground and up and down.
    far: f64,
}

impl Site<'_> {
    /// Where across the ground to try: where it is, and then further and
    /// further off all round (beside a wall, there's room a little away).
    fn tries(&self) -> impl Iterator<Item = DVec2> + use<> {
        let most = WORK / (self.parts.len() * self.blocks.len()).max(1);
        let step = self.far / 4.0;
        let round = (1..=4).flat_map(move |k| {
            let ways = [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
            ];
            ways.map(|(x, z)| DVec2::new(x as f64, z as f64).normalize() * step * k as f64)
        });
        std::iter::once(DVec2::ZERO).chain(round).take(most.max(1))
    }

    /// Where its middle can go, moved across the ground by `by`, if
    /// anywhere: the lowest place it can stand (on the water, if that's at
    /// `level`), heeding players or ropes only if told to.
    fn place(
        &self,
        by: DVec2,
        level: Option<f64>,
        (players, ropes): (bool, bool),
    ) -> Option<DVec3> {
        let l = self.lying;
        let there = DVec2::new(l.at.x, l.at.z) + by;
        let bottom = self.parts.iter().map(|p| p.low).fold(f64::MAX, f64::min);
        let (low, high) = (l.bounds.min.y as f64, l.bounds.max.y as f64);
        let highest = low + self.far.min(high - low);
        let level = level.filter(|&y| y <= highest);
        // How high its middle can't be, and may be, for all it's over.
        let mut not = Vec::new();
        let mut may: Vec<f64> = level.map(|y| y - bottom).into_iter().collect();
        for p in &self.parts {
            for b in self.blocks.iter().filter(|b| players || !b.player) {
                if p.over(b, there) {
                    not.push((b.min.y - p.high, b.max.y - p.low));
                    if !b.player {
                        may.push(b.max.y - p.low);
                    }
                }
            }
        }
        let lowest = (low - self.far).max(level.unwrap_or(f64::MIN));
        may.retain(|y| (lowest..=highest).contains(&(y + bottom)));
        may.sort_by(f64::total_cmp);
        may.dedup();
        let free = |y: &f64| !(not.iter()).any(|&(a, b)| a + TOUCH < *y && *y < b - TOUCH);
        may.into_iter()
            .filter(free)
            .map(|y| DVec3::new(there.x, y + TOUCH, there.y))
            .find(|&at| {
                let solid = |b: &&Block| !b.player;
                (!ropes || self.reach(at))
                    && !(self.blocks.iter().filter(solid)).any(|b| b.crosses(l.at, at))
            })
    }

    /// Whether the ropes it's tied by reach it at `at`: pulled tight at once
    /// they'd throw it.
    fn reach(&self, at: DVec3) -> bool {
        let l = self.lying;
        l.ropes.iter().all(|m| {
            let end = at + l.to * (m.rope.b() - l.centre).as_dvec3();
            m.rope.a().as_dvec3().distance(end) <= m.length as f64
        })
    }
}

impl Server {
    /// If construct `k`, with that `seat`, is an overturned vehicle, set it
    /// upright, or tell client `i` why not. False if it isn't.
    pub(crate) fn set_upright(&mut self, i: usize, k: usize, seat: &Brick) -> bool {
        let c = &self.constructs[k];
        let (at, rot) = self.physics.pose(c.body);
        let Some(turn) = lies_over(&self.reg, &c.bricks, seat, rot) else {
            return false;
        };
        let (body, motion) = (c.body, self.physics.motion_of(c.body));
        if motion.speed.length() > STILL || motion.spin.length() > STILL {
            self.tell_client(i, "wait until it lies still, to set it upright");
            return true;
        }
        // (They're tied to it as it was built.)
        if turn != Orientation::IDENTITY && !c.ropes.is_empty() {
            self.tell_client(i, "it's tied up: take its ropes off to set it upright");
            return true;
        }
        if self.too_soon(i) {
            return true;
        }
        let c = &self.constructs[k];
        let laid = Turned::new(&self.reg, &c.bricks, (c.centre, c.centre.as_dvec3()), turn);
        let (centre, ropes) = (c.centre, c.ropes.clone());
        let bounds = self.physics.bounds(body);
        let lying = self.as_it_lies_over(&laid, seat, turn, (centre, at, rot, bounds, ropes));
        match self.place_for(&lying, Some(body), &HashSet::new()) {
            Ok(place) => {
                let k = if turn == Orientation::IDENTITY {
                    k
                } else {
                    self.rebuild(k, &laid, turn)
                };
                self.stand(i, k, place, &lying);
            }
            Err(why) => self.tell_client(i, why),
        }
        true
    }

    /// The same for one that's part of the world, all its `bricks`: it's
    /// lifted out only if there's room for it.
    pub(crate) fn lift_upright(&mut self, i: usize, bricks: &[Brick], seat: &Brick) -> bool {
        let Some(turn) = lies_over(&self.reg, bricks, seat, DQuat::IDENTITY) else {
            return false;
        };
        if self.too_soon(i) {
            return true;
        }
        let bounds = self.around(bricks);
        let centre = (bounds.min + bounds.max) / 2;
        let at = centre.as_dvec3();
        let laid = Turned::new(&self.reg, bricks, (centre, at), turn);
        let as_is = (centre, at, DQuat::IDENTITY, bounds, Vec::new());
        let lying = self.as_it_lies_over(&laid, seat, turn, as_is);
        let own: HashSet<_> = bricks.iter().map(|b| b.key()).collect();
        match self.place_for(&lying, None, &own) {
            Ok(place) => {
                let k = self.lift_out(bricks.to_vec(), None);
                let k = self.rebuild(k, &laid, turn);
                self.stand(i, k, place, &lying);
            }
            Err(why) => self.tell_client(i, why),
        }
        true
    }

    /// Whether a place was looked for for client `i` just now. If not, it's
    /// about to be.
    fn too_soon(&mut self, i: usize) -> bool {
        let now = self.ticks;
        let c = &mut self.clients[i];
        let soon = c.righted.is_some_and(|t| now < t + AGAIN);
        if !soon {
            c.righted = Some(now);
        }
        soon
    }

    fn tell_client(&mut self, i: usize, what: &str) {
        self.clients[i].send(ServerMsg::Chat(what.into()));
    }

    /// Bricks `laid` out by `turn`, the right way up, of something whose
    /// middle as built (`centre`) is `at`, turned by `rot`.
    fn as_it_lies_over(
        &self,
        laid: &Turned,
        seat: &Brick,
        turn: Orientation,
        (centre, at, rot, bounds, ropes): (I64Vec3, DVec3, DQuat, WorldBox, Vec<Mooring>),
    ) -> Lying {
        let around = self.around(&laid.bricks);
        let middle = (around.min + around.max) / 2;
        let rot = rot * turn.inverse().quat();
        let ahead = turn.apply(seat.orient.apply(IVec3::NEG_Z)).as_dvec3();
        Lying {
            at: at + rot * (middle - laid.to(centre)).as_dvec3(),
            to: levelled(rot, ahead),
            bricks: laid.bricks.clone(),
            centre: middle,
            rot,
            bounds,
            ropes,
        }
    }

    /// Where the middle of what's `lying` there (`body`, or the world's
    /// bricks `own`) can stand, or why it can't.
    fn place_for(
        &mut self,
        lying: &Lying,
        body: Option<BodyId>,
        own: &HashSet<BrickKey>,
    ) -> Result<DVec3, &'static str> {
        let boxes: Vec<WorldBox> = (lying.bricks.iter())
            .filter(|b| !self.is_soft(b))
            .flat_map(|b| physics::world_boxes(&self.reg, b))
            .collect();
        let all = self.around(&lying.bricks);
        let size = (all.max - all.min).as_dvec3();
        if size.max_element() > MOST_LONG {
            return Err("it's too big to set upright");
        }
        let far = size.max_element() / 2.0;
        let from = |p: I64Vec3| (p - lying.centre).as_dvec3();
        let parts = (physics::merged(boxes).into_iter())
            .map(|b| Part::new((from(b.min), from(b.max)), lying.to))
            .collect();
        // All it could be over, in or under.
        let wide = far + size.with_y(0.0).length() / 2.0 + UNITS_PER_STUD as f64;
        let region = WorldBox {
            min: (lying.at - wide)
                .with_y(lying.bounds.min.y as f64 - far - WAVES)
                .floor()
                .as_i64vec3(),
            max: (lying.at + wide)
                .with_y(lying.bounds.max.y as f64 + far + size.y)
                .ceil()
                .as_i64vec3(),
        };
        let site = Site {
            lying,
            parts,
            blocks: self.in_region(region, body, own),
            far,
        };
        let find = |heed: (bool, bool)| {
            (site.tries()).find_map(|by| site.place(by, self.level_by(lying, by), heed))
        };
        if let Some(at) = find((true, true)) {
            return Ok(at);
        }
        Err(if find((false, true)).is_some() {
            "somebody's in the way of setting it upright"
        } else if !lying.ropes.is_empty() && find((true, false)).is_some() {
            "it's tied up: take its ropes off to set it upright"
        } else {
            "there's no room to set it upright here"
        })
    }

    /// What's solid in `region`, and who's there, but for construct `body`
    /// and the world's bricks `own`.
    fn in_region(
        &mut self,
        region: WorldBox,
        body: Option<BodyId>,
        own: &HashSet<BrickKey>,
    ) -> Vec<Block> {
        self.load_around(region);
        let mut solid = Vec::new();
        self.world.query(&self.reg, region, |_, b| {
            if !self.is_soft(&b) && !own.contains(&b.key()) {
                solid.extend(physics::world_boxes(&self.reg, &b));
            }
        });
        let block = |(min, max)| Block {
            min,
            max,
            player: false,
        };
        let mut blocks: Vec<Block> = (physics::merged(solid).into_iter())
            .map(|b| block((b.min.as_dvec3(), b.max.as_dvec3())))
            .collect();
        blocks.extend(self.physics.boxes_in(region, body).into_iter().map(block));
        let there = |(i, c): &(usize, &Client)| !c.gone && !self.spectates(*i);
        blocks.extend(
            (self.clients.iter().enumerate().filter(there)).filter_map(|(_, c)| {
                let eye = c.pos?;
                let feet = eye - DVec3::Y * c.posture.eye();
                Some(Block {
                    min: feet - DVec3::new(PLAYER, 0.0, PLAYER),
                    max: feet + DVec3::new(PLAYER, c.posture.height(), PLAYER),
                    player: true,
                })
            }),
        );
        blocks
    }

    /// The level of the water (or lava) what's `lying` there floats in,
    /// where it would be moved across the ground by `by`. (One that's sunk
    /// stays down.)
    fn level_by(&self, lying: &Lying, by: DVec2) -> Option<f64> {
        let stud = |v: f64| (v / UNITS_PER_STUD as f64).floor() as i64;
        let (low, high) = (lying.bounds.min.y as f64, lying.bounds.max.y as f64);
        let (x, z) = (stud(lying.at.x + by.x), stud(lying.at.z + by.y));
        let (lo, hi) = ((low - WAVES) as i64 * Q, (high + WAVES) as i64 * Q);
        let spans = self.world.fluid_spans(x, z, lo, hi);
        // (One that goes on past there is over it.)
        let top = |s: &FluidSpan| s.1 < hi && !s.3.rises();
        (spans.iter().rev().find(|s| top(s))).map(|s| s.1 as f64 / Q as f64)
    }

    /// Make construct `k` anew of its bricks as they're `laid` out by
    /// `turn`, so that its own up is up. Returns its index.
    fn rebuild(&mut self, k: usize, laid: &Turned, turn: Orientation) -> usize {
        self.take_berth(k);
        let c = self.constructs.remove(k);
        self.physics.remove_body(c.body);
        for client in &mut self.clients {
            client.send(ServerMsg::ConstructGone {
                id: c.id,
                landed: None,
            });
        }
        let cables: Vec<Cable> = (c.cables.iter())
            .map(|k| k.moved(|p| laid.to(p), |d| turn.apply_dir(d)))
            .collect();
        let full = c.fills_now();
        let fills: HashMap<I64Vec3, f32> = (c.bricks.iter().zip(&laid.bricks))
            .filter_map(|(old, new)| Some((new.pos, *full.get(&old.pos)?)))
            .collect();
        self.add_construct(laid.bricks.clone(), cables, fills, None)
    }

    /// Construct `k`, which was `lying`, stands at `place`, at rest.
    fn stand(&mut self, i: usize, k: usize, place: DVec3, lying: &Lying) {
        self.take_berth(k);
        let c = &mut self.constructs[k];
        // (Somebody cares for it.)
        (c.asleep, c.crumb, c.tended) = (false, None, self.ticks);
        let still = Motion {
            at: place,
            speed: Default::default(),
            spin: Default::default(),
        };
        self.physics.go_on(c.body, place, lying.to, still);
        log::debug!(
            "construct {} set upright at {place}, from {} turned {:?}",
            c.id,
            lying.at,
            lying.rot
        );
        self.constructs_unsaved = true;
        // What leant on it falls.
        self.wake_near(lying.bounds);
        self.tell_client(i, "it's upright: press E again to get in");
    }
}
