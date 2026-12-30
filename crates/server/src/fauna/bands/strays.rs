//! One out of a band: somebody has fed, hooked or hit it, so it's an animal of
//! its own, from right where it was. Left alone it goes back to its place
//! among the others. Those that are somebody's, or hurt, stay out for good;
//! as do those let go into a tank or a pond, which live there.

use brickstead_common::fauna::band::sea::Kind;
use brickstead_common::fauna::band::{Change, sea_kind};
use brickstead_common::fauna::{Act, Species, Who};
use brickstead_common::protocol::PlayerId;
use glam::DVec3;

use super::{Key, room};
use crate::fauna::mind::{act, go, halt};
use crate::fauna::way::{Look, ahead, towards};
use crate::fauna::{Animal, Fauna, Now, Pet, Watcher};

/// Most of them out at once, in all and for one player: whoever chases through
/// a shoal doesn't make a hundred animals.
const MOST: usize = 40;
const PER_PLAYER: usize = 8;
/// How long (seconds) one's left alone till it goes back.
pub(super) const ALONE: (f64, f64) = (12.0, 20.0);
/// How near its place (units) it's back among them.
const BACK: f64 = 9.0;
/// Most let go that are kept for one player, wherever they are.
pub const KEPT: usize = 40;
/// How long ago (ticks) somebody may have seen what they reach for, and how
/// far ahead their clock may be.
pub(super) const AGO: f64 = 75.0;
pub(super) const SOON: f64 = 6.0;

/// What one that's by itself has besides.
#[derive(Clone, Debug, Default)]
pub struct Stray {
    /// Its band and its place in that, and where they live.
    pub(super) from: Option<(u16, u8)>,
    key: Option<Key>,
    /// Whose doing it is that it's out.
    by: u32,
    /// It goes back from then on.
    busy_until: u64,
    pub hurt: bool,
    /// It's after a bait there.
    pub hook: Option<DVec3>,
    /// The water it's in, if that's something built: from corner to corner.
    pub pool: Option<(DVec3, DVec3)>,
    /// There's none where it is: it waits for some.
    pub dry: bool,
}

impl Stray {
    /// One of a band, `from` there by the doing of player `by`.
    pub(super) fn out_of(from: (u16, u8), by: u32, busy_until: u64) -> Self {
        Self {
            from: Some(from),
            by,
            busy_until,
            ..Self::default()
        }
    }

    /// Where it goes back to, once it's been left alone for long enough.
    pub(super) fn goes_back(&self, tick: u64) -> Option<(u16, u8)> {
        self.from.filter(|_| tick > self.busy_until && !self.hurt)
    }
}

impl Animal {
    /// Which kind of sea life it is, if it's any.
    pub fn sea(&self) -> Option<Kind> {
        (self.species == Species::Sea).then(|| sea_kind(self.variant))
    }

    /// Let go somewhere, and kept there: nobody's friend, only theirs.
    pub fn is_kept(&self) -> bool {
        self.pet.is_some() && self.sea().is_some_and(|k| k.trusts_after().is_none())
    }

    /// In a tank or such: from side to side of it.
    pub(in crate::fauna) fn swim_in(&mut self, (lo, hi): (DVec3, DVec3), dt: f64) {
        let Some(aim) = self.aim else {
            self.speed -= self.speed * (2.0 * dt).min(1.0);
            return;
        };
        let to = aim - self.at;
        if to.length() < 4.0 + self.speed * dt {
            self.aim = None;
            return;
        }
        self.course = towards(to);
        let off = crate::fauna::way::wrapped(self.course - self.yaw);
        self.yaw += off.clamp(-4.0 * dt, 4.0 * dt);
        let want = self.pace * off.cos().max(0.1);
        self.speed += (want - self.speed) * (3.0 * dt).min(1.0);
        let step = ahead(self.yaw) * self.speed * dt;
        let up = (0.5 * self.pace * dt).min(to.y.abs()) * to.y.signum();
        self.at = (self.at + step + DVec3::Y * up).max(lo).min(hi);
        self.afloat = true;
    }
}

impl Fauna {
    /// Where the one that a player at `eye` means is, and what it is, if
    /// they're near enough and it's there.
    pub fn sea_there(&self, who: Who, eye: DVec3, reach: f64, now: Now) -> Option<(Kind, DVec3)> {
        let (kind, at) = match who {
            Who::Member { band, member, when } => {
                let lot = self.bands.all.get(&band)?;
                let tick = now.tick as f64;
                // (NaN is in no range.)
                let ok = (tick - AGO..=tick + SOON).contains(&when);
                if !ok || !lot.band.has(member as usize) {
                    return None;
                }
                (lot.kind, lot.band.place(member as usize, when.min(tick))?)
            }
            Who::One(id) => {
                let a = &self.animals[*self.slots.get(&id)?];
                (a.sea()?, a.at)
            }
        };
        (at.distance(eye) <= reach + kind.half()).then_some((kind, at))
    }

