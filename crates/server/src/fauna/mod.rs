//! The animals (§15): which are about, and what they do.
//!
//! They live only near players: a few groups at a time come to be on land
//! that suits them, out of the way, and are gone again when everyone's
//! left. Nothing wild is saved; animals that are somebody's are.
//!
//! They're cheap by design. There are never more than `TOTAL`. Each thinks
//! only now and then (`mind.rs`), those far from everyone hardly ever,
//! groups once for all their members; in between they carry on to where
//! they were going. What they go by is a small map of the land (`way.rs`,
//! `ground.rs`), made on other threads. Players are told where those near
//! them are, less often the further off.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{DVec3, IVec2};
use superbrick_common::fauna::{Act, Body, Bond, Info, Move, REACH, SEEN, Species};
use superbrick_common::protocol::{PlayerId, Posture, ServerMsg};
use superbrick_common::worldgen::realms::{Layer, Slab};
use superbrick_common::worldgen::{Biome, SEA_LEVEL, biome};

use crate::ground::Tile;

mod body;
mod doings;
mod gulls;
mod manners;
mod mind;
mod needs;
mod way;

use crate::TICK_HZ;
use body::Fit;
use manners::Charge;
use needs::Needs;
use way::{Finder, Look, Map, Medium, Spot, tile_of};

/// A player's eyes above their feet (units).
pub const EYE: f64 = 50.0;

/// Most animals in the world, and round one player.
pub const TOTAL: usize = 240;
pub const PER_PLAYER: usize = 64;
/// They stop coming by themselves at this many round a player: ducklings
/// and such want room, too.
const ENOUGH: usize = 48;

/// The map reaches this many columns round each player, and is let go of
/// past this many.
const REACH_COLS: i32 = 5;
const FORGET_COLS: i32 = 7;
/// Tiles of it asked for at once.
const ASKING: usize = 16;
/// New animals appear between these distances (units) of a player, in
/// front of them only past `UNSEEN`; when a player's just come, from
/// `FIRST` on.
const APPEAR: (f64, f64) = (1900.0, 3300.0);
const UNSEEN: f64 = 2700.0;
const FIRST: f64 = 800.0;
/// How long (ticks) the land round a player who's just come fills up fast.
const FILLING: u64 = 20 * 30;
/// Groups further than this from every player are gone.
const GONE: f64 = 4700.0;
/// Ground from here up (units) is mountains.
const HIGH: f64 = 1100.0;
/// Faster than this (units a second) a player's only passing by.
const PASSING: f64 = 900.0;
/// A changed tile is made again after this long at the earliest (ticks).
const STALE_FOR: u64 = 20;

/// Quick, and good enough for animals.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(superbrick_common::worldgen::noise::mix(seed) | 1)
    }

    /// From 0 up to 1.
    pub fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }

    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// So many seconds, in ticks.
    pub fn secs(&mut self, lo: f64, hi: f64) -> u64 {
        (self.range(lo, hi) * TICK_HZ as f64) as u64
    }

    /// Any direction, level.
    pub fn way(&mut self) -> DVec3 {
        way::ahead(self.range(0.0, std::f64::consts::TAU))
    }
}

/// A player, as animals see them.
#[derive(Clone, Debug)]
pub struct Watcher {
    pub client: u32,
    pub player: PlayerId,
    pub feet: DVec3,
    pub yaw: f64,
    /// Standing, crouched or lying down.
    pub posture: Posture,
    /// Units a second, smoothed; and which way.
    pub speed: f64,
    going: DVec3,
    /// Seconds they've been standing still.
    pub still: f64,
    /// It's raining on them.
    pub wet: bool,
    /// On their own feet, neither flying nor riding.
    pub afoot: bool,
    /// When an animal last hit them (a tick).
    hit_at: u64,
    /// When they came (a tick).
    since: u64,
}

/// How things are now.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub tick: u64,
    pub seed: u64,
    /// Time of day, 0 midnight.
    pub day: f64,
}

impl Now {
    pub fn night(&self) -> bool {
        !(0.24..0.79).contains(&self.day)
    }

    /// Whether it's night as far as `species` minds: rabbits are about at
    /// dusk and dawn, and keep still at noon as well.
    fn late(&self, species: Species) -> bool {
        if species == Species::Rabbit {
            let d = self.day;
            return !((0.17..0.42).contains(&d) || (0.62..0.87).contains(&d));
        }
        self.night()
    }
}

/// What an animal's going by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// On its feet, or swimming at the surface if it does.
    Foot,
    /// In the water.
    Under,
    Air,
    /// Up a trunk.
    Trunk,
}

/// Whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Pet {
    pub owner: PlayerId,
    pub stay: bool,
    pub name: Option<String>,
}

pub struct Animal {
    pub id: u16,
    pub species: Species,
    pub variant: u8,
    pub young: bool,
    /// Its feet, or its middle if it flies or swims under water.
    pub at: DVec3,
    pub yaw: f64,
    /// How far (radians) its nose is up: with the slope under it.
    pub lean: f64,
    pub speed: f64,
    pub act: Act,
    /// What it's doing goes on until then.
    until: u64,
    think_at: u64,
    mode: Mode,
    /// Where it's going, and how fast it'd like to.
    aim: Option<DVec3>,
    pace: f64,
    /// Which way it's going to get there, and which side it last turned.
    course: f64,
    side: f64,
    way: Vec<DVec3>,
    /// How long it's got nowhere (ticks).
    stuck: u32,
    /// How its body fits where it is, and the pose that's for.
    fit: (Fit, Act),
    /// How long its body's been in its way (ticks) and from where it hasn't
    /// got on since; and how long it may squeeze through regardless, if
    /// that's been too long.
    wedged: (u32, DVec3),
    /// It's making room to turn: which way it steps, and for how long.
    dodge: (DVec3, u32),
    squeeze: u32,
    /// It swims at the surface now.
    pub afloat: bool,
    pub group: u16,
    /// Its place in the group: 0 leads.
    rank: u8,
    /// Frightened by something there, until then.
    fright: (DVec3, u64),
    /// Its flower, perch, tree or such.
    spot: DVec3,
    /// It sits up there, whatever's under it: a treetop, a roof, a jetty.
    perched: bool,
    /// How many of something it has seen to.
    count: u8,
    /// The trunk it's on: its middle, how far round it, and which way up.
    trunk: (DVec3, f64),
    born: u64,
    /// Where its flock was off to when it last flew after it.
    after: DVec3,
    /// Who it's getting used to, and how many times they've fed it.
    trust: Option<(PlayerId, u8)>,
    /// A skunk's: when it can spray again.
    spent: u64,
    /// When it was last fed, if it has been.
    fed: Option<u64>,
    pub pet: Option<Pet>,
    /// Goes up when what players know of it (`Info`) changes.
    rev: u8,
    /// Far from everyone: it thinks and moves seldom.
    far: bool,
}

/// What a group's about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Travel,
    Feed,
    /// At the water, to drink, wash or fish.
    Drink,
    /// After something smaller (`Group::hunt`).
    Hunt,
    Play,
    Rest,
    Sleep,
    /// Out of the rain.
    Shelter,
    /// All eyes on somebody.
    Watch,
    Howl,
    /// One of them's going at somebody (`Group::charge`).
    Charge,
}

/// Animals that keep together: a family, pack, herd, shoal, flock or
/// colony.
pub struct Group {
    pub species: Species,
    /// Ids, the leader first.
    pub members: Vec<u16>,
    home: DVec3,
    goal: DVec3,
    mood: Mood,
    until: u64,
    think_at: u64,
    since: u64,
    /// What frightened them, where they're off to, and until when.
    alarm: Option<(DVec3, DVec3, u64)>,
    needs: Needs,
    /// It's at home in the cold: what falls there is snow, and no bother.
    hardy: bool,
    /// Where the water is, when they're off to drink.
    water: DVec3,
    /// What they're after, and when they'd next go after something.
    hunt: Option<Hunt>,
    hunts_at: u64,
    /// Whom one of them's going at; not again until `calm_until`.
    charge: Option<Charge>,
    calm_until: u64,
    /// A polar bear's had a good look by then (0: nobody's there).
    stared: u64,
    /// Someone's feeding them there, until then.
    treat: Option<(DVec3, u64)>,
}

#[derive(Clone, Copy, Debug)]
struct Hunt {
    prey: u16,
    /// They've stopped creeping up, and run.
    rush: bool,
    /// They give up then.
    until: u64,
}

/// An animal as the others see it.
#[derive(Clone, Copy)]
struct Peek {
    id: u16,
    species: Species,
    young: bool,
    at: DVec3,
    yaw: f64,
    speed: f64,
    act: Act,
    group: u16,
    mode: Mode,
    pet: bool,
}

