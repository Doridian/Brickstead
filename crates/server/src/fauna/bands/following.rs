//! The rest of a herd, a flock or a swarm. A group of animals on land or in
//! the air is a few that are animals of their own, and makes up its mind as
//! ever (`mind.rs`): whether to graze, drink, sleep or run, and where to. The
//! others are one band that does as the group does. So all there is to one
//! is where it stands and what it's doing there, or where it's off to, said
//! once: nothing's thought, and nothing told, till it does something else.
//!
//! What each kind does in each mood is in `herds.rs` and `wings.rs`. One that
//! somebody feeds is an animal of its own, in the same group, till it's been
//! left alone for a while.

use brickstead_common::fauna::band::{Band, Change, MOST, own};
use brickstead_common::fauna::{Act, Species, Who};
use glam::DVec3;

use super::strays::{AGO, ALONE, SOON};
use super::{AHEAD, Stray, TOTAL};
use crate::fauna::way::{Look, Medium, ahead, clear, steer, towards};
use crate::fauna::{Fauna, GONE, Group, Mood, Now, TICK_HZ, Watcher, medium};

/// Most of them round one player.
const PER_PLAYER: usize = 130;
/// From this far off (units) on from everyone they do things less often.
const FAR: f64 = 1900.0;
/// Told in halves of a unit from where it came to be, a band gets no further
/// than this (units): it's a new one then.
const STRAYS: f64 = 13_000.0;
/// Most that are thought about in a tick, of one band.
const AT_ONCE: usize = 10;
/// Left by themselves with somebody as near as this (units), they go on.
const LEADS_ON: f64 = 3500.0;
/// How far off (units) everybody is before one that's been out is back among
/// the others.
const NOBODY: f64 = 900.0;

/// What one does next.
pub(super) struct Next {
    /// Where it goes first, how fast (units a second), and how high it rises
    /// on the way.
    pub to: Option<(DVec3, f64, f64)>,
    pub act: Act,
    pub face: Option<f64>,
    /// How long (ticks) it does that, once it's there.
    pub long: u64,
}

impl Next {
    pub fn stay(act: Act, long: u64) -> Self {
        Self {
            to: None,
            act,
            face: None,
            long,
        }
    }

    pub fn go(to: DVec3, pace: f64, act: Act, long: u64) -> Self {
        Self {
            to: Some((to, pace, 0.0)),
            ..Self::stay(act, long)
        }
    }

    pub fn facing(self, yaw: f64) -> Self {
        Self {
            face: Some(yaw),
            ..self
        }
    }
}

/// What a group's about, as far as those with it notice.
type About = (Mood, DVec3, Option<u64>, bool);

/// One of them, as the server minds it.
#[derive(Clone, Copy, Debug)]
pub(super) struct One {
    /// When it does something else.
    due: u64,
    /// Where it's off to in the end, if that's further than it goes at once.
    pub aim: Option<DVec3>,
    /// The goal of its group it last went after.
    pub after: DVec3,
    /// How many flowers it's been to.
    pub count: u8,
}

/// Those with a group.
pub struct Following {
    pub band: Band,
    pub(super) news: Vec<(u64, Change)>,
    pub group: u16,
    pub(super) each: Vec<One>,
    about: Option<About>,
}

/// Whether member `k` of a band of `species` is a young one: those go with the
/// one before them, which never is.
pub(super) fn is_young(band: &Band, k: usize) -> bool {
    brickstead_common::fauna::band::young(band.species, band.seed, k)
}

/// How many more there are to a group of `species`, at the least and most.
fn many(species: Species, variant: u8) -> Option<(usize, usize)> {
    Some(match species {
        // (Reindeer go in herds, deer in small ones.)
        Species::Deer if variant >= 2 => (9, 26),
        Species::Deer => (2, 9),
        Species::Songbird => (4, 13),
        Species::Bee => (6, 14),
        Species::Butterfly => (4, 10),
        Species::Moth => (4, 9),
        _ => return None,
    })
}

impl Following {
    fn say(&mut self, tick: u64, change: Change) {
        self.band.change(change.clone());
        self.news.push((tick, change));
    }

    /// Where member `k` is off to, or stands.
    pub(super) fn bound(&self, k: usize) -> DVec3 {
        self.band.bound(k).unwrap_or(self.band.home())
    }