    /// Whether there's water at `at` by the map animals go by, with room to
    /// swim.
    pub fn lives_at(&self, at: DVec3) -> bool {
        let look = Look::new(&self.map, at.y);
        room::column(&look, at)
            .is_some_and(|(lo, hi)| hi - lo > 8.0 && (lo - 6.0..=hi + 15.0).contains(&at.y))
    }

    /// How deep and how high the water at `at` goes, by that map.
    pub fn water_at(&self, at: DVec3) -> Option<(f64, f64)> {
        let s = Look::new(&self.map, at.y).at(at)?;
        let top = s.water?.min(s.roof);
        (s.ground < at.y && at.y < top).then_some((s.ground, top))
    }

    /// Whether player `client` may do something to one of them again: a few
    /// times a second.
    pub fn may_touch(&mut self, client: u32, now: Now) -> bool {
        let last = self.bands.acted.entry(client).or_insert(0);
        let may = now.tick >= *last + 8;
        if may {
            *last = now.tick;
        }
        may
    }

    /// Whether another may be out by the doing of player `client`.
    pub(super) fn may_split(&self, client: u32) -> bool {
        let out = self.animals.iter().filter_map(|a| a.stray.as_ref());
        let out = out.filter(|s| s.from.is_some());
        let (all, theirs) = out.fold((0, 0), |n, s| (n.0 + 1, n.1 + (s.by == client) as usize));
        all < MOST && theirs < PER_PLAYER
    }

    /// Member `member` of `band` becomes an animal of its own, by the doing of
    /// player `client`. None if there are too many of those already.
    pub fn split(&mut self, band: u16, member: u8, client: u32, now: Now) -> Option<u16> {
        if !self.may_split(client) {
            return None;
        }
        let lot = self.bands.all.get(&band)?;
        let (k, t) = (member as usize, now.tick as f64);
        let at = lot.band.place(k, t).filter(|_| lot.band.has(k))?;
        let went = at - lot.band.place(k, t - 3.0)?;
        let (variant, key) = (lot.band.variant, lot.key);
        let id = self.add(now, Species::Sea, variant, false, at, 0)?;
        let busy_until = now.tick + self.rng.secs(ALONE.0, ALONE.1);
        let a = &mut self.animals[self.slots[&id]];
        if went.with_y(0.0).length_squared() > 0.01 {
            (a.yaw, a.course) = (towards(went), towards(went));
        }
        a.speed = went.length() * 10.0;
        a.stray = Some(Box::new(Stray {
            key,
            ..Stray::out_of((band, member), client, busy_until)
        }));
        self.leaves_band(band, member, now);
        Some(id)
    }

    /// It's no longer among them.
    fn leaves_band(&mut self, band: u16, member: u8, now: Now) {
        if let Some(lot) = self.bands.all.get_mut(&band) {
            let here = lot.band.here() & !(1u64 << member);
            lot.say(now.tick, Change::Here(here));
            lot.held.retain(|h| h.1 != member);
        }
    }

    /// Whoever has just been fed, hit or hooked is busy for a while.
    pub(in crate::fauna) fn keeps_busy(&mut self, i: usize, now: Now) {
        let long = self.rng.secs(ALONE.0, ALONE.1);
        if let Some(s) = &mut self.animals[i].stray {
            s.busy_until = now.tick + long;
        }
    }

    /// Player `client` holds food out to member `member` of `band`: it comes
    /// out for it, and the others gather round.
    pub fn feed_band(&mut self, client: u32, band: u16, member: u8, now: Now) -> Option<String> {
        let feet = self.watchers.iter().find(|w| w.client == client)?.feet;
        let lot = self.bands.all.get_mut(&band)?;
        let (kind, k) = (lot.kind, member as usize);
        let called = kind.name();
        if !kind.eats() {
            return Some(format!("the {called} has better things to do"));
        }
        let at = lot.band.place(k, now.tick as f64)?;
        let eye = feet + DVec3::Y * 35.0;
        lot.treat = Some((eye + (at - eye).normalize_or_zero() * 70.0, now.tick + 600));
        lot.calm_until = now.tick + 1200;
        lot.hunt = None;
        if lot.ashore {
            // (They come for it, and needn't be animals of their own.)
            let ground = Look::new(&self.map, feet.y).ground(feet).unwrap_or(feet.y);
            let off = (at - feet).with_y(0.0).normalize_or(DVec3::X) * 45.0;
            lot.treat = Some(((feet + off).with_y(ground), now.tick + 600));
            // (Out they come, those that have dug themselves in, too.)
            lot.hops.fill(now.tick);
            return Some(format!("the {called} eats out of your hand"));
        }
        match self.split(band, member, client, now) {
            Some(id) => self.greet(client, id, now),
            None => Some(format!("the {called} eats out of your hand")),
        }
    }