/// A pet as saved (`pets.bin`).
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct SavedPet {
    /// By name, so that kinds can come and go.
    kind: String,
    variant: u8,
    name: Option<String>,
    owner: PlayerId,
    stay: bool,
    at: [f64; 3],
}

const PETS_MAGIC: &[u8] = b"SBA1";
/// One player's pets, at most.
const MOST_PETS: usize = 12;
/// A pet left this far behind comes after its owner in one go.
const LEFT_BEHIND: f64 = 2400.0;

/// What a client has been told of an animal: where it was, and its `rev`.
type Told = HashMap<u16, (Move, DVec3, u8)>;

pub struct Fauna {
    /// Whether there are any animals (not without threads to look over the
    /// land).
    pub on: bool,
    /// Whether wild ones come by themselves (tests put them there).
    pub wild: bool,
    pub map: Map,
    /// Tiles that need making again, and from when.
    stale: HashMap<Slab, u64>,
    asking: HashSet<Slab>,
    pub animals: Vec<Animal>,
    /// Where each is in `animals`.
    slots: HashMap<u16, usize>,
    pub groups: BTreeMap<u16, Group>,
    next_id: u16,
    next_group: u16,
    finder: Finder,
    pub watchers: Vec<Watcher>,
    /// Pets not about: their owner isn't here, or nobody's near them.
    away: Vec<SavedPet>,
    /// `pets.bin` as last saved.
    saved: Vec<u8>,
    told: HashMap<u32, Told>,
    rng: Rng,
    peeks: Vec<Peek>,
    /// Blows not told of yet: whose client, and how they're pushed.
    shoves: Vec<(u32, DVec3)>,
}

impl Fauna {
    pub fn new(seed: u64, pets: Option<Vec<u8>>) -> Self {
        let away = match pets.as_deref().map(|d| d.strip_prefix(PETS_MAGIC)) {
            Some(Some(rest)) => bitcode::decode(rest).unwrap_or_else(|err| {
                log::error!("reading pets: {err}");
                Vec::new()
            }),
            Some(None) => {
                log::error!("reading pets: not a list of them");
                Vec::new()
            }
            None => Vec::new(),
        };
        Self {
            on: false,
            wild: true,
            map: Map::default(),
            stale: HashMap::new(),
            asking: HashSet::new(),
            animals: Vec::new(),
            slots: HashMap::new(),
            groups: BTreeMap::new(),
            next_id: 0,
            next_group: 0,
            finder: Finder::default(),
            watchers: Vec::new(),
            away,
            saved: pets.unwrap_or_default(),
            told: HashMap::new(),
            rng: Rng::new(seed ^ 0xfa_0a),
            peeks: Vec::new(),
            shoves: Vec::new(),
        }
    }

    /// Player `client` is at `feet`, `dt` seconds after they last were
    /// somewhere.
    pub fn see(&mut self, seen: Watcher, dt: f64, tick: u64) {
        match self.watchers.iter_mut().find(|w| w.client == seen.client) {
            Some(w) => {
                let far = seen.feet.distance(w.feet);
                if far > 600.0 {
                    // Put there: that's not moving.
                    (w.speed, w.still, w.going) = (0.0, 0.0, DVec3::ZERO);
                } else {
                    let (dt, k) = (dt.max(1e-3), (dt * 5.0).min(1.0));
                    w.speed += (far / dt - w.speed) * k;
                    w.going += ((seen.feet - w.feet) / dt - w.going) * k;
                }
                w.still = if w.speed < 25.0 { w.still + dt } else { 0.0 };
                (w.feet, w.yaw) = (seen.feet, seen.yaw);
                (w.player, w.afoot, w.posture) = (seen.player, seen.afoot, seen.posture);
            }
            None => self.watchers.push(Watcher {
                since: tick,
                ..seen
            }),
        }
    }

    pub fn watcher(client: u32, player: PlayerId, feet: DVec3, yaw: f64) -> Watcher {
        Watcher {
            client,
            player,
            feet,
            yaw,
            posture: Posture::Standing,
            speed: 0.0,
            going: DVec3::ZERO,
            still: 0.0,
            wet: false,
            afoot: true,
            hit_at: 0,
            since: 0,
        }
    }

    /// The animals' tick.
    pub fn tick(&mut self, now: Now) {
        if self.watchers.is_empty() {
            self.put_away_all();
            return;
        }
        if self.wild {
            self.populate(now);
        }
        if now.tick.is_multiple_of(10) {
            self.fetch_pets(now);
        }
        if now.tick.is_multiple_of(30) {
            self.thin_out();
        }
        self.peeks.clear();
        self.peeks.extend(self.animals.iter().map(|a| Peek {
            id: a.id,
            species: a.species,
            young: a.young,
            at: a.at,
            yaw: a.yaw,
            speed: a.speed,
            act: a.act,
            group: a.group,
            mode: a.mode,
            pet: a.pet.is_some(),
        }));
        self.groups_think(now);
        self.think(now);
        if let Some((who, way)) = self.finder.step(&self.map)
            && let Some(&i) = self.slots.get(&who)
        {
            self.animals[i].way = way;
            self.animals[i].stuck = 0;
        }
        for (i, a) in self.animals.iter_mut().enumerate() {
            // Those far off go three ticks' way every third.
            if !a.far {
                a.advance(&self.map, 1.0 / TICK_HZ as f64, now.tick);
            } else if (now.tick + i as u64).is_multiple_of(3) {
                a.advance(&self.map, 3.0 / TICK_HZ as f64, now.tick);
            }
        }
    }

    /// Whether it rains on player `client`.
    pub fn set_rain(&mut self, client: u32, wet: bool) {
        if let Some(w) = self.watchers.iter_mut().find(|w| w.client == client) {
            w.wet = wet;
        }
    }

    /// Whether it rains at `p`, as far as animals there care.
    fn wet(&self, p: DVec3) -> bool {
        let near = |w: &&Watcher| w.feet.distance_squared(p) as i64;
        (self.watchers.iter().min_by_key(near)).is_some_and(|w| w.wet)
    }

