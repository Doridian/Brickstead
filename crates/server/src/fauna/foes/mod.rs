//! Those that mean harm (docs/survival.md §8): rust hounds, cinders and
//! wreckers in hell, witches over the sky islands; and where the rules have
//! it harder further out (docs/progression.md §1), brambles, scarecrows,
//! snowmen and colossi on the land; and in the backrooms grins and wiremen,
//! who keep to the dark, and papercuts, bath ducks and snatchboxes, who
//! don't.
//!
//! They're animals as far as getting about, being told of and being gone
//! when nobody's there go; what's theirs is a [`Fight`]: how much they can
//! take, whom they're after, and the blow they're winding up. A blow is
//! always in two steps: first it shows (`Act::Warn`, `Cast`, `Smash`), and
//! a while later it comes down ([`Blow`]) where it was meant to, whoever's
//! still there. What's thrown is aimed as it leaves, and slow. What comes of
//! it in the world, harm and broken walls and what's got for beating one, is
//! handed to the server as [`Deed`]s (`crate::foes`).
//!
//! A group shares what it sees and whom it's after (`plan_foes`); each then
//! goes about it its own way (`ways.rs`, `land.rs`, `dark.rs`, `paper.rs`,
//! `bath.rs`, `thief.rs`).
//! When and where they come is in `coming.rs`, and for the backrooms in
//! `dark.rs`.
//!
//! **To add one**: a `Species` with `hostile` set, its `Nature` and its way
//! here, where it comes in `coming.rs`, and its looks as any animal's.

use std::collections::HashMap;

use brickstead_common::fauna::{
    Act, Blow as Told, Bolt, BoltKind, GRADES, How, On, Species, grown,
};
use glam::DVec3;

use super::mind::{act, face, go, halt};
use super::way::{self, Look};
use super::*;

mod bath;
mod coming;
mod dark;
mod flying;
mod land;
mod paper;
#[cfg(test)]
mod tests;
mod thief;
mod ways;

pub(super) use bath::{DEEP, DIVES};
pub use ways::BURNS;

/// Most foes in the world, and round one player.
const MOST: usize = 60;
const ROUND: usize = 8;
/// Most things in the air that they've thrown.
const BOLTS: usize = 64;
/// They forget whoever they haven't seen for so long (ticks), and whoever's
/// got this far (units) from them, or them from where they live.
const FORGETS: u64 = 8 * TICK_HZ as u64;
const LOST: f64 = 3000.0;
const STRAYS: f64 = 4500.0;
/// Kept from somebody for this long (ticks) they leave it, for a while.
const TIRES: u64 = 20 * TICK_HZ as u64;
const LETS_BE: (f64, f64) = (15.0, 25.0);
/// How long (ticks) one that's beaten takes to fall to bits, and one that's
/// struck to be itself again.
const CRUMBLES: u64 = 36;
const FLINCHES: u64 = 9;
/// A player's middle, over their feet (units).
const MIDDLE: f64 = 30.0;
/// How far (units) from there what hits them does.
const SKIN: f64 = 9.0;

/// One's kind, its grade, and which it is, unless it's only thrown it.
type By = (Species, u8, Option<u16>);

/// `halves` half hearts, as a foe of grade `grade` strikes.
fn harder(halves: u8, grade: u8) -> u8 {
    let more = [4, 5, 7][grade.min(GRADES - 1) as usize];
    ((halves as u32 * more + 2) / 4).min(10) as u8
}

/// How one of a kind is in a fight.
#[derive(Clone, Copy, Debug)]
pub struct Nature {
    /// What it can take, in half hearts.
    pub health: u8,
    /// How far off (units) it sees somebody who stands.
    pub sees: f64,
    /// A blow stops it in what it's about.
    pub flinches: bool,
    /// It goes through walls, where it may.
    pub breaks: bool,
}

