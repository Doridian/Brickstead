//! Many animals as one: a level of detail for them. A shoal is one thing here
//! (a [`Lot`]): of a kind, so many, somewhere and on its way, and more or less
//! frightened. Where each of its members is follows from that, the same for
//! everybody (`common/src/fauna/band/`). So it costs as much as one animal,
//! and as little to tell of.
//!
//! Only one that somebody has to do with becomes an animal of its own, right
//! where it was, and goes back once it's left alone (`strays.rs`).
//!
//! Who lives where in the water is in `homes.rs`, how they get about in
//! `leading.rs` and `bottom.rs`, and what they do to people in `harm.rs`. On
//! land bands are what most of a herd or a swarm is (`following.rs`), and high
//! up in the air flocks that pass over (`flights.rs`).

use std::collections::HashMap;

use brickstead_common::fauna::Species;
use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::band::{Band, BandNews, Change, FEARS, PAST, sea_kind};
use brickstead_common::protocol::ServerMsg;
use brickstead_common::quick;
use glam::DVec3;

use super::way::Look;
use super::{FILLING, Fauna, Now, PASSING, Watcher};
use homes::{HOMES, Home, SQUARE};

mod bottom;
mod fished;
mod flights;
mod following;
mod harm;
mod herds;
mod homes;
mod leading;
mod room;
mod strays;
mod wings;

pub use fished::Fished;
use flights::Flight;
use following::Following;
pub(super) use harm::Sting;
pub(super) use strays::wet_beside;
pub use strays::{KEPT, Stray};

/// Most bands in the world, and round one player; and most of their members
/// round one.
const TOTAL: usize = 600;
const PER_PLAYER: usize = 26;
const MEMBERS: usize = 320;
/// How near (units) one's home has to be for it to come, how far off they
/// can't be seen coming, the small ones and the large, and where they're
/// forgotten.
const FROM: f64 = 1750.0;
const UNSEEN: (f64, f64) = (1300.0, 1600.0);
const GONE: f64 = 2250.0;
/// Behind somebody's back they come nearer by than that.
const BEHIND: f64 = 450.0;
/// Players are told of those this near, and no longer once they're further
/// off than that by a bit.
const TOLD: f64 = 2300.0;
/// The same of those with a group on land, and of those high up.
const TOLD_LAND: f64 = brickstead_common::fauna::SEEN;
const TOLD_HIGH: f64 = 6200.0;
/// Knots and what frightens them are said this many ticks before they count:
/// till then everybody's been told.
const AHEAD: u64 = 8;
/// How often (ticks) it's looked at what frightens a band.
const LOOKS: u64 = 6;
/// Squares looked at round a player, each way.
const SQUARES: i32 = 3;
/// How long (ticks) till a home where they couldn't come is tried again.
const AGAIN: u64 = 45;

/// A home: its square, and which of that one's homes it is.
pub type Key = (i32, i32, u8);

/// Who frightens a band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Watcher(u32),
    Hunter(u16),
    /// A boat's hull, by which one it is.
    Hull(u32),
}

/// A shark after somebody.
#[derive(Clone, Copy, Debug)]
struct Hunt {
    client: u32,
    at: DVec3,
    pace: f64,
    until: u64,
}

/// A band, and what the server knows of it besides.
pub struct Lot {
    pub band: Band,
    pub kind: Kind,
    key: Option<Key>,
    /// What's new, and since when: the last few seconds of it.
    news: Vec<(u64, Change)>,
    goal: DVec3,
    /// It goes elsewhere then, whether it's got there or not.
    stays: u64,
    laid_at: u64,
    /// Someone's feeding them there, until then.
    treat: Option<(DVec3, u64)>,
    hunt: Option<Hunt>,
    /// Nothing's hunted, or minded, until then.
    calm_until: u64,
    sources: [Option<Source>; FEARS],
    /// They live on the shore, not under water.
    ashore: bool,
    /// Who holds on to which of them.
    held: Vec<(u32, u8)>,
    /// When each of those on the bottom goes somewhere else.
    hops: Vec<u64>,
}

