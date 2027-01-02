//! Volcanoes that erupt (`brickstead_worldgen::eruption` says when): lava
//! that breaks out under the rim and runs down the cone, goes cold and stays
//! there as rock, and what the rocks thrown out do where they come down.
//!
//! - The lava is the world's own fluid, so it runs as any does (`flow.rs`):
//!   round what stands in its way, and where a ditch leads it. What's come
//!   out of a vent, and what that ran on into, is kept in [`Hot`] till it's
//!   cold. Lava players have poured isn't, unless it runs together.
//! - Lava hardens where it hasn't moved for `COLD`, or where streams have run
//!   for `CRUSTS`, as it does in rain (`quench.rs`): a plate a cell, two by
//!   two where it can. It goes down in tongues as thick as a plate or so
//!   (`flow/creeping.rs`), and rock's left where those have been, not on all
//!   of the cone; what little comes off their edges, `THIN`, dries up. Nor does it raise that by more than
//!   `GROWS`, however often it erupts.
//! - Vents wait while there's `MOST_HOT` of it. That bounds what a tick does,
//!   whatever erupts (`what_an_eruption_costs`).
//! - By the rule `eruptions` it spares what's built: lava that comes near
//!   goes cold and is gone, and so does what runs into diggings. Or it does
//!   damage: what can burn or melt does, while stone, metal and glass hold
//!   it off.
//!
//! Only volcanoes near players do anything to the world. The land it does it
//! to is made ahead by other threads (`Hot::wanted`): the server has little of
//! what players only look at.

use std::collections::VecDeque;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::protocol::Crash;
use brickstead_common::quick::{Map, Set};
use brickstead_common::rules::{Crashes, Eruptions};
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::health::Harm;
use brickstead_common::survival::material::{self, Material};
use brickstead_common::water::{CELL, COLS, Fluid, Q};
use brickstead_common::weather::{Forced, Weather};
use brickstead_common::world::Brick;
use brickstead_worldgen::eruption::{self, Eruption, Rock};
use brickstead_worldgen::volcano::{self, Volcano};
use glam::swizzles::Vec3Swizzles as _;
use glam::{DVec3, I64Vec3, IVec3};

use crate::flow::{Cell, cell_box, section_of};
use crate::quench::ENOUGH;
use crate::saving::{HOT_FILE, HOT_MAGIC, Saves, read_saved};
use crate::{Client, FORCED_SECS, Server, TICK_HZ};

const STUD: i64 = 10;
const PLATE: i64 = 4;
/// Volcanoes this near (units) a player do something to the world.
const NEAR: i64 = 7000;
/// And this near they can be asked to erupt.
const ASKED_WITHIN: i64 = 40_000;
/// Who's near which is looked at every so many ticks.
const LOOKS: u64 = TICK_HZ as u64;
/// This long (ticks) after it last moved lava hardens.
const COLD: u64 = 9 * TICK_HZ as u64;
/// This long after the first came to where it is, or the last out of a vent,
/// it does though it moves: a trickle never lies still. (Long enough for what
/// comes out to get down what ran there before it.)
const CRUSTS: u64 = 70 * TICK_HZ as u64;
/// Less than this (steps) in a cell dries up (a film is somewhat less).
const THIN: i64 = 2 * ENOUGH;
/// What it loses (steps) each time it's looked at.
const DRIES: i64 = 3;
/// So often it's tried to harden a cell before it dries up instead.
const TRIES: u8 = 5;
/// How far (units) over the land as it was made rock piles up.
const GROWS: i64 = 60;
/// How far (studs) from its middle a vent pours.
const VENT: f64 = 6.0;
/// Cells of hot lava at most.
const MOST_HOT: usize = 10_000;
/// How many of them are looked at each time lava moves.
const A_TURN: usize = 300;
/// And how many of those that have just come, which are looked at first: they
/// may have to spare something.
const FRESH: usize = 640;
/// How far down (cells) lava falls in one go and is still known, and how far
/// to the side it runs.
const DROPS: i64 = 120;
const ASIDE: i64 = 2;
/// How near (units) to what's built lava comes where it has to spare it, to
/// each side; and how far under the land as it was made it runs.
const KEEPS_OFF: i64 = 45;
const DUG: i64 = 24;
/// Sections asked for in a tick: one that's saved is read there and then.
const ASKS: usize = 3;
/// Bricks it has burn or melt each time, and a rock breaks at most.
const BURNS: usize = 3;
const SMASHED: usize = 14;
/// How far (units) from where it comes down a rock breaks things and hurts.
const HITS: f64 = 24.0;
const HURTS: f64 = 90.0;