pub fn nature(species: Species) -> Nature {
    let it = Nature {
        health: 8,
        sees: 1500.0,
        flinches: true,
        breaks: false,
    };
    match species {
        Species::Cinder => Nature {
            health: 6,
            sees: 1700.0,
            ..it
        },
        Species::Wrecker => Nature {
            health: 36,
            sees: 1300.0,
            flinches: false,
            breaks: true,
        },
        Species::Witch => Nature {
            health: 12,
            sees: 1900.0,
            ..it
        },
        Species::Bramble => Nature {
            health: 9,
            sees: 1000.0,
            ..it
        },
        Species::Scarecrow => Nature {
            health: 12,
            sees: 1400.0,
            ..it
        },
        Species::Snowman => Nature { health: 10, ..it },
        Species::Grin => Nature {
            health: 7,
            sees: 1300.0,
            ..it
        },
        // (How far off it hears somebody who runs.)
        Species::Wireman => Nature {
            health: 20,
            sees: 1500.0,
            flinches: false,
            ..it
        },
        Species::Snatchbox => Nature {
            health: 7,
            sees: 1100.0,
            ..it
        },
        Species::BathDuck => Nature {
            health: 14,
            sees: 1200.0,
            ..it
        },
        Species::Papercut => Nature {
            health: 10,
            sees: 1000.0,
            ..it
        },
        Species::Colossus => Nature {
            health: 48,
            sees: 1700.0,
            flinches: false,
            breaks: false,
        },
        _ => it,
    }
}

/// What's about to come down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Blow {
    /// Off the ground, at whoever that was; then its teeth.
    Leap,
    Bite,
    Throw(BoltKind),
    /// On the ground before it, and with what's there, if it's to break.
    Smash {
        wall: Option<DVec3>,
    },
    /// Over whoever's in its way, till then (a tick; 0: it's only starting).
    Roll {
        till: u64,
    },
    Rake,
    Stomp,
    /// Up from under somebody, in a few steps.
    Dive(bath::Dive),
    /// At somebody's bag.
    Snatch,
}

#[derive(Clone, Copy, Debug)]
struct Strike {
    blow: Blow,
    /// When it comes down (a tick), and where.
    lands: u64,
    at: DVec3,
}

/// What a foe has besides what animals have.
#[derive(Clone, Debug)]
pub struct Fight {
    pub health: u8,
    /// How strong it is (`GRADES`).
    pub grade: u8,
    /// It's gone by day.
    by_night: bool,
    strike: Option<Strike>,
    /// It winds up again from then on.
    ready: u64,
    /// Out of step till then.
    flinch: u64,
    /// Beaten: it's gone then.
    gone: Option<u64>,
    /// How many it's thrown since it last had to get its breath, and till
    /// when it does that.
    thrown: u8,
    spent: u64,
    /// Walls don't give: it doesn't try before then.
    futile: u64,
    /// How it moves, in the air (units a second).
    going: DVec3,
    /// When it last had somebody to go for (a tick).
    last: u64,
    /// What it's taken off somebody (a colour, and how much), and when.
    took: Option<(u16, u32)>,
    since: u64,
}

impl Fight {
    pub fn new(species: Species, grade: u8) -> Self {
        let more = [10, 16, 24][grade.min(GRADES - 1) as usize];
        let health = nature(species).health as u32 * more / 10;
        Self {
            health: health.min(255) as u8,
            grade,
            by_night: false,
            strike: None,
            ready: 0,
            flinch: 0,
            gone: None,
            thrown: 0,
            spent: 0,
            futile: 0,
            going: DVec3::ZERO,
            last: 0,
            took: None,
            since: 0,
        }
    }

    /// How much of a blow of `halves` gets to it: little of it through a
    /// colossus's stone, and twice as much where that's open; and the same
    /// for a papercut, which is open when it's unfolded.
    fn takes(&self, species: Species, halves: u8, now: Now) -> u8 {
        match species {
            Species::Colossus if now.tick < self.spent => halves.saturating_mul(2),
            Species::Colossus => halves.div_ceil(2),
            // (There's little to hit of a sheet of paper, edge on.)
            Species::Papercut if self.strike.is_some() || now.tick < self.spent => {
                halves.saturating_mul(2)
            }
            Species::Papercut => halves.div_ceil(2),
            _ => halves,
        }
    }
}

