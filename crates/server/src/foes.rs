//! What foes do to players and to the world (docs/survival.md §8), and
//! players to them. How they come by it is in `fauna/foes/`.

use brickstead_common::colour::{
    BARK, COLOURS, COPPER, CREAM, DARK_TAN, GLASS, GOLD, LAMP, METAL, ORANGE, PLANKS, ROCK, SNOW,
    TAN, WALLPAPER, YELLOW,
};
use brickstead_common::fauna::{Blow, Blows, GIVES, GRADES, Given, Species};
use brickstead_common::goals::Feat;
use brickstead_common::lattice::WorldBox;
use brickstead_common::protocol::ServerMsg;
use brickstead_common::rules::Crashes;
use brickstead_common::shape::Colour;
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::Harm;
use brickstead_common::world::Brick;
use brickstead_worldgen::noise::mix;
use glam::DVec3;

use crate::fauna::foes::{Deed, Landing};
use crate::{Server, TICK_HZ};

/// Whatever they do, no more than this many bricks go for it in a second,
/// all over the world; so many can go at once if it's been quiet; and so
/// many at one blow.
const A_SECOND: f32 = 40.0;
const AT_ONCE: f32 = 60.0;
const A_BLOW: usize = 14;
/// What a snatchbox takes of what one has most of: one part in so many, no
/// more than so much (20 2 × 4 bricks), and nothing if that's not worth it.
const SNATCHES: (u32, u32, u32) = (10, 480, 24);
/// How far (units) from players' eyes a foe's thrown things are told of.
const IN_SIGHT: f64 = 5000.0;
/// And of their blows, which are smaller.
const TOLD: f64 = 3000.0;
/// How long (ticks) more than bricks take to give a blow waits for what's there to be made, at most.
const LATE: u8 = 45;
/// Bricks a blow breaks go on for about so far (units), and others hang on
/// them.
const BESIDE: i64 = 80;

/// What's got for beating a plain one: stuff, and parts; and in how many of
/// a hundred there's a heartstone.
struct Loot {
    stuff: &'static [(Colour, u32)],
    parts: &'static [(&'static str, u32)],
    hearts: u32,
}

fn loot(species: Species, variant: u8) -> Loot {
    let of = |stuff, parts, hearts| Loot {
        stuff,
        parts,
        hearts,
    };
    match species {
        Species::RustHound => of(&[(METAL, 24), (COPPER, 8)], &[], 0),
        Species::Cinder => of(&[(LAMP, 12), (GOLD, 4)], &[], 0),
        Species::Wrecker => of(&[(METAL, 120), (COPPER, 48)], &[("gold_bar", 1)], 25),
        Species::Witch => of(&[(LAMP, 16), (GOLD, 16)], &[("coin", 5)], 0),
        Species::Bramble if variant == 1 => of(&[(DARK_TAN, 24), (COPPER, 6)], &[], 0),
        Species::Bramble => of(&[(BARK, 24), (COPPER, 6)], &[], 0),
        Species::Scarecrow => of(&[(PLANKS, 24), (TAN, 16)], &[("coin", 1)], 0),
        Species::Snowman => of(&[(SNOW, 32), (GLASS, 8)], &[], 0),
        Species::Grin => of(&[(LAMP, 12), (GLASS, 8)], &[("coin", 2)], 0),
        Species::Wireman => of(&[(COPPER, 64), (GOLD, 24)], &[("gold_bar", 1)], 20),
        Species::Papercut => of(&[(WALLPAPER, 24), (CREAM, 8)], &[("coin", 1)], 0),
        Species::BathDuck => of(&[(YELLOW, 48), (ORANGE, 12)], &[("coin", 3)], 0),
        Species::Snatchbox => of(&[(TAN, 24), (CREAM, 8)], &[("coin", 1)], 0),
        Species::Colossus => of(
            &[(ROCK, 200), (METAL, 80), (GOLD, 24)],
            &[("gold_bar", 2), ("coin", 6)],
            100,
        ),
        _ => of(&[], &[], 0),
    }
}