/// A cell of lava out of a volcano: when it last moved.
#[derive(Clone, Copy)]
struct Since {
    moved: u64,
    /// How often it should have hardened. It can't by bricks that fill some
    /// of its cell, or where somebody stands.
    tried: u8,
}

/// A column lava has run in: how high the last of it was, and since when
/// there's been some, or some on top of what has hardened.
#[derive(Clone, Copy)]
struct Ran {
    high: i64,
    from: u64,
}

/// The lava that hasn't gone cold yet.
#[derive(Default)]
pub(crate) struct Hot {
    cells: Map<Cell, Since>,
    /// They're looked at in turn.
    queue: VecDeque<Cell>,
    /// Those nobody has looked at yet.
    fresh: VecDeque<Cell>,
    /// Each column it's been in, till all of it is cold.
    ran: Map<(i64, i64), Ran>,
    /// Those near players that erupt, or are about to, and their vents.
    active: Vec<(Volcano, Eruption, Vec<Cell>)>,
    /// Sections it takes that aren't there yet.
    wanted: VecDeque<SectionPos>,
    /// When some last came out of a vent.
    poured: u64,
    unsaved: bool,
}

impl Hot {
    pub fn load(saves: &mut Option<Box<dyn Saves>>) -> Self {
        let all: Option<Vec<Cell>> = read_saved(saves, HOT_FILE, HOT_MAGIC, |s| s.load_hot());
        let mut hot = Self::default();
        for c in all.into_iter().flatten().take(MOST_HOT) {
            hot.add(c, 0);
        }
        hot.unsaved = false;
        hot
    }