impl Animal {
    pub(super) fn grade(&self) -> u8 {
        self.fight.as_ref().map_or(0, |f| f.grade)
    }

    fn by(&self) -> By {
        (self.species, self.grade(), Some(self.id))
    }
}

/// Whom a group's after.
#[derive(Clone, Copy, Debug)]
pub struct Quarry {
    pub client: u32,
    /// When one of them last saw them, and could last get at them.
    seen: u64,
    reached: u64,
}

/// Something thrown, on its way.
#[derive(Clone, Copy, Debug)]
struct Flying {
    bolt: Bolt,
    since: u64,
    by: By,
}

/// What foes have done, for the server to see to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Deed {
    /// Client `client` is hit by a `by`: how many half hearts, and pushed
    /// how (units a second).
    Hurt {
        client: u32,
        by: Species,
        halves: u8,
        push: DVec3,
    },
    /// It'll break something there in a moment.
    Aims {
        at: DVec3,
    },
    /// Something heavy, or hot, has come down there; what's within its
    /// strength (seconds of mining) breaks in a moment.
    Lands {
        at: DVec3,
        strength: f32,
    },
    Throws(Bolt),
    /// It's seen and heard to come down.
    Falls(Told),
    /// Client `client` has beaten one.
    Beaten {
        client: u32,
        species: Species,
        variant: u8,
        grade: u8,
        /// What it had taken off somebody.
        took: Option<(u16, u32)>,
    },
    /// Foe `by` takes something out of client `client`'s bag.
    Snatches {
        client: u32,
        by: u16,
    },
}

/// A blow that comes down once what's there is made (`crate::foes`).
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pub at: DVec3,
    pub strength: f32,
    /// The bricks have been cracking till then (a tick).
    pub gives: u64,
    /// How many ticks more it waits.
    pub tries: u8,
}

/// What's about them all.
#[derive(Debug, Default)]
pub struct Foes {
    /// Whether they come, and whether they break things: the world's rules.
    pub on: bool,
    pub breaks: bool,
    /// And whether they come on the land too, stronger the further out.
    pub wilds: bool,
    bolts: Vec<Flying>,
    pub deeds: Vec<Deed>,
    pub landing: Vec<Landing>,
    /// How many bricks they may break yet, for now (`crate::foes`).
    pub spare: f32,
    /// A dev run's own have come (`crate::staged`).
    pub staged: bool,
    /// When some may next come near a client's player (a tick).
    rest: HashMap<u32, u64>,
}

impl Group {
    /// They could get at whomever they're after.
    fn reaches(&mut self, now: Now) {
        if let Some(q) = &mut self.after {
            q.reached = now.tick;
        }
    }

    #[cfg(test)]
    pub(crate) fn is_after(&self) -> bool {
        self.after.is_some()
    }
}

impl Fauna {
    /// Whether foes come, and break things. Once they don't, those there
    /// are go.
    pub fn have_foes(&mut self, on: bool, breaks: bool) {
        if self.foes.on && !on {
            self.remove(|a| a.fight.is_some());
            self.foes.bolts.clear();
            self.foes.landing.clear();
        }
        (self.foes.on, self.foes.breaks) = (on, breaks);
    }

    /// Whether it's harder further out. Once it isn't, those on the land go.
    pub fn have_wilds(&mut self, on: bool) {
        if self.foes.wilds && !on {
            let ground = brickstead_common::layer::Layer::Ground;
            self.remove(|a| a.fight.is_some() && way::tile_of(a.at).0 == ground);
        }
        self.foes.wilds = on;
    }

    /// All of group `g` are of that grade.
    pub(super) fn regrade(&mut self, g: u16, grade: u8) {
        for a in self.animals.iter_mut().filter(|a| a.group == g) {
            if let Some(f) = &mut a.fight {
                **f = Fight::new(a.species, grade);
            }
        }
    }