impl Lot {
    fn new(h: &Home, key: Option<Key>, many: usize, now: Now) -> Self {
        let wide = homes::wide(h.kind, many);
        let what = (Species::Sea, h.variant);
        Self {
            band: Band::new(what, h.own as u32, h.at, many, wide),
            kind: h.kind,
            key,
            news: Vec::new(),
            goal: h.at,
            stays: 0,
            laid_at: now.tick,
            treat: None,
            hunt: None,
            calm_until: 0,
            sources: Default::default(),
            ashore: false,
            held: Vec::new(),
            hops: Vec::new(),
        }
    }

    /// Something's new, for everyone who's told of it.
    fn say(&mut self, tick: u64, change: Change) {
        self.band.change(change.clone());
        self.news.push((tick, change));
    }

    #[cfg(test)]
    pub fn holders(&self) -> usize {
        self.held.len()
    }

    /// Where its middle is.
    pub fn at(&self, tick: u64) -> DVec3 {
        let lead = self.band.lead(tick as f64);
        lead.map_or(self.band.home(), |l| l.at)
    }

    fn forget(&mut self, tick: u64) {
        self.band.forget(tick as u32);
        let old = |n: &(u64, Change)| n.0 + (PAST as u64) < tick;
        let past = self.news.partition_point(old);
        self.news.drain(..past);
    }
}

/// Which of some places are near another, without looking at all of them.
struct Nearby(quick::Map<(i32, i32), Vec<u32>>);

impl Nearby {
    const CELL: f64 = 700.0;

    fn cell(p: DVec3) -> (i32, i32) {
        let of = |v: f64| (v / Self::CELL).floor() as i32;
        (of(p.x), of(p.z))
    }

    fn new(all: impl Iterator<Item = DVec3>) -> Self {
        let mut cells: quick::Map<(i32, i32), Vec<u32>> = Default::default();
        for (k, p) in all.enumerate() {
            cells.entry(Self::cell(p)).or_default().push(k as u32);
        }
        Self(cells)
    }

    /// Those that may be within a cell's width of `p`.
    fn of(&self, p: DVec3) -> impl Iterator<Item = usize> {
        let (x, z) = Self::cell(p);
        (x - 1..=x + 1)
            .flat_map(move |x| (z - 1..=z + 1).map(move |z| (x, z)))
            .filter_map(|c| self.0.get(&c))
            .flatten()
            .map(|&k| k as usize)
    }
}

/// A band as players are told of it.
struct Shown<'a> {
    id: u16,
    band: &'a Band,
    news: &'a [(u64, Change)],
    at: DVec3,
    told: f64,
}

#[derive(Default)]
pub struct Bands {
    /// Those in the water, or at its edge.
    pub all: quick::Map<u16, Lot>,
    /// Those with a group on land.
    pub with: quick::Map<u16, Following>,
    /// Those passing over; and when the next do by each player.
    pub flights: quick::Map<u16, Flight>,
    flies: HashMap<u32, u64>,
    next: u16,
    /// Those who're known to live somewhere there's a band of already.
    settled: quick::Map<Key, u16>,
    /// Homes nobody comes to for now, and till when.
    tried: quick::Map<Key, u64>,
    /// Of which day, and whether by night, that is.
    when: Option<(i64, bool)>,
    /// How far round each player it's been looked.
    cursor: HashMap<u32, usize>,
    /// Which bands each client knows, and what of them as of which tick.
    told: HashMap<u32, (u64, quick::Map<u16, ()>)>,
    pub fished: Fished,
    /// Places on hulls of boats near players, and which boat's.
    pub hulls: Vec<(u32, DVec3)>,
    /// What's stung or bitten whom, not told of yet.
    pub(super) stings: Vec<Sting>,
    /// When each player last did something to one of them.
    acted: HashMap<u32, u64>,
}