    /// Whether none of the others is, or will be, within `room` of `p`.
    pub(super) fn is_free(&self, k: usize, p: DVec3, room: f64) -> bool {
        (self.band.members())
            .filter(|&o| o != k)
            .all(|o| self.bound(o).distance_squared(p) > room * room)
    }

    /// Where they are.
    pub fn places(&self, tick: u64) -> impl Iterator<Item = (usize, DVec3)> {
        let of = move |k| Some((k, self.band.place(k, tick as f64)?));
        self.band.members().filter_map(of)
    }

    fn forget(&mut self, tick: u64) {
        let old = |n: &(u64, Change)| n.0 + (super::PAST as u64) < tick;
        let past = self.news.partition_point(old);
        self.news.drain(..past);
    }

    /// Member `k` does `next`, from now or from when it's got to where it was
    /// going.
    fn does(&mut self, k: usize, next: Next, now: Now) {
        let soon = (now.tick + AHEAD) as u32;
        let Some(last) = self.band.seat(k).copied() else {
            return;
        };
        // (What's nearly over is done first.)
        let start = match last.ends() {
            end if end > soon && end <= soon + 4 => end,
            _ => soon,
        };
        let Some(from) = self.band.place(k, start as f64) else {
            return;
        };
        let long = |to: DVec3, pace: f64| {
            let secs = to.distance(from) / pace.max(1.0);
            (secs * TICK_HZ as f64).clamp(1.0, 3000.0) as u16
        };
        let went = next.to.filter(|t| t.0.distance(from) > 2.0);
        let one = &mut self.each[k];
        let (seat, due) = match went {
            Some((to, pace, rises)) => {
                let takes = long(to, pace);
                let due = start as u64 + takes as u64 + next.long;
                let s = self.band.trip(start, from, to, takes, rises);
                (s, due.saturating_sub(AHEAD))
            }
            None => {
                let due = start as u64 + next.long;
                one.due = due.max(now.tick + 3);
                // (It's at that already: nobody needs to be told.)
                let same = last.is_over(start) && last.act == next.act;
                let turns = |yaw: f64| {
                    let off = last.faces().map_or(9.0, |f| f - yaw);
                    crate::fauna::way::wrapped(off).abs() > 0.2
                };
                if same && !next.face.is_some_and(turns) {
                    return;
                }
                (self.band.trip(start, from, from, 0, 0.0), due)
            }
        };
        one.due = due.max(now.tick + 3);
        let seat = seat.then(next.act, next.face);
        self.say(now.tick, Change::Seat(k as u8, seat));
    }
}

/// The spot that's member `k`'s own about the middle of them, `room` to each.
/// (Turning by as much each time, they fill a disc evenly.)
pub(super) fn round(k: usize, room: f64) -> DVec3 {
    ahead(k as f64 * 2.4) * 0.57 * room * (k as f64 + 1.0).sqrt()
}

impl Fauna {
    /// Whether there may be so many more with a group near `p`.
    fn room_for_more(&self, p: DVec3, more: usize) -> bool {
        let b = &self.bands;
        if b.all.len() + b.with.len() >= TOTAL {
            return false;
        }
        self.watchers.iter().all(|w| {
            let near = |f: &&Following| f.band.home().distance_squared(w.feet) < GONE * GONE;
            let there: usize = b.with.values().filter(near).map(|f| f.band.many()).sum();
            w.feet.distance_squared(p) > GONE * GONE || there + more <= PER_PLAYER
        })
    }