    /// Those of the night fall to bits by day, one after the other, and
    /// there's nothing to be had for it.
    fn dawns(&mut self, now: Now) {
        for a in &mut self.animals {
            if let Some(f) = &mut a.fight
                && f.by_night
                && f.gone.is_none()
                && self.rng.chance(0.15)
            {
                (f.strike, f.gone) = (None, Some(now.tick + CRUMBLES));
                halt(a);
                act(a, Act::Crumble, now, 2 * CRUMBLES);
            }
        }
    }

    /// Group `g` is after client `client`, as if it had just seen them.
    pub(crate) fn set_on(&mut self, g: u16, client: u32, now: Now) {
        let (seen, reached) = (now.tick, now.tick);
        if let Some(g) = self.groups.get_mut(&g) {
            g.after = Some(Quarry {
                client,
                seen,
                reached,
            });
        }
    }

    /// Their share of a tick, once all have thought.
    pub(super) fn foes_tick(&mut self, now: Now) {
        if self.foes.on && self.wild {
            self.bring_foes(now);
        }
        self.bolts_fly(now);
        if now.tick.is_multiple_of(30) && !now.night() {
            self.dawns(now);
        }
        for i in 0..self.animals.len() {
            let due = |s: &Strike| s.lands <= now.tick;
            let Some(f) = &mut self.animals[i].fight else {
                continue;
            };
            if let Some(s) = f.strike.take_if(|s| due(s)) {
                self.comes_down(i, s, now);
            }
        }
        let over = |a: &Animal| {
            let gone = a.fight.as_ref().and_then(|f| f.gone);
            gone.is_some_and(|t| t <= now.tick)
        };
        if self.animals.iter().any(over) {
            self.remove(over);
        }
    }

    /// Only live foes stand in the way of shots.
    pub(crate) fn targets(&self) -> impl Iterator<Item = &Animal> {
        self.animals
            .iter()
            .filter(|a| a.fight.as_ref().is_some_and(|f| f.gone.is_none()))
    }

    /// Client `client` hits foe `id` for `halves` half hearts. Whether they
    /// could: how near they have to be is `reach` (units, from their eye).
    pub fn strike_foe(&mut self, client: u32, id: u16, halves: u8, reach: f64, now: Now) -> bool {
        let Some(&i) = self.slots.get(&id) else {
            return false;
        };
        let Some(w) = self.watchers.iter().find(|w| w.client == client) else {
            return false;
        };
        let eye = w.feet + DVec3::Y * w.posture.eye();
        let a = &mut self.animals[i];
        let t = a.species.traits();
        // (From their eye to the nearest of it.)
        let near = a.at.with_y(eye.y.clamp(a.at.y, a.at.y + t.tall));
        let away = (a.at - w.feet).with_y(0.0).normalize_or(DVec3::X);
        let Some(f) = &mut a.fight else {
            return false;
        };
        if f.gone.is_some() || near.distance(eye) > reach + t.long {
            return false;
        }
        f.health = f.health.saturating_sub(f.takes(a.species, halves, now));
        if f.health == 0 {
            (f.strike, f.gone) = (None, Some(now.tick + CRUMBLES));
            let took = f.took.take();
            halt(a);
            act(a, Act::Crumble, now, 2 * CRUMBLES);
            self.foes.deeds.push(Deed::Beaten {
                client,
                species: a.species,
                variant: a.variant,
                grade: a.grade(),
                took,
            });
            // (And then it's quiet for a while.)
            let quiet = now.tick + self.rng.secs(45.0, 90.0);
            let rest = self.foes.rest.entry(client).or_default();
            *rest = (*rest).max(quiet);
        } else if nature(a.species).flinches {
            f.strike = None;
            (f.flinch, f.ready) = (now.tick + FLINCHES, f.ready.max(now.tick + 2 * FLINCHES));
            f.going += away * 160.0;
            act(a, Act::Flinch, now, FLINCHES);
            go(a, a.at + away * 45.0, t.run);
        }
        // The others know whom to go for.
        let group = self.animals[i].group;
        if let Some(g) = self.groups.get_mut(&group) {
            g.calm_until = 0;
            g.after = Some(Quarry {
                client,
                seen: now.tick,
                reached: now.tick,
            });
        }
        true
    }