    /// Take the one that `player` has caught out of the water. Which piece
    /// it is then, or why not.
    pub fn catch(&mut self, player: PlayerId, who: Who, now: Now) -> Result<Kind, String> {
        let (variant, key) = match who {
            Who::Member { band, .. } => {
                let lot = self.bands.all.get(&band).ok_or("it's gone")?;
                (lot.band.variant, lot.key)
            }
            Who::One(id) => {
                let i = *self.slots.get(&id).ok_or("it's gone")?;
                let a = &self.animals[i];
                let theirs = a.pet.as_ref().is_some_and(|p| p.owner != player);
                if theirs {
                    return Err("it's somebody else's".into());
                }
                (a.variant, a.stray.as_ref().and_then(|s| s.key))
            }
        };
        let kind = sea_kind(variant);
        if kind.piece().is_none() {
            return Err(format!("the {} is too much for that", kind.name()));
        }
        match who {
            Who::Member { band, member, .. } => {
                self.leaves_band(band, member, now);
                // (The others have seen it.)
                if let Some(lot) = self.bands.all.get_mut(&band) {
                    (lot.treat, lot.calm_until) = (None, 0);
                }
            }
            Who::One(id) => {
                if let Some(s) = &self.animals[self.slots[&id]].stray
                    && let Some((band, _)) = s.from
                    && let Some(lot) = self.bands.all.get_mut(&band)
                {
                    (lot.treat, lot.calm_until) = (None, 0);
                }
                self.remove(|a| a.id == id);
            }
        }
        if let Some(key) = key {
            self.bands.fished.take(key, self.days);
        }
        Ok(kind)
    }

    /// Hit: it's hurt, and off. (Those that can be caught are, by that.)
    pub fn strike_sea(&mut self, client: u32, who: Who, from: DVec3, now: Now) -> Option<Kind> {
        let id = match who {
            Who::Member { band, member, .. } => {
                let lot = self.bands.all.get_mut(&band)?;
                if lot.ashore || matches!(lot.kind, Kind::Shark | Kind::Eel) {
                    // (That's enough for a shark, and nothing to an eel.)
                    let kind = lot.kind;
                    lot.calms(now, 900);
                    return Some(kind);
                }
                self.split(band, member, client, now)?
            }
            Who::One(id) => id,
        };
        let i = *self.slots.get(&id)?;
        self.keeps_busy(i, now);
        let long = self.rng.secs(5.0, 8.0);
        let a = &mut self.animals[i];
        a.fright = (from, now.tick + long);
        (a.think_at, a.until) = (now.tick, 0);
        let kind = a.sea()?;
        let key = a.stray.as_mut().and_then(|s| {
            let first = !std::mem::replace(&mut s.hurt, true);
            s.key.filter(|_| first)
        });
        // (It won't be back among them.)
        if let Some(key) = key {
            self.bands.fished.take(key, self.days);
        }
        Some(kind)
    }

    /// One's let go at `at`, in the water of `pool` if that's something
    /// built. Whether it's kept.
    pub fn free(
        &mut self,
        player: PlayerId,
        kind: Kind,
        at: DVec3,
        pool: Option<(DVec3, DVec3)>,
        now: Now,
    ) -> Option<bool> {
        let mine = |p: &PlayerId| *p == player;
        let here = self.animals.iter().filter(|a| a.is_kept());
        let here = here.filter(|a| a.pet.as_ref().is_some_and(|p| mine(&p.owner)));
        let away = self.away.iter().filter(|p| p.is_kept_by(player));
        let kept = here.count() + away.count() < KEPT;
        let look = (self.rng.below(kind.looks() as usize)) as u8;
        let variant = brickstead_common::fauna::band::sea_variant(kind, look);
        let id = self.add(now, Species::Sea, variant, false, at, 0)?;
        let a = &mut self.animals[self.slots[&id]];
        a.stray = Some(Box::new(Stray {
            pool,
            ..Stray::default()
        }));
        a.pet = kept.then_some(Pet {
            owner: player,
            stay: true,
            name: None,
        });
        Some(kept)
    }

