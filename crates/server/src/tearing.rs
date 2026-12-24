//! Storms that damage (docs/survival.md §7): tornadoes and hurricanes tear
//! off what's least well held of what stands in their way, and hurt whoever
//! is out in the worst of them.

use glam::{DVec3, I64Vec3};
use superbrick_common::connect;
use superbrick_common::lattice::WorldBox;
use superbrick_common::rules::{Crashes, Storms};
use superbrick_common::section::BrickFlags;
use superbrick_common::survival::health::Harm;
use superbrick_common::survival::material::{self, Material};
use superbrick_common::world::Brick;
use superbrick_worldgen::noise::{hash2, mix};
use superbrick_worldgen::weather::whirl;

use crate::apart::{CLEARED, STUD};
use crate::constructs::Construct;
use crate::{Server, TICK_HZ};

/// How hard wind of a metre a second pulls at a square metre, by the measure
/// of [`STUD`]: 18 m/s takes off what's held by half its studs, and no wind
/// there is (26 at most) what's held by all.
const PULL: f32 = 0.0142;
/// How much less what grows, and loose earth and sand, hold.
const CRUMBLES: f32 = 0.4;
/// Slower than this (units a second) there's no need to look.
const BREEZE: f64 = 700.0;
/// Places looked at in a tick: round each tornado, and near each player in
/// a hurricane, up to so far off (units).
const TRIES: u64 = 2;
const NEAR: f64 = 1500.0;
/// Out of so many places where the land itself could be torn up, one is.
const LAND: u64 = 6;
/// How far under and over the lie of the land something may stand (units).
const UNDER: i64 = 100;
const OVER: i64 = 2500;
/// As many torn off bits fly about at once: more are gone at once.
const MOST_FLYING: usize = 40;
/// With as many constructs moving, whatever set them off, nothing more is
/// torn off: the wind keeps all those near it awake, and 225 of them in a
/// town took 35 to 55 ms of every tick.
const MOST_MOVING: usize = 80;
/// Wind that hurts whoever's out in it (units a second), and how often
/// (ticks).
const HURTS: f64 = 1600.0;
const EVERY: u64 = TICK_HZ as u64;

impl Server {
    /// Whether so much is falling or flying about that nothing should be set
    /// off besides.
    pub(crate) fn much_moves(&self) -> bool {
        let moves = |c: &&Construct| !self.physics.asleep(c.body) && !self.physics.is_held(c.body);
        self.constructs.iter().filter(moves).count() >= MOST_MOVING
    }