    /// Group `id`, that's just come to be, has others with it, if its kind
    /// does.
    pub(in crate::fauna) fn has_others(&mut self, id: u16, variant: u8, now: Now) {
        let Some(g) = self.groups.get(&id) else {
            return;
        };
        let (species, home) = (g.species, g.home);
        let Some((few, most)) = many(species, variant) else {
            return;
        };
        let n = few + self.rng.below(most - few + 1);
        if !self.room_for_more(home, n) {
            return;
        }
        let seed = self.rng.below(u32::MAX as usize) as u32;
        // (Of deer the variant says the kind and whether it's a stag.)
        let variant = if species == Species::Deer {
            variant & !1
        } else {
            variant
        };
        let mut f = Following {
            band: Band::new((species, variant), seed, home, 0, 0.0),
            news: Vec::new(),
            group: id,
            each: Vec::new(),
            about: None,
        };
        for _ in 0..n.min(MOST) {
            let k = f.each.len();
            let Some((at, act)) = self.begins(&f, k, home) else {
                continue;
            };
            let yaw = self.rng.range(0.0, std::f64::consts::TAU);
            let s = f.band.trip(now.tick as u32, at, at, 0, 0.0);
            f.band.change(Change::Seat(k as u8, s.then(act, Some(yaw))));
            f.each.push(One {
                due: now.tick + self.rng.secs(0.2, 5.0),
                aim: None,
                after: home,
                count: 0,
            });
        }
        if f.each.is_empty() {
            return;
        }
        let here = u64::MAX >> (MOST - f.each.len());
        f.band.change(Change::Here(here));
        let band = self.bands.adds_with(f);
        if let Some(g) = self.groups.get_mut(&id) {
            g.with = Some(band);
        }
    }

    /// Where member `k` of those with a group at `home` is to begin with, and
    /// what it's doing.
    fn begins(&mut self, f: &Following, k: usize, home: DVec3) -> Option<(DVec3, Act)> {
        match f.band.species {
            Species::Deer => {
                let at = self.stands(f, k, home + round(k + 5, 80.0), home)?;
                Some((at, Act::Forage))
            }
            Species::Songbird => Some((self.lands(f, k, home, false)?, Act::Idle)),
            Species::Bee => Some((home, Act::Hide)),
            _ => {
                let at = self.flower(home, 700.0)?;
                Some((at + DVec3::Y, Act::Sit))
            }
        }
    }

    /// The tick of those with groups.
    pub(super) fn others_tick(&mut self, now: Now) {
        let ids: Vec<u16> = self.bands.with.keys().copied().collect();
        for id in ids {
            let Some(mut f) = self.bands.with.remove(&id) else {
                continue;
            };
            if !self.groups.contains_key(&f.group) && !self.leads_on(id, &mut f, now) {
                continue;
            }
            let Some(g) = self.groups.remove(&f.group) else {
                continue;
            };
            self.others(&mut f, &g, now);
            self.groups.insert(f.group, g);
            if (now.tick + id as u64).is_multiple_of(30) {
                f.forget(now.tick);
                if f.places(now.tick)
                    .any(|p| p.1.distance(f.band.home()) > STRAYS)
                {
                    self.settles_anew(f, now);
                    continue;
                }
            }
            self.bands.with.insert(id, f);
        }
        if now.tick.is_multiple_of(15) {
            self.others_join(now);
        }
    }

    /// Those they went with are gone: somebody's friends now, or caught. If
    /// anyone's there to see it, one of them leads on; or else they're gone as
    /// well. Whether one does.
    fn leads_on(&mut self, id: u16, f: &mut Following, now: Now) -> bool {
        let near = |at: DVec3| {
            let mut all = self.watchers.iter();
            all.any(|w| w.feet.distance_squared(at) < LEADS_ON * LEADS_ON)
        };
        let grown = |k: &usize| !is_young(&f.band, *k);
        let Some((k, at)) = f.places(now.tick).find(|p| near(p.1) && grown(&p.0)) else {
            return false;
        };
        let ground = self.map.at(at).map_or(at.y, |s| s.ground);
        let group = self.new_group(now, f.band.species, at.with_y(ground));
        let (species, variant) = (f.band.species, f.band.variant);
        if (self.add(now, species, variant, false, at, group)).is_none() {
            self.groups.remove(&group);
            return false;
        }
        if let Some(g) = self.groups.get_mut(&group) {
            g.with = Some(id);
        }
        f.group = group;
        f.say(now.tick, Change::Here(f.band.here() & !(1u64 << k)));
        true
    }

