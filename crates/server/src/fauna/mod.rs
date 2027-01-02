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

use std::collections::{HashMap, HashSet};

use brickstead_common::fauna::{Act, Species};
use brickstead_common::layer::{Layer, Slab};
use brickstead_common::protocol::{HandLight, PlayerId, Posture};
use brickstead_common::quick;
use glam::{DVec3, IVec2};

use crate::ground::Tile;

pub mod bands;
mod beasts;
mod birds;
mod body;
mod coming;
mod crowd;
mod doings;
mod ducks;
mod fairies;
pub mod foes;
mod gulls;
mod kinds;
mod manners;
mod mind;
mod moving;
mod needs;
mod pets;
mod places;
mod small;
mod telling;
mod visits;
pub(crate) mod way;

use crate::{PLAYERS_INTERVAL, TICK_HZ};
use bands::{Bands, Stray};
use body::Fit;
use crowd::{Crowd, Peek};
use manners::Charge;
use needs::Needs;
use pets::SavedPet;
use telling::Told;
use way::{Finder, Look, Map, Medium, Spot, tile_of};

/// A player's eyes above their feet (units).
pub const EYE: f64 = 50.0;

/// Most animals in the world, and round one player.
pub const TOTAL: usize = 240;
pub const PER_PLAYER: usize = 64;

/// How many there may be; other than the usual only where it's measured
/// what more of them would cost.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub total: usize,
    pub per_player: usize,
}

/// They stop coming by themselves at this many round a player: ducklings
/// and such want room, too.
const ENOUGH: usize = 48;

/// Those further (units) from every player than this don't do things so
/// often.
const FAR: f64 = 2600.0;

/// How much less (at least 1) of everything each of `many` animals gets,
/// for there being so many: near by is that much nearer. So it costs more
/// to have more of them about, but not in proportion.
fn crowding(many: usize) -> f64 {
    (many as f64 / 800.0).sqrt().clamp(1.0, 4.0)
}

/// The map reaches this many columns round each player, and is let go of
/// past this many.
const REACH_COLS: i32 = 5;
const FORGET_COLS: i32 = 7;
/// Tiles of it asked for at once.
const ASKING: usize = 16;
/// Players whose surroundings are looked over for more at once.
const AT_ONCE: usize = 8;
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
        Self(brickstead_worldgen::noise::mix(seed) | 1)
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
    /// Foes go for them: they're alive, and can be hurt.
    pub prey: bool,
    /// What lights their way.
    pub light: HandLight,
    /// How dangerous it is where they are (`worldgen::danger`), if the rules
    /// have it so.
    pub danger: u8,
    /// When they last built something (a tick).
    pub built_at: Option<u64>,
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
    /// And of the year.
    pub year: brickstead_common::season::Year,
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
        if species == Species::Fairy {
            // Up from dawn till well after midnight.
            return (0.04..0.24).contains(&self.day);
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
    /// When it last got on (a tick).
    went_at: u64,
    /// Come to rest, doing that and facing that way: there's nothing to it
    /// until it does something else.
    rests: Option<(Act, f64)>,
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
    /// What one of the sea by itself has besides (`bands/strays.rs`).
    pub stray: Option<Box<Stray>>,
    /// What a foe has besides (`foes/`).
    fight: Option<Box<foes::Fight>>,
    /// Which change (`Fauna::changes`) the last in what players know of it
    /// (`Info`) was.
    rev: u32,
    /// Far from everyone: it thinks seldom.
    far: bool,
    /// Far enough, for how many there are, to move only every third tick
    /// and not to mind its body.
    rough: bool,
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
    /// Gone to see somebody who's standing still (`visits.rs`).
    Visit,
}

/// Animals that keep together: a family, pack, herd, shoal, flock or
/// colony.
pub struct Group {
    pub species: Species,
    /// Ids, the leader first.
    pub members: Vec<u16>,
    /// The band of the others that are with them, if there are more
    /// (`bands/following.rs`).
    pub with: Option<u16>,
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
    /// Whom one of them's going at; not again until `calm_until` (nor do
    /// those that go to see people).
    charge: Option<Charge>,
    calm_until: u64,
    /// A polar bear's had a good look by then (0: nobody's there).
    stared: u64,
    /// Someone's feeding them there, until then.
    treat: Option<(DVec3, u64)>,
    /// Whom foes are after.
    after: Option<foes::Quarry>,
}

#[derive(Clone, Copy, Debug)]
struct Hunt {
    prey: u16,
    /// They've stopped creeping up, and run.
    rush: bool,
    /// They'll get it, unless it gets away first.
    wins: bool,
    /// They give up then.
    until: u64,
}

