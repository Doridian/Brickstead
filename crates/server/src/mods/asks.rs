//! What mods ask of the game, and the answers. All of it comes from a
//! stranger: a question that makes no sense, or that the mod hasn't the right
//! to ask, gets -1.

use brickstead_common::colour;
use brickstead_common::lattice::{WorldBox, exists};
use brickstead_common::orientation::Orientation;
use brickstead_common::shape::{Colour, ShapeId};
use brickstead_mod::wire::{Field, Person};
use glam::I64Vec3;

use super::run::Ask;
use super::{Is, Mod, Right, block};
use crate::Server;
use crate::sections::sections_round;

/// What they're called in the mod, where `brickstead_mod` has them.
pub(super) const QUESTIONS: &[&str] = &[
    "events",
    "log",
    "now",
    "shape",
    "shape_name",
    "height",
    "colour",
    "colour_name",
    "bricks_in",
    "people",
    "name_of",
    "carries",
    "load",
];

/// What any question costs, a section looked through, a brick or a player
/// found there, and so many bytes written.
const ASKED: i64 = 500;
const SECTION: i64 = 3000;
const FOUND: i64 = 50;
const BYTES: i64 = 32;
/// How far apart the corners of what's looked through are at most (units), and
/// how large it all is: 20 studs each way, or 64 by 64 and a brick and a third
/// high.
const WIDE: i64 = 640;
const LARGE: i64 = 8_000_000;
/// Longest names asked for.
const NAME: i64 = 64;

/// -1 if it isn't there, or may not be known.
const NO: i64 = -1;

impl Server {
    /// Answer `it`, and what that costs.
    pub(super) fn answer_mod(&mut self, it: &mut Mod, ask: Ask) -> (i64, i64) {
        let mut costs = ASKED;
        let answer = self.try_answer(it, ask, &mut costs);
        (answer.unwrap_or(NO), costs)
    }

    fn try_answer(&mut self, it: &mut Mod, ask: Ask, costs: &mut i64) -> Option<i64> {
        let Ask(which, [a, b, c, d]) = ask;
        match *QUESTIONS.get(which)? {
            "events" => {
                let told = std::mem::take(&mut it.call.told);
                let n = give(it, &told, a, b, costs);
                it.call.told = told;
                n
            }
            "log" => {
                let line = text(it, a, b.min(super::LOG_LINE as i64))?;
                it.log(self.ticks, &line);
                Some(0)
            }
            "now" => i64::try_from(self.ticks).ok(),
            "shape" => Some(self.reg.by_name(&name(it, a, b)?)?.0.into()),
            "shape_name" => {
                let shape = self.reg.get(ShapeId(u16::try_from(a).ok()?))?;
                give(it, shape.name.as_bytes(), b, c, costs)
            }
            "height" => {
                let shape = self.reg.get(ShapeId(u16::try_from(a).ok()?))?;
                Some(shape.placed_bounds(Orientation::IDENTITY).max.y.into())
            }
            "colour" => Some(colour::by_name(&name(it, a, b)?)?.0.into()),
            "colour_name" => {
                let it_is = colour::get(Colour(u16::try_from(a).ok()?))?;
                give(it, it_is.name.as_bytes(), b, c, costs)
            }
            "bricks_in" => {
                let corners = machine(it)?.read(a, 48)?;
                let mut from = brickstead_mod::wire::Reader::new(corners);
                let min = I64Vec3::from_array(Field::take(&mut from)?);
                let max = I64Vec3::from_array(Field::take(&mut from)?);
                let found = self.bricks_in(WorldBox { min, max }, costs)?;
                give(it, &found, b, c, costs)
            }
            "people" => {
                if !self.has(it, Right::Players) {
                    return None;
                }
                let mut all = Vec::new();
                for i in 0..self.clients.len() {
                    let (Some(p), Some(pos)) = (self.clients[i].player, self.clients[i].pos) else {
                        continue;
                    };
                    if self.clients[i].gone {
                        continue;
                    }
                    *costs += FOUND;
                    let person = Person {
                        id: it.id_of(&self.mods.allowed.secret, p),
                        pos: pos.to_array(),
                        yaw: self.clients[i].yaw,
                        alive: self.alive(i),
                        survives: self.survives(i),
                        spectates: self.spectates(i),
                    };
                    person.put(&mut all);
                }
                give(it, &all, a, b, costs)
            }
            "name_of" => {
                if !self.has(it, Right::Players) {
                    return None;
                }
                let i = self.player_of(it, a as u64)?;
                let name = self.clients[i].name.clone();
                give(it, name.as_bytes(), b, c, costs)
            }
            "carries" => {
                if !self.has(it, Right::Items) {
                    return None;
                }
                let i = self.player_of(it, a as u64)?;
                let what = name(it, b, c)?;
                let life = self.lives.all.get(&self.clients[i].player?)?;
                let n = match colour::by_name(&what) {
                    Some(c) => life.bag.has(c),
                    None => life.bag.count(&what),
                };
                Some(n.into())
            }
            "load" => {
                let key = name(it, a, b)?;
                let value = it.kept.all.get(&key)?.clone();
                give(it, &value, c, d, costs)
            }
            _ => None,
        }
    }

    /// Whether `it` may do that. If it tries and may not its maker should know.
    pub(super) fn has(&self, it: &mut Mod, right: Right) -> bool {
        let has = it.may(right);
        if !has {
            let line = format!("it needs the right {:?} for that", right.of().1);
            it.log(self.ticks, &line);
        }
        has
    }

    /// Which client is the one `it` knows as `id`.
    pub(super) fn player_of(&self, it: &mut Mod, id: u64) -> Option<usize> {
        let secret = &self.mods.allowed.secret;
        (self.clients.iter())
            .position(|c| !c.gone && c.player.is_some_and(|p| it.id_of(secret, p) == id))
    }

    /// Whether all land that bricks in `b` could be of is loaded. (`b` has to be
    /// within the world.)
    pub(super) fn has_land(&self, b: WorldBox) -> bool {
        sections_round(b).all(|pos| self.loaded.contains(&pos))
    }

    fn bricks_in(&self, b: WorldBox, costs: &mut i64) -> Option<Vec<u8>> {
        if !exists(b.min) || !exists(b.max) {
            return None;
        }
        let size = b.max - b.min;
        let large = || size.x * size.y * size.z > LARGE;
        if size.min_element() <= 0 || size.max_element() > WIDE || large() {
            return None;
        }
        *costs += SECTION * sections_round(b).count() as i64;
        if !self.has_land(b) {
            return None;
        }
        let mut out = Vec::new();
        self.world.query(&self.reg, b, |_, brick| {
            *costs += FOUND;
            block(&brick).put(&mut out);
        });
        Some(out)
    }
}

fn machine(it: &mut Mod) -> Option<&mut super::engine::Machine> {
    match &mut it.is {
        Is::Runs(machine) => Some(machine),
        _ => None,
    }
}

/// The text that's there in its memory.
fn text(it: &mut Mod, at: i64, n: i64) -> Option<String> {
    let bytes = machine(it)?.read(at, n)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn name(it: &mut Mod, at: i64, n: i64) -> Option<String> {
    (n <= NAME).then(|| text(it, at, n))?
}

/// Write `bytes` to where there's `room`, if that's enough. How many there are.
fn give(it: &mut Mod, bytes: &[u8], at: i64, room: i64, costs: &mut i64) -> Option<i64> {
    let n = bytes.len() as i64;
    *costs += n / BYTES;
    if n <= room && !machine(it)?.write(at, bytes) {
        return None;
    }
    Some(n)
}