    /// Tiles of the map wanted next, nearest first, and forget those far
    /// off. The caller has them made (`asked`), and hands them in (`learn`).
    pub fn wants(&mut self, tick: u64) -> Vec<Slab> {
        let centres: Vec<Slab> = (self.watchers.iter())
            .filter(|w| w.speed < PASSING)
            .map(|w| tile_of(w.feet))
            .filter(|s| matches!(s.0, Layer::Ground | Layer::Sky))
            .collect();
        let far = |s: &Slab| {
            let away = |c: &Slab| {
                if c.0 == s.0 {
                    (c.1 - s.1).length_squared()
                } else {
                    i32::MAX
                }
            };
            centres.iter().map(away).min().unwrap_or(i32::MAX)
        };
        if tick.is_multiple_of(30) && !centres.is_empty() {
            let most = FORGET_COLS * FORGET_COLS;
            self.map.tiles.retain(|s, _| far(s) <= most);
            self.stale.retain(|s, _| far(s) <= most);
        }
        if self.asking.len() >= ASKING {
            return Vec::new();
        }
        let r = REACH_COLS;
        let mut out: Vec<Slab> = (centres.iter())
            .flat_map(|&(l, c)| {
                (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (l, c + IVec2::new(x, z))))
            })
            .filter(|s| far(s) <= r * r && !self.asking.contains(s))
            .filter(|s| {
                !self.map.tiles.contains_key(s) || self.stale.get(s).is_some_and(|&t| t <= tick)
            })
            .collect();
        out.sort_unstable_by_key(|s| (far(s), s.1.x, s.1.y));
        out.dedup();
        out.truncate(ASKING - self.asking.len());
        out
    }

    pub fn asked(&mut self, slab: Slab) {
        self.asking.insert(slab);
        self.stale.remove(&slab);
    }

    pub fn learn(&mut self, slab: Slab, tile: Tile) {
        self.asking.remove(&slab);
        self.map.tiles.insert(slab, tile);
    }

    /// Something was built, broken or flooded in column `slab`.
    pub fn changed(&mut self, slab: Slab, tick: u64) {
        // (Bricks reach over into the columns past it.)
        for d in crate::ground::FROM {
            let s = (slab.0, slab.1 - d);
            if self.map.tiles.contains_key(&s) || self.asking.contains(&s) {
                self.stale.entry(s).or_insert(tick + STALE_FOR);
            }
        }
    }

    fn wild_count(&self) -> usize {
        self.animals.iter().filter(|a| a.pet.is_none()).count()
    }

    /// How many wild ones there are round whichever player's nearest `p`.
    fn round_player(&self, p: DVec3) -> usize {
        let far = |w: &&Watcher| w.feet.distance_squared(p) as i64;
        let Some(w) = self.watchers.iter().min_by_key(far) else {
            return 0;
        };
        let near = |a: &&Animal| a.pet.is_none() && a.at.distance_squared(w.feet) < GONE * GONE;
        self.animals.iter().filter(near).count()
    }

    /// Whether `more` may come to be near `p`.
    fn room(&self, p: DVec3, more: usize) -> bool {
        let wild = self.wild_count() + more;
        // Once half of all there can be are about, everyone gets a share.
        let most = if wild > TOTAL / 2 {
            (TOTAL / self.watchers.len().max(1)).clamp(16, PER_PLAYER)
        } else {
            PER_PLAYER
        };
        wild <= TOTAL && self.round_player(p) + more <= most
    }

    /// Have some animals come to be somewhere round a player, if there's
    /// room for them.
    fn populate(&mut self, now: Now) {
        let i = (now.tick / 2) as usize % self.watchers.len();
        let w = self.watchers[i].clone();
        let filling = now.tick < w.since + FILLING;
        let every = if filling { 2 } else { 16 };
        if !now.tick.is_multiple_of(every)
            || w.speed > PASSING
            || self.round_player(w.feet) >= ENOUGH
        {
            return;
        }
        let (from, to) = if filling { (FIRST, APPEAR.1) } else { APPEAR };
        let dir = self.rng.way();
        // As likely anywhere.
        let k = self.rng.unit();
        let r = (from * from + (to * to - from * from) * k).sqrt();
        let p = w.feet + dir * r;
        if !filling && r < UNSEEN && dir.dot(way::ahead(w.yaw)) > 0.4 {
            return;
        }
        // Not where another player's standing.
        if (self.watchers.iter()).any(|o| (o.feet - p).with_y(0.0).length() < from.min(1500.0)) {
            return;
        }
        let Some(s) = self.map.at(p) else {
            return;
        };
        if (s.ground - w.feet.y).abs() > 2500.0 {
            return;
        }
        let p = p.with_y(s.ground);
        let Some((species, variant)) = self.suited(now, p, &s) else {
            return;
        };
        // One lot of a kind about, or two of small fry.
        let lots = match species {
            Species::Fish
            | Species::Squirrel
            | Species::Rabbit
            | Species::Songbird
            | Species::Butterfly => 2,
            Species::Duck | Species::Gull => 2,
            _ => 1,
        };
        let about = (self.groups.values())
            .filter(|g| g.species == species && g.goal.distance(p) < 4500.0)
            .count();
        if about < lots {
            self.settle(now, species, variant, p);
        }
    }

    /// What would live at `p`, one of those that would.
    fn suited(&mut self, now: Now, p: DVec3, s: &Spot) -> Option<(Species, u8)> {
        use Species::*;
        let seed = now.seed;
        let b = biome::biome(seed, p.x, p.z);
        let night = now.night();
        if tile_of(p).0 == Layer::Sky {
            return Some((Butterfly, 1));
        }
        if let Some(level) = s.water {
            let sea = level == SEA_LEVEL as f64;
            let vast = biome::vastness(seed, p.x, p.z);
            if s.depth() < 14.0 {
                return None;
            }
            let banks = [(260.0, 0.0), (-260.0, 0.0), (0.0, 260.0), (0.0, -260.0)];
            let shore = banks.iter().any(|&(x, z)| {
                let b = self.map.at(p + DVec3::new(x, 0.0, z));
                b.is_some_and(|b| b.water.is_none())
            });
            // (On the sea, and well out on lakes that large.)
            if !b.frozen() && (sea || !shore) && self.gulls_like(p, SEA_LEVEL as f64) {
                return Some((Gull, 0));
            }
            if shore && !b.frozen() && !b.sandy() && vast < 0.3 && self.rng.chance(0.5) {
                return Some((Duck, 0));
            }
            if s.depth() < 30.0 {
                return None;
            }
            let warm = biome::warm_water(seed, p.x, p.z);
            return Some((
                Fish,
                match (sea, warm) {
                    (true, true) => self.rng.below(2) as u8,
                    (true, false) => 3,
                    (false, _) => 2,
                },
            ));
        }
        if s.roof - s.ground < 40.0 {
            return None;
        }
        let sea = SEA_LEVEL as f64;
        if !b.frozen() && s.ground < sea + 400.0 && self.gulls_like(p, sea) {
            return Some((Gull, 0));
        }
        if s.ground >= sea && s.ground < sea + 13.0 && !b.frozen() && self.rng.chance(0.6) {
            let warm = biome::warm_water(seed, p.x, p.z);
            return Some((Crab, warm as u8 & self.rng.chance(0.4) as u8));
        }
        let list: &[(Species, u8, u32)] = match b {
            Biome::Temperate => &[
                (Deer, 0, 3),
                (Fox, 0, 2),
                (Squirrel, 1, 3),
                (Songbird, 0, 3),
                (Butterfly, 0, 3),
                (Bee, 0, 2),
                (Cat, 0, 1),
                (Raccoon, 0, 2),
                (Crow, 0, 2),
                (Rabbit, 0, 3),
                (Hedgehog, 0, 2),
                (Skunk, 0, 1),
            ],
            Biome::Forest => &[
                (Bear, 1, 2),
                (Bear, 0, 1),
                (Wolf, 0, 2),
                (Fox, 0, 2),
                (Raccoon, 0, 2),
                (Squirrel, 0, 4),
                (Deer, 0, 2),
                (Songbird, 1, 3),
                (Bee, 0, 1),
                (Cat, 0, 1),
                (Cougar, 0, 1),
                (Rabbit, 0, 1),
                (Hedgehog, 0, 1),
                (Skunk, 0, 2),
            ],
            Biome::Autumn => &[
                (Bear, 0, 2),
                (Squirrel, 0, 5),
                (Raccoon, 0, 3),
                (Deer, 0, 2),
                (Fox, 0, 2),
                (Songbird, 0, 2),
                (Crow, 0, 3),
                (Rabbit, 0, 2),
                (Hedgehog, 0, 3),
                (Skunk, 0, 1),
            ],
            Biome::Meadow => &[
                (Butterfly, 0, 5),
                (Butterfly, 2, 3),
                (Bee, 0, 5),
                (Deer, 0, 2),
                (Songbird, 2, 3),
                (Fox, 0, 1),
                (Crow, 0, 2),
                (Rabbit, 0, 4),
                (Hedgehog, 0, 1),
            ],
            Biome::Taiga => &[
                (Bear, 0, 2),
                (Wolf, 0, 3),
                (Deer, 2, 3),
                (Squirrel, 0, 3),
                (Fox, 1, 1),
                (Cougar, 0, 1),
            ],
            Biome::Snowy => &[
                (Wolf, 1, 3),
                (Deer, 2, 3),
                (Fox, 1, 2),
                (Bear, 2, 1),
                (Rabbit, 1, 2),
                (SnowLeopard, 0, 1),
            ],
            Biome::Arctic => &[(Bear, 2, 3), (Fox, 1, 3), (Wolf, 1, 1), (Rabbit, 1, 1)],
            Biome::Jungle | Biome::Rainforest => &[
                (Parrot, 0, 3),
                (Parrot, 1, 2),
                (Parrot, 2, 3),
                (Tiger, 0, 1),
                (Panther, 0, 1),
                (Panther, 2, 1),
                (Cat, 1, 2),
                (Butterfly, 1, 4),
            ],
            Biome::Tropical => &[
                (Parrot, 0, 3),
                (Parrot, 1, 2),
                (Butterfly, 0, 4),
                (Cat, 1, 1),
                (Panther, 1, 1),
            ],
            Biome::Desert => &[(Fox, 2, 3), (Cat, 2, 3), (Coyote, 1, 3), (Rabbit, 2, 2)],
            Biome::Badlands => &[(Fox, 2, 6), (Cat, 2, 6), (Coyote, 1, 6), (Cougar, 0, 1)],
            Biome::Steppe => &[
                (Deer, 0, 4),
                (Wolf, 0, 1),
                (Coyote, 0, 3),
                (Lion, 0, 1),
                (Cheetah, 0, 1),
                (Crow, 0, 2),
                (Fox, 0, 2),
                (Rabbit, 0, 2),
                (Skunk, 0, 1),
                (Songbird, 2, 3),
                (Butterfly, 2, 2),
            ],
            Biome::City => &[
                (Cat, 0, 5),
                (Raccoon, 0, 3),
                (Squirrel, 1, 3),
                (Songbird, 0, 4),
                (Crow, 0, 4),
                (Fox, 0, 1),
                (Hedgehog, 0, 2),
                (Skunk, 0, 1),
                (Butterfly, 0, 1),
            ],
            Biome::Magical => &[
                (Butterfly, 1, 6),
                (Deer, 0, 2),
                (Squirrel, 1, 2),
                (Fox, 0, 1),
            ],
        };
        // Up in the mountains there are the cats that climb.
        if s.ground > HIGH && self.rng.chance(0.12) {
            let cold = superbrick_common::weather::snow(seed, p, None) > 0.5;
            return Some(if cold { (SnowLeopard, 0) } else { (Cougar, 0) });
        }
        // Day's animals aren't out at night, but some do sleep in sight.
        let weight = |&(s, _, w): &(Species, u8, u32)| match s {
            Butterfly | Bee | Songbird | Crow if night => 0,
            Wolf | Coyote | Raccoon | Hedgehog | Skunk if night => 3 * w,
            _ => w,
        };
        let all: u32 = list.iter().map(weight).sum();
        let mut k = self.rng.below(all.max(1) as usize) as u32;
        for l in list {
            if k < weight(l) {
                return Some((l.0, l.1));
            }
            k -= weight(l);
        }
        None
    }

    /// A group of `species` comes to be at `p`, if it suits them there.
    pub fn settle(&mut self, now: Now, species: Species, variant: u8, p: DVec3) -> Option<u16> {
        use Species::*;
        let rng = &mut self.rng;
        let two = |rng: &mut Rng, lo: usize, hi: usize| lo + rng.below(hi - lo + 1);
        // The old ones' variants, and how many young.
        let (old, young): (Vec<u8>, usize) = match species {
            Bear if rng.chance(0.4) => (vec![variant], two(rng, 1, 2)),
            Bear | Cat => (vec![variant], 0),
            Wolf => (vec![variant; two(rng, 3, 5)], 0),
            // A pride: lionesses, their cubs, and a lion.
            Lion if variant == 0 => (vec![1, 1, 0], two(rng, 0, 2)),
            Lion => (vec![1, 1, 1, 0], 0),
            // The others by themselves, or with their young.
            Cougar | SnowLeopard | Cheetah | Tiger if rng.chance(0.25) => {
                (vec![variant], two(rng, 1, 2))
            }
            Cougar | SnowLeopard | Cheetah | Tiger | Panther => (vec![variant], 0),
            // By themselves, in twos, and in small packs.
            Coyote => match rng.below(6) {
                0 | 1 => (vec![variant], 0),
                2 | 3 => (vec![variant; 2], 0),
                4 => (vec![variant; 2], two(rng, 2, 3)),
                _ => (vec![variant; two(rng, 3, 4)], 0),
            },
            Fox => match rng.below(3) {
                0 => (vec![variant], two(rng, 2, 3)),
                1 => (vec![variant; 2], 0),
                _ => (vec![variant], 0),
            },
            Raccoon if rng.chance(0.6) => (vec![variant], two(rng, 2, 4)),
            Raccoon => (vec![variant; 2], 0),
            Squirrel => (vec![variant; two(rng, 1, 3)], 0),
            Rabbit => (vec![variant; two(rng, 3, 5)], two(rng, 0, 2)),
            Hedgehog => (vec![variant], 0),
            Skunk if rng.chance(0.4) => (vec![variant], two(rng, 2, 4)),
            Skunk => (vec![variant], 0),
            Deer => {
                // One stag, last; variants come in pairs.
                let mut v = vec![variant & !1; two(rng, 2, 4)];
                v.push(variant | 1);
                (v, two(rng, 0, 2))
            }
            Duck => match rng.below(4) {
                // Someone still to find somebody.
                0 => (vec![rng.below(2) as u8], 0),
                1 => (vec![0, 1], 0),
                _ => (vec![0, 1], two(rng, 3, 6)),
            },
            Fish => (vec![variant; two(rng, 5, 9)], 0),
            Crab => (vec![variant; two(rng, 2, 4)], 0),
            Parrot => (vec![variant; two(rng, 2, 4)], 0),
            Songbird => (vec![variant; two(rng, 3, 6)], 0),
            Crow => (vec![variant; two(rng, 2, 5)], 0),
            Gull => (vec![variant; two(rng, 3, 6)], two(rng, 0, 2)),
            Bee | Hive => (vec![0; two(rng, 4, 6)], 0),
            Butterfly => (vec![variant; two(rng, 2, 4)], 0),
        };
        let hive = matches!(species, Bee | Hive);
        let many = old.len() + young + hive as usize;
        if !self.room(p, many) {
            return None;
        }
        // Those that need a tree or flowers want them near.
        let trees = |map: &Map, far: f64| {
            let near = |t: &&(glam::I64Vec3, i64)| t.0.as_dvec3().distance(p) < far;
            let all = map.near(p, 2).flat_map(|t| t.trunks.iter());
            all.filter(near)
                .min_by_key(|t| t.0.as_dvec3().distance(p) as i64)
                .copied()
        };
        let flowers = |map: &Map, far: f64| {
            let all = map.near(p, 1).flat_map(|t| t.flowers.iter());
            all.filter(|f| f.as_dvec3().distance(p) < far).count()
        };
        let mut home = p;
        let species = if hive { Bee } else { species };
        match species {
            Squirrel => home = trees(&self.map, 900.0)?.0.as_dvec3(),
            Bee => {
                let (foot, bare) = trees(&self.map, 1200.0)?;
                if flowers(&self.map, 900.0) < 3 {
                    return None;
                }
                let up = (bare as f64 - 14.0).clamp(12.0, 46.0);
                home = foot.as_dvec3() + DVec3::new(0.0, up, 14.0);
            }
            Butterfly if flowers(&self.map, 700.0) < 2 => return None,
            Parrot => {
                let all = self.map.near(p, 2).flat_map(|t| t.perches.iter());
                home = all
                    .map(|q| q.as_dvec3())
                    .min_by_key(|q| (*q - p).with_y(0.0).length() as i64)?;
            }
            _ => {}
        }
        let g = self.new_group(now, species, home);
        if hive {
            let id = self.add(now, Hive, 0, false, home, g)?;
            let i = self.slots[&id];
            self.animals[i].yaw = std::f64::consts::PI;
        }
        // (Deer's variants come in pairs, hind and stag; the young are like
        // their mothers.)
        let child = match species {
            Deer => variant & !1,
            Duck => 0,
            Lion => 1,
            _ => variant,
        };
        for (k, v) in (old.iter().map(|&v| (v, false)))
            .chain((0..young).map(|_| (child, true)))
            .enumerate()
        {
            // Close together, wherever there's room.
            let m = medium(species);
            let mut at = home;
            for _ in 0..12 {
                let d = self.rng.way() * self.rng.range(0.2, 1.0) * (20.0 + 14.0 * k as f64);
                if let Some(s) = self.map.at(home + d)
                    && m.holds(&s)
                    && (s.ground - home.y).abs() < 60.0
                {
                    at = (home + d).with_y(surface(species, &s));
                    break;
                }
            }
            self.add(now, species, v.0, v.1, at, g);
        }
        Some(g)
    }

    fn new_group(&mut self, now: Now, species: Species, home: DVec3) -> u16 {
        loop {
            self.next_group = self.next_group.wrapping_add(1);
            if self.next_group != 0 && !self.groups.contains_key(&self.next_group) {
                break;
            }
        }
        let asleep = species.nocturnal() != now.late(species);
        let needs = Needs::new(&mut self.rng, now.tick, asleep);
        let first = self.rng.secs(10.0, 60.0);
        let hardy = superbrick_common::weather::snow(now.seed, home, None) > 0.5;
        self.groups.insert(
            self.next_group,
            Group {
                species,
                members: Vec::new(),
                home,
                goal: home,
                mood: Mood::Rest,
                until: 0,
                think_at: 0,
                since: now.tick,
                alarm: None,
                needs,
                hardy,
                water: home,
                hunt: None,
                hunts_at: now.tick + first,
                charge: None,
                calm_until: 0,
                stared: 0,
                treat: None,
            },
        );
        self.next_group
    }

    /// One more animal, in group `group` (0: none). Its id.
    fn add(
        &mut self,
        now: Now,
        species: Species,
        variant: u8,
        young: bool,
        at: DVec3,
        group: u16,
    ) -> Option<u16> {
        // (More than there can be wild: pets come on top.)
        if self.animals.len() >= 4 * TOTAL {
            return None;
        }
        loop {
            self.next_id = self.next_id.wrapping_add(1);
            if !self.slots.contains_key(&self.next_id) {
                break;
            }
        }
        let id = self.next_id;
        let mut rank = 0;
        if let Some(g) = self.groups.get_mut(&group) {
            rank = g.members.len() as u8;
            g.members.push(id);
        }
        let yaw = self.rng.range(0.0, std::f64::consts::TAU);
        self.slots.insert(id, self.animals.len());
        self.animals.push(Animal {
            id,
            species,
            variant,
            young,
            at,
            yaw,
            lean: 0.0,
            speed: 0.0,
            act: Act::Idle,
            until: 0,
            // Not all at once.
            think_at: now.tick + id as u64 % 12,
            mode: match species {
                Species::Fish => Mode::Under,
                Species::Bee | Species::Hive | Species::Butterfly => Mode::Air,
                _ => Mode::Foot,
            },
            aim: None,
            pace: 0.0,
            course: yaw,
            side: if id.is_multiple_of(2) { 1.0 } else { -1.0 },
            way: Vec::new(),
            stuck: 0,
            // (Looked at as soon as it's there.)
            fit: (Fit::unknown(), Act::Fly),
            wedged: (0, at),
            dodge: (DVec3::ZERO, 0),
            squeeze: 0,
            afloat: false,
            group,
            rank,
            fright: (at, 0),
            spot: at,
            perched: false,
            count: 0,
            trunk: (at, 0.0),
            born: now.tick,
            after: DVec3::NAN,
            trust: None,
            spent: 0,
            fed: None,
            pet: None,
            rev: 0,
            far: false,
        });
        Some(id)
    }

    /// Take out those `gone` says are.
    fn remove(&mut self, gone: impl Fn(&Animal) -> bool) {
        let before = self.animals.len();
        self.animals.retain(|a| !gone(a));
        if self.animals.len() == before {
            return;
        }
        self.slots = (self.animals.iter().enumerate())
            .map(|(i, a)| (a.id, i))
            .collect();
        let slots = &self.slots;
        self.groups.retain(|_, g| {
            g.members.retain(|m| slots.contains_key(m));
            !g.members.is_empty()
        });
        self.rank();
    }

    /// Tell each animal its place in its group again.
    fn rank(&mut self) {
        for (&id, g) in &self.groups {
            for (k, m) in g.members.iter().enumerate() {
                let a = &mut self.animals[self.slots[m]];
                (a.group, a.rank) = (id, k as u8);
            }
        }
    }

    /// Those nobody's near are gone (a group all together), or away if
    /// they're somebody's.
    fn thin_out(&mut self) {
        let near = |p: DVec3, far: f64| {
            (self.watchers.iter()).any(|w| w.feet.distance_squared(p) < far * far)
        };
        let mut kept: HashSet<u16> = HashSet::new();
        for a in &mut self.animals {
            if near(a.at, GONE) && self.map.at(a.at).is_some() {
                kept.insert(a.group);
            }
            a.far = !near(a.at, 2600.0);
        }
        let map = &self.map;
        let lost = |a: &Animal| match &a.pet {
            Some(p) => {
                let here = self.watchers.iter().any(|w| w.player == p.owner);
                !(near(a.at, GONE + 300.0) && map.at(a.at).is_some())
                    && (p.stay || !here || !near(a.at, 4.0 * GONE))
            }
            None => !kept.contains(&a.group) || !near(a.at, GONE + 1200.0),
        };
        let lost: HashSet<u16> = (self.animals.iter())
            .filter(|a| lost(a))
            .map(|a| a.id)
            .collect();
        if !lost.is_empty() {
            let away: Vec<_> = (self.animals.iter())
                .filter(|a| lost.contains(&a.id))
                .filter_map(saved)
                .collect();
            self.away.extend(away);
            self.remove(|a| lost.contains(&a.id));
        }
    }

    /// Nobody's here: nor is anything else.
    fn put_away_all(&mut self) {
        if self.animals.is_empty() {
            return;
        }
        self.away.extend(self.animals.iter().filter_map(saved));
        self.animals.clear();
        self.slots.clear();
        self.groups.clear();
        self.told.clear();
    }

    /// Bring back the pets whose owner's here, or that wait where someone's
    /// come; and those left behind, to their owner.
    fn fetch_pets(&mut self, now: Now) {
        let mut back = Vec::new();
        for (i, p) in self.away.iter().enumerate() {
            let at = DVec3::from_array(p.at);
            if p.stay {
                let near = self.watchers.iter().any(|w| w.feet.distance(at) < 4000.0);
                if near && let Some(s) = self.map.at(at) {
                    back.push((i, at.with_y(s.ground)));
                }
            } else if let Some(w) = self.watchers.iter().find(|w| w.player == p.owner)
                && let Some(to) = beside(&self.map, w, i)
            {
                back.push((i, to));
            }
        }
        for (i, at) in back.into_iter().rev() {
            let p = self.away.remove(i);
            let Some((species, _)) = Species::by_name(&p.kind) else {
                continue;
            };
            if let Some(id) = self.add(now, species, p.variant, false, at, 0) {
                let a = &mut self.animals[self.slots[&id]];
                a.pet = Some(Pet {
                    owner: p.owner,
                    stay: p.stay,
                    name: p.name,
                });
            }
        }
        for i in 0..self.animals.len() {
            let a = &self.animals[i];
            let Some(p) = a.pet.as_ref().filter(|p| !p.stay) else {
                continue;
            };
            let Some(w) = self.watchers.iter().find(|w| w.player == p.owner) else {
                continue;
            };
            let far = a.at.distance(w.feet);
            if (far > LEFT_BEHIND || (far > 700.0 && a.stuck > 90))
                && w.speed < PASSING
                && let Some(to) = beside(&self.map, w, i)
            {
                let a = &mut self.animals[i];
                (a.at, a.aim, a.stuck) = (to, None, 0);
                a.mode = Mode::Foot;
                a.way.clear();
            }
        }
    }

    /// Player `client` holds out food to animal `id`, or tells it to stay
    /// or come along, if it's theirs. What came of it.
    pub fn greet(&mut self, client: u32, id: u16, now: Now) -> Option<String> {
        let w = self.watchers.iter().find(|w| w.client == client)?.clone();
        let &i = self.slots.get(&id)?;
        let a = &mut self.animals[i];
        let species = a.species;
        let called = species.called(a.variant, a.young);
        // (An arm's length more than they're offered it at: both move.)
        if a.at.distance(w.feet) > REACH + 150.0 {
            return Some(format!("the {called} is too far off"));
        }
        if let Some(p) = &mut a.pet {
            let name = p.name.clone().unwrap_or_else(|| format!("the {called}"));
            if p.owner != w.player {
                return Some(format!("{name} is somebody else's"));
            }
            p.stay = !p.stay;
            a.rev = a.rev.wrapping_add(1);
            (a.aim, a.until, a.think_at) = (None, 0, now.tick);
            a.way.clear();
            return Some(if a.pet.as_ref().is_some_and(|p| p.stay) {
                format!("{name} waits here")
            } else {
                format!("{name} comes along")
            });
        }
        if !a.species.eats() {
            return Some(format!("the {called} has better things to do"));
        }
        if a.fed_within(now, 90) {
            return Some(format!("the {called} is still eating"));
        }
        a.fed = Some(now.tick);
        (a.act, a.until) = (Act::Eat, now.tick + 75);
        a.aim = None;
        a.fright.1 = 0;
        let to = way::towards(w.feet - a.at);
        (a.yaw, a.course) = (to, to);
        let Some(need) = a.species.traits().trusts_after.filter(|_| !a.young) else {
            // Nobody's pet, but the word gets round that there's food.
            let around = w.feet + (a.at - w.feet).normalize_or_zero() * 60.0;
            if let Some(g) = self.groups.get_mut(&a.group) {
                let long = if species == Species::Gull {
                    gulls::BEGS
                } else {
                    30 * 20
                };
                g.treat = Some((around, now.tick + long));
                g.alarm = None;
            }
            return Some(format!("the {called} eats out of your hand"));
        };
        let times = match a.trust {
            Some((p, n)) if p == w.player => n + 1,
            _ => 1,
        };
        a.trust = Some((w.player, times));
        if times < need {
            return Some(match need - times {
                1 => format!("the {called} all but trusts you"),
                _ => format!("the {called} takes it, and looks at you"),
            });
        }
        let own = |a: &&Animal| a.pet.as_ref().is_some_and(|p| p.owner == w.player);
        let away = self.away.iter().filter(|p| p.owner == w.player).count();
        if self.animals.iter().filter(own).count() + away >= MOST_PETS {
            return Some("you've as many pets as you can look after".into());
        }
        self.tame(i, w.player);
        Some(format!(
            "the {called} is yours now! E: stay or come along; /pet name ... names it"
        ))
    }

    /// Animal `i` is `owner`'s from now on.
    fn tame(&mut self, i: usize, owner: PlayerId) {
        let a = &mut self.animals[i];
        a.pet = Some(Pet {
            owner,
            stay: false,
            name: None,
        });
        a.rev = a.rev.wrapping_add(1);
        let (id, group) = (a.id, std::mem::take(&mut a.group));
        a.rank = 0;
        if let Some(g) = self.groups.get_mut(&group) {
            g.members.retain(|&m| m != id);
            if g.members.is_empty() {
                self.groups.remove(&group);
            }
        }
        self.rank();
    }

    /// `/pet ...` from player `client`.
    pub fn pet_command(&mut self, client: u32, args: &[&str]) -> String {
        const USAGE: &str = "usage: /pet [name NAME|come|stay|free] (the nearest of yours)";
        let Some(w) = self.watchers.iter().find(|w| w.client == client).cloned() else {
            return "there are no animals here".into();
        };
        let mine = |a: &Animal| a.pet.as_ref().is_some_and(|p| p.owner == w.player);
        let title = |a: &Animal| {
            let called = a.species.called(a.variant, a.young);
            let name = a.pet.as_ref().and_then(|p| p.name.clone());
            name.map_or_else(|| format!("the {called}"), |n| format!("{n} the {called}"))
        };
        if args.is_empty() {
            let here = self.animals.iter().filter(|a| mine(a)).map(title);
            let away = (self.away.iter().filter(|p| p.owner == w.player)).map(|p| {
                let name = p.name.clone().unwrap_or_else(|| "one".into());
                let (x, z) = (p.at[0] / 100.0, p.at[2] / 100.0);
                format!("{name} (waiting at x {x:.0}, z {z:.0})")
            });
            let all: Vec<_> = here.chain(away).collect();
            return if all.is_empty() {
                "you've no pets: stand still near a fox, cat, raccoon or parrot, and feed it (E)"
                    .into()
            } else {
                format!("yours: {}; {USAGE}", all.join(", "))
            };
        }
        let nearest = (0..self.animals.len())
            .filter(|&i| mine(&self.animals[i]))
            .min_by_key(|&i| self.animals[i].at.distance(w.feet) as i64);
        if args[0] == "come" {
            // All of them, wherever they are.
            let mut n = 0;
            for a in self.animals.iter_mut().filter(|a| mine(a)) {
                a.pet.as_mut().expect("mine").stay = false;
                a.rev = a.rev.wrapping_add(1);
                n += 1;
            }
            for p in self.away.iter_mut().filter(|p| p.owner == w.player) {
                p.stay = false;
                n += 1;
            }
            return format!("you call, and {n} come");
        }
        let Some(i) = nearest else {
            return "none of your pets is here".into();
        };
        let a = &mut self.animals[i];
        let title = title(a);
        match (args[0], args.get(1)) {
            ("name", Some(_)) => {
                let name: String = args[1..].join(" ").chars().take(20).collect();
                a.pet.as_mut().expect("mine").name = Some(name.clone());
                a.rev = a.rev.wrapping_add(1);
                format!("{title} is called {name} now")
            }
            ("stay", _) => {
                a.pet.as_mut().expect("mine").stay = true;
                a.rev = a.rev.wrapping_add(1);
                a.aim = None;
                format!("{title} waits here")
            }
            ("free", _) => {
                a.pet = None;
                a.trust = None;
                a.rev = a.rev.wrapping_add(1);
                let (id, species, at) = (a.id, a.species, a.at);
                let now = Now {
                    tick: 0,
                    seed: 0,
                    day: 0.5,
                };
                let g = self.new_group(now, species, at);
                self.groups.get_mut(&g).expect("new").members.push(id);
                self.rank();
                format!("{title} is free to go")
            }
            _ => USAGE.into(),
        }
    }

    /// `/animal kind`: a group of them in front of player `client` (for
    /// trying things out).
    pub fn summon(&mut self, client: u32, what: &str, now: Now) -> String {
        let Some((species, variant)) = Species::by_name(what) else {
            let all: Vec<_> = (Species::ALL.iter())
                .map(|s| format!("{s:?}").to_lowercase())
                .collect();
            return format!("/animal [{}], or a kind of one", all.join("|"));
        };
        let Some(w) = self.watchers.iter().find(|w| w.client == client).cloned() else {
            return "there are no animals here".into();
        };
        let m = medium(species);
        for far in [300.0, 400.0, 220.0, 550.0, 800.0, 1100.0, 1500.0] {
            for turn in [0.0, 0.3, -0.3, 0.7, -0.7] {
                let p = w.feet + way::ahead(w.yaw + turn) * far;
                // (Ducks can be ashore, but live on the water.)
                let suits = |s: &Spot| m.holds(s) && (species != Species::Duck || s.depth() > 12.0);
                let Some(s) = self.map.at(p).filter(suits) else {
                    continue;
                };
                let p = p.with_y(s.ground);
                if let Some(g) = self.settle(now, species, variant.unwrap_or(0), p) {
                    let n = self.groups[&g].members.len();
                    return format!("{n}: {what}");
                }
            }
        }
        format!("no place for a {what} in front of you (or too many animals already)")
    }

    /// The pets, for `pets.bin`, if that's changed since they were last
    /// asked for.
    pub fn to_save(&mut self) -> Option<Vec<u8>> {
        let all: Vec<SavedPet> = (self.animals.iter().filter_map(saved))
            .chain(self.away.iter().cloned())
            .collect();
        if all.is_empty() && self.saved.is_empty() {
            return None;
        }
        let mut data = PETS_MAGIC.to_vec();
        data.extend(bitcode::encode(&all));
        (data != self.saved).then_some(data)
    }

    pub fn has_saved(&mut self, data: Vec<u8>) {
        self.saved = data;
    }

    /// What to tell player `client`, at `eye`, this time (every third
    /// tick): who's come into sight or changed, who's gone, and where those
    /// near are, less often further off.
    pub fn tell(
        &mut self,
        client: u32,
        player: PlayerId,
        eye: DVec3,
        tick: u64,
    ) -> Option<ServerMsg> {
        let from = eye.floor().as_i64vec3();
        let told = self.told.entry(client).or_default();
        let (mut here, mut gone, mut moves) = (Vec::new(), Vec::new(), Vec::new());
        let mut seen = 0;
        for a in &self.animals {
            let far = a.at.distance(eye);
            let had = told.get(&a.id);
            if far > if had.is_some() { SEEN * 1.05 } else { SEEN } {
                continue;
            }
            seen += 1;
            let m = Move::new(a.id, a.at, from, a.yaw, a.act, a.afloat).leaning(a.lean);
            let every = superbrick_common::fauna::told_every(far) as u64;
            match had {
                Some(&(was, at, rev)) => {
                    if rev != a.rev {
                        here.push(a.info(player));
                    }
                    let moved = at.distance_squared(a.at) > 0.2 * 0.2
                        || (was.yaw, was.lean, was.act, was.afloat)
                            != (m.yaw, m.lean, m.act, m.afloat);
                    let due = (tick / 3 + a.id as u64).is_multiple_of(every);
                    if (moved && due) || rev != a.rev {
                        moves.push(m);
                        told.insert(a.id, (m, a.at, a.rev));
                    }
                }
                None => {
                    here.push(a.info(player));
                    moves.push(m);
                    told.insert(a.id, (m, a.at, a.rev));
                }
            }
        }
        if told.len() > seen {
            let slots = &self.slots;
            let animals = &self.animals;
            told.retain(|id, _| {
                let near = |&i: &usize| animals[i].at.distance(eye) <= SEEN * 1.05;
                let keep = slots.get(id).is_some_and(near);
                if !keep {
                    gone.push(*id);
                }
                keep
            });
        }
        (!here.is_empty() || !gone.is_empty() || !moves.is_empty()).then(|| ServerMsg::Animals {
            from: from.to_array(),
            here,
            gone,
            moves,
        })
    }

    /// Only these clients are still here.
    pub fn keep_clients(&mut self, here: impl Fn(u32) -> bool) {
        self.watchers.retain(|w| here(w.client));
        self.told.retain(|c, _| here(*c));
    }
}

