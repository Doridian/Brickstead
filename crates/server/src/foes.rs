//! What foes do to players and to the world (docs/survival.md §8), and
//! players to them. How they come by it is in `fauna/foes/`.

use brickstead_common::colour::{
    BARK, COLOURS, COPPER, DARK_TAN, GLASS, GOLD, LAMP, METAL, PLANKS, ROCK, SNOW, TAN,
};
use brickstead_common::fauna::{GRADES, Species};
use brickstead_common::goals::Feat;
use brickstead_common::lattice::WorldBox;
use brickstead_common::protocol::{Crash, ServerMsg};
use brickstead_common::rules::Crashes;
use brickstead_common::shape::Colour;
use brickstead_common::survival::bag::Bag;
use brickstead_common::survival::health::Harm;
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
/// How far (units) from players' eyes a foe's thrown things are told of.
const IN_SIGHT: f64 = 5000.0;
/// How it sounds when a blow comes down (joules, as crashes go).
const THUD: f32 = 12.0;
/// How long (ticks) a blow waits for what's there to be made, at most.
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
        let any = (0..self.clients.len()).any(|i| self.rules_for(i).foes());
        self.fauna.have_foes(any, breaks);
        let wilds = (0..self.clients.len()).any(|i| self.rules_for(i).wilds());
        self.fauna.have_wilds(wilds);
        let spare = &mut self.fauna.foes.spare;
        *spare = (*spare + A_SECOND / TICK_HZ as f32).min(AT_ONCE);
    }

    /// And after it: what they've done.
    pub(crate) fn see_to_foes(&mut self) {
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
                    let tries = LATE;
                    self.fauna.foes.landing.push(Landing {
                        at,
                        strength,
                        tries,
                    });
                }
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
                } => self.beaten(client, (species, variant, grade)),
            }
        }
        for mut l in std::mem::take(&mut self.fauna.foes.landing) {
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
            self.lands(l.at, l.strength);
        }
    }

    /// A foe's blow comes down at `at`, and breaks what the rules let it.
    fn lands(&mut self, at: DVec3, strength: f32) {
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
        // (An ember that's broken nothing has only burst, which they see.)
        let heavy = strength != crate::fauna::foes::BURNS;
        if heavy && strength > 0.0 && gone.is_empty() && most > 0 {
            self.fauna.held(at, self.ticks);
        }
        if heavy || !gone.is_empty() {
            self.tell_crash(Crash {
                at: at.to_array(),
                lost: if heavy { THUD } else { 1.0 },
                bits: gone.first().map(|b| b.kind.colour.0),
            });
        }
    }

    /// Client `client` has beaten one of that kind, variant and grade.
    fn beaten(&mut self, client: u32, (species, variant, grade): (Species, u8, u8)) {
        let Some(i) = self.clients.iter().position(|c| c.id == client) else {
            return;
        };
        let chance = (mix(self.seed ^ self.ticks ^ (client as u64) << 40) % 100) as u32;
        let mut got = leavings(species, variant, grade, chance);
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
