//! Animals that are somebody's: feeding one until it is, what it does then,
//! and how they're saved.

use brickstead_common::fauna::band::sea_kind;
use brickstead_common::fauna::{Act, REACH, Species};
use brickstead_common::protocol::PlayerId;
use glam::DVec3;

use super::bands::{Fished, wet_beside};
use super::doings::spins;
use super::mind::{act, face, go, halt};
use super::way::{self, Map, ahead};
use super::*;

/// A pet as saved (`pets.bin`).
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct SavedPet {
    /// By name, so that kinds can come and go.
    pub(super) kind: String,
    variant: u8,
    pub(super) name: Option<String>,
    owner: PlayerId,
    stay: bool,
    pub(super) at: [f64; 3],
}

/// Pets, and how many fish are missing where (`bands/fished.rs`).
const PETS_MAGIC: &[u8] = b"SBA2";
/// Pets only, till 0.4.5.
const PETS_MAGIC_1: &[u8] = b"SBA1";

/// What's in `pets.bin`, of either form.
pub(super) fn read(data: Option<&[u8]>) -> Result<(Vec<SavedPet>, Fished), String> {
    let Some(data) = data else {
        return Ok(Default::default());
    };
    if let Some(rest) = data.strip_prefix(PETS_MAGIC) {
        let (pets, fished) = bitcode::decode(rest).map_err(|e| e.to_string())?;
        return Ok((pets, Fished::of(fished)));
    }
    let Some(rest) = data.strip_prefix(PETS_MAGIC_1) else {
        return Err("not a list of them".into());
    };
    let pets = bitcode::decode(rest).map_err(|e| e.to_string())?;
    Ok((pets, Fished::default()))
}

/// One player's pets, at most.
const MOST_PETS: usize = 12;
/// A pet left this far behind comes after its owner in one go.
const LEFT_BEHIND: f64 = 2400.0;

impl SavedPet {
    /// Whether it's a fish or such that `player` let go somewhere.
    pub(super) fn is_kept_by(&self, player: PlayerId) -> bool {
        self.owner == player
            && Species::by_name(&self.kind).map(|s| s.0) == Some(Species::Sea)
            && sea_kind(self.variant).trusts_after().is_none()
    }
}