    /// What group `g`, whose first is at `at`, is about: after somebody, or
    /// up and down where it lives.
    pub(super) fn plan_foes(&mut self, g: &mut Group, lead: usize, now: Now) {
        let at = self.animals[lead].at;
        let sees = nature(g.species).sees;
        let near = |w: &&Watcher| w.prey && w.feet.distance(at) < LOST;
        // Whom one of them sees, the nearest first.
        let mut seen: Option<(f64, u32)> = None;
        for w in self.watchers.iter().filter(near) {
            // (Whoever they're after can't just crouch.)
            let known = g.after.is_some_and(|q| q.client == w.client);
            let blind = g.species == Species::Wireman;
            let far = if blind {
                sees * dark::heard(w)
            } else if known {
                1.3 * sees
            } else {
                sees * w.posture.noticed()
            };
            for p in self.peers(&g.members) {
                let d = p.at.distance(w.feet);
                // (One that goes through walls hears them behind one.)
                let hears =
                    self.foes.breaks && nature(p.species).breaks && known && d < 600.0 || blind;
                if d < far
                    && seen.is_none_or(|s| d < s.0)
                    && (hears || self.in_sight(p.species, p.at, w))
                {
                    seen = Some((d, w.client));
                }
            }
        }
        let after = g.after.filter(|q| {
            let there = self.watchers.iter().find(|w| w.client == q.client);
            there.is_some_and(|w| near(&w))
                && now.tick < q.seen + FORGETS
                && now.tick < q.reached + TIRES
                && at.distance(g.home) < STRAYS
        });
        if g.after.is_some() && after.is_none() {
            // Lost them, or had enough.
            g.after = None;
            g.calm_until = now.tick + self.rng.secs(LETS_BE.0, LETS_BE.1);
            g.until = 0;
        }
        g.after = match (after, seen) {
            // (They keep to one, unless there's another much nearer.)
            (Some(q), Some((_, client))) if client == q.client || now.tick > q.seen + 45 => {
                let reached = if client == q.client {
                    q.reached
                } else {
                    now.tick
                };
                Some(Quarry {
                    client,
                    seen: now.tick,
                    reached,
                })
            }
            (Some(q), _) => Some(q),
            (None, Some((_, client))) if now.tick >= g.calm_until => {
                // One looks up, and lets the others know.
                let a = &mut self.animals[lead];
                if a.mode == Mode::Foot {
                    act(a, Act::Alert, now, 20);
                }
                Some(Quarry {
                    client,
                    seen: now.tick,
                    reached: now.tick,
                })
            }
            _ => None,
        };
        if g.after.is_some() || now.tick < g.until {
            return;
        }
        // (On the land they've no place of their own, and drift towards
        // people: or whoever stands still would never meet those who come.)
        // (It's the same in the backrooms.)
        let layer = way::tile_of(at).0;
        let on_land = layer.is_rooms() || layer == brickstead_common::layer::Layer::Ground;
        if on_land {
            g.home = at;
        }
        let from = if at.distance(g.home) > 900.0 {
            g.home
        } else {
            at
        };
        // As often as not that's towards whoever's about. (Mostly on the
        // land, but not by who've just had enough: they come from further
        // off than they see, and one would hardly ever meet them.)
        let towards = if on_land && now.tick >= g.calm_until {
            0.9
        } else {
            0.5
        };
        let nearest = (self.watchers.iter().filter(near))
            .min_by_key(|w| w.feet.distance_squared(at) as i64)
            .map(|w| (w.feet - at).with_y(0.0).normalize_or(DVec3::X));
        let dir = nearest.filter(|_| self.rng.chance(towards));
        let to = self.somewhere(g.species, from, dir, (150.0, 700.0), |_| true);
        // (On the land they don't go to see what people have built.)
        let ours = |p: &DVec3| !self.foes.wilds || !self.is_built_at(*p);
        let dark = |p: &DVec3| !dark::is_dark(g.species) || !self.in_light(*p);
        if let Some(p) = to.filter(ours).filter(dark) {
            g.goal = p;
        }
        g.mood = Mood::Travel;
        g.until = now.tick + self.rng.secs(8.0, 16.0);
    }