impl Bands {
    pub fn with(fished: Fished) -> Self {
        Self {
            fished,
            ..Self::default()
        }
    }

    /// The number of the next band there is.
    fn free_id(&mut self) -> u16 {
        loop {
            self.next = self.next.wrapping_add(1);
            let id = self.next;
            let taken = self.all.contains_key(&id) || self.with.contains_key(&id);
            if id != 0 && !taken && !self.flights.contains_key(&id) {
                return id;
            }
        }
    }

    fn add(&mut self, lot: Lot) -> u16 {
        let id = self.free_id();
        if let Some(key) = lot.key {
            self.settled.insert(key, id);
        }
        self.all.insert(id, lot);
        id
    }

    fn adds_with(&mut self, others: Following) -> u16 {
        let id = self.free_id();
        self.with.insert(id, others);
        id
    }

    /// All there are: what's known of each, what's new of it, where it is, and
    /// how near (units) players are told of it.
    fn each(&self, tick: u64) -> impl Iterator<Item = Shown<'_>> {
        let sea = self.all.iter().map(move |(&id, l)| Shown {
            id,
            band: &l.band,
            news: &l.news,
            at: l.at(tick),
            told: TOLD,
        });
        let with = self.with.iter().map(move |(&id, f)| Shown {
            id,
            band: &f.band,
            news: &f.news,
            at: f.places(tick).next().map_or(f.band.home(), |p| p.1),
            told: TOLD_LAND,
        });
        let high = self.flights.iter().map(move |(&id, f)| Shown {
            id,
            band: &f.band,
            news: &f.news,
            at: f.at(tick),
            told: TOLD_HIGH,
        });
        sea.chain(with).chain(high)
    }

    /// Nobody's here.
    pub fn clear(&mut self) {
        let fished = std::mem::take(&mut self.fished);
        *self = Self {
            fished,
            next: self.next,
            ..Self::default()
        };
    }

    pub fn keep_clients(&mut self, here: impl Fn(u32) -> bool) {
        self.told.retain(|c, _| here(*c));
        self.cursor.retain(|c, _| here(*c));
        self.flies.retain(|c, _| here(*c));
        self.acted.retain(|c, _| here(*c));
        for lot in self.all.values_mut() {
            lot.held.retain(|h| here(h.0));
        }
    }
}

impl Fauna {
    /// The bands' tick.
    pub(super) fn bands_tick(&mut self, now: Now) {
        self.settle_bands(now);
        self.others_tick(now);
        self.flights_tick(now);
        let people = Nearby::new(self.watchers.iter().map(|w| w.feet));
        if now.tick.is_multiple_of(30) {
            self.leave_bands(now);
        }
        // (What they feared last goes on till they've been looked at again.)
        let hunters: Vec<(u16, DVec3)> = (self.bands.all.iter())
            .filter(|(_, l)| l.kind.feared())
            .map(|(&id, l)| (id, l.at(now.tick)))
            .collect();
        let hunters_near = Nearby::new(hunters.iter().map(|h| h.1));
        let hulls_near = Nearby::new(self.bands.hulls.iter().map(|h| h.1));
        let mut near = Vec::new();
        for (&id, lot) in &mut self.bands.all {
            let turn = (now.tick + id as u64).is_multiple_of(LOOKS);
            if turn {
                let at = lot.at(now.tick);
                near.clear();
                near.extend(people.of(at).map(|k| {
                    let w = &self.watchers[k];
                    (Source::Watcher(w.client), w.feet + DVec3::Y * 25.0, w.going)
                }));
                lot.mind(&near, &self.watchers, now, || {
                    let others = hunters_near.of(at).map(|k| hunters[k]);
                    let others = others
                        .filter(|h| h.0 != id)
                        .map(|h| (Source::Hunter(h.0), h.1));
                    let hulls = hulls_near.of(at).map(|k| self.bands.hulls[k]);
                    others
                        .chain(hulls.map(|h| (Source::Hull(h.0), h.1)))
                        .collect()
                });
                lot.treat.take_if(|t| t.1 < now.tick);
                lot.forget(now.tick);
            }
            let look = Look::new(&self.map, lot.goal.y);
            if lot.kind.swims().is_some() {
                lot.lay(&look, &mut self.rng, now);
            } else if (now.tick + id as u64).is_multiple_of(3) {
                let home = lot.band.home();
                let by: Vec<(DVec3, f64)> = (people.of(home))
                    .map(|k| &self.watchers[k])
                    .map(|w| (w.feet + DVec3::Y * 10.0, super::mind::manner(w, home)))
                    .collect();
                let rests = lot.ashore && now.night();
                lot.hop(&look, &mut self.rng, now, &by, rests);
            }
        }
        self.bands_harm(&people, now);
    }