    pub fn save(&mut self, saves: &mut dyn Saves) {
        if !self.unsaved {
            return;
        }
        let mut all: Vec<Cell> = self.cells.keys().copied().collect();
        all.sort_unstable();
        let mut data = HOT_MAGIC.to_vec();
        data.extend(bitcode::encode(&all));
        match saves.save_hot(&data) {
            Ok(()) => self.unsaved = false,
            Err(err) => log::error!("saving hot lava: {err}"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    fn add(&mut self, c: Cell, now: u64) {
        let new = Since {
            moved: now,
            tried: 0,
        };
        if self.cells.insert(c, new).is_none() {
            self.fresh.push_back(c);
        }
        self.ran_in(c, now);
        self.unsaved = true;
    }

    fn ran_in(&mut self, c: Cell, now: u64) {
        let new = Ran {
            high: c.1,
            from: now,
        };
        self.ran.entry((c.0, c.2)).or_insert(new).high = c.1;
    }

    /// What was in `c` hardens, and what it takes along (`crust_over`).
    fn hardens(&mut self, c: Cell, now: u64) {
        for (x, z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if let Some(ran) = self.ran.get_mut(&((c.0 & !1) + x, (c.2 & !1) + z)) {
                ran.from = now;
            }
        }
    }

    /// Whether the lava in `c` is a volcano's.
    pub fn has(&self, c: Cell) -> bool {
        self.cells.contains_key(&c)
    }

    /// How much lava runs in `c` has changed: if that, or some beside or over
    /// it, was a volcano's, so is this.
    pub fn moved(&mut self, c: Cell, now: u64) {
        if let Some(since) = self.cells.get_mut(&c) {
            since.moved = now;
            self.ran_in(c, now);
            return;
        }
        let (x, y, z) = c;
        let from = |dx: i64, dz: i64| {
            let high = self.ran.get(&(x + dx, z + dz));
            high.is_some_and(|r| (y - 3..y + DROPS).contains(&r.high))
        };
        let near = |dx: i64| {
            let left = ASIDE - dx.abs();
            (-left..=left).any(|dz| from(dx, dz))
        };
        if (-ASIDE..=ASIDE).any(near) {
            self.add(c, now);
        }
    }

    /// Lava goes on through `cells`, though there may be as much in them as
    /// before.
    pub fn still_run(&mut self, cells: &[Cell], now: u64) {
        for c in cells {
            if let Some(since) = self.cells.get_mut(c) {
                since.moved = now;
            }
        }
    }

    /// The same for all in `cells`, which ran in any order.
    pub fn all_moved(&mut self, mut cells: Vec<Cell>, now: u64) {
        loop {
            let n = cells.len();
            cells.retain(|c| {
                self.moved(*c, now);
                !self.has(*c)
            });
            if cells.is_empty() || cells.len() == n {
                return;
            }
        }
    }
}

impl Server {
    /// What volcanoes do in a tick, before the lava runs.
    pub(crate) fn erupt(&mut self) {
        if self.ticks.is_multiple_of(LOOKS) {
            self.look_for_eruptions();
            self.hot.wanted = self.land_for_lava().into();
        }
        let asks = ASKS.min(self.hot.wanted.len());
        for pos in self.hot.wanted.drain(..asks).collect::<Vec<_>>() {
            self.is_ready(pos);
        }
        if !self.hot.active.is_empty() {
            let active = std::mem::take(&mut self.hot.active);
            for (v, e, vents) in &active {
                self.pour_out(e, vents);
                self.rocks_land(v, e);
            }
            self.hot.active = active;
        }
        if !self.hot.is_empty() && self.flow.lava_next() {
            self.cool();
        }
    }

    fn look_for_eruptions(&mut self) {
        let was = std::mem::take(&mut self.hot.active);
        if self.rules.eruptions == Eruptions::Off {
            return;
        }
        let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
        let mut found: Vec<(Volcano, Eruption)> = Vec::new();
        for i in 0..self.clients.len() {
            // (Nothing happens for somebody only looking on.)
            let Some(at) = self.clients[i].pos.filter(|_| !self.spectates(i)) else {
                continue;
            };
            let (x, z) = (at.x as i64, at.z as i64);
            for v in volcano::near(self.seed, (x, x + 1), (z, z + 1), NEAR) {
                if !found.iter().any(|f| f.0 == v)
                    && let Some(e) = eruption::now(&v, secs, forced)
                {
                    found.push((v, e));
                }
            }
        }
        self.hot.active = (found.into_iter())
            .map(|(v, e)| {
                let old = was.iter().find(|o| o.0 == v && o.1 == e);
                let vents = old.map(|o| o.2.clone()).filter(|all| !all.is_empty());
                (v, e, vents.unwrap_or_else(|| self.vents(&v, &e)))
            })
            .collect();
    }

    /// The sections lava and rocks near players come to next that aren't
    /// loaded.
    fn land_for_lava(&self) -> Vec<SectionPos> {
        let mut all: Set<SectionPos> = Set::default();
        let mut round = |at: SectionPos, sides: &[(i32, i32)]| {
            for &(x, z) in sides {
                all.extend((-1..=1).map(|y| SectionPos(at.0 + IVec3::new(x, y, z))));
            }
        };
        let beside = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];
        let on = |(x, z): (i64, i64)| {
            let high = self.wg.surface_height(x, z);
            SectionPos::containing(I64Vec3::new(x, high, z))
        };
        let (secs, damage) = (
            self.weather_secs(),
            self.rules.eruptions == Eruptions::Damage,
        );
        for (v, e, _) in &self.hot.active {
            for at in e.vents(self.seed, v) {
                round(on(at), &beside);
            }
            for r in e.rocks(v, secs).filter(|_| damage) {
                round(on((r.to.x as i64, r.to.z as i64)), &beside[..1]);
            }
        }
        let hot: Set<SectionPos> = self.hot.cells.keys().map(|c| section_of(*c)).collect();
        for &at in &hot {
            let middle = at.origin().as_dvec3() + 0.5 * SECTION_SIZE as f64;
            let near = |c: &Client| {
                (c.pos).is_some_and(|p| (p - middle).xz().length() < 2.0 * NEAR as f64)
            };
            if self.clients.iter().any(near) {
                round(at, &beside);
            }
        }
        all.retain(|p| !self.loaded.contains(p));
        let mut all: Vec<_> = all.into_iter().collect();
        // (Where there's lava first, and from the top.)
        all.sort_by_key(|p| (!hot.contains(p), -p.0.y, p.0.x, p.0.z));
        all
    }

    /// Where lava breaks out of `v` in `e`: on top of what's there. None
    /// while the land there isn't loaded.
    fn vents(&self, v: &Volcano, e: &Eruption) -> Vec<Cell> {
        let mut out = Vec::new();
        for (x, z) in e.vents(self.seed, v) {
            let land = self.wg.surface_height(x, z);
            let here = SectionPos::containing(I64Vec3::new(x, land, z));
            if !self.loaded.contains(&here) {
                return Vec::new();
            }
            let top = self.topmost(x, z, (land - 200, land + 600));
            let high = top.map_or(land, |t| t.0);
            out.push((
                x.div_euclid(STUD),
                high.div_euclid(PLATE),
                z.div_euclid(STUD),
            ));
        }
        out
    }

    fn pour_out(&mut self, e: &Eruption, vents: &[Cell]) {
        let power = e.power(self.weather_secs());
        if power <= 0.0 || self.hot.cells.len() >= MOST_HOT || !self.flow.lava_next() {
            return;
        }
        let amount = (CELL as f64 * (0.35 + 0.65 * power)) as i64;
        // (Narrower the more there is: steady streams, rather than gushes.)
        let room = 1.0 - self.hot.cells.len() as f64 / MOST_HOT as f64;
        let wide = VENT * VENT * room;
        let side = VENT as i64;
        let spares = self.rules.eruptions != Eruptions::Damage;
        let mut solid = std::mem::take(&mut self.flow.solid);
        for &(x, y, z) in vents {
            // (Somebody has built right there.)
            if spares && self.is_to_spare((x, y, z)) {
                continue;
            }
            let all = (-side..=side).flat_map(|dx| (-side..=side).map(move |dz| (dx, dz)));
            for (dx, dz) in all.filter(|d| ((d.0 * d.0 + d.1 * d.1) as f64) < wide) {
                // (On the slope, and over what's gone cold in it.)
                let up = (y - side..y + 24).map(|y| (x + dx, y, z + dz));
                let Some(c) = up.into_iter().find(|c| !self.blocked(&mut solid, *c)) else {
                    continue;
                };
                let (a, natural, fluid) = self.held(c);
                if natural || a >= amount || a > 0 && fluid != Fluid::Lava {
                    continue;
                }
                self.hold(c, amount, Fluid::Lava);
                self.flow.wake(c);
                self.hot.add(c, self.ticks);
                self.hot.poured = self.ticks;
            }
        }
        self.flow.solid = solid;
    }

    /// Look at some of the hot lava: what has to spare what's built, or does
    /// it damage, and what has gone cold.
    fn cool(&mut self) {
        let spares = self.rules.eruptions != Eruptions::Damage;
        let mut burnt: Vec<Brick> = Vec::new();
        let mut crust: Vec<Cell> = Vec::new();
        let fresh = self.hot.fresh.len().min(FRESH);
        let mut looked: Vec<Cell> = self.hot.fresh.drain(..fresh).collect();
        let old = self.hot.queue.len().min(A_TURN);
        looked.extend(self.hot.queue.drain(..old));
        for (k, c) in looked.into_iter().enumerate() {
            let Some(&since) = self.hot.cells.get(&c) else {
                continue;
            };
            if !self.loaded.contains(&section_of(c)) {
                self.hot.queue.push_back(c);
                continue;
            }
            let (a, natural, fluid) = self.held(c);
            let gone = a == 0 || natural || fluid != Fluid::Lava;
            let ran = self.hot.ran.get(&(c.0, c.2)).map_or(0, |r| r.from);
            let crusts = self.ticks >= ran + CRUSTS;
            let cold = crusts || self.ticks >= (since.moved + COLD).min(self.hot.poured + CRUSTS);
            let no_rock = || a < ENOUGH && !crusts || since.tried > TRIES || self.is_grown(c);
            // (Something may have been built since it came.)
            let spare = || spares && (k < fresh || cold) && self.is_to_spare(c);
            if gone || cold && no_rock() || spare() {
                // (It has run on or is hard already, or it dries up.)
                if !gone {
                    self.hold(c, 0, Fluid::Lava);
                }
                self.hot.cells.remove(&c);
                self.hot.unsaved = true;
                continue;
            }
            self.hot.queue.push_back(c);
            if !spares && burnt.len() < BURNS {
                let b = self.burns(c);
                burnt.extend(b.filter(|b| !burnt.iter().any(|o| o.key() == b.key())));
            }
            if cold {
                if let Some(s) = self.hot.cells.get_mut(&c) {
                    s.tried += 1;
                }
                crust.push(c);
                self.hot.hardens(c, self.ticks);
            } else if a < THIN && k >= fresh {
                self.hold(c, (a - DRIES).max(0), Fluid::Lava);
            }
        }
        self.crust_over(&crust);
        if self.hot.is_empty() {
            self.hot.ran.clear();
        }
        if !burnt.is_empty() {
            self.smash(burnt);
        }
    }

    /// Whether the cone has grown as much as it may where `c` is.
    fn is_grown(&self, c: Cell) -> bool {
        let b = cell_box(c);
        b.max.y > self.wg.surface_height(b.min.x, b.min.z) + GROWS
    }

    /// Whether lava in `c` would be in somebody's way: near what's built or
    /// parked, or in what's been dug.
    fn is_to_spare(&self, c: Cell) -> bool {
        let b = cell_box(c);
        if b.max.y < self.wg.surface_height(b.min.x, b.min.z) - DUG {
            return true;
        }
        let round = WorldBox {
            min: b.min - I64Vec3::new(KEEPS_OFF, 20, KEEPS_OFF),
            max: b.max + I64Vec3::new(KEEPS_OFF, 60, KEEPS_OFF),
        };
        let mut built = false;
        self.world.query(&self.reg, round, |_, b| {
            // (Nor what's just lying there.)
            let land = b.flags.contains(BrickFlags::NATURAL);
            built |= !land && !b.flags.contains(BrickFlags::RESTING);
        });
        built || (self.constructs.iter()).any(|c| self.physics.bounds(c.body).intersects(round))
    }

    /// Something built beside the lava in `c` that doesn't stand it.
    fn burns(&self, c: Cell) -> Option<Brick> {
        let b = cell_box(c);
        let round = WorldBox {
            min: b.min - I64Vec3::new(1, 1, 1),
            max: b.max + I64Vec3::new(1, 1, 1),
        };
        let mut found = None;
        self.world.query(&self.reg, round, |_, b| {
            let holds = matches!(
                Material::of(b.kind.colour),
                Material::Stone
                    | Material::DeepStone
                    | Material::HardStone
                    | Material::Metal
                    | Material::Glass
            );
            if !holds && self.gives_way(&b, false) {
                found = Some(b);
            }
        });
        found
    }

    /// Whether `b` can be broken: what's built, or with `land` that too.
    fn gives_way(&self, b: &Brick, land: bool) -> bool {
        (land || !b.flags.contains(BrickFlags::NATURAL))
            && (self.reg.get(b.kind.shape)).is_some_and(|s| material::seconds(s, b).is_some())
    }

    /// What's thrown out and comes down in this tick.
    fn rocks_land(&mut self, v: &Volcano, e: &Eruption) {
        if self.rules.eruptions != Eruptions::Damage {
            return;
        }
        let now = self.weather_secs();
        let landing: Vec<Rock> = e.landing(v, now - 1.0 / TICK_HZ as f64, now).collect();
        for r in landing {
            self.rock_lands(&r);
        }
    }

    fn rock_lands(&mut self, r: &Rock) {
        let (x, z) = (r.to.x.floor() as i64, r.to.z.floor() as i64);
        let land = self.wg.surface_height(x, z);
        let side = SECTION_SIZE as i64;
        let top = self.topmost(x, z, (land - side, land + 3 * side));
        let high = top.map_or(land, |t| t.0);
        let at = DVec3::new(r.to.x, high as f64, r.to.z);
        let wide = HITS * (r.size / 20.0).max(0.8);
        let whole = WorldBox {
            min: (at - wide).floor().as_i64vec3(),
            max: (at + wide).ceil().as_i64vec3(),
        };
        let all = self.rules.crashes == Crashes::Everything;
        let mut hit = Vec::new();
        self.world.query(&self.reg, whole, |_, b| {
            if self.gives_way(&b, all) {
                hit.push(b);
            }
        });
        hit.sort_by_key(|b| ((b.pos.as_dvec3().distance(at)) as i64, b.pos.to_array()));
        hit.truncate(SMASHED);
        for i in 0..self.clients.len() {
            let Some(eye) = self.clients[i].pos else {
                continue;
            };
            let far = eye.distance(at);
            if far < HURTS {
                self.hurt(i, Harm::Eruption, 2 + (8.0 * (1.0 - far / HURTS)) as u8);
            }
        }
        if !hit.is_empty() {
            self.smash(hit);
        }
    }

    /// `bricks` are gone, and what they held may come down.
    fn smash(&mut self, bricks: Vec<Brick>) {
        let first = bricks[0];
        let mut freed = self.break_off(&bricks);
        freed.retain(|b| !bricks.iter().any(|o| o.key() == b.key()));
        self.tell_crash(Crash {
            at: first.pos.as_dvec3().to_array(),
            lost: 1.0,
            bits: Some(first.kind.colour.0),
        });
        self.blow_loose(freed);
    }

    /// The cells of section `pos`'s column `col` with loose lava in.
    pub(crate) fn lava_in(&self, pos: SectionPos, (x, z): (usize, usize)) -> Vec<Cell> {
        let Some(section) = self.world.section(pos) else {
            return Vec::new();
        };
        let base = (pos.0.as_i64vec3()) * COLS as i64;
        let low = pos.0.y as i64 * SECTION_SIZE as i64 * Q;
        (section.water().column(x, z).iter())
            .filter(|s| !s.natural && s.fluid == Fluid::Lava)
            .flat_map(|s| {
                let (lo, hi) = (low + s.lo as i64, low + s.hi as i64 - 1);
                lo.div_euclid(CELL)..=hi.div_euclid(CELL)
            })
            .map(|y| (base.x + x as i64, y, base.z + z as i64))
            .collect()
    }

    /// Have the volcano nearest to client `i` erupt, or say why not.
    pub(crate) fn have_erupt(&mut self, i: usize) -> Result<(), String> {
        if self.rules.eruptions == Eruptions::Off {
            return Err("Volcanoes only smoke here, as the rule eruptions is off.".into());
        }
        let at = self.clients[i].pos.unwrap_or_default();
        let v = eruption::nearest(self.seed, at.x, at.z, ASKED_WITHIN);
        let v = v.ok_or("no volcano near enough: /find volcano")?;
        let forced = Forced {
            kind: Weather::Eruption,
            x: v.x as f64,
            z: v.z as f64,
            since: self.weather_secs(),
        };
        self.forced = Some((forced, self.ticks + FORCED_SECS * TICK_HZ as u64));
        self.send_weather();
        Ok(())
    }

    /// Volcanoes near `p`, what they're up to, for those who ask.
    pub(crate) fn told_of_volcanoes(&self, p: DVec3) -> Option<String> {
        if p.y < 0.0 || self.rules.eruptions == Eruptions::Off {
            return None;
        }
        let v = eruption::nearest(self.seed, p.x, p.z, 2 * NEAR)?;
        Some(format!("the volcano near here {}", self.told_of(&v)))
    }

    /// What `v` is up to, as the end of a sentence.
    pub(crate) fn told_of(&self, v: &Volcano) -> String {
        if self.rules.eruptions == Eruptions::Off {
            return "only smokes, as the rule eruptions is off".into();
        }
        let secs = self.weather_secs();
        let now = eruption::now(v, secs, self.forced.map(|f| f.0));
        let Some(e) = now.or_else(|| eruption::next(v, secs)) else {
            return "is asleep".into();
        };
        let mins = ((e.from - secs) / 60.0).ceil() as i64;
        match mins {
            ..=0 => "is erupting".into(),
            1 => "is about to erupt".into(),
            2..=5 => format!("rumbles: it will erupt in {mins} minutes"),
            6..=99 => format!("is quiet: it erupts again in {mins} minutes"),
            _ => format!(
                "is quiet: it erupts again in some {} hours",
                (mins + 30) / 60
            ),
        }
    }
}

#[cfg(test)]
impl Server {
    /// For tests: how much is hot, where it breaks out, and what's hot too.
    pub(crate) fn hot_cells(&self) -> usize {
        self.hot.cells.len()
    }

    pub(crate) fn hot_list(&self) -> Vec<Cell> {
        self.hot.cells.keys().copied().collect()
    }

    pub(crate) fn hot_lowest(&self) -> i64 {
        self.hot
            .cells
            .keys()
            .map(|c| c.1 * PLATE)
            .min()
            .unwrap_or(i64::MAX)
    }

    pub(crate) fn vents_now(&self) -> Vec<Cell> {
        (self.hot.active.iter()).flat_map(|a| a.2.clone()).collect()
    }

    pub(crate) fn hot_again(&mut self, cells: &[Cell]) {
        cells.iter().for_each(|c| self.hot.add(*c, 0));
    }
}