    /// What a tick of the storms does, `twisters` being those near anyone.
    pub(crate) fn tear(&mut self, twisters: &[whirl::Twister]) {
        if self.rules.storms != Storms::Damage {
            return;
        }
        if self.ticks.is_multiple_of(EVERY) {
            self.batter();
        }
        if self.rules.crashes == Crashes::Nothing {
            return;
        }
        if self.much_moves() {
            return;
        }
        let mut n = 0;
        // From 0 up to 1, other ones each tick.
        let (seed, ticks) = (self.seed, self.ticks);
        let mut some = || {
            n += 1;
            let h = hash2(mix(seed ^ 0x7ea2), ticks as i64, n);
            (h >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut spots = Vec::new();
        for t in twisters {
            for _ in 0..TRIES {
                let (turn, far) = (some() * std::f64::consts::TAU, some().sqrt());
                let r = 1.4 * t.wide * far;
                spots.push((t.x + r * turn.cos(), t.z + r * turn.sin()));
            }
        }
        // (Nothing breaks for somebody only looking on.)
        let plays = (0..self.clients.len()).filter(|&i| !self.spectates(i));
        for p in plays.filter_map(|i| self.clients[i].pos) {
            let (dx, dz) = (some() - 0.5, some() - 0.5);
            spots.push((p.x + 2.0 * NEAR * dx, p.z + 2.0 * NEAR * dz));
        }
        for (x, z) in spots {
            self.tear_at(x, z, twisters);
        }
    }

    /// The wind of tornadoes and hurricanes at `p`.
    fn storm_wind(&self, p: DVec3, twisters: &[whirl::Twister]) -> DVec3 {
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        let h = whirl::hurricane(self.seed, p.x, p.z, secs, forced);
        let (x, z) = h.map_or((0.0, 0.0), |h| h.at(p.x, p.z).wind);
        let round: DVec3 = twisters.iter().map(|t| t.wind(p)).sum();
        round + DVec3::new(x, 0.0, z)
    }

    /// Tear off what's topmost at (x, z), if it doesn't hold.
    fn tear_at(&mut self, x: f64, z: f64, twisters: &[whirl::Twister]) {
        // (Nearly always there's no storm, and how high the ground is takes
        // up to 20 ms to find where nobody's been.)
        let calm = |s: &Self| s.storm_wind(DVec3::new(x, 0.0, z), &[]).length() < BREEZE;
        if twisters.is_empty() && calm(self) {
            return;
        }
        let (cx, cz) = (x.floor() as i64, z.floor() as i64);
        let ground = self.wg.surface_height(cx, cz);
        let wind = self.storm_wind(DVec3::new(x, ground as f64, z), twisters);
        if wind.length() < BREEZE {
            return;
        }
        // (Only of what's loaded: nobody's near the rest.)
        let column = WorldBox {
            min: I64Vec3::new(cx, ground - UNDER, cz),
            max: I64Vec3::new(cx + 1, ground + OVER, cz + 1),
        };
        let mut top: Option<(i64, Brick)> = None;
        self.world.query(&self.reg, column, |_, b| {
            let solid = !superbrick_common::colour::is_water(b.kind.colour);
            let Some(shape) = self.reg.get(b.kind.shape).filter(|_| solid) else {
                return;
            };
            let high = shape.placed_bounds(b.orient).to_world(b.pos).max.y;
            if top.is_none_or(|t| high > t.0) {
                top = Some((high, b));
            }
        });
        let Some((_, b)) = top else {
            return;
        };
        let natural = b.flags.contains(BrickFlags::NATURAL);
        if natural
            && (self.rules.crashes != Crashes::Everything
                || !mix(self.ticks ^ cx as u64).is_multiple_of(LAND))
        {
            return;
        }
        let Some(shape) = self.reg.get(b.kind.shape) else {
            return;
        };
        if material::seconds(shape, &b).is_none() {
            return;
        }
        let size = shape.placed_bounds(b.orient);
        let wide = ((size.max.x - size.min.x) * (size.max.z - size.min.z)) as f32 / 1e4;
        let reach = self.reach(&b);
        self.load_around(reach);
        let mut held = connect::connected(&self.reg, &self.world, &b);
        held.insert(0, b);
        let studs: u32 = (connect::joints(&self.reg, &held).iter())
            .filter(|j| j.0 == 0)
            .map(|j| j.2)
            .sum();
        let fast = (wind.length() / 100.0) as f32;
        let holds = match Material::of(b.kind.colour) {
            Material::Earth | Material::Sand | Material::Plant => CRUMBLES,
            _ => 1.0,
        };
        let holds = holds * STUD * self.rules.toughness * studs as f32;
        if PULL * wide * fast * fast <= holds {
            return;
        }
        let flying = self.constructs.iter().filter(|c| c.crumb.is_some());
        if natural || self.is_soft(&b) || flying.count() >= MOST_FLYING {
            self.break_bricks(&[b]);
        } else {
            self.carry_off(b, wind);
        }
    }

    /// `b` goes with the `wind`, and what it held falls.
    fn carry_off(&mut self, b: Brick, wind: DVec3) {
        let freed = connect::connected(&self.reg, &self.world, &b);
        let k = self.lift_out(vec![b], None);
        let c = &mut self.constructs[k];
        c.crumb = Some(self.ticks + CLEARED);
        let body = c.body;
        let (at, rot) = self.physics.pose(body);
        let mut motion = self.physics.motion_of(body);
        motion.speed = (wind * 0.005 + DVec3::Y * 4.0).as_vec3();
        self.physics.go_on(body, at, rot, motion);
        self.detach_unsupported(freed, None);
    }

    /// Those out in the worst of it are hurt, but not under a roof.
    fn batter(&mut self) {
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        for i in 0..self.clients.len() {
            let Some(eye) = self.clients[i].pos else {
                continue;
            };
            let near = whirl::twisters(self.seed, eye.x, eye.z, secs, forced);
            if self.storm_wind(eye, &near).length() < HURTS {
                continue;
            }
            let at = eye.floor().as_i64vec3();
            let over = WorldBox {
                min: at + I64Vec3::new(0, 10, 0),
                max: at + I64Vec3::new(1, 400, 1),
            };
            let mut roof = false;
            self.world.query(&self.reg, over, |_, _| roof = true);
            if !roof {
                self.hurt(i, Harm::Storm, 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use superbrick_common::colour as c;
    use superbrick_common::orientation::Orientation;
    use superbrick_common::rules::{Mode, Rules};
    use superbrick_common::weather::{Forced, Weather};

    use super::*;
    use crate::tests::{join, piece, settle_in};

    /// Of 64 bricks held by all their studs, and as many plates each on a
    /// post in its corner, how many still stand after a tornado's gone over them by these rules.
    fn left(rules: Rules) -> (usize, usize) {
        let mut server = Server::new(1, None);
        server.set_rules(rules);
        let _a = join(&mut server, DVec3::ZERO);
        for _ in 0..60 {
            server.tick();
        }
        let ground = server.wg.surface_height(0, 0);
        let up = ground.div_euclid(4) * 4 + 400;
        let reg = superbrick_common::shape::ShapeRegistry::builtin();
        server.load_around(WorldBox {
            min: I64Vec3::new(-400, up - 100, -400),
            max: I64Vec3::new(400, up + 200, 400),
        });
        let mut of = |name: &str, x: i64, y: i64, z: i64, natural: bool| {
            let at = I64Vec3::new(x, up + y, z);
            let mut b = piece(&reg, name, c::RED, Orientation::IDENTITY, at);
            if natural {
                b.flags = BrickFlags::NATURAL;
            }
            server.world.place(&reg, b).unwrap();
            b
        };
        let (mut firm, mut loose) = (Vec::new(), Vec::new());
        for x in -4..4 {
            for z in -4..4 {
                let (x, z) = (x * 80, z * 80);
                of("plate_8x8", x, 0, z, true);
                firm.push(of("brick_2x4", x, 4, z, false));
                // On a post in its corner.
                of("brick_1x1", x + 40, 4, z, false);
                loose.push(of("plate_4x4", x + 40, 16, z, false));
            }
        }
        let mut forced = Forced::from(Weather::Tornado);
        forced.since = server.weather_secs() - 100.0;
        let there = whirl::twisters(1, 0.0, 0.0, server.weather_secs() + 5.0, Some(forced));
        (forced.x, forced.z) = (-there[0].x, -there[0].z);
        server.forced = Some((forced, u64::MAX));
        for _ in 0..TICK_HZ * 40 {
            server.tick();
        }
        let stand = |all: &[Brick]| {
            let there = |b: &&Brick| server.world.find(&reg, b.key()).is_some();
            all.iter().filter(there).count()
        };
        (stand(&firm), stand(&loose))
    }

    #[test]
    fn a_tornado_tears_off_what_is_least_held_where_it_may() {
        let rules = |storms, crashes| Rules {
            storms,
            crashes,
            ..Rules::new(Mode::Creative)
        };
        assert_eq!(left(rules(Storms::Push, Crashes::Everything)), (64, 64));
        assert_eq!(left(rules(Storms::Damage, Crashes::Nothing)), (64, 64));
        let (firm, loose) = left(rules(Storms::Damage, Crashes::Builds));
        assert_eq!(firm, 64, "what's well held stays");
        assert!(loose < 45, "{loose}");
        let (firm, loose) = left(rules(Storms::Off, Crashes::Everything));
        assert_eq!((firm, loose), (64, 64));
    }

    #[test]
    fn a_tornado_hurts_who_is_out_in_it() {
        for (storms, hurts) in [(Storms::Push, false), (Storms::Damage, true)] {
            let mut server = Server::new(1, None);
            server.set_rules(Rules {
                storms,
                ..Rules::new(Mode::Survival)
            });
            let high = server.wg.surface_height(0, 0) as f64 + 3000.0;
            let a = join(&mut server, DVec3::new(0.0, high, 0.0));
            settle_in(&mut server, &a);
            let mut forced = Forced::from(Weather::Tornado);
            forced.since = server.weather_secs() - 100.0;
            let there = whirl::twisters(1, 0.0, 0.0, server.weather_secs(), Some(forced));
            (forced.x, forced.z) = (500.0 - there[0].x, -there[0].z);
            server.forced = Some((forced, u64::MAX));
            for _ in 0..TICK_HZ * 5 {
                server.tick();
            }
            let mut hurt = false;
            while let Ok(Some(m)) = a.try_recv() {
                use superbrick_common::protocol::ServerMsg;
                hurt |= matches!(m, ServerMsg::Health(_, Some(Harm::Storm)));
            }
            assert_eq!(hurt, hurts, "{storms:?}");
        }
    }
}