    /// Have those who live near a player come, a home or a few at a time.
    fn settle_bands(&mut self, now: Now) {
        if !self.wild || self.watchers.is_empty() {
            return;
        }
        let when = (self.days.floor() as i64, now.night());
        let b = &mut self.bands;
        if b.when.replace(when) != Some(when) {
            b.tried.clear();
        }
        let k = now.tick as usize % self.watchers.len().max(2);
        let Some(w) = self.watchers.get(k).cloned() else {
            return;
        };
        let deep = brickstead_worldgen::SEA_LEVEL as f64 + 4.0 * FROM;
        let ground = super::layer_of(w.feet) == brickstead_common::layer::Layer::Ground;
        if !ground || w.feet.y > deep || w.speed > PASSING {
            return;
        }
        let filling = now.tick < w.since + FILLING;
        let side = 2 * SQUARES + 1;
        let homes = (side * side) as usize * HOMES;
        let cursor = b.cursor.entry(w.client).or_default();
        let from = *cursor;
        let some = if filling { 16 } else { 4 };
        *cursor = (from + some) % homes;
        let square = |v: f64| (v / SQUARE).floor() as i32;
        let (x, z) = (square(w.feet.x), square(w.feet.z));
        for k in (from..from + some).map(|k| k % homes) {
            let (n, home) = ((k / HOMES) as i32, (k % HOMES) as u8);
            let key = (x + n % side - SQUARES, z + n / side - SQUARES, home);
            let b = &mut self.bands;
            if b.settled.contains_key(&key) || b.tried.get(&key).is_some_and(|&t| t > now.tick) {
                continue;
            }
            let Ok(home) = homes::home(&self.map, now.seed, key, when.0, when.1) else {
                b.tried.insert(key, now.tick + 15);
                continue;
            };
            let Some(home) = home else {
                b.tried.insert(key, u64::MAX);
                continue;
            };
            if home.at.distance(w.feet) > FROM || !self.may_come(&w, &home, filling, now) {
                continue;
            }
            let gone = self.bands.fished.missing(key, self.days);
            let many = homes::many(&home).saturating_sub(gone as usize);
            if many == 0 || self.settle_band(&home, Some(key), many, now).is_none() {
                self.bands.tried.insert(key, now.tick + AGAIN);
            }
        }
    }

    /// Whether there's room for more at `home`, near `w`, and nobody sees them
    /// come.
    fn may_come(&self, w: &Watcher, home: &Home, filling: bool, now: Now) -> bool {
        let unseen = if home.kind.large() {
            UNSEEN.1
        } else {
            UNSEEN.0
        };
        let hidden = |o: &Watcher| {
            let d = home.at - o.feet;
            let far = d.length();
            let behind = far > BEHIND && d.dot(super::way::ahead(o.yaw)) < -0.2 * far;
            far > unseen || behind || now.tick < o.since + FILLING
        };
        if !(filling || hidden(w)) || !self.watchers.iter().all(hidden) {
            return false;
        }
        let all = &self.bands.all;
        let near = all
            .values()
            .filter(|l| l.at(now.tick).distance(w.feet) < GONE);
        let (bands, members) = near.fold((0, 0), |n, l| (n.0 + 1, n.1 + l.band.many()));
        all.len() < TOTAL && bands < PER_PLAYER && members < MEMBERS
    }

