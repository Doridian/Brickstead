//! Shots, of the rifles and of what packs add (`packs.rs`). They start at the eye
//! the server knows. A ray waits at the edge of
//! known land, so it can neither pass through a missing wall nor make the
//! tick generate one.

use std::collections::VecDeque;

use brickstead_common::lattice::{WorldBox, exists};
use brickstead_common::pack::{Fires, Heat};
use brickstead_common::protocol::{
    Holding, Impact, ROUNDS, RifleSkin, SHOT_RANGE as RANGE, ServerMsg,
};
use brickstead_common::quick::Map;
use brickstead_common::rules::Crashes;
use brickstead_common::survival::{health::Harm, material};
use brickstead_common::world::{Brick, BrickKey, ray_box};
use glam::DVec3;

use crate::apart::SPREAD;
use crate::physics::Blow;
use crate::{Server, TICK_HZ};

const HEARD: f64 = 6000.0;
const PER_TICK: usize = 24;
const STRENGTH: f32 = 0.9;
const A_SECOND: f32 = 48.0;
/// Most bolts of one player's in the air at once. (Each has its own number, or
/// two could keep everybody from firing. Forty players' of them took a tick
/// 0.7 ms at worst, on a Ryzen 9 8945HS.)
const FLYING: usize = 40;
/// A player's clock runs on where the ticks fall behind, and what they say
/// comes in bursts: things cool faster here than there, and are too hot later.
const COOLER: f32 = 1.25;
const TOO_HOT: f32 = 1.15;

/// The server keeps count too. Changing pieces halfway through a reload
/// leaves the old magazine in place.
///
/// How long a reload took isn't checked: a busy server's ticks fall behind
/// the player's clock, and a magazine refused is a rifle that shows 30 and
/// fires none.
pub(crate) struct Fire {
    /// The rifles'. Each of the packs' things has its own: one they shared
    /// would fill at the pace of the quickest.
    rate: Rate,
    rounds: [u8; 2],
    loading: Option<RifleSkin>,
    things: Map<u8, Fired>,
}

/// How one of a pack's things has been fired.
#[derive(Default)]
struct Fired {
    rate: Rate,
    /// How hot it is, and since when.
    heat: Heat,
    since: u64,
}

impl Default for Fire {
    fn default() -> Self {
        Self {
            rate: Rate::default(),
            rounds: [ROUNDS; 2],
            loading: None,
            things: Map::default(),
        }
    }
}

impl Fire {
    pub fn hold(&mut self, holding: Holding) {
        let started = self.loading.take();
        let Holding::Rifle {
            skin, reloading, ..
        } = holding
        else {
            return;
        };
        if reloading {
            self.loading = Some(skin);
        } else if started == Some(skin) {
            self.rounds[skin as usize] = ROUNDS;
        }
    }
}

/// So many a second, and for packets that came together up to two at once.
pub(crate) struct Rate {
    tick: u64,
    left: f64,
}

impl Default for Rate {
    fn default() -> Self {
        Self { tick: 0, left: 2.0 }
    }
}

impl Rate {
    pub(crate) fn take(&mut self, now: u64, pace: f64) -> bool {
        let most = (1.0 + 0.1 * pace).min(2.0);
        self.left = (self.left + (now - self.tick) as f64 * pace / TICK_HZ as f64).min(most);
        self.tick = now;
        if self.left < 1.0 {
            return false;
        }
        self.left -= 1.0;
        true
    }
}

#[derive(Default)]
pub(crate) struct Shots {
    waiting: VecDeque<Shot>,
    /// Bolts on their way.
    flying: VecDeque<Shot>,
    damage: Map<BrickKey, (u64, f32)>,
    spare: f32,
    requests: usize,
    reads: usize,
}

/// What fired it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Of {
    Rifle(RifleSkin),
    /// This one of the packs' things.
    Thing(u8),
}

/// What a shot of it does.
struct Gun {
    /// Half hearts.
    players: u8,
    foes: u8,
    /// In seconds of mining.
    strength: f32,
    pushes: bool,
}

const RIFLE: Gun = Gun {
    players: 5,
    foes: 8,
    strength: STRENGTH,
    pushes: true,
};
/// A second.
const RIFLE_PACE: f64 = 12.5;

struct Shot {
    who: u32,
    of: Of,
    /// Where the stretch of its way begins that's looked at, and how long that
    /// is: of a rifle's all of it, of a bolt's as far as it gets in a tick.
    from: DVec3,
    dir: DVec3,
    reach: f64,
    /// How far it goes after that.
    left: f64,
    since: u64,
    travelled: f64,
}

enum Target {
    Air,
    Brick(Brick),
    Construct(usize),
    Player(usize),
    Foe(u16),
}

