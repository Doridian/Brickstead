//! Goals at work (`common/src/goals.rs`, docs/progression.md §3): whoever
//! sees somebody do something says so with [`Server::did`], and that's all
//! it takes. Where somebody's got to is looked at now and then, each player
//! in a tick of their own.

use brickstead_common::goals::{Feat, GOALS, Place};
use brickstead_common::lattice::SECTION_SIZE;
use brickstead_common::layer::{FLOOR, HELL_TOP, SKY_FROM};
use brickstead_common::protocol::{Holding, ServerMsg};
use brickstead_common::rules::Eruptions;
use brickstead_common::world::Brick;
use brickstead_worldgen::realms::{self, Isle};
use brickstead_worldgen::{Biome, biome, eruption, volcano, weather};
use glam::DVec3;
use glam::swizzles::Vec3Swizzles as _;

use crate::{Server, TICK_HZ};

/// Ticks between two looks at where somebody is.
const LOOKS: u64 = 2 * TICK_HZ as u64;
/// Units to a metre.
const METRE: f64 = 100.0;
/// This deep (units) under the land it's underground.
const DEEP: i64 = 2000;
/// This high over it, what's driven flies.
const HIGH: f64 = 600.0;
/// Nobody goes further (units) than this from one look to the next: they
/// were put there.
const LEAP: f64 = 40_000.0;
/// A whale's near from here (units).
const BY_A_WHALE: f64 = 4000.0;
/// How near (units) a volcano's foot one has to be to have seen it erupt.
const IN_SIGHT: i64 = 4000;
/// How stormy it has to be.
const STORMY: f32 = 0.5;

impl Server {
    /// Client `i` did `feat`: any goals it counts for get on by it. Nothing
    /// in a creative world, or for who only looks on.
    pub(crate) fn did(&mut self, i: usize, feat: Feat) {
        if !self.survives(i) {
            return;
        }
        let Some(life) = self.life(i) else {
            return;
        };
        let steps = life.goals.did(&feat);
        if steps.is_empty() {
            return;
        }
        self.lives.unsaved = true;
        for s in steps {
            let goal = &GOALS[s.goal];
            self.clients[i].send(ServerMsg::Goal(s.goal as u16, s.kept, s.done));
            if !s.done {
                continue;
            }
            let mut gift = goal.gift();
            if !gift.is_empty() {
                self.put_in_bag(i, &mut gift);
                if !gift.is_empty() {
                    let line = "there was no room in your bag for all of what you got";
                    self.clients[i].send(ServerMsg::Chat(line.into()));
                }
            }
            let name = self.clients[i].name.clone();
            log::info!("{name} did {}", goal.name);
            if goal.big && self.rules.cheers {
                let line = format!("{name} reached a goal: {}", goal.title);
                for (k, c) in self.clients.iter_mut().enumerate() {
                    if k != i && c.player.is_some() && !c.gone {
                        c.send(ServerMsg::Chat(line.clone()));
                    }
                }
            }
        }
    }

    /// Client `i` built `b`.
    pub(crate) fn did_build(&mut self, i: usize, b: &Brick) {
        self.did_put(i, b);
        self.did_build_high(i, b);
    }

    /// The part of it about what `b` is.
    pub(crate) fn did_put(&mut self, i: usize, b: &Brick) {
        let Some(shape) = self.reg.get(b.kind.shape) else {
            return;
        };
        let name = shape.name.clone();
        self.did(
            i,
            Feat::Built {
                shape: &name,
                colour: b.kind.colour,
            },
        );
    }

    /// The part of it about how high `b` stands.
    pub(crate) fn did_build_high(&mut self, i: usize, b: &Brick) {
        let Some(shape) = self.reg.get(b.kind.shape) else {
            return;
        };
        let top = shape.placed_bounds(b.orient).to_world(b.pos).max.y;
        // (On the land, not on an island or in a cave.)
        if (0..SKY_FROM as i64 * SECTION_SIZE as i64).contains(&b.pos.y) {
            let over = top - self.wg.surface_height(b.pos.x, b.pos.z);
            if over > 0 {
                self.did(i, Feat::Tall((over as f64 / METRE) as u32));
            }
        }
    }

    /// The tick's share of it: where some of them have got to.
    pub(crate) fn look_at_goals(&mut self) {
        for i in 0..self.clients.len() {
            let c = &self.clients[i];
            if (self.ticks + 7 * c.id as u64).is_multiple_of(LOOKS)
                && self.survives(i)
                && self.alive(i)
            {
                self.look_where(i);
            }
        }
    }

