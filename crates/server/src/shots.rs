//! Shots start at the eye the server knows. A ray waits at the edge of
//! known land, so it can neither pass through a missing wall nor make the
//! tick generate one.

use std::collections::VecDeque;

use brickstead_common::lattice::{WorldBox, exists};
use brickstead_common::protocol::{
    Holding, Impact, RELOAD, RELOAD_EMPTY, ROUNDS, RifleSkin, SHOT_RANGE as RANGE, ServerMsg,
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

/// The server keeps count too. Changing pieces halfway through a reload
/// leaves the old magazine in place.
pub(crate) struct Fire {
    rate: Rate,
    rounds: [u8; 2],
    loading: Option<(RifleSkin, u64)>,
}

impl Default for Fire {
    fn default() -> Self {
        Self {
            rate: Rate::default(),
            rounds: [ROUNDS; 2],
            loading: None,
        }
    }
}

impl Fire {
    pub fn hold(&mut self, holding: Holding, now: u64) {
        let started = self.loading.take();
        let Holding::Rifle {
            skin, reloading, ..
        } = holding
        else {
            return;
        };
        let since = started.filter(|s| s.0 == skin);
        if reloading {
            self.loading = since.or(Some((skin, now)));
        } else if let Some((_, tick)) = since {
            let left = &mut self.rounds[skin as usize];
            let seconds = if *left == 0 { RELOAD_EMPTY } else { RELOAD };
            // Allow for two reports arriving closer together than they left.
            if (now - tick + 6) as f64 >= seconds * TICK_HZ as f64 {
                *left = ROUNDS;
            }
        }
    }
}

/// Two on the same tick for packets that came together, then 750 a minute.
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
    pub(crate) fn take(&mut self, now: u64) -> bool {
        self.left = (self.left + (now - self.tick) as f64 * 12.5 / TICK_HZ as f64).min(2.0);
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
    damage: Map<BrickKey, (u64, f32)>,
    spare: f32,
    requests: usize,
    reads: usize,
}

struct Shot {
    who: u32,
    skin: RifleSkin,
    from: DVec3,
    dir: DVec3,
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
    fn may_shoot(&self, i: usize, skin: RifleSkin) -> bool {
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
                    .is_some_and(|l| l.bag.count(skin.name()) > 0))
    }

    pub(crate) fn shoot(&mut self, i: usize, dir: DVec3) {
        let c = &self.clients[i];
        let (
            Some(from),
            Holding::Rifle {
                skin,
                reloading: false,
                ..
            },
            Some(dir),
        ) = (c.pos, c.holding, dir.try_normalize())
        else {
            return;
        };
        let who = c.id;
        if !from.is_finite()
            || !exists(from.as_i64vec3())
            || self.shots.waiting.len() >= PER_TICK * 5
            || !self.may_shoot(i, skin)
            || !self.clients[i].fire.rate.take(self.ticks)
            || self.is_riding(who)
        {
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
            skin,
            from,
            dir,
            since: self.ticks,
            travelled: 0.0,
        });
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
            if !self.may_shoot(i, s.skin) {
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
            let to = s.at(t);
            let hit = match target {
                Target::Air => Impact::Air,
                Target::Brick(b) => {
                    let strength = self.chip(b, to + s.dir * 0.1);
                    Impact::Brick {
                        colour: b.kind.colour.0,
                        strength,
                    }
                }
                Target::Player(k) => {
                    self.hurt(k, Harm::Player, 5);
                    Impact::Player
                }
                Target::Foe(id) => {
                    self.fauna.strike_foe(s.who, id, 8, RANGE, self.fauna_now());
                    Impact::Foe
                }
                Target::Construct(k) => self.strike_body(k, to, s.dir),
            };
            for c in &mut self.clients {
                if c.id == s.who
                    || c.pos
                        .is_some_and(|p| p.distance(s.from).min(p.distance(to)) < HEARD)
                {
                    c.send(ServerMsg::Shot {
                        who: (c.id != s.who).then_some(s.who),
                        from: s.from,
                        to,
                        hit,
                    });
                }
            }
        }
    }

    fn targets(&self, i: usize, s: &Shot) -> (f64, Target) {
        let (mut far, mut target) = (RANGE, Target::Air);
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
    fn chip(&mut self, b: Brick, at: DVec3) -> f32 {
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
        *damage = (self.ticks, damage.1 + STRENGTH);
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
