//! Storms that damage (docs/survival.md §7): tornadoes and hurricanes tear
//! off what doesn't hold of what stands in their way, and hurt whoever is
//! out in the worst of them.
//!
//! A tick has no time to make land: a section is 5 to 30 ms, and how high
//! the ground is where nobody's been up to 130. So what's round a tornado is
//! made ahead by other threads (`land_round`), and it tears only where that's
//! done. What it costs is measured by `what_tornadoes_cost`
//! (`tests/twisters.rs`; docs/tech-design.md has the numbers).

use brickstead_common::colour::is_water;
use brickstead_common::connect;
use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::layer::Layer;
use brickstead_common::protocol::Crash;
use brickstead_common::quick::{Map, Set};
use brickstead_common::rules::{Crashes, Storms};
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::health::Harm;
use brickstead_common::survival::material::{self, Material};
use brickstead_common::world::{Brick, BrickKey};
use brickstead_worldgen::noise::{hash2, mix};
use brickstead_worldgen::weather::whirl;
use glam::{DVec3, I64Vec3, IVec2, IVec3};

use crate::constructs::{Construct, WATCHED};
use crate::{Server, TICK_HZ};

/// What one stud holds in the wind, with toughness 1, which pulls and doesn't
/// knock.
const STUD: f32 = 0.1;
/// How hard wind of a metre a second pulls at a square metre, by the measure
/// of [`STUD`]: 18 m/s takes off what's held by half its studs, and no
/// hurricane there is what's held by all.
const PULL: f32 = 0.0142;
/// How much harder a tornado's own wind does, right by it: it sucks, too.
/// That takes what's held by all its studs, unless `toughness` is 1.8 or more.
const SUCKS: f32 = 1.8;
/// How much less what grows, and loose earth and sand, hold.
const CRUMBLES: f32 = 0.4;
/// Slower than this (units a second) there's no need to look.
const BREEZE: f64 = 700.0;
/// How far from the middle of a tornado it tears, by how wide it is, and how
/// much further (units) the land is kept ready for what falls and flies.
const TEARS: f64 = 1.5;
const BESIDE: f64 = 900.0;
/// Places looked at in a tick round each tornado; and of all those near
/// players in a hurricane, up to so far off (units).
const TRIES: usize = 6;
const GUSTS: usize = 4;
const NEAR: f64 = 640.0;
/// What's torn off in a tick at most, and how many bricks of it hang
/// together, up to so far (units) from the first.
const MOST_TORN: usize = 2;
const MOST_BRICKS: u64 = 20;
const HANGS: i64 = 60;
/// Where water runs into what's torn open, that takes up to 15 ms of a tick:
/// it's torn at only every so many ticks till that's done.
const AFTER_FLOODS: u64 = 8;
/// Sections that are saved, or that no thread can make, take a tick a good
/// millisecond each.
const LOADED_A_TICK: usize = 2;
/// Out of so many places where the land itself could be torn up, one is.
const LAND: u64 = 6;
/// As many torn off bits fly about at once, and lie about: more are gone at
/// once. And how long they lie there (ticks).
const MOST_FLYING: usize = 40;
const MOST_BITS: usize = 150;
const LIES: u64 = 40 * TICK_HZ as u64;
/// With as many constructs moving, whatever set them off, no more are set off
/// or torn off: 225 of them in a town took 35 to 55 ms of every tick. Of what
/// a tornado sweeps along, which costs most, there are no more than this
/// second number: what's torn off is just gone then.
const MOST_MOVING: usize = 80;
pub(crate) const MOST_SWEPT: usize = 60;
/// What was only held by what's torn off is gone with it, if it's no more
/// bricks than this: it would lie about in hundreds of bits.
const LITTLE: usize = 12;
/// Wind that hurts whoever's out in it (units a second), and how often
/// (ticks).
const HURTS: f64 = 1600.0;
const EVERY: u64 = TICK_HZ as u64;

/// Columns of sections whose land is there, and from where to where (units)
/// something may stand in each.
type Ready = Map<IVec2, (i64, i64)>;

impl Server {
    /// How much is falling or flying about. (Boats lie at their berths, and
    /// are never quite still.)
    pub(crate) fn how_much_moves(&self) -> usize {
        let moves = |c: &&Construct| {
            let lies = c.berth.is_some() && !c.ropes.is_empty();
            !lies && !self.physics.asleep(c.body) && !self.physics.is_held(c.body)
        };
        self.constructs.iter().filter(moves).count()
    }