/// What `species` gets about in.
fn medium(species: Species) -> Medium {
    match species {
        Species::Fish => Medium::Water { deep: 14.0 },
        s => Medium::land(&s.traits(), s.swims()),
    }
}

/// How high up `species` is at `s`, standing or swimming there.
fn surface(species: Species, s: &Spot) -> f64 {
    match species {
        Species::Fish => s.ground + 0.5 * s.depth(),
        Species::Duck | Species::Gull => s.footing(true),
        Species::Bee | Species::Butterfly => s.ground + 20.0,
        _ => s.ground,
    }
}

/// Somewhere by `w` for a pet to come to: behind them, on the ground.
fn beside(map: &Map, w: &Watcher, i: usize) -> Option<DVec3> {
    let m = medium(Species::Cat);
    [2.6, -2.6, 3.1, 2.0, -2.0].iter().find_map(|&turn| {
        let p = w.feet + way::ahead(w.yaw + turn) * (170.0 + 25.0 * (i % 4) as f64);
        let s = map.at(p)?;
        (m.holds(&s) && (s.ground - w.feet.y).abs() < 160.0).then(|| p.with_y(s.ground))
    })
}

fn saved(a: &Animal) -> Option<SavedPet> {
    let p = a.pet.as_ref()?;
    Some(SavedPet {
        kind: format!("{:?}", a.species),
        variant: a.variant,
        name: p.name.clone(),
        owner: p.owner,
        stay: p.stay,
        // (To the unit: a cat turning over needn't be saved again.)
        at: a.at.round().to_array(),
    })
}