    /// Those that have been found their water again, or haven't: `found` says
    /// what there is where animal `id` is.
    pub fn set_pool(&mut self, id: u16, found: Option<Option<(DVec3, DVec3)>>) {
        if let Some(&i) = self.slots.get(&id) {
            let a = &mut self.animals[i];
            let s = a.stray.get_or_insert_default();
            (s.pool, s.dry) = (found.flatten(), found.is_none());
        }
    }

    /// The one whose water's to be looked at next: where it is.
    pub fn next_pool(&mut self, turn: u64) -> Option<(u16, DVec3)> {
        let mut all = self.animals.iter().filter(|a| a.sea().is_some());
        let many = all.clone().count();
        let a = all.nth(turn as usize % many.max(1))?;
        Some((a.id, a.at))
    }

    /// What one by itself does.
    pub(in crate::fauna) fn stray(&mut self, i: usize, now: Now) {
        let a = &self.animals[i];
        if a.act == Act::Eat && now.tick < a.until {
            return;
        }
        let (Some(kind), at) = (a.sea(), a.at) else {
            return;
        };
        let s = a.stray.clone().unwrap_or_default();
        let (speed, body) = kind.swims().map_or((26.0, 2.0), |t| (t.speed, t.body));
        if s.dry {
            halt(&mut self.animals[i]);
            return;
        }
        if let Some(hook) = s.hook {
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            let far = at.distance(hook);
            if far > 8.0 {
                // (There before whoever's waiting gives up, from far down
                // too.)
                go(a, hook, (1.5 * speed).max(0.35 * far).clamp(60.0, 240.0));
                a.stuck = 0;
            } else {
                halt(a);
            }
            return;
        }
        if now.tick < a.fright.1 {
            let away = (at - a.fright.0).with_y(0.0).normalize_or(DVec3::X);
            let off = 0.5 * ahead(a.id as f64 * 2.4);
            let to = self.swims_to(at, at + (away + off) * 160.0, body);
            let a = &mut self.animals[i];
            a.act = Act::Flee;
            go(a, to.unwrap_or(at + away * 40.0), 2.2 * speed + 40.0);
            return;
        }
        let pet = a.pet.clone();
        if let Some(p) = pet.as_ref().filter(|p| !p.stay)
            && let Some(w) = self.watchers.iter().find(|w| w.player == p.owner)
        {
            // By their side, where that's under water.
            let own = w.feet + ahead(w.yaw + 2.2) * 85.0 + DVec3::Y * 30.0;
            let far = at.distance(w.feet);
            if far > 120.0 {
                let to = self.swims_to(at, own, body);
                let pace = far.max(1.05 * w.speed).clamp(speed, 320.0);
                let a = &mut self.animals[i];
                a.act = Act::Idle;
                go(a, to.unwrap_or(own), pace);
                return;
            }
        } else if pet.is_none()
            && !s.hurt
            && now.tick > s.busy_until
            && let Some((band, member)) = s.from
            && let Some(lot) = self.bands.all.get(&band)
            && let Some(to) = lot.band.place(member as usize, now.tick as f64 + 5.0)
            && !lot.band.has(member as usize)
        {
            // Back to the others.
            let far = at.distance(to);
            let a = &mut self.animals[i];
            a.act = Act::Idle;
            // (To the point where it'll be, and as fast as it goes there.)
            go(a, to, (1.5 * speed + 1.2 * far).min(3.0 * speed + 80.0));
            a.stuck = 0;
            return;
        }
        let a = &mut self.animals[i];
        if a.act == Act::Flee || now.tick >= a.until {
            a.act = Act::Idle;
        }
        if a.aim.is_some() || now.tick < a.until {
            return;
        }
        // About where it lives.
        let lives = if a.pet.is_some() { a.spot } else { at };
        if kind == Kind::Starfish {
            act(a, Act::Idle, now, 900);
            return;
        }
        let far = self.rng.range(20.0, 170.0);
        let to = match s.pool {
            Some((lo, hi)) => {
                let k = DVec3::new(self.rng.unit(), self.rng.unit(), self.rng.unit());
                let k = if kind.swims().is_none() {
                    k.with_y(0.0)
                } else {
                    k
                };
                Some(lo + (hi - lo) * k)
            }
            None => {
                let up = self.rng.range(-40.0, 40.0);
                let to = lives + self.rng.way() * far + DVec3::Y * up;
                self.swims_to(at, to, body)
            }
        };
        let (pace, rest) = (self.rng.range(0.35, 0.7) * speed, self.rng.secs(0.0, 3.0));
        let a = &mut self.animals[i];
        match to {
            Some(to) => go(a, to, pace.min(45.0)),
            None => a.until = now.tick + 10,
        }
        if self.rng.chance(0.3) {
            self.animals[i].until = now.tick + rest;
        }
    }