    /// Whether that's so much that nothing should be set off besides.
    pub(crate) fn much_moves(&self) -> bool {
        self.how_much_moves() >= MOST_MOVING
    }

    /// What a tick of the storms does, `twisters` being those near anyone.
    pub(crate) fn tear(&mut self, twisters: &[whirl::Twister]) {
        if self.rules.storms != Storms::Damage {
            return;
        }
        if self.ticks.is_multiple_of(EVERY) {
            self.batter();
        }
        if !self.rules.storms_break() {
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
        // (Nothing breaks for somebody only looking on.)
        let players: Vec<DVec3> = (0..self.clients.len())
            .filter(|&i| !self.spectates(i))
            .filter_map(|i| self.clients[i].pos)
            .collect();
        let mut ready = Ready::default();
        let mut left = LOADED_A_TICK;
        let mut spots = Vec::new();
        for t in twisters {
            let at = DVec3::new(t.x, 0.0, t.z);
            // (Further off nothing that comes loose would move.)
            let by = |p: &DVec3| (*p - at).with_y(0.0).length() < WATCHED;
            if !players.iter().any(by) {
                continue;
            }
            let r = TEARS * t.wide;
            self.land_round(at, r + BESIDE, &mut left, &mut ready);
            for _ in 0..TRIES {
                let (turn, far) = (some() * std::f64::consts::TAU, r * some().sqrt());
                spots.push((t.x + far * turn.cos(), t.z + far * turn.sin()));
            }
        }
        for k in 0..GUSTS.min(players.len()) {
            let p = players[(ticks as usize * GUSTS + k) % players.len()];
            let (x, z) = (some() - 0.5, some() - 0.5);
            let at = p + 2.0 * NEAR * DVec3::new(x, 0.0, z);
            if self.storm_wind(at.with_y(0.0), &[]).length() >= BREEZE {
                self.land_round(at, 1.0, &mut left, &mut ready);
                spots.push((at.x, at.z));
            }
        }
        // (What the last ones held is still being looked for: that goes
        // through all of a building.)
        let moves = self.how_much_moves();
        let floods = self.flow.is_busy() && !ticks.is_multiple_of(AFTER_FLOODS);
        if spots.is_empty() || !self.falls.is_empty() || moves >= MOST_MOVING || floods {
            return;
        }
        let (mut torn, mut freed) = (0, Vec::new());
        for (x, z) in spots {
            let Some((bricks, wind)) = self.gives(x, z, twisters, &ready) else {
                continue;
            };
            freed.extend(self.goes_with(bricks, wind, moves < MOST_SWEPT));
            torn += 1;
            if torn == MOST_TORN {
                break;
            }
        }
        self.blow_loose(freed);
    }

    /// Have the land within `r` of `at` made, and put what of it is there in
    /// `ready`. At most `left` sections are loaded in this tick.
    fn land_round(&mut self, at: DVec3, r: f64, left: &mut usize, ready: &mut Ready) {
        let side = SECTION_SIZE as f64;
        let on = |v: f64| (v / side).floor() as i32;
        let mut near = Vec::new();
        for z in on(at.z - r) - 1..=on(at.z + r) + 1 {
            for x in on(at.x - r) - 1..=on(at.x + r) + 1 {
                let mid = (IVec2::new(x, z).as_dvec2() + 0.5) * side;
                let off = (mid.x - at.x).hypot(mid.y - at.z);
                near.push((off, IVec2::new(x, z)));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // (Half a section's corner to corner, and those round what it's over.)
        near.retain(|n| n.0 < r + 1.8 * side);
        for (_, col) in near {
            let slab = (Layer::Ground, col);
            if ready.contains_key(&col) || !self.is_surveyed(slab) {
                continue;
            }
            let (mut lo, mut hi) = self.bounds(slab);
            if let Some(built) = self.built(slab) {
                (lo, hi) = (lo.min(built.0), hi.max(built.1));
            }
            let mut all = true;
            for y in lo - 1..=hi + 1 {
                let pos = SectionPos(IVec3::new(col.x, y, col.y));
                if self.loaded.contains(&pos) || self.take_in_air(pos) {
                    continue;
                }
                let there = *left > 0 && self.is_ready(pos);
                *left -= there as usize;
                all &= there;
            }
            if all {
                let side = SECTION_SIZE as i64;
                ready.insert(col, (lo as i64 * side, (hi as i64 + 2) * side));
            }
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

    /// What's topmost at (x, z), if there's something solid there and it
    /// isn't under water; and how high that is. (Grass isn't looked at.)
    pub(crate) fn topmost(&self, x: i64, z: i64, (lo, hi): (i64, i64)) -> Option<(i64, Brick)> {
        let column = WorldBox {
            min: I64Vec3::new(x, lo, z),
            max: I64Vec3::new(x + 1, hi, z + 1),
        };
        let mut top: Option<(i64, Brick)> = None;
        self.world.query(&self.reg, column, |_, b| {
            let Some(shape) = self.reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                return;
            };
            let high = shape.placed_bounds(b.orient).to_world(b.pos).max.y;
            if top.is_none_or(|t| high > t.0) {
                top = Some((high, b));
            }
        });
        let over = |y: i64| WorldBox {
            min: I64Vec3::new(x, y, z),
            max: I64Vec3::new(x + 1, y + 1, z + 1),
        };
        top.filter(|t| !is_water(t.1.kind.colour) && !self.is_wet(over(t.0)))
    }

    /// What the wind tears off at (x, z), if something there doesn't hold,
    /// and that wind.
    fn gives(
        &self,
        x: f64,
        z: f64,
        twisters: &[whirl::Twister],
        ready: &Ready,
    ) -> Option<(Vec<Brick>, DVec3)> {
        let side = SECTION_SIZE as f64;
        let col = IVec2::new((x / side).floor() as i32, (z / side).floor() as i32);
        let round = (0..9).map(|k| col + IVec2::new(k % 3 - 1, k / 3 - 1));
        if !round.into_iter().all(|c| ready.contains_key(&c)) {
            return None;
        }
        let (x, z) = (x.floor() as i64, z.floor() as i64);
        let (high, b) = self.topmost(x, z, ready[&col])?;
        let at = I64Vec3::new(x, high, z).as_dvec3();
        let wind = self.storm_wind(at, twisters);
        if wind.length() < BREEZE {
            return None;
        }
        let natural = b.flags.contains(BrickFlags::NATURAL);
        let lands = || mix(self.ticks ^ x as u64).is_multiple_of(LAND);
        if natural && (self.rules.crashes != Crashes::Everything || !lands()) {
            return None;
        }
        let shape = self.reg.get(b.kind.shape)?;
        material::seconds(shape, &b)?;
        let by = |t: &whirl::Twister| (t.x - at.x).hypot(t.z - at.z) < TEARS * t.wide;
        let sucks = if twisters.iter().any(by) { SUCKS } else { 1.0 };
        let fast = (wind.length() / 100.0) as f32;
        let pull = sucks * PULL * fast * fast;
        if !self.pulls_off(&b, pull, &Set::default()) {
            return None;
        }
        let bricks = if natural {
            vec![b]
        } else {
            self.hanging_on(b, high, pull)
        };
        Some((bricks, wind))
    }

    /// Whether something that pulls at each square metre as hard as `pull`
    /// has `b` off all it's joined to but those `gone` with it.
    fn pulls_off(&self, b: &Brick, pull: f32, gone: &Set<BrickKey>) -> bool {
        let Some(shape) = self.reg.get(b.kind.shape) else {
            return false;
        };
        let size = shape.placed_bounds(b.orient);
        let wide = ((size.max.x - size.min.x) * (size.max.z - size.min.z)) as f32 / 1e4;
        let mut held = connect::connected(&self.reg, &self.world, b);
        held.retain(|o| !gone.contains(&o.key()));
        held.insert(0, *b);
        let studs: u32 = (connect::joints(&self.reg, &held).iter())
            .filter(|j| j.0 == 0)
            .map(|j| j.2)
            .sum();
        let holds = match Material::of(b.kind.colour) {
            Material::Earth | Material::Sand | Material::Plant => CRUMBLES,
            _ => 1.0,
        };
        pull * wide > holds * STUD * self.rules.toughness * studs as f32
    }

    /// `b`, whose top is at `high`, and some of what hangs together with it
    /// close by and doesn't hold any better: a bit of a roof, with what of
    /// the walls comes with it.
    fn hanging_on(&self, b: Brick, high: i64, pull: f32) -> Vec<Brick> {
        let most = 1 + mix(self.ticks ^ b.pos.x as u64) % MOST_BRICKS;
        let mid = |b: &Brick| {
            let r = self.reach(b);
            (r.min + r.max) / 2
        };
        let at = mid(&b);
        let near = |o: &Brick| {
            let off = mid(o) - at;
            off.x.abs().max(off.z.abs()) <= HANGS && high - mid(o).y <= HANGS
        };
        let goes = |o: &Brick| {
            let shape = self.reg.get(o.kind.shape);
            !o.flags.anchors() && shape.is_some_and(|s| material::seconds(s, o).is_some())
        };
        let mut all = vec![b];
        let mut keys = Set::from_iter([b.key()]);
        let mut next = 0;
        while next < all.len() && (all.len() as u64) < most {
            for o in connect::connected(&self.reg, &self.world, &all[next]) {
                if (all.len() as u64) < most
                    && !keys.contains(&o.key())
                    && near(&o)
                    && goes(&o)
                    && self.pulls_off(&o, pull, &keys)
                {
                    keys.insert(o.key());
                    all.push(o);
                }
            }
            next += 1;
        }
        all
    }

    /// Whether `bricks`, which a storm left nothing to hold, are gone with it
    /// rather than falling.
    pub(crate) fn is_blown_away(&self, bricks: &[Brick]) -> bool {
        bricks.len() <= LITTLE || self.how_much_moves() >= MOST_SWEPT
    }

    /// `bricks`, which hang together, go with the `wind`: without `room` for
    /// more that moves, they're just gone. Returns what they may have held.
    fn goes_with(&mut self, bricks: Vec<Brick>, wind: DVec3, room: bool) -> Vec<Brick> {
        let (first, at) = (bricks[0], bricks[0].pos.as_dvec3());
        let bits = self.constructs.iter().filter(|c| c.crumb.is_some());
        let (mut lie, mut fly) = (0, 0);
        for c in bits {
            lie += 1;
            fly += !self.physics.asleep(c.body) as usize;
        }
        let natural = first.flags.contains(BrickFlags::NATURAL);
        let freed = if natural || !room || fly >= MOST_FLYING || lie >= MOST_BITS {
            self.break_off(&bricks)
        } else {
            self.carry_off(bricks, wind)
        };
        // (Its bits are seen to fly, and it's heard.)
        self.tell_crash(Crash {
            at: at.to_array(),
            lost: 1.0,
            bits: Some(first.kind.colour.0),
        });
        freed
    }

    fn carry_off(&mut self, bricks: Vec<Brick>, wind: DVec3) -> Vec<Brick> {
        let own: Set<_> = bricks.iter().map(|b| b.key()).collect();
        let freed: Vec<Brick> = (bricks.iter())
            .flat_map(|b| connect::connected(&self.reg, &self.world, b))
            .filter(|o| !own.contains(&o.key()))
            .collect();
        let k = self.lift_out(bricks, None);
        let c = &mut self.constructs[k];
        c.crumb = Some(self.ticks + LIES);
        let body = c.body;
        let (at, rot) = self.physics.pose(body);
        let mut motion = self.physics.motion_of(body);
        motion.speed = (wind * 0.005 + DVec3::Y * 4.0).as_vec3();
        self.physics.go_on(body, at, rot, motion);
        freed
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
    use brickstead_common::colour as c;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::rules::{Mode, Rules};
    use brickstead_common::weather::{Forced, Weather};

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
        let reg = brickstead_common::shape::ShapeRegistry::builtin();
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
        // (Whatever crashes do.)
        let (firm, loose) = left(rules(Storms::Damage, Crashes::Nothing));
        assert!(loose < 32, "{firm} and {loose}");
        let tough = Rules {
            toughness: 2.0,
            ..rules(Storms::Damage, Crashes::Nothing)
        };
        let (firm, _) = left(tough);
        // (Some's hit by what flies about.)
        assert!(firm > 48, "what's held well enough stays: {firm}");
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
                use brickstead_common::protocol::ServerMsg;
                hurt |= matches!(m, ServerMsg::Health(_, Some(Harm::Storm)));
            }
            assert_eq!(hurt, hurts, "{storms:?}");
        }
    }
}