    /// Whether nothing's between one of `species` at `at` and player `w`.
    fn in_sight(&self, species: Species, at: DVec3, w: &Watcher) -> bool {
        let from = at + DVec3::Y * 0.8 * species.traits().tall;
        let to = w.feet + DVec3::Y * 0.8 * w.posture.eye();
        let look = Look::new(&self.map, at.y);
        let n = (from.distance(to) / 25.0).ceil().max(1.0);
        (1..n as u32).all(|k| !in_the_way(&look, from.lerp(to, k as f64 / n), 0.0))
    }

    /// One of them thinks.
    pub(super) fn foe(&mut self, i: usize, g: &mut Group, now: Now) {
        let a = &self.animals[i];
        let Some(f) = &a.fight else { return };
        if f.gone.is_some() || f.strike.is_some() || now.tick < f.flinch {
            return;
        }
        if a.species == Species::Scarecrow && self.looked_at(&self.animals[i]) {
            self.stands_still(i, now);
            return;
        }
        if a.species == Species::Snatchbox {
            if self.makes_off(i, now) {
                return;
            }
            if g.after.is_none() && self.looked_at(&self.animals[i]) {
                self.only_a_carton(i, now);
                return;
            }
        }
        let a = &self.animals[i];
        if a.species == Species::BathDuck && self.is_stranded(i, now) {
            return;
        }
        let a = &self.animals[i];
        if dark::is_dark(a.species) && self.shuns_light(i, now) {
            return;
        }
        let w = g.after.and_then(|q| {
            let w = self.watchers.iter().find(|w| w.client == q.client);
            w.filter(|w| w.prey).cloned()
        });
        let Some(w) = w else {
            if !self.is_bored(i, now) {
                self.wanders(i, g, now);
            }
            return;
        };
        if let Some(f) = &mut self.animals[i].fight {
            f.last = now.tick;
        }
        self.animals[i].think_at = now.tick + 3;
        match self.animals[i].species {
            Species::RustHound => self.hound(i, g, &w, now),
            Species::Cinder => self.cinder(i, g, &w, now),
            Species::Wrecker => self.wrecker(i, g, &w, now),
            Species::Bramble => self.bramble(i, g, &w, now),
            Species::Scarecrow => self.scarecrow(i, g, &w, now),
            Species::Snowman => self.snowman(i, g, &w, now),
            Species::Colossus => self.colossus(i, g, &w, now),
            Species::Grin => self.grin(i, g, &w, now),
            Species::Wireman => self.wireman(i, g, &w, now),
            Species::Papercut => self.papercut(i, g, &w, now),
            Species::BathDuck => self.bath_duck(i, g, &w, now),
            Species::Snatchbox => self.snatchbox(i, g, &w, now),
            _ => self.witch(i, g, &w, now),
        }
    }

    /// `a` winds up a blow that comes down on `at` in `ticks`.
    fn wind_up(&mut self, i: usize, blow: Blow, at: DVec3, ticks: u64, now: Now) {
        let a = &mut self.animals[i];
        face(a, at);
        let what = match blow {
            Blow::Leap | Blow::Bite | Blow::Roll { .. } | Blow::Rake | Blow::Snatch => Act::Warn,
            Blow::Throw(_) => Act::Cast,
            Blow::Smash { .. } | Blow::Stomp => Act::Smash,
            Blow::Dive(_) => Act::Dabble,
        };
        act(a, what, now, ticks + 12);
        if let Some(f) = &mut a.fight {
            let lands = now.tick + ticks;
            f.strike = Some(Strike { blow, lands, at });
        }
    }