impl Shot {
    fn at(&self, t: f64) -> DVec3 {
        self.from + t * self.dir
    }

    fn enters(&self, lo: DVec3, hi: DVec3) -> Option<f64> {
        ray_box(self.dir, lo - self.from, hi - self.from).map(|h| h.0)
    }
}

impl Server {
    /// How many bolts are in the air.
    #[cfg(test)]
    pub(crate) fn shots_flying(&self) -> usize {
        self.shots.flying.len()
    }

    /// What a thing of a pack's fires, if it does.
    fn fires(&self, thing: u8) -> Option<&Fires> {
        self.packs.now.things.get(thing as usize)?.fires.as_ref()
    }

    fn gun(&self, of: Of) -> Option<Gun> {
        let Of::Thing(thing) = of else {
            return Some(RIFLE);
        };
        let hits = &self.fires(thing)?.hits;
        Some(Gun {
            players: hits.players,
            foes: hits.foes,
            strength: hits.bricks,
            pushes: hits.pushes,
        })
    }

    fn may_shoot(&self, i: usize, of: Of) -> bool {
        let name = match of {
            Of::Rifle(skin) => skin.name(),
            Of::Thing(k) => match self.packs.now.things.get(k as usize) {
                Some(t) => &t.name,
                None => return false,
            },
        };
        let c = &self.clients[i];
        let Some(id) = c.player else { return false };
        !c.gone
            && !self.spectates(i)
            && self.alive(i)
            && (!self.survives(i)
                || self
                    .lives
                    .all
                    .get(&id)
                    .is_some_and(|l| l.bag.count(name) > 0))
    }

    pub(crate) fn shoot(&mut self, i: usize, dir: DVec3) {
        let c = &self.clients[i];
        let of = match c.holding {
            Holding::Rifle {
                skin,
                reloading: false,
                ..
            } => Of::Rifle(skin),
            Holding::Given { thing, .. } => Of::Thing(thing),
            _ => return,
        };
        let (Some(from), Some(dir)) = (c.pos, dir.try_normalize()) else {
            return;
        };
        let who = c.id;
        if !from.is_finite()
            || !exists(from.as_i64vec3())
            || self.shots.waiting.len() >= PER_TICK * 5
            || !self.may_shoot(i, of)
            || self.is_riding(who)
        {
            return;
        }
        let skin = match of {
            Of::Rifle(skin) => skin,
            Of::Thing(thing) => return self.fire_thing(i, thing, from, dir),
        };
        if !self.clients[i].fire.rate.take(self.ticks, RIFLE_PACE) {
            return;
        }
        let rounds = &mut self.clients[i].fire.rounds[skin as usize];
        if *rounds == 0 {
            self.clients[i].send(ServerMsg::EmptyRifle(skin));
            return;
        }
        *rounds -= 1;
        self.attacks(i);
        self.shots.waiting.push_back(Shot {
            who,
            of,
            from,
            dir,
            reach: RANGE,
            left: 0.0,
            since: self.ticks,
            travelled: 0.0,
        });
    }

    /// Client `i` fires a pack's thing: a bolt's on its way, and those near see
    /// it go.
    fn fire_thing(&mut self, i: usize, thing: u8, from: DVec3, dir: DVec3) {
        let Some(f) = self.packs.now.things.get(thing as usize) else {
            return;
        };
        let Some(f) = &f.fires else { return };
        let who = self.clients[i].id;
        if self.shots.flying.iter().filter(|s| s.who == who).count() >= FLYING {
            return;
        }
        let fire = self.clients[i].fire.things.entry(thing).or_default();
        if !fire.rate.take(self.ticks, f.pace as f64) {
            return;
        }
        if let Some(by) = &f.heat {
            let gone = (self.ticks - fire.since) as f32 / TICK_HZ as f32;
            fire.since = self.ticks;
            fire.heat.cool(by, gone * COOLER);
            if !fire.heat.fire(by, TOO_HOT) {
                self.clients[i].send(ServerMsg::Spent(thing));
                return;
            }
        }
        let reach = (f.bolt.speed / TICK_HZ as f32) as f64;
        let left = f.bolt.reach as f64 - reach;
        self.attacks(i);
        self.shots.flying.push_back(Shot {
            who,
            of: Of::Thing(thing),
            from,
            dir,
            reach: reach + left.min(0.0),
            left: left.max(0.0),
            since: self.ticks,
            travelled: 0.0,
        });
        for c in &mut self.clients {
            if c.id != who && c.pos.is_some_and(|p| p.distance(from) < HEARD) {
                c.send(ServerMsg::Fired {
                    who,
                    thing,
                    from,
                    dir,
                });
            }
        }
    }