    /// So many of them at `home`, if there's room for them there.
    fn settle_band(&mut self, home: &Home, key: Option<Key>, many: usize, now: Now) -> Option<u16> {
        let mut lot = Lot::new(home, key, many, now);
        let look = Look::new(&self.map, home.at.y);
        let fits = if home.kind.swims().is_some() {
            lot.start(&look, &mut self.rng, now)
        } else {
            lot.sit(&look, &mut self.rng, now, many)
        };
        fits.then(|| self.bands.add(lot))
    }

    /// Those nobody's near are gone.
    fn leave_bands(&mut self, now: Now) {
        let watchers = &self.watchers;
        let b = &mut self.bands;
        b.all.retain(|_, l| {
            let at = l.at(now.tick);
            let near = |w: &Watcher| w.feet.distance_squared(at) < GONE * GONE;
            l.band.many() > 0 && watchers.iter().any(near)
        });
        let all = &b.all;
        b.settled.retain(|_, id| all.contains_key(id));
        if b.tried.len() > 20_000 {
            b.tried.clear();
        }
    }

    /// What to tell player `client`, at `eye`, of the bands there.
    pub fn tell_bands(&mut self, client: u32, eye: DVec3, tick: u64) -> Option<ServerMsg> {
        let b = &mut self.bands;
        let (since, was) = b.told.remove(&client).unwrap_or_default();
        let mut known: quick::Map<u16, ()> = Default::default();
        let mut out = BandNews {
            tick: tick as u32,
            ..BandNews::default()
        };
        for s in b.each(tick) {
            let knows = was.contains_key(&s.id);
            let near = s.told + if knows { 200.0 } else { 0.0 };
            if s.at.distance_squared(eye) > near * near {
                continue;
            }
            known.insert(s.id, ());
            if knows {
                let new = s.news.iter().filter(|n| n.0 > since);
                out.news.extend(new.map(|n| (s.id, n.1.clone())));
            } else {
                out.come.push((s.id, s.band.clone()));
            }
        }
        out.gone = (was.keys().copied())
            .filter(|id| !known.contains_key(id))
            .collect();
        b.told.insert(client, (tick, known));
        let said = !(out.come.is_empty() && out.gone.is_empty() && out.news.is_empty());
        said.then_some(ServerMsg::Bands(out))
    }

    /// `/animal shark` and such: some of them in front of player `client`.
    pub(super) fn summon_band(&mut self, client: u32, variant: u8, now: Now) -> Option<usize> {
        let w = self.watchers.iter().find(|w| w.client == client)?.clone();
        let kind = sea_kind(variant);
        let body = kind.swims().map_or(0.0, |t| t.body);
        for far in [260.0, 180.0, 400.0, 600.0, 900.0] {
            for turn in [0.0, 0.3, -0.3, 0.7, -0.7] {
                let at = w.feet + super::way::ahead(w.yaw + turn) * far;
                let look = Look::new(&self.map, at.y);
                // (Crabs live on the shore, too.)
                let dry = || {
                    let s = look
                        .at(at)
                        .filter(|s| kind == Kind::Crab && s.water.is_none())?;
                    Some((s.ground, s.roof))
                };
                let Some((lo, hi)) = room::column(&look, at).or_else(dry) else {
                    continue;
                };
                if hi < lo + 2.0 * body {
                    continue;
                }
                let y = if kind.swims().is_some() {
                    (w.feet.y + 20.0).min(hi).max(lo + body)
                } else {
                    lo
                };
                let own = brickstead_worldgen::noise::mix(now.tick ^ (client as u64) << 32);
                let home = Home {
                    kind,
                    variant: brickstead_common::fauna::band::sea_variant(
                        kind,
                        (own >> 32) as u8 % kind.looks(),
                    ),
                    at: at.with_y(y),
                    own,
                };
                let many = homes::many(&home);
                if let Some(id) = self.settle_band(&home, None, many, now) {
                    return Some(self.bands.all[&id].band.many());
                }
            }
        }
        None
    }
}