    /// Hurt whoever's within `reach` of `at`, and as high as that, for
    /// `halves` if it's a plain one. Whether anyone was.
    fn hits(&mut self, by: By, how: How, (at, reach): (DVec3, f64), halves: u8, hard: f64) -> bool {
        let mut any = false;
        for w in self.watchers.iter().filter(|w| w.prey) {
            let mid = w.feet + DVec3::Y * MIDDLE;
            let d = mid - at;
            if d.with_y(0.0).length() > reach || d.y.abs() > MIDDLE + 0.6 * reach {
                continue;
            }
            any = true;
            let way = d.with_y(0.0).normalize_or_zero();
            let push = way * hard + DVec3::Y * 0.4 * hard;
            // (On the side of them it comes from, as high as it does.)
            let up = (at.y - w.feet.y).clamp(0.3 * MIDDLE, 1.4 * MIDDLE);
            let on = if w.afoot { On::Body } else { On::Vehicle };
            let there = w.feet + DVec3::Y * up - way * SKIN;
            let blow = Told {
                by: by.2,
                ..Told::new(how, on, there, d)
            };
            self.foes.deeds.push(Deed::Falls(blow));
            self.foes.deeds.push(Deed::Hurt {
                client: w.client,
                by: by.0,
                halves: harder(halves, by.1),
                push,
            });
        }
        any
    }

    /// What foe `i` wound up comes down.
    fn comes_down(&mut self, i: usize, s: Strike, now: Now) {
        let a = &mut self.animals[i];
        let (at, by, group) = (a.at, a.by(), a.group);
        match s.blow {
            Blow::Leap => {
                // At where they are as it jumps, and not a step further.
                let d = (s.at - at).with_y(0.0);
                let far = (d.length() - 14.0).clamp(10.0, 170.0);
                a.way.clear();
                a.aim = Some(at + d.normalize_or(way::ahead(a.yaw)) * far);
                a.pace = 420.0;
                act(a, Act::Pounce, now, 17);
                let bite = Strike {
                    blow: Blow::Bite,
                    lands: now.tick + 12,
                    at: s.at,
                };
                if let Some(f) = &mut a.fight {
                    f.strike = Some(bite);
                }
            }
            Blow::Bite => {
                let mouth = at + way::ahead(a.yaw) * 20.0 + DVec3::Y * 20.0;
                act(a, Act::Strike, now, 12);
                halt(a);
                self.hits(by, How::Bite, (mouth, 38.0), 3, 230.0);
            }
            Blow::Throw(kind) => {
                act(a, Act::Strike, now, 12);
                let from = at + DVec3::Y * 0.6 * by.0.traits().tall;
                // (Where they are as it leaves its hand: it's on its way for
                // long enough to be gone from there.)
                let after = self.groups.get(&group).and_then(|g| g.after);
                let whom = |w: &&Watcher| after.is_some_and(|q| q.client == w.client);
                let to = self.watchers.iter().find(whom).map_or(s.at, |w| w.feet);
                let to = match kind {
                    BoltKind::Ember | BoltKind::Snowball | BoltKind::Boulder => to,
                    BoltKind::Star => to + DVec3::Y * MIDDLE,
                };
                if self.foes.bolts.len() < BOLTS {
                    let bolt = Bolt::new(kind, from, to);
                    let (since, by) = (now.tick, (by.0, by.1, None));
                    self.foes.bolts.push(Flying { bolt, since, by });
                    self.foes.deeds.push(Deed::Throws(bolt));
                }
            }
            Blow::Smash { wall } => {
                a.until = now.tick + 18;
                let ground = s.at.with_y(at.y);
                let way = way::ahead(a.yaw);
                self.hits(by, How::Club, (ground + DVec3::Y * 20.0, 78.0), 6, 420.0);
                let strength = if wall.is_some() { ways::SMASHES } else { 0.0 };
                let blow = Told::new(How::Club, On::Bricks, wall.unwrap_or(ground), way);
                self.falls(blow, by.2, strength);
            }
            Blow::Roll { till } => self.rolls(i, s, till, now),
            // (It's only straw, once one looks at it.)
            Blow::Rake if by.0 == Species::Scarecrow && self.looked_at(&self.animals[i]) => {
                self.stands_still(i, now)
            }
            Blow::Rake => {
                let a = &mut self.animals[i];
                act(a, Act::Strike, now, 12);
                halt(a);
                let rake = at + way::ahead(a.yaw) * 26.0 + DVec3::Y * 30.0;
                let (halves, hard) = match by.0 {
                    Species::Wireman => (6, 380.0),
                    Species::Papercut => (3, 180.0),
                    _ => (4, 240.0),
                };
                self.hits(by, How::Rake, (rake, 40.0), halves, hard);
                if by.0 == Species::Papercut {
                    self.is_spent(i, now.tick + paper::FOLDS, now);
                }
            }
            Blow::Stomp => self.stomps(i, now),
            Blow::Dive(at) => self.dives(i, s, at, now),
            Blow::Snatch => self.snatches(i, now),
        }
    }