    /// They've gone so far that they have to be told of from somewhere else.
    fn settles_anew(&mut self, f: Following, now: Now) {
        let at = f.places(now.tick).map(|p| p.1).next();
        let what = (f.band.species, f.band.variant);
        let home = at.unwrap_or(f.band.home());
        let mut band = Band::new(what, f.band.seed, home, 0, 0.0);
        for k in 0..f.each.len() {
            let at = f.band.place(k, now.tick as f64).unwrap_or(home);
            let (act, yaw) = (f.band.seat(k)).map_or((Act::Idle, None), |s| (s.act, s.faces()));
            let s = band.trip(now.tick as u32, at, at, 0, 0.0).then(act, yaw);
            band.change(Change::Seat(k as u8, s));
        }
        band.change(Change::Here(f.band.here()));
        let group = f.group;
        let mut f = Following {
            band,
            news: Vec::new(),
            ..f
        };
        for o in &mut f.each {
            (o.due, o.aim) = (now.tick + 1, None);
        }
        let id = self.bands.adds_with(f);
        // (Those that are out come back to the new one.)
        let was = self.groups.get_mut(&group).and_then(|g| g.with.replace(id));
        for s in self.animals.iter_mut().filter_map(|a| a.stray.as_mut()) {
            if let Some((band, _)) = &mut s.from
                && Some(*band) == was
            {
                *band = id;
            }
        }
    }

    /// Those of `f` whose turn it is do as their group `g` does.
    fn others(&mut self, f: &mut Following, g: &Group, now: Now) {
        let about: About = (g.mood, g.goal, g.alarm.map(|a| a.2), g.treat.is_some());
        let was = f.about.replace(about);
        if was != Some(about) {
            let frightened = about.2.is_some();
            // (Where they are when it begins.)
            for k in f.band.members() {
                let at = f.bound(k);
                let wait = match g.alarm {
                    // Those next to it first, and the others as they see them
                    // go.
                    Some((from, ..)) => (from.distance(at) / 55.0).min(16.0) as u64,
                    None => (own(f.band.seed, k, 11) * 80.0) as u64,
                };
                let one = &mut f.each[k];
                if frightened || was.is_none_or(|w| w.0 != about.0) {
                    one.aim = None;
                }
                one.due = one.due.min(now.tick + wait);
            }
        }
        let due: Vec<usize> = (f.band.members())
            .filter(|&k| f.each[k].due <= now.tick)
            .take(AT_ONCE)
            .collect();
        for k in due {
            let t = (now.tick + AHEAD) as f64;
            let Some(at) = f.band.place(k, t) else {
                continue;
            };
            let next = match f.band.species {
                Species::Deer => self.grazes(f, g, k, at, now),
                Species::Songbird => self.flits(f, g, k, at, now),
                Species::Bee => self.gathers(f, g, k, at, now),
                _ => self.flutters(f, g, k, at, now),
            };
            // (Nobody's near enough to see much of it.)
            let near = |w: &Watcher| w.feet.distance_squared(at) < FAR * FAR;
            let far = g.alarm.is_none() && !self.watchers.iter().any(near);
            let long = next.long * if far { 3 } else { 1 };
            f.does(k, Next { long, ..next }, now);
        }
    }

    /// Where those with group `g` are.
    pub(in crate::fauna) fn others_of(&self, g: &Group, tick: u64) -> Vec<DVec3> {
        let f = g.with.and_then(|id| self.bands.with.get(&id));
        f.map_or(Vec::new(), |f| f.places(tick).map(|p| p.1).collect())
    }

    /// Up to `most` units straight from `at` towards `to`, or the way nearest
    /// that which is clear: where it gets to.
    pub(super) fn leg(&self, m: &Medium, at: DVec3, to: DVec3, most: f64) -> Option<DVec3> {
        let wide = 14.0;
        let look = Look::new(&self.map, at.y);
        let d = (to - at).with_y(0.0);
        let far = d.length().min(most);
        let yaw = towards(d);
        let (yaw, far) = if clear(&look, m, at, yaw, far, wide) >= far {
            (yaw, far)
        } else {
            let far = far.min(90.0);
            let (yaw, _) = steer(&look, m, at, yaw, far, 1.0, wide)?;
            (yaw, clear(&look, m, at, yaw, far, wide))
        };
        let p = at + ahead(yaw) * far;
        Some(p.with_y(look.ground(p)?))
    }