/// What's had for beating one of `grade`; `chance` is from 0 to 99.
fn leavings(species: Species, variant: u8, grade: u8, chance: u32) -> Bag {
    let k = grade.min(GRADES - 1) as usize;
    let Loot {
        stuff,
        parts,
        hearts,
    } = loot(species, variant);
    let more = |n: u32| (n * [4, 6, 10][k]).div_ceil(4);
    let mut got = Bag::default();
    got.stuff.extend(stuff.iter().map(|&(c, n)| (c.0, more(n))));
    let all = parts.iter().map(|&(p, n)| (p.to_string(), more(n)));
    got.parts.extend(all);
    // The strong ones all have something about them.
    for (part, n) in [("coin", [0, 2, 4][k]), ("gold_bar", [0, 0, 1][k])] {
        if n > 0 {
            *got.parts.entry(part.into()).or_default() += n;
        }
    }
    let hearts = hearts + [0, 15, 50][k];
    let n = hearts / 100 + (chance < hearts % 100) as u32;
    if n > 0 {
        got.parts.insert("heartstone".into(), n);
    }
    got
}

impl Server {
    /// Before the animals' tick: what the rules let foes do.
    pub(crate) fn brief_foes(&mut self) {
        let breaks = self.rules.ravages != Crashes::Nothing;
        // (Some may play for survival though the world isn't for it.)
        let any =
            self.staged.is_some() || (0..self.clients.len()).any(|i| self.rules_for(i).foes());
        self.fauna.have_foes(any, breaks);
        let wilds = (0..self.clients.len()).any(|i| self.rules_for(i).wilds());
        self.fauna.have_wilds(wilds);
        let spare = &mut self.fauna.foes.spare;
        *spare = (*spare + A_SECOND / TICK_HZ as f32).min(AT_ONCE);
    }

    /// And after it: what they've done.
    pub(crate) fn see_to_foes(&mut self) {
        let mut fell: Vec<Blow> = Vec::new();
        for deed in std::mem::take(&mut self.fauna.foes.deeds) {
            match deed {
                Deed::Hurt {
                    client,
                    by,
                    halves,
                    push,
                } => {
                    if let Some(i) = self.clients.iter().position(|c| c.id == client)
                        && self.survives(i)
                    {
                        self.clients[i].send(ServerMsg::Shove(push.as_vec3().to_array()));
                        self.hurt(i, Harm::Foe(by), halves);
                    }
                }
                // (Made by other threads till it comes down.)
                Deed::Aims { at } => {
                    self.make_ahead(round(at));
                }
                Deed::Lands { at, strength } => {
                    self.make_ahead(round(at));
                    self.fauna.foes.landing.push(Landing {
                        at,
                        strength,
                        gives: self.ticks + GIVES,
                        tries: LATE,
                    });
                }
                Deed::Falls(blow) => fell.push(blow),
                Deed::Throws(bolt) => {
                    let from = bolt.at(0.0);
                    for c in &mut self.clients {
                        if c.pos.is_some_and(|p| p.distance(from) < IN_SIGHT) {
                            c.send(ServerMsg::Bolt(bolt));
                        }
                    }
                }
                Deed::Beaten {
                    client,
                    species,
                    variant,
                    grade,
                    took,
                } => self.beaten(client, (species, variant, grade), took),
                Deed::Snatches { client, by } => self.snatched(client, by),
            }
        }
        let mut gave = Vec::new();
        for mut l in std::mem::take(&mut self.fauna.foes.landing) {
            if self.ticks < l.gives {
                self.fauna.foes.landing.push(l);
                continue;
            }
            // What it could break is made by other threads: a few sections
            // of a ruined city took 50 to 65 ms of a tick.
            let breaks = l.strength > 0.0 && self.rules.ravages != Crashes::Nothing;
            if breaks && self.ahead.is_some() && !self.make_ahead(round(l.at)) {
                l.tries -= 1;
                if l.tries > 0 {
                    self.fauna.foes.landing.push(l);
                }
                continue;
            }
            gave.extend(self.lands(l.at, l.strength));
        }
        if fell.is_empty() && gave.is_empty() {
            return;
        }
        let blows = Blows { fell, gave };
        for c in &mut self.clients {
            if let Some(near) = c.pos.and_then(|p| blows.near(p, TOLD)) {
                c.send(ServerMsg::Blows(near));
            }
        }
    }