    /// `blow` comes down, foe `by`'s own if it's not thrown, and with that
    /// `strength`, where they may break things.
    fn falls(&mut self, blow: Told, by: Option<u16>, strength: f32) {
        let strength = if self.foes.breaks { strength } else { 0.0 };
        let at = blow.at();
        self.foes.deeds.push(Deed::Falls(Told {
            by,
            strength,
            ..blow
        }));
        if strength > 0.0 {
            self.foes.deeds.push(Deed::Lands { at, strength });
        }
    }

    /// It's no use: what foe near `at` meant to break is still there.
    pub fn held(&mut self, at: DVec3, tick: u64) {
        for a in &mut self.animals {
            if a.species == Species::Wrecker
                && a.at.distance(at) < 220.0
                && let Some(f) = &mut a.fight
            {
                f.futile = tick + 12 * TICK_HZ as u64;
            }
        }
    }

    /// What they've thrown goes on, till it meets something.
    fn bolts_fly(&mut self, now: Now) {
        let mut bolts = std::mem::take(&mut self.foes.bolts);
        bolts.retain(|b| {
            let secs = (now.tick - b.since) as f64 / TICK_HZ as f64;
            let at = b.bolt.at(secs);
            let (kind, reach) = (b.bolt.kind, b.bolt.kind.reach());
            let look = Look::new(&self.map, at.y);
            // (Whatever it is it's thrown over, it's off the ground.)
            let stopped = secs > 0.1 && in_the_way(&look, at, 0.0);
            let thick = if kind == BoltKind::Boulder {
                45.0
            } else {
                24.0
            };
            let near = |w: &Watcher| {
                let (feet, tall) = (w.feet, w.posture.eye());
                let mid = feet + DVec3::Y * (at.y - feet.y).clamp(0.0, tall);
                w.prey && mid.distance(at) < thick
            };
            if !stopped && !self.watchers.iter().any(near) {
                return secs < kind.lasts();
            }
            // (An ember bursts, and is hot all round.)
            let (halves, hard) = match kind {
                BoltKind::Ember => (2, 90.0),
                BoltKind::Star => (3, 130.0),
                BoltKind::Snowball => (2, 110.0),
                BoltKind::Boulder => (5, 380.0),
            };
            self.hits(b.by, How::Burst(kind), (at, reach), halves, hard);
            let strength = match kind {
                BoltKind::Ember => ways::BURNS,
                BoltKind::Boulder => ways::CRUSHES,
                BoltKind::Star | BoltKind::Snowball => 0.0,
            };
            let way = at - b.bolt.at((secs - 0.05).max(0.0));
            let blow = Told::new(How::Burst(kind), On::Bricks, at, way);
            self.falls(blow, None, strength);
            false
        });
        self.foes.bolts = bolts;
    }
}

/// Whether something `tall` can't be at `p`: in the ground, in a building,
/// or up in hell's roof. (Where there's no ground nothing's in the way.)
fn in_the_way(look: &Look, p: DVec3, tall: f64) -> bool {
    look.at(p).is_some_and(|s| {
        p.y < s.ground || (p.y + tall > s.roof && s.roof < f64::MAX && p.y < s.top.max(s.roof))
    })
}