    fn look_where(&mut self, i: usize) {
        let c = &mut self.clients[i];
        let Some(at) = c.pos else {
            return;
        };
        let was = c.at_work.looked_at.replace(at);
        let went = was.map_or(0.0, |w| at.distance(w));
        let metres = if went < LEAP { went / METRE } else { 0.0 };
        let glides = c.holding == Holding::Glider(true);
        // Whole metres count; the rest waits for the next look.
        let metres = metres + c.at_work.metres;
        c.at_work.metres = metres.fract();
        let (metres, id) = (metres as u32, c.id);
        let land = self.wg.surface_height(at.x as i64, at.z as i64);
        let ridden =
            (self.constructs.iter()).find(|k| k.ride.as_ref().is_some_and(|r| r.client == id));
        if let Some(k) = ridden {
            let water = self.wg.water_level(at.x as i64, at.z as i64);
            let air = at.y - land.max(water) as f64 > HIGH;
            let jet = self.reg.by_name("jet_engine");
            let jet = air && k.bricks.iter().any(|b| Some(b.kind.shape) == jet);
            if metres > 0 {
                self.did(i, Feat::Drove { metres, air, jet });
            }
        } else if glides && metres > 0 {
            self.did(i, Feat::Glided(metres));
        }
        self.did(i, Feat::Away((at.xz().length() / METRE) as u32));
        for place in self.places(i, at, land) {
            self.did(i, Feat::At(place));
        }
        // Up on the land, what kind it is.
        if at.y < (SKY_FROM as i64 * SECTION_SIZE as i64) as f64
            && at.y > (land - DEEP) as f64
            && biome::Ocean::at(self.seed, at.x, at.z).is_none()
        {
            let here = biome::biome(self.seed, at.x, at.z);
            if let Some(k) = Biome::ALL.iter().position(|b| *b == here) {
                self.did(i, Feat::Biome(k as u8));
            }
        }
    }

    /// Which places worth getting to `at` is, of those client `i` hasn't
    /// been to: `land` is the height of the ground there.
    fn places(&mut self, i: usize, at: DVec3, land: i64) -> Vec<Place> {
        let (seed, secs) = (self.seed, self.weather_secs());
        let forced = self.forced.map(|f| f.0);
        let Some(life) = self.life(i) else {
            return Vec::new();
        };
        let goals = life.goals.clone();
        let y = at.y as i64;
        let (sky, hell) = (y > SKY_FROM as i64 * SECTION_SIZE as i64, y < HELL_TOP);
        let ground = !sky && y > FLOOR;
        let storey = realms::rooms::depth(y);
        let isle = |kind: Option<Isle>| {
            sky && realms::isle_at(seed, at).is_some_and(|k| kind.is_none_or(|w| k == w))
        };
        let is = |place| match place {
            Place::Sea => ground && y > land && biome::Ocean::at(seed, at.x, at.z).is_some(),
            Place::Volcano => {
                let (x, z) = (at.x as i64, at.z as i64);
                let up = |v: volcano::Volcano| {
                    let d = DVec3::new((x - v.x) as f64, 0.0, (z - v.z) as f64).length();
                    d < (v.pool() * 2) as f64 && y > land - 200
                };
                ground && volcano::near(seed, (x, x + 1), (z, z + 1), 0).any(up)
            }
            Place::Eruption => {
                let (x, z) = (at.x as i64, at.z as i64);
                // (Where they don't, raging has to do.)
                let off = self.rules.eruptions == Eruptions::Off;
                let erupts = |v: volcano::Volcano| {
                    let now = eruption::now(&v, secs, forced);
                    let rages = off && volcano::fury(v.x, v.z, secs) > 0.8;
                    !v.underwater && (rages || !off && now.is_some_and(|e| e.power(secs) > 0.1))
                };
                let near = || volcano::near(seed, (x, x + 1), (z, z + 1), IN_SIGHT);
                ground && y > land - 200 && near().any(erupts)
            }
            Place::Cave => ground && y < land - DEEP,
            Place::Deep => y < FLOOR,
            Place::Hell => hell,
            Place::Ruins => hell && realms::ruin_at(seed, at.x, at.z),
            Place::Sky => isle(None),
            Place::Heaven => isle(Some(Isle::City)),
            Place::Space => at.y >= realms::space::FLOATS_FROM,
            Place::Backrooms => storey >= 1,
            Place::FarDown => storey >= 10,
            Place::Whale => {
                sky && (realms::whales(seed, (at.x, at.z), BY_A_WHALE).iter())
                    .any(|w| w.at(secs).at.distance(at) < BY_A_WHALE)
            }
            Place::Storm => {
                ground
                    && y > land - 200
                    && weather::at(seed, at.x, at.z, secs, forced).storm > STORMY
            }
        };
        const ALL: [Place; 14] = [
            Place::Sea,
            Place::Volcano,
            Place::Eruption,
            Place::Cave,
            Place::Deep,
            Place::Hell,
            Place::Ruins,
            Place::Sky,
            Place::Heaven,
            Place::Whale,
            Place::Storm,
            Place::Space,
            Place::Backrooms,
            Place::FarDown,
        ];
        let new = |p: &Place| goals.wants(*p) && is(*p);
        ALL.into_iter().filter(new).collect()
    }
}