impl Fauna {
    /// Bring back the pets whose owner's here, or that wait where someone's
    /// come; and those left behind, to their owner.
    pub(super) fn fetch_pets(&mut self, now: Now) {
        let mut back = Vec::new();
        for (i, p) in self.away.iter().enumerate() {
            let at = DVec3::from_array(p.at);
            if p.stay {
                let near = self.watchers.iter().any(|w| w.feet.distance(at) < 4000.0);
                if near && let Some(s) = self.map.at(at) {
                    // (Those of the sea are as high as the water has them.)
                    let sea = p.kind == format!("{:?}", Species::Sea);
                    back.push((i, if sea { at } else { at.with_y(s.ground) }));
                }
            } else if let Some(w) = self.watchers.iter().find(|w| w.player == p.owner)
                && let Some(to) = if p.kind == format!("{:?}", Species::Sea) {
                    wet_beside(&way::Look::new(&self.map, w.feet.y), w)
                } else {
                    beside(&self.map, w, i)
                }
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
                && let sea = a.sea().is_some()
                && let Some(to) = if sea {
                    wet_beside(&way::Look::new(&self.map, w.feet.y), w)
                } else {
                    beside(&self.map, w, i)
                }
            {
                let a = &mut self.animals[i];
                (a.at, a.aim, a.stuck) = (to, None, 0);
                a.mode = if sea { Mode::Under } else { Mode::Foot };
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
        let kept = a.is_kept();
        if let Some(p) = a.pet.as_mut().filter(|_| !kept) {
            let name = p.name.clone().unwrap_or_else(|| format!("the {called}"));
            if p.owner != w.player {
                return Some(format!("{name} is somebody else's"));
            }
            p.stay = !p.stay;
            self.changes += 1;
            a.rev = self.changes;
            (a.aim, a.until, a.think_at) = (None, 0, now.tick);
            a.way.clear();
            return Some(if a.pet.as_ref().is_some_and(|p| p.stay) {
                format!("{name} waits here")
            } else {
                format!("{name} comes along")
            });
        }
        if !a.species.eats() || a.sea().is_some_and(|k| !k.eats()) {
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
        self.keeps_busy(i, now);
        let a = &mut self.animals[i];
        let Some(need) = a.species.trusts_after(a.variant).filter(|_| !a.young) else {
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
        let own = |a: &&Animal| !a.is_kept() && a.pet.as_ref().is_some_and(|p| p.owner == w.player);
        let away = (self.away.iter())
            .filter(|p| p.owner == w.player && !p.is_kept_by(w.player))
            .count();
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
        self.changes += 1;
        a.rev = self.changes;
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
                self.changes += 1;
                a.rev = self.changes;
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
                self.changes += 1;
                a.rev = self.changes;
                format!("{title} is called {name} now")
            }
            ("stay", _) => {
                a.pet.as_mut().expect("mine").stay = true;
                self.changes += 1;
                a.rev = self.changes;
                a.aim = None;
                format!("{title} waits here")
            }
            ("free", _) => {
                a.pet = None;
                a.trust = None;
                self.changes += 1;
                a.rev = self.changes;
                let (id, species, at) = (a.id, a.species, a.at);
                let now = Now {
                    tick: 0,
                    seed: 0,
                    day: 0.5,
                    year: Default::default(),
                };
                let g = self.new_group(now, species, at);
                self.groups.get_mut(&g).expect("new").members.push(id);
                self.rank();
                format!("{title} is free to go")
            }
            _ => USAGE.into(),
        }
    }

    /// Somebody's: by their side, or where it was told to stay.
    pub(super) fn pet(&mut self, i: usize, now: Now) {
        // (Down from wherever it sat when it was wild.)
        self.animals[i].perched = false;
        let a = &self.animals[i];
        let (at, id, species) = (a.at, a.id, a.species);
        let t = species.traits();
        let flies = species == Species::Parrot;
        if a.act == Act::Eat && now.tick < a.until {
            return;
        }
        let Some(p) = a.pet.clone() else { return };
        // Whatever it's been told, not next to a skunk.
        let skunk = (self.peeks.near(Species::Skunk, at, 170.0)).find(|o| !o.pet);
        if let Some(from) = skunk.map(|o| o.at).filter(|_| !flies) {
            let away = (at - from).with_y(0.0).normalize_or(DVec3::X);
            let a = &mut self.animals[i];
            a.act = Act::Flee;
            go(a, at + away * 120.0, 0.7 * t.run);
            return;
        }
        let owner = (self.watchers.iter().find(|w| w.player == p.owner)).cloned();
        if a.mode == Mode::Air && a.aim.is_none() {
            let a = &mut self.animals[i];
            (a.mode, a.act) = (Mode::Foot, Act::Idle);
        }
        if let Some(w) = owner.filter(|_| !p.stay) {
            // By turns round them, not all in one place.
            let own = w.feet + ahead(w.yaw + 2.2 + 0.7 * (id % 4) as f64) * 75.0;
            let far = (w.feet - at).with_y(0.0).length();
            let high = (w.feet.y - at.y).abs() > 45.0;
            let on_way = self.animals[i].aim.is_some();
            if far > if on_way { 95.0 } else { 170.0 } || (flies && high && far > 60.0) {
                let ground = self.map.at(own).filter(|s| s.depth() <= 0.0);
                let a = &mut self.animals[i];
                if flies {
                    // To them, wherever that is; down once they stop.
                    let y = match ground {
                        Some(s) if (s.ground - w.feet.y).abs() < 60.0 => s.ground,
                        _ => w.feet.y + 60.0,
                    };
                    (a.mode, a.act) = (Mode::Air, Act::Fly);
                    a.way.clear();
                    a.aim = Some(own.with_y(y));
                    a.pace = (1.1 * w.speed).clamp(t.walk, 700.0);
                } else if high && far < 95.0 {
                    face(a, w.feet);
                    a.act = Act::Sit;
                } else {
                    a.act = Act::Idle;
                    let pace = (0.9 * far).max(1.05 * w.speed).clamp(t.walk, 1.25 * t.run);
                    go(a, if ground.is_some() { own } else { w.feet }, pace);
                }
                return;
            }
            if w.speed > 40.0 {
                return;
            }
        }
        let a = &mut self.animals[i];
        if a.mode == Mode::Air {
            return;
        }
        if a.aim.is_some() {
            halt(a);
        }
        if now.tick < a.until {
            return;
        }
        let what = if now.night() {
            Act::Sleep
        } else {
            [Act::Sit, Act::Sit, Act::Wash, Act::Alert, Act::Sleep][self.rng.below(5)]
        };
        a.course += self.rng.range(-0.6, 0.6);
        if !now.night() && a.mode == Mode::Foot && self.rng.chance(0.15) {
            // At play, waiting for one.
            let (what, long) = [
                (Act::Roll, 60),
                (Act::Spin, spins()),
                (Act::Hop, 45),
                (Act::Swat, 45),
                (Act::Bow, 40),
            ][self.rng.below(5)];
            let fits = a.species.legs(false).is_some();
            return act(a, if fits { what } else { Act::Wash }, now, long);
        }
        act(a, what, now, self.rng.secs(4.0, 12.0));
    }

    /// The pets, for `pets.bin`, if that's changed since they were last
    /// asked for.
    pub fn to_save(&mut self) -> Option<Vec<u8>> {
        let all: Vec<SavedPet> = (self.animals.iter().filter_map(saved))
            .chain(self.away.iter().cloned())
            .collect();
        let fished = self.bands.fished.to_save();
        if all.is_empty() && fished.is_empty() && self.saved.is_empty() {
            return None;
        }
        let mut data = PETS_MAGIC.to_vec();
        data.extend(bitcode::encode(&(all, fished)));
        (data != self.saved).then_some(data)
    }

    pub fn has_saved(&mut self, data: Vec<u8>) {
        self.saved = data;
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

pub(super) fn saved(a: &Animal) -> Option<SavedPet> {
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