pub struct Fauna {
    /// Whether there are any animals (not without threads to look over the
    /// land).
    pub on: bool,
    /// Whether wild ones come by themselves (tests put them there).
    pub wild: bool,
    pub limits: Limits,
    pub map: Map,
    /// Tiles that need making again, and from when.
    stale: HashMap<Slab, u64>,
    asking: HashSet<Slab>,
    pub animals: Vec<Animal>,
    /// Where each is in `animals`.
    slots: quick::Map<u16, usize>,
    pub groups: quick::Map<u16, Box<Group>>,
    next_id: u16,
    next_group: u16,
    finder: Finder,
    pub watchers: Vec<Watcher>,
    /// Pets not about: their owner isn't here, or nobody's near them.
    away: Vec<SavedPet>,
    /// `pets.bin` as last saved.
    saved: Vec<u8>,
    told: HashMap<u32, Told>,
    changes: u32,
    /// Goes up when any go.
    leavings: u32,
    rng: Rng,
    peeks: Crowd,
    /// Those hunters have got, gone once all have thought.
    caught: Vec<u16>,
    /// Blows not told of yet: whose client, and how they're pushed.
    shoves: Vec<(u32, DVec3)>,
    pub foes: foes::Foes,
    pub bands: Bands,
    /// How many days this world's been going (`Server::days`).
    pub days: f64,
}

impl Fauna {
    pub fn new(seed: u64, pets: Option<Vec<u8>>) -> Self {
        let (away, fished) = pets::read(pets.as_deref()).unwrap_or_else(|err| {
            log::error!("reading pets: {err}");
            Default::default()
        });
        Self {
            on: false,
            wild: true,
            limits: Limits {
                total: TOTAL,
                per_player: PER_PLAYER,
            },
            map: Map::default(),
            stale: HashMap::new(),
            asking: HashSet::new(),
            animals: Vec::new(),
            slots: Default::default(),
            groups: Default::default(),
            next_id: 0,
            next_group: 0,
            finder: Finder::default(),
            watchers: Vec::new(),
            away,
            saved: pets.unwrap_or_default(),
            told: HashMap::new(),
            changes: 0,
            leavings: 0,
            rng: Rng::new(seed ^ 0xfa_0a),
            caught: Vec::new(),
            peeks: Crowd::default(),
            shoves: Vec::new(),
            foes: Default::default(),
            bands: Bands::with(fished),
            days: 0.0,
        }
    }