    /// What a foe's blow at `at` has cracked gives, as far as the rules let
    /// it: what did.
    fn lands(&mut self, at: DVec3, strength: f32) -> Option<Given> {
        // (No more comes down while a lot is still coming down.)
        let most = if self.much_moves() {
            0
        } else {
            (self.fauna.foes.spare as usize).min(A_BLOW)
        };
        let what = self.rules.ravages;
        let gone = if strength > 0.0 && what != Crashes::Nothing && most > 0 {
            let near = self.within_strength(&[at], strength, most, what);
            self.break_bricks(&near);
            near
        } else {
            Vec::new()
        };
        self.fauna.foes.spare -= gone.len() as f32;
        if gone.is_empty() {
            // (An ember's only burst.)
            if strength > crate::fauna::foes::BURNS && most > 0 {
                self.fauna.held(at, self.ticks);
            }
            return None;
        }
        let middle = |b: &Brick| {
            let shape = self.reg.get(b.kind.shape)?;
            let all = shape.placed_bounds(b.orient).to_world(b.pos);
            let mid = (all.min.as_dvec3() + all.max.as_dvec3()) / 2.0;
            // (Of a long one, what's by the blow.)
            let far = DVec3::splat(BESIDE as f64);
            Some((mid.clamp(at - far, at + far), b.kind.colour.0))
        };
        Some(Given::new(at, gone.iter().filter_map(middle)))
    }

    /// Foe `by` has its hands in client `client`'s bag.
    fn snatched(&mut self, client: u32, by: u16) {
        let now = self.fauna_now();
        let (part, most, least) = SNATCHES;
        let i = self.clients.iter().position(|c| c.id == client);
        let i = i.filter(|&i| self.survives(i));
        let taken = i.and_then(|i| {
            let bag = &mut self.life(i)?.bag;
            let (&colour, n) = bag.stuff.iter_mut().max_by_key(|s| *s.1)?;
            let take = (*n / part).min(most);
            (take >= least).then(|| *n -= take)?;
            Some((i, colour, take))
        });
        if let Some((i, colour, n)) = taken {
            self.lives.unsaved = true;
            self.clients[i].at_work.bag_unsent = true;
            let what = COLOURS[colour as usize].name;
            let said = format!("a snatchbox makes off with {n} {what} of yours: after it!");
            self.clients[i].send(ServerMsg::Chat(said));
        }
        let what = taken.map(|(_, colour, n)| (colour, n));
        self.fauna.has_snatched(by, what, now);
    }

    /// Client `client` has beaten one of that kind, variant and grade.
    /// It had `took` of somebody's on it.
    fn beaten(
        &mut self,
        client: u32,
        (species, variant, grade): (Species, u8, u8),
        took: Option<(u16, u32)>,
    ) {
        let Some(i) = self.clients.iter().position(|c| c.id == client) else {
            return;
        };
        let chance = (mix(self.seed ^ self.ticks ^ (client as u64) << 40) % 100) as u32;
        let mut got = leavings(species, variant, grade, chance);
        if let Some((colour, n)) = took {
            *got.stuff.entry(colour).or_default() += n;
        }
        let mut said: Vec<String> = (got.stuff.iter())
            .map(|(&c, n)| format!("{n} {}", COLOURS[c as usize].name))
            .collect();
        said.extend((got.parts.iter()).map(|(p, n)| format!("{n} {}", p.replace('_', " "))));
        self.put_in_bag(i, &mut got);
        let called = species.graded(variant, grade);
        let said = format!("you beat the {called}: {}", said.join(", "));
        self.clients[i].send(ServerMsg::Chat(said));
        self.did(i, Feat::Beat(species, grade));
    }
}

/// What a blow at `at` could reach, and what's next to that.
fn round(at: DVec3) -> WorldBox {
    let at = at.round().as_i64vec3();
    let far = crate::apart::SPREAD + BESIDE;
    WorldBox {
        min: at - far,
        max: at + far,
    }
}