impl Animal {
    fn fed_within(&self, now: Now, ticks: u64) -> bool {
        self.fed.is_some_and(|t| now.tick < t + ticks)
    }

    fn info(&self, to: PlayerId) -> Info {
        Info {
            id: self.id,
            species: self.species,
            variant: self.variant,
            young: self.young,
            bond: match &self.pet {
                None => Bond::Wild,
                Some(p) if p.owner == to => Bond::Yours,
                Some(_) => Bond::Theirs,
            },
            name: self.pet.as_ref().and_then(|p| p.name.clone()),
        }
    }

    /// Get on with where it's going, `dt` seconds.
    fn advance(&mut self, map: &Map, dt: f64, tick: u64) {
        match self.mode {
            Mode::Foot | Mode::Under => self.walk(map, dt, tick),
            Mode::Air => self.fly(map, dt),
            Mode::Trunk => self.climb(dt),
        }
    }

    fn walk(&mut self, map: &Map, dt: f64, tick: u64) {
        if self.perched {
            // (The ground under it is no matter.)
            (self.at, self.speed, self.afloat) = (self.spot, 0.0, false);
            let off = way::wrapped(self.course - self.yaw);
            self.yaw += off.clamp(-5.0 * dt, 5.0 * dt);
            return;
        }
        let m = medium(self.species);
        let look = Look::new(map, self.at.y);
        let Some(here) = look.at(self.at) else {
            return;
        };
        let under = self.mode == Mode::Under;
        // (From far off it doesn't show, and once it's nearer it gets itself
        // out of whatever it's in.)
        let body = self.body().filter(|_| !under && !self.far);
        let mut want = 0.0;
        // How far it is to where it's going.
        let mut left = f64::MAX;
        if let Some(aim) = self.aim {
            let to = self.way.first().copied().unwrap_or(aim);
            let d = (to - self.at).with_y(0.0);
            left = d.length();
            // (A large one needn't tread on every turn of its way.)
            let near = match &body {
                Some(b) if !self.way.is_empty() => b.half + 5.0,
                _ => 5.0,
            };
            if left < near + self.speed * dt {
                if self.way.is_empty() {
                    self.aim = None;
                } else {
                    self.way.remove(0);
                }
            } else {
                // Where to put its feet, a few times a second: its nose
                // gets there first, if it's going that far.
                if self.far || (tick + self.id as u64).is_multiple_of(3) {
                    let far = (self.pace * 0.22).clamp(16.0, 40.0).min(left.max(10.0));
                    let yaw = way::towards(d);
                    let roomy = body.filter(|_| self.squeeze == 0).and_then(|b| {
                        let far = (far + b.nose).min(left.max(10.0));
                        way::steer(&look, &m, self.at, yaw, far, self.side, body::width(&b))
                    });
                    match roomy.or_else(|| way::steer(&look, &m, self.at, yaw, far, self.side, 0.0))
                    {
                        Some((y, side)) => (self.course, self.side) = (y, side),
                        None => self.stuck += 9,
                    }
                }
                want = self.pace;
            }
        }
        // Crabs go sideways, everyone else the way they face.
        let sideways = self.species == Species::Crab;
        let facing = if sideways {
            // Whichever side's nearer.
            let q = std::f64::consts::FRAC_PI_2;
            let (a, b) = (self.course + q, self.course - q);
            if way::wrapped(a - self.yaw).abs() < way::wrapped(b - self.yaw).abs() {
                a
            } else {
                b
            }
        } else {
            self.course
        };
        let off = way::wrapped(facing - self.yaw);
        let faced = self.yaw;
        if want > 0.0 || self.aim.is_none() {
            // Small ones turn on the spot; big ones take their time.
            let long = self.species.traits().long * if self.young { 0.5 } else { 1.0 };
            let turn = (60.0 / (long + 4.0)).clamp(2.2, 7.0) * (1.0 + self.speed / 200.0);
            self.yaw += off.clamp(-turn * dt, turn * dt);
        }
        want *= off.cos().max(0.12);
        self.speed += (want - self.speed) * (dt * 7.0).min(1.0);
        if self.speed > 0.5 {
            let way = if sideways {
                way::ahead(self.course)
            } else {
                way::ahead(self.yaw)
            };
            let mut step = way * self.speed * dt;
            let fits = |p: DVec3| {
                look.at(p)
                    .is_some_and(|s| m.goes(&here, &s) || !m.holds(&here))
            };
            let mut goes = fits(self.at + step);
            if !goes {
                // Along it, then.
                for along in [step.with_x(0.0), step.with_z(0.0)] {
                    if along.length_squared() > 0.01 && fits(self.at + along) {
                        (step, goes) = (along, true);
                        break;
                    }
                }
            }
            let goes = goes
                && match &body {
                    Some(b) => self.fit_in(&look, b, &m, (step, faced, off), left, dt),
                    None => {
                        self.at += step;
                        true
                    }
                };
            if goes {
                self.stuck = self.stuck.saturating_sub(1);
            } else {
                self.speed *= 0.5;
                self.stuck += 1;
            }
        } else if let Some(b) = &body {
            // Turned, or in another pose; or what's round it has changed,
            // which is looked at now and then.
            let new = self.fit.1 != self.act || self.fit.0.jam > 0 || self.yaw != faced;
            if new || (tick + self.id as u64).is_multiple_of(45) {
                self.fit_in(&look, b, &m, (DVec3::ZERO, faced, off), left, dt);
            }
        }
        let here = look.at(self.at).unwrap_or(here);
        self.afloat = here.depth() > 5.0 && (under || self.species.swims());
        if under {
            let (lo, hi) = (here.ground + 6.0, here.water.unwrap_or(here.ground) - 5.0);
            let y = self.aim.map_or(self.at.y, |a| a.y).clamp(lo.min(hi), hi);
            self.at.y += (y - self.at.y).clamp(-30.0 * dt, 30.0 * dt);
            self.at.y = self.at.y.clamp(lo.min(hi), hi);
        } else {
            let mut y = here.footing(self.species.swims());
            let mut lean = 0.0;
            if let Some(legs) = self.species.legs(self.young) {
                // Those whose bodies don't matter now do lie along a slope.
                let looks = self.speed > 0.5 || self.yaw != faced || self.fit.0.y == f64::MIN;
                if body.is_none() && (looks || (tick + self.id as u64).is_multiple_of(45)) {
                    self.fit.0 = body::slope(&look, legs, &m, self.at, self.yaw).unwrap_or(Fit {
                        y,
                        ..Fit::default()
                    });
                    // (All of it is to be looked at once it does.)
                    self.fit.1 = Act::Fly;
                }
                if self.fit.0.y > f64::MIN {
                    (y, lean) = (self.fit.0.y, self.fit.0.lean);
                }
            }
            self.lean += (lean - self.lean) * (dt * 7.0).min(1.0);
            // Up and down steps in a stride, not at once.
            let quick = 60.0 + self.speed;
            self.at.y += (y - self.at.y).clamp(-2.0 * quick * dt, quick * dt);
            if (self.at.y - y).abs() > 60.0 {
                self.at.y = y;
            }
        }
    }