    /// Player `client` is at `feet`, `dt` seconds after they last were
    /// somewhere.
    pub fn see(&mut self, seen: Watcher, dt: f64, tick: u64) {
        match self.watchers.iter_mut().find(|w| w.client == seen.client) {
            Some(w) => {
                let far = seen.feet.distance(w.feet);
                if far > 600.0 {
                    // Put there: that's not moving, but like coming anew.
                    w.since = tick;
                    (w.speed, w.still, w.going) = (0.0, 0.0, DVec3::ZERO);
                } else {
                    let (dt, k) = (dt.max(1e-3), (dt * 5.0).min(1.0));
                    w.speed += (far / dt - w.speed) * k;
                    w.going += ((seen.feet - w.feet) / dt - w.going) * k;
                }
                w.still = if w.speed < 25.0 { w.still + dt } else { 0.0 };
                (w.feet, w.yaw) = (seen.feet, seen.yaw);
                (w.player, w.afoot, w.posture) = (seen.player, seen.afoot, seen.posture);
                (w.prey, w.danger, w.built_at) = (seen.prey, seen.danger, seen.built_at);
                w.light = seen.light;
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
            prey: false,
            light: HandLight::None,
            danger: 0,
            built_at: None,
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
        self.peeks.look(&self.animals);
        self.groups_think(now);
        if !self.caught.is_empty() {
            let caught = std::mem::take(&mut self.caught);
            self.remove(|a| caught.contains(&a.id));
            self.peeks.look(&self.animals);
        }
        self.think(now);
        self.foes_tick(now);
        self.bands_tick(now);
        if let Some((who, way)) = self.finder.step(&self.map)
            && let Some(&i) = self.slots.get(&who)
        {
            self.animals[i].way = way;
            self.animals[i].stuck = 0;
        }
        for a in &mut self.animals {
            a.advance(&self.map, now.tick);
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
            // (Hell too when no foes come: `/animal` calls some up there.)
            .filter(|s| {
                matches!(
                    s.0,
                    Layer::Ground | Layer::Sky | Layer::Hell | Layer::Rooms(_)
                )
            })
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
        // (With everybody only passing there are none to go by.)
        if tick.is_multiple_of(30) && (!centres.is_empty() || self.watchers.is_empty()) {
            let most = FORGET_COLS * FORGET_COLS;
            self.map.tiles.retain(|s, _| far(s) <= most);
            self.stale.retain(|s, _| far(s) <= most);
        }
        if self.asking.len() >= ASKING {
            return Vec::new();
        }
        // (An island over the one they're on, or under it, is another place.)
        let (watchers, tiles) = (&self.watchers, &self.map.tiles);
        let level_off = |s: &Slab| {
            let made_for = |t: &Tile| {
                let near = |w: &&Watcher| {
                    (tile_of(w.feet).1 - s.1).length_squared() <= 2 * REACH_COLS * REACH_COLS
                };
                let mut near = watchers.iter().filter(near);
                near.any(|w| (t.suits.0..t.suits.1).contains(&(w.feet.y.floor() as i64)))
            };
            let stacked = s.0 == Layer::Sky || s.0.is_rooms();
            stacked && tiles.get(s).is_some_and(|t| !made_for(t))
        };
        // (Each goes by who they're looked for, not by everyone; and with
        // many players some are looked for each time, in turn.)
        let r = REACH_COLS;
        let turn = tick as usize / PLAYERS_INTERVAL as usize * AT_ONCE;
        let mut found: Vec<(i32, Slab)> = Vec::new();
        for k in 0..centres.len().min(AT_ONCE) {
            let (l, c) = centres[(turn + k) % centres.len()];
            let round = (-r..=r).flat_map(|z| (-r..=r).map(move |x| IVec2::new(x, z)));
            for d in round.filter(|d| d.length_squared() <= r * r) {
                let s = (l, c + d);
                let known =
                    self.map.tiles.contains_key(&s) && self.stale.get(&s).is_none_or(|&t| t > tick);
                if (!known || level_off(&s)) && !self.asking.contains(&s) {
                    found.push((d.length_squared(), s));
                }
            }
        }
        found.sort_unstable_by_key(|&(far, s)| (far, s.1.x, s.1.y));
        let mut out: Vec<Slab> = Vec::new();
        for (_, s) in found {
            if out.len() < ASKING && !out.contains(&s) {
                out.push(s);
            }
        }
        out.truncate(ASKING - self.asking.len());
        out
    }

    /// The height the tile over `slab` is wanted for: that of whoever's
    /// nearest.
    pub fn level(&self, slab: Slab) -> i64 {
        let off = |w: &&Watcher| {
            let at = tile_of(w.feet);
            (at.0 != slab.0, (at.1 - slab.1).length_squared())
        };
        let w = self.watchers.iter().min_by_key(off);
        w.map_or(0, |w| w.feet.y as i64)
    }

    /// Which of the lamps in the backrooms shine is what `is_lit` says.
    pub fn mind_lamps(&mut self, is_lit: impl Fn(&crate::ground::Lamp) -> bool) {
        let tiles = self.map.tiles.iter_mut().filter(|t| t.0.0.is_rooms());
        for lamp in tiles.flat_map(|t| &mut t.1.lamps) {
            lamp.on = is_lit(lamp);
        }
    }

    pub fn asked(&mut self, slab: Slab) {
        self.asking.insert(slab);
        self.stale.remove(&slab);
    }

    pub fn learn(&mut self, slab: Slab, tile: Tile) {
        self.asking.remove(&slab);
        self.map.tiles.insert(slab, tile);
    }

    /// Whether the map at `p` lags behind what's there.
    #[cfg(test)]
    pub fn lags_at(&self, p: DVec3) -> bool {
        let slab = tile_of(p);
        self.stale.contains_key(&slab) || self.asking.contains(&slab)
    }

    /// Whether any of the map is being made.
    #[cfg(test)]
    pub fn is_mapping(&self) -> bool {
        !self.asking.is_empty()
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

    /// Only these clients are still here.
    pub fn keep_clients(&mut self, here: impl Fn(u32) -> bool) {
        self.watchers.retain(|w| here(w.client));
        self.told.retain(|c, _| here(*c));
        self.bands.keep_clients(here);
    }
}

/// The layer of the world `p` is in.
pub fn layer_of(p: DVec3) -> Layer {
    tile_of(p).0
}

/// What `species` gets about in.
fn medium(species: Species) -> Medium {
    match species {
        Species::Sea => Medium::Water {
            deep: 4.0,
            tall: 0.0,
        },
        Species::BathDuck => Medium::Water {
            deep: foes::DEEP,
            tall: 34.0,
        },
        s => Medium::land(s.traits(), s.swims()),
    }
}

/// How high up `species` is at `s`, standing or swimming there.
fn surface(species: Species, s: &Spot) -> f64 {
    match species {
        Species::Sea => s.ground + 0.5 * s.depth(),
        Species::Duck | Species::Gull | Species::BathDuck => s.footing(true),
        Species::Bee | Species::Butterfly | Species::Moth => s.ground + 20.0,
        Species::Fairy => s.ground + 30.0,
        Species::Cinder | Species::Witch => s.footing(true) + 60.0,
        _ => s.ground,
    }
}

impl Animal {
    /// An animal nobody has.
    fn is_wild(&self) -> bool {
        self.pet.is_none() && self.fight.is_none()
    }

    fn fed_within(&self, now: Now, ticks: u64) -> bool {
        self.fed.is_some_and(|t| now.tick < t + ticks)
    }
}

#[cfg(test)]
mod tests;