    /// Who's nearest to `at`, and how far off.
    pub(super) fn who_is_near(&self, at: DVec3) -> Option<(DVec3, f64)> {
        let all = self.watchers.iter().map(|w| (w.feet, w.feet.distance(at)));
        all.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Where the one a player at `eye` means is, and of which kind, if it's one
    /// of those with a group, and near enough.
    pub fn other_there(&self, who: Who, eye: DVec3, reach: f64, now: Now) -> Option<Species> {
        let Who::Member { band, member, when } = who else {
            return None;
        };
        let f = self.bands.with.get(&band)?;
        let tick = now.tick as f64;
        let ok = (tick - AGO..=tick + SOON).contains(&when) && f.band.has(member as usize);
        let at = f
            .band
            .place(member as usize, when.min(tick))
            .filter(|_| ok)?;
        (at.distance(eye) <= reach).then_some(f.band.species)
    }

    /// Player `client` holds food out to one of those with a group: it's an
    /// animal of its own from then on, with the others of that.
    pub fn feed_other(&mut self, client: u32, band: u16, member: u8, now: Now) -> Option<String> {
        let f = self.bands.with.get(&band)?;
        let (species, variant, k) = (f.band.species, f.band.variant, member as usize);
        if !f.band.has(k) {
            return None;
        }
        let young = is_young(&f.band, k);
        let called = species.called(variant, young);
        if !species.eats() {
            return Some(format!("the {called} has better things to do"));
        }
        if !self.may_split(client) {
            return Some(format!("the {called} eats out of your hand"));
        }
        let t = now.tick as f64;
        let (at, was) = (f.band.place(k, t)?, f.band.place(k, t - 3.0)?);
        let (faces, act) = (f.band.seat_at(k, t)).map_or((None, Act::Idle), |s| (s.faces(), s.act));
        let (group, went) = (f.group, at - was);
        let id = self.add(now, species, variant, young, at, group)?;
        let a = &mut self.animals[self.slots[&id]];
        let yaw = if went.length() > 0.5 {
            Some(towards(went))
        } else {
            faces
        };
        (a.yaw, a.course) = yaw.map_or((a.yaw, a.course), |y| (y, y));
        a.act = act;
        a.perched = self.map.at(at).is_some_and(|s| at.y > s.ground + 8.0);
        let busy_until = now.tick + self.rng.secs(ALONE.0, ALONE.1);
        self.animals[self.slots[&id]].stray =
            Some(Box::new(Stray::out_of((band, member), client, busy_until)));
        let f = self.bands.with.get_mut(&band)?;
        let here = f.band.here() & !(1u64 << member);
        f.say(now.tick, Change::Here(here));
        self.greet(client, id, now)
    }

    /// Those left alone for a while are with the others again.
    fn others_join(&mut self, now: Now) {
        let mut back = Vec::new();
        for a in &self.animals {
            let Some((band, member)) = a.stray.as_ref().and_then(|s| s.goes_back(now.tick)) else {
                continue;
            };
            let calm = |g: &Group| {
                g.alarm.is_none() && g.hunt.is_none() && g.charge.is_none() && g.treat.is_none()
            };
            let near = |w: &Watcher| w.feet.distance_squared(a.at) < NOBODY * NOBODY;
            // (On its feet, or it'd hang in the air.)
            if self.bands.with.contains_key(&band)
                && self.groups.get(&a.group).is_some_and(|g| calm(g))
                && a.mode == crate::fauna::Mode::Foot
                && !self.watchers.iter().any(near)
            {
                back.push((a.id, band, member, a.at, a.yaw, a.act));
            }
        }
        for &(_, band, member, at, yaw, act) in &back {
            let Some(f) = self.bands.with.get_mut(&band) else {
                continue;
            };
            let s = f.band.trip(now.tick as u32, at, at, 0, 0.0);
            f.say(now.tick, Change::Seat(member, s.then(act, Some(yaw))));
            let here = f.band.here() | 1u64 << member;
            f.say(now.tick, Change::Here(here));
            let one = &mut f.each[member as usize];
            (one.due, one.aim) = (now.tick + 30, None);
        }
        if !back.is_empty() {
            self.remove(|a| back.iter().any(|b| b.0 == a.id));
        }
    }

    pub(super) fn medium_of(f: &Following) -> Medium {
        medium(f.band.species)
    }
}