    /// The room it takes, if that matters.
    fn body(&self) -> Option<Body> {
        self.species.body(self.act, self.young)
    }

    /// Take `step`, having turned from `faced` with `off` still to turn, as
    /// far as its body has room: or stay as it was, or step aside, or back.
    /// Whether it got on.
    fn fit_in(
        &mut self,
        look: &Look,
        body: &Body,
        m: &Medium,
        (step, faced, off): (DVec3, f64, f64),
        left: f64,
        dt: f64,
    ) -> bool {
        let to = |at: DVec3, yaw: f64| body::fit(look, body, m, at, yaw);
        let here = look.at(self.at);
        let stands = |p: DVec3| {
            let there = look.at(p);
            here.zip(there)
                .is_some_and(|(a, b)| m.goes(&a, &b) || !m.holds(&a))
        };
        // In another pose, or with something built where it is, it's as it
        // is.
        let mut was = self.fit.0;
        if self.fit.1 != self.act || step == DVec3::ZERO {
            was = to(self.at, faced).unwrap_or(was);
            // With no room to swing its head about it only stands there.
            // (Where it's to lie down, it looks for room instead.)
            let lies = matches!(self.act, Act::Sit | Act::Sleep | Act::Huddle);
            if was.jam > 0
                && !lies
                && let Some(b) = self.species.body(Act::Idle, self.young)
                && b != *body
                && let Some(f) = body::fit(look, &b, m, self.at, faced)
                && f.jam < was.jam
            {
                (self.act, self.yaw) = (Act::Idle, faced);
                self.fit = (f, Act::Idle);
                return false;
            }
        }
        let yaw = self.yaw;
        self.fit.1 = self.act;
        // Backwards or sideways, where it hasn't room to turn; and in a
        // narrow place it doesn't try to, or it'd be stuck across it.
        let moves = step != DVec3::ZERO;
        let back = way::ahead(self.course) * (0.6 * self.species.traits().walk).min(self.pace) * dt;
        let sidles = moves && off.cos() < 0.5;
        if sidles
            && body::hemmed(look, body, self.at, faced)
            && stands(self.at + back)
            && let Some(f) = to(self.at + back, faced)
            && f.jam <= was.jam
        {
            self.at += back;
            (self.yaw, self.fit.0) = (faced, f);
            return true;
        }
        let Some(new) = to(self.at + step, yaw) else {
            self.yaw = faced;
            return false;
        };
        if self.wedged.1.distance_squared(self.at) > 40.0 * 40.0 {
            self.wedged = (0, self.at);
        }
        if self.wedged.0 > 100 && self.aim.is_some() {
            (self.wedged.0, self.squeeze) = (0, 40);
        }
        // Never further into anything than it is; or, squeezing, no more than
        // a brush with it.
        let most = if self.squeeze > 0 { 3 } else { 0 };
        self.squeeze = self.squeeze.saturating_sub(1);
        let dodging = moves && self.dodge.1 > 0;
        // (What it's in already, it gets out of first.)
        let free = new.jam == 0 || moves && (new.jam < was.jam || new.jam <= most);
        if free && !dodging {
            self.at += step;
            self.fit.0 = new;
            return true;
        }
        // As near a wall as its nose lets it is there.
        if moves && left < body.nose + 12.0 && new.jam > was.jam && self.way.is_empty() {
            self.aim = None;
            (self.yaw, self.fit.0, self.dodge.1) = (faced, was, 0);
            return true;
        }
        // Nor need it come to every turn of its way, if it can go on past.
        if let Some(&next) = self.way.get(1)
            && way::straight(look, m, self.at, next, body::width(body))
        {
            self.way.remove(0);
        }
        self.wedged.0 += 1;
        // It steps out of the way of what it'd turn into, for a stride: else
        // it'd be back the next moment.
        if !dodging {
            let away = if new.jam > 0 { new.away } else { was.away };
            // (Held on both sides, it's back the way it came.)
            self.dodge = (away.normalize_or(-way::ahead(faced)), 12);
        }
        let aside = self.dodge.0 * 45.0 * dt;
        self.dodge.1 -= 1;
        let tries = [
            Some((aside, yaw)),
            Some((aside, faced)),
            sidles.then_some((back, faced)),
            (moves && !sidles).then_some((step, faced)),
            moves.then_some((step, yaw)),
        ];
        // (Getting out may bring another corner of it in for a moment.)
        let most = if was.jam > 0 { was.jam + 1 } else { most };
        let better = |f: &Fit| f.jam <= most;
        for (d, yaw) in tries.into_iter().flatten() {
            if d.length_squared() > 1e-6
                && stands(self.at + d)
                && let Some(f) = to(self.at + d, yaw)
                && better(&f)
            {
                self.at += d;
                (self.yaw, self.fit.0) = (yaw, f);
                // (Shuffling about isn't getting on.)
                return d == back || d == step;
            }
        }
        (self.yaw, self.fit.0, self.dodge.1) = (faced, was, 0);
        // No room to be like that here: somewhere close by, then.
        if !moves && was.jam > 0 && self.wedged.0 > 20 {
            self.wedged.0 = 0;
            let near = (0..16).find_map(|k| {
                let far = if k < 8 { 25.0 } else { 45.0 };
                let d = way::ahead(faced + k as f64 * 0.785) * far;
                let room = |yaw: f64| to(self.at + d, yaw).is_some_and(|f| f.jam < was.jam);
                // (Not out from under a tree, either.)
                let covered = |p: DVec3| look.at(p).is_some_and(|s| s.roof < f64::MAX);
                let same = covered(self.at) == covered(self.at + d);
                (same && stands(self.at + d) && room(way::towards(d))).then_some(self.at + d)
            });
            if near.is_some() {
                (self.aim, self.act) = (near, Act::Idle);
                self.pace = self.species.traits().walk;
            }
        }
        false
    }