    /// Bolts go on, each as far as it gets in a tick.
    fn fly(&mut self) {
        for _ in 0..self.shots.flying.len() {
            let Some(mut s) = self.shots.flying.pop_front() else {
                break;
            };
            let Some(i) = self.clients.iter().position(|c| c.id == s.who) else {
                continue;
            };
            let (mut t, mut target) = self.targets(i, &s);
            if !self.trace(&mut s, &mut t, &mut target) {
                // (Where land won't come it's as if it had flown out of sight.)
                if self.ticks - s.since < 15 && self.ahead.is_some() {
                    self.shots.flying.push_back(s);
                }
                continue;
            }
            if !matches!(target, Target::Air) {
                self.shot_lands(i, &s, t, target);
            } else if s.left > 0.0 {
                let next = s.reach.min(s.left);
                self.shots.flying.push_back(Shot {
                    from: s.at(s.reach),
                    reach: next,
                    left: s.left - next,
                    since: self.ticks,
                    travelled: 0.0,
                    ..s
                });
            }
        }
    }

    pub(crate) fn resolve_shots(&mut self) {
        self.shots.requests = 24;
        self.shots.reads = 2;
        self.shots.spare = (self.shots.spare + A_SECOND / TICK_HZ as f32).min(12.0);
        self.shots
            .damage
            .retain(|_, (tick, _)| self.ticks - *tick < 3 * TICK_HZ as u64);
        for _ in 0..PER_TICK.min(self.shots.waiting.len()) {
            let Some(mut s) = self.shots.waiting.pop_front() else {
                break;
            };
            let Some(i) = self.clients.iter().position(|c| c.id == s.who) else {
                continue;
            };
            if !self.may_shoot(i, s.of) {
                continue;
            }
            let (mut t, mut target) = self.targets(i, &s);
            if !self.trace(&mut s, &mut t, &mut target) {
                if self.ticks - s.since < 15 && self.ahead.is_some() {
                    self.shots.waiting.push_back(s);
                    continue;
                }
                t = s.travelled;
                target = Target::Air;
            }
            self.shot_lands(i, &s, t, target);
        }
        self.fly();
    }

    /// Shot `s` of client `i` ends after `t`, at `target`: do what it does there,
    /// and tell those near.
    fn shot_lands(&mut self, i: usize, s: &Shot, t: f64, target: Target) {
        let Some(gun) = self.gun(s.of) else { return };
        let to = s.at(t);
        let hit = match target {
            Target::Air => Impact::Air,
            Target::Brick(b) => {
                let strength = match gun.strength > 0.0 {
                    true => self.chip(b, to + s.dir * 0.1, gun.strength),
                    false => 0.0,
                };
                Impact::Brick {
                    colour: b.kind.colour.0,
                    strength,
                }
            }
            Target::Player(k) => {
                if gun.players > 0 {
                    self.hurt(k, Harm::Player, gun.players);
                }
                Impact::Player
            }
            Target::Foe(id) => {
                if gun.foes > 0 {
                    let now = self.fauna_now();
                    self.fauna.strike_foe(s.who, id, gun.foes, RANGE, now);
                }
                Impact::Foe
            }
            Target::Construct(k) if gun.pushes => self.strike_body(k, to, s.dir),
            Target::Construct(k) => Impact::Construct(self.constructs[k].bricks[0].kind.colour.0),
        };
        let of = match s.of {
            Of::Thing(k) => Some(k),
            Of::Rifle(_) => None,
        };
        for (k, c) in self.clients.iter_mut().enumerate() {
            let near = |p: DVec3| p.distance(s.from).min(p.distance(to)) < HEARD;
            if k == i || c.pos.is_some_and(near) {
                c.send(ServerMsg::Shot {
                    who: (k != i).then_some(s.who),
                    from: s.from,
                    to,
                    hit,
                    of,
                });
            }
        }
    }