impl Lot {
    /// Look at who's near, and what else there is to be afraid of (`others`).
    fn mind(
        &mut self,
        people: &[(Source, DVec3, DVec3)],
        watchers: &[Watcher],
        now: Now,
        others: impl FnOnce() -> Vec<(Source, DVec3)>,
    ) {
        let shy = self.kind.swims().map_or(0.0, |t| t.shy);
        if shy == 0.0 {
            return;
        }
        let at = self.at(now.tick);
        let near = shy * 1.25 + 1.6 * self.band.wide() + 60.0;
        let calm = self.treat.is_some() || now.tick < self.calm_until;
        let mut found: Vec<(Source, DVec3, f64)> = Vec::new();
        for &(who, p, going) in people {
            let Source::Watcher(client) = who else {
                continue;
            };
            let minds = !calm && !self.held.iter().any(|h| h.0 == client);
            if let Some(w) = watchers.iter().find(|w| w.client == client && minds) {
                let hard = super::mind::manner(w, at).clamp(0.5, 1.0);
                let soon = p + going.clamp_length_max(400.0) * AHEAD as f64 / 30.0;
                found.push((who, soon, hard));
            }
        }
        // (Hunters aren't afraid of each other.)
        for (who, p) in others() {
            match who {
                Source::Hunter(_) if !self.kind.feared() => found.push((who, p, 0.8)),
                Source::Hull(_) => found.push((who, p, 0.6)),
                _ => {}
            }
        }
        found.retain(|f| f.1.distance(at) < near);
        found.sort_by(|a, b| a.1.distance(at).total_cmp(&b.1.distance(at)));
        found.dedup_by_key(|f| f.0);
        found.truncate(FEARS);
        let (tick, then) = (now.tick as u32, (now.tick + AHEAD) as u32);
        for slot in 0..FEARS {
            let Some(who) = self.sources[slot] else {
                continue;
            };
            let Some(last) = self.band.last_fear(slot).copied() else {
                self.sources[slot] = None;
                continue;
            };
            let was = (self.band.fear_at(&last), last.hard());
            let say = |lot: &mut Self, tick: u32, at: DVec3, hard: f64| {
                let f = lot.band.fear(tick, at, hard);
                lot.say(now.tick, Change::Fear(slot as u8, f));
            };
            match found.iter().position(|f| f.0 == who) {
                Some(k) => {
                    let (_, p, hard) = found.swap_remove(k);
                    // (It's stood still, and what was said still goes.)
                    let same = p.distance(was.0) < 4.0 && (hard - was.1).abs() < 0.06;
                    if same || last.tick >= then {
                        continue;
                    }
                    if last.tick < tick {
                        say(self, tick, was.0, was.1);
                    }
                    say(self, then, p, hard);
                }
                None if last.hard() == 0.0 => {
                    if last.tick <= tick {
                        self.sources[slot] = None;
                    }
                }
                None => {
                    let from = last.tick.max(tick);
                    if last.tick < tick {
                        say(self, from, was.0, was.1);
                    }
                    say(self, from + 40, was.0, 0.0);
                }
            }
        }
        for (who, p, hard) in found {
            let free = (0..FEARS).find(|&s| {
                self.sources[s].is_none() && self.band.last_fear(s).is_none_or(|f| f.tick <= tick)
            });
            let Some(slot) = free else { return };
            self.sources[slot] = Some(who);
            for (tick, hard) in [(tick, 0.0), (then, hard)] {
                let f = self.band.fear(tick, p, hard);
                self.say(now.tick, Change::Fear(slot as u8, f));
            }
        }
    }
}

#[cfg(test)]
mod land_tests;
#[cfg(test)]
mod tests;