    fn fly(&mut self, map: &Map, dt: f64) {
        let Some(aim) = self.aim else {
            self.speed = 0.0;
            return;
        };
        let d = aim - self.at;
        let level = d.with_y(0.0).length();
        if d.length() < 3.0 + self.pace * dt {
            (self.at, self.aim) = (aim, None);
            return;
        }
        let small = matches!(self.species, Species::Bee | Species::Butterfly);
        // Over what's in the way: whatever's highest here and just ahead.
        let mut y = aim.y;
        if level > 45.0 {
            let on = self.at + way::ahead(self.yaw) * if small { 14.0 } else { 45.0 };
            let clear = if small { 9.0 } else { 26.0 };
            for p in [self.at, on] {
                if let Some(s) = map.at(p) {
                    let floor = s.water.unwrap_or(s.ground).max(s.ground);
                    // (Small ones go under trees.)
                    let over = if small && s.roof - s.ground > 30.0 {
                        floor
                    } else {
                        s.top.max(floor)
                    };
                    y = y.max(over + clear);
                }
            }
        }
        let turn = if small { 9.0 } else { 4.5 };
        self.course = way::towards(d);
        let off = way::wrapped(self.course - self.yaw);
        self.yaw += off.clamp(-turn * dt, turn * dt);
        // Slower to land and to turn.
        let slow = (level / 70.0).clamp(0.3, 1.0) * off.cos().max(0.35);
        self.speed += (self.pace * slow - self.speed) * (dt * 5.0).min(1.0);
        let go = if level < 25.0 {
            d.with_y(0.0) / level.max(1.0) * self.speed.min(level / dt)
        } else {
            way::ahead(self.yaw) * self.speed
        };
        self.at += go * dt;
        let climb = 0.75 * self.pace + 20.0;
        self.at.y += (y - self.at.y).clamp(-climb * dt, climb * dt);
    }

    /// Up, down or round the trunk.
    fn climb(&mut self, dt: f64) {
        let Some(aim) = self.aim else {
            self.speed = 0.0;
            return;
        };
        let dy = aim.y - self.at.y;
        let round = way::wrapped(aim.x - self.trunk.1);
        if dy.abs() < 1.5 && round.abs() < 0.1 {
            self.aim = None;
            return;
        }
        let r = self.trunk.0.y;
        self.at.y += dy.clamp(-self.pace * dt, self.pace * dt);
        self.trunk.1 += round.clamp(-self.pace * dt / r, self.pace * dt / r);
        self.speed = self.pace;
        self.on_trunk();
    }

    /// Sit it against its trunk, facing it. (`trunk` is the trunk's middle,
    /// with how thick it is for a height; aims on one are how far round and
    /// how high.)
    fn on_trunk(&mut self) {
        let (mid, a) = self.trunk;
        let out = way::ahead(a);
        self.at = DVec3::new(mid.x, self.at.y, mid.z) + out * mid.y;
        self.yaw = a + std::f64::consts::PI;
        self.course = self.yaw;
    }
}

#[cfg(test)]
mod tests;