    /// `to`, no deeper or higher than the water is there, if nothing's in the
    /// way.
    fn swims_to(&self, at: DVec3, to: DVec3, body: f64) -> Option<DVec3> {
        let look = Look::new(&self.map, at.y);
        let (lo, hi) = room::column(&look, to)?;
        let to = to.with_y(to.y.min(hi).max((lo + body).min(hi)));
        room::open(&look, at, to, 0.0).then_some(to)
    }

    /// Those that have got back to their places are among the others again.
    pub(super) fn strays_join(&mut self, now: Now) {
        let mut back = Vec::new();
        for a in &self.animals {
            if let Some(s) = &a.stray
                && let Some((band, member)) = s.from
                && a.pet.is_none()
                && !s.hurt
                && s.hook.is_none()
                && now.tick > s.busy_until
                && let Some(lot) = self.bands.all.get(&band)
                && !lot.band.has(member as usize)
                && let Some(at) = lot.band.place(member as usize, now.tick as f64)
                && at.distance(a.at) < BACK + 0.04 * a.speed
            {
                back.push((a.id, band, member));
            }
        }
        for &(_, band, member) in &back {
            if let Some(lot) = self.bands.all.get_mut(&band) {
                let here = lot.band.here() | 1u64 << member;
                lot.say(now.tick, Change::Here(here));
            }
        }
        if !back.is_empty() {
            self.remove(|a| back.iter().any(|b| b.0 == a.id));
        }
    }

    /// Player `client` holds on to one of a band, or lets go of all.
    pub fn hold_band(&mut self, client: u32, to: Option<(u16, u8)>) {
        for lot in self.bands.all.values_mut() {
            lot.held.retain(|h| h.0 != client);
        }
        if let Some((band, member)) = to
            && let Some(lot) = self.bands.all.get_mut(&band)
            && lot.kind.carries()
        {
            lot.held.push((client, member));
            // (Up to where whoever it is can breathe.)
            lot.stays = 0;
        }
    }

    /// A member of a band near `at` that takes a bait.
    pub fn bites_near(&mut self, at: DVec3, far: f64, now: Now) -> Option<(u16, u8)> {
        let t = now.tick as f64;
        let near = (self.bands.all.iter())
            .filter(|(_, l)| l.kind.bites() && l.kind.piece().is_some())
            .map(|(&id, l)| (id, l.at(now.tick).distance(at)))
            .filter(|l| l.1 < far)
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        let lot = &self.bands.all[&near.0];
        let off = |k: usize| lot.band.place(k, t).map_or(f64::MAX, |p| p.distance(at));
        let k = (lot.band.members()).min_by(|&a, &b| off(a).total_cmp(&off(b)))?;
        Some((near.0, k as u8))
    }

    /// Have animal `id` go for a bait there, or leave it alone.
    pub fn lure(&mut self, id: u16, hook: Option<DVec3>, now: Now) {
        let Some(&i) = self.slots.get(&id) else {
            return;
        };
        self.keeps_busy(i, now);
        let a = &mut self.animals[i];
        a.think_at = now.tick;
        if let Some(s) = &mut a.stray {
            if hook.is_none() {
                s.busy_until = now.tick + 60;
                a.fright = (a.at + DVec3::X, now.tick + 45);
            }
            s.hook = hook;
        }
    }

    /// Whether animal `id` has got to the bait there; none if it's gone.
    pub fn is_at(&self, id: u16, hook: DVec3) -> Option<bool> {
        let a = &self.animals[*self.slots.get(&id)?];
        Some(a.at.distance(hook) < 14.0)
    }
}

/// Somewhere under water behind `w` for a pet from the sea to come to.
pub(in crate::fauna) fn wet_beside(look: &Look, w: &Watcher) -> Option<DVec3> {
    [2.6, -2.6, 2.0, -2.0].iter().find_map(|&turn| {
        let p = w.feet + ahead(w.yaw + turn) * 130.0;
        let (lo, hi) = room::column(look, p)?;
        (hi > lo + 20.0).then(|| p.with_y((p.y + 30.0).clamp(lo + 10.0, hi)))
    })
}