    fn targets(&self, i: usize, s: &Shot) -> (f64, Target) {
        let (mut far, mut target) = (s.reach, Target::Air);
        if self.rules.fighting && self.survives(i) {
            for (k, c) in self.clients.iter().enumerate() {
                let Some(p) = c.pos.filter(|_| !c.gone && self.can_fight(i, k)) else {
                    continue;
                };
                let feet = p - DVec3::Y * c.posture.eye();
                if let Some(t) = s.enters(
                    feet - DVec3::new(8., 0., 8.),
                    feet + DVec3::new(8., c.posture.height(), 8.),
                ) && t >= s.travelled
                    && t < far
                {
                    (far, target) = (t, Target::Player(k));
                }
            }
        }
        if self.rules_for(i).foes() {
            for a in self.fauna.targets() {
                let size = a.species.traits();
                let half = size.long * 0.5;
                if let Some(t) = s.enters(
                    a.at - DVec3::new(half, 0., half),
                    a.at + DVec3::new(half, size.tall, half),
                ) && t >= s.travelled
                    && t < far
                {
                    (far, target) = (t, Target::Foe(a.id));
                }
            }
        }
        for (k, c) in self.constructs.iter().enumerate() {
            let b = self.physics.bounds(c.body);
            let (lo, hi) = (b.min.as_dvec3(), b.max.as_dvec3());
            if (s.enters(lo, hi).is_some_and(|t| t < far) || s.from.clamp(lo, hi) == s.from)
                && let Some(t) = self.physics.ray_body(c.body, s.from, s.dir, far)
                && t >= s.travelled
                && t < far
            {
                (far, target) = (t, Target::Construct(k));
            }
        }
        (far, target)
    }

    fn ready_for_shot(&mut self, area: WorldBox) -> bool {
        // As in make_ahead, but limit how many saved sections a volley
        // can bring in and how many new ones it can ask the workers for.
        let mut ready = true;
        for pos in crate::sections::sections_round(area) {
            if self.loaded.contains(&pos) {
                continue;
            }
            if self.ahead.is_none() || self.shots.requests == 0 || self.shots.reads == 0 {
                return false;
            }
            self.shots.requests -= 1;
            if self.take_in_air(pos) {
                continue;
            }
            if self.is_ready(pos) {
                self.shots.reads -= 1;
            } else {
                ready = false;
            }
        }
        ready
    }

    /// Test short stretches in order, never a box as big as the whole ray.
    fn trace(&mut self, s: &mut Shot, far: &mut f64, target: &mut Target) -> bool {
        while s.travelled < *far {
            let end = (s.travelled + 320.0).min(*far);
            let (a, b) = (s.at(s.travelled), s.at(end));
            let area = WorldBox {
                min: a.min(b).floor().as_i64vec3() - 1,
                max: a.max(b).ceil().as_i64vec3() + 1,
            };
            if !self.ready_for_shot(area) {
                return false;
            }
            if let Some(h) = self
                .world
                .raycast_by(&self.reg, a, s.dir, end - s.travelled, |b| !self.is_soft(b))
                && let Some(brick) = self.world.get(h.brick)
            {
                *far = s.travelled + h.t;
                *target = Target::Brick(brick);
                let p = s.at(*far).round().as_i64vec3();
                return self.ready_for_shot(self.reach(&brick))
                    && self.ready_for_shot(WorldBox {
                        min: p - SPREAD - 1,
                        max: p + SPREAD + 1,
                    });
            }
            s.travelled = end;
        }
        true
    }

    /// Keep the strength of earlier blows only while the same brick stands.
    fn chip(&mut self, b: Brick, at: DVec3, by: f32) -> f32 {
        let Some(takes) = self
            .reg
            .get(b.kind.shape)
            .and_then(|shape| material::seconds(shape, &b))
        else {
            return 0.0;
        };
        let most = (self.shots.spare as usize).min(3);
        if most == 0 || self.much_moves() {
            return 0.0;
        }
        let damage = self.shots.damage.entry(b.key()).or_default();
        *damage = (self.ticks, damage.1 + by);
        let strength = damage.1;
        if strength < takes {
            return strength;
        }
        let mut gone = self.within_strength(&[at], strength, most, Crashes::Everything);
        gone.retain(|brick| exists(brick.pos) && self.ready_for_shot(self.reach(brick)));
        for brick in &gone {
            self.shots.damage.remove(&brick.key());
        }
        self.shots.spare -= gone.len() as f32;
        self.break_bricks(&gone);
        0.0
    }

    fn strike_body(&mut self, k: usize, at: DVec3, dir: DVec3) -> Impact {
        let c = &mut self.constructs[k];
        let impact = Impact::Construct(c.bricks[0].kind.colour.0);
        if c.rotor.is_some() {
            return impact;
        }
        c.asleep = false;
        c.tended = self.ticks;
        let body = c.body;
        let before = self.physics.motion_of(body);
        self.physics.strike(body, at, dir);
        if self.rules.breaking && (2..=128).contains(&c.bricks.len()) && c.crumb.is_none() {
            let (centre, rot) = self.physics.pose(body);
            self.come_apart(
                k,
                &Blow {
                    body,
                    before,
                    after: self.physics.motion_of(body),
                    pose: (centre, rot),
                    mass: self.physics.mass(body),
                    points: vec![rot.inverse() * (at - centre)],
                    ground: Vec::new(),
                    force: 12.0,
                },
            );
        }
        impact
    }
}
