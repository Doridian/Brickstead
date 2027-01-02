//! What mods wish for, done as if a player had asked for it: the same checks,
//! and the same told to everybody. All of it comes from a stranger.

use brickstead_common::colour;
use brickstead_common::hub::one_line;
use brickstead_common::lattice::{WorldBox, exists};
use brickstead_common::protocol::{EditOp, ServerMsg, WireBrick};
use brickstead_common::section::BrickFlags;
use brickstead_common::survival::bag::ROOM;
use brickstead_common::world::Brick;
use brickstead_mod::wire::{Block, Event, Thing, Wish};
use glam::DVec3;
use web_time::{Duration, Instant};

use super::{KEPT, Mod, PIECE, PIECES, Right};
use crate::Server;

/// How long a mod's wishes are seen to at a time.
const TURN: Duration = Duration::from_micros(500);
/// What a line to everybody takes of what it may say, and one to one player:
/// two and ten a second.
const TO_ALL: u32 = 15;
const TO_ONE: u32 = 3;
/// Longest line of its, in characters.
const LINE: usize = 500;
/// Most timers, and furthest off.
const WAKES: usize = 256;
const KEY: usize = 64;
/// Most things in one trade.
const THINGS: usize = 32;
/// Most answers that wait, with all else that does: as many as there can be
/// wishes in a call.
const ANSWERS: usize = 4096;
/// How far off what it shows is seen (units).
const SEEN: f64 = 6000.0;

impl Server {
    /// Do some of what `it` wishes for. Whether more could be done this tick.
    pub(super) fn grant(&mut self, it: &mut Mod) -> bool {
        let began = Instant::now();
        while let Some(wish) = it.wishes.front() {
            let bricks = matches!(wish, Wish::Place { .. } | Wish::Take { .. });
            if bricks && it.bricks == 0 {
                return false;
            }
            it.bricks -= bricks as usize;
            if let Some(wish) = it.wishes.pop_front() {
                self.do_wish(it, wish);
            }
            if began.elapsed() > TURN {
                break;
            }
        }
        true
    }

    fn do_wish(&mut self, it: &mut Mod, wish: Wish) {
        match wish {
            Wish::Ticks { on } => it.ticks = on,
            Wish::Wake { id, after } => {
                it.wakes.retain(|w| w.1 != id);
                if it.wakes.len() < WAKES {
                    it.wakes.push((self.ticks + after.max(1) as u64, id));
                }
            }
            Wish::Place { tag, block } => {
                let done = self.mod_places(it, block);
                self.say_refused(it, tag, done);
            }
            Wish::Take { tag, block } => {
                let done = self.mod_takes(it, block);
                self.say_refused(it, tag, done);
            }
            Wish::Give {
                tag,
                player,
                what,
                count,
            } => {
                let done = self.mod_trades(it, player, &[], &[Thing { what, count }]);
                self.say_refused(it, tag, done);
            }
            Wish::Collect {
                tag,
                player,
                what,
                count,
            } => {
                let done = self.mod_trades(it, player, &[Thing { what, count }], &[]);
                self.say_refused(it, tag, done);
            }
            Wish::Trade {
                tag,
                player,
                take,
                give,
                key,
                value,
            } => {
                // (Nothing but this could take its room meanwhile.)
                let fits = key.is_empty() || fits(it, &key, &value);
                let done = match fits {
                    true => self.mod_trades(it, player, &take, &give),
                    false => Err("there's no room to save that"),
                };
                if done.is_ok() {
                    if !key.is_empty() {
                        self.keep(it, key, value);
                    }
                    say(it, Event::Traded { tag });
                }
                self.say_refused(it, tag, done);
            }
            Wish::Move { player, to } => self.mod_moves(it, player, DVec3::from_array(to)),
            Wish::Say { line } => {
                if self.has(it, Right::Chat) && talks(it, self.ticks, TO_ALL) {
                    // (With what else it logs: at two lines a second it could
                    // fill a disk.)
                    it.log(self.ticks, &format!("says: {line}"));
                    self.chat(signed(it, &line));
                }
            }
            Wish::Tell { player, line } => {
                let Some(i) = self.player_of(it, player) else {
                    return;
                };
                let asked = (self.clients[i].player).is_some_and(|p| it.asked.contains_key(&p));
                if (asked || self.has(it, Right::Chat)) && talks(it, self.ticks, TO_ONE) {
                    let line = signed(it, &line);
                    self.clients[i].send(ServerMsg::Chat(line));
                }
            }
            Wish::Sound { name, at } => {
                let at = DVec3::from_array(at);
                if self.has(it, Right::Show) && shows(it, at) {
                    let which = self.packs.now.sound(&it.code.pack, &name);
                    self.show(at, which.map(|which| ServerMsg::Sound { which, at }));
                }
            }
            Wish::Bolt { thing, from, dir } => {
                let (from, dir) = (DVec3::from_array(from), DVec3::from_array(dir));
                if self.has(it, Right::Show) && shows(it, from) && dir.is_normalized() {
                    let name = format!("{}:{thing}", it.code.pack);
                    let things = &self.packs.now.things;
                    let thing = things.iter().position(|t| t.name == name);
                    let fired = thing.map(|thing| ServerMsg::Fired {
                        // (Nobody has that one.)
                        who: u32::MAX,
                        thing: thing as u8,
                        from,
                        dir,
                    });
                    self.show(from, fired);
                }
            }
            Wish::Save { key, value } => self.keep(it, key, value),
        }
    }

    /// Send `what`, if there's such a thing, to those near `at`.
    fn show(&mut self, at: DVec3, what: Option<ServerMsg>) {
        let Some(what) = what else { return };
        for c in &mut self.clients {
            if c.pos.is_some_and(|p| p.distance(at) < SEEN) {
                c.send(what.clone());
            }
        }
    }

    fn say_refused(&self, it: &mut Mod, tag: u32, done: Result<(), &str>) {
        if let Err(why) = done {
            let why = why.into();
            say(it, Event::Refused { tag, why });
        }
    }

    /// The brick that's meant by `b`, if it may be changed: where the land's
    /// loaded, which is all round players.
    fn meant(&self, it: &mut Mod, b: Block) -> Result<Brick, &'static str> {
        if !self.has(it, Right::Build) {
            return Err("it hasn't the right to build");
        }
        if !exists(b.pos.into()) {
            return Err("there's nothing that far off");
        }
        let wire = WireBrick {
            shape: b.shape,
            colour: b.colour,
            pos: b.pos,
            orient: b.orient,
            state: b.state,
        };
        let brick = wire.brick(&self.reg).ok_or("there's no such brick")?;
        let round = self.reach(&brick);
        if !exists(round.min) || !exists(round.max) || !self.has_land(round) {
            return Err("that land isn't at hand");
        }
        Ok(brick)
    }

    fn mod_places(&mut self, it: &mut Mod, b: Block) -> Result<(), &'static str> {
        let brick = self.meant(it, b)?;
        if self.somebody_at(&brick) {
            return Err("somebody's in the way");
        }
        let op = EditOp::Place(WireBrick::new(&brick));
        let applied = self.apply(op, &mut Vec::new());
        let why = "there's no room, or nothing it holds on to";
        let (section, from_version) = applied.ok_or(why)?;
        log::debug!("mod {} placed {brick:?}", it.code.pack);
        self.broadcast_edit(section, from_version, op, None);
        self.reflag(brick, BrickFlags::GIVEN);
        it.did.placed += 1;
        Ok(())
    }

    fn mod_takes(&mut self, it: &mut Mod, b: Block) -> Result<(), &'static str> {
        let brick = self.meant(it, b)?;
        let op = EditOp::Remove(WireBrick::new(&brick));
        let mut freed = Vec::new();
        let applied = self.apply(op, &mut freed);
        let (section, from_version) = applied.ok_or("it isn't there")?;
        log::debug!("mod {} took {brick:?}", it.code.pack);
        self.broadcast_edit(section, from_version, op, None);
        self.detach_unsupported(freed, None);
        it.did.taken += 1;
        Ok(())
    }

    /// Whether `b` would be built into somebody on foot.
    fn somebody_at(&self, b: &Brick) -> bool {
        let Some(shape) = self.reg.get(b.kind.shape) else {
            return false;
        };
        let people = self.people_about();
        shape.placed_boxes(b.orient).any(|x| {
            let x = x.to_world(b.pos);
            let (min, max) = (x.min.as_dvec3() + 0.5, x.max.as_dvec3() - 0.5);
            let hit = |&(lo, hi): &(DVec3, DVec3)| lo.cmplt(max).all() && hi.cmpgt(min).all();
            people.iter().any(hit)
        })
    }

    /// Take all of `take` out of a player's bag and put all of `give` in, or
    /// do neither.
    fn mod_trades(
        &mut self,
        it: &mut Mod,
        player: u64,
        take: &[Thing],
        give: &[Thing],
    ) -> Result<(), &'static str> {
        if !self.has(it, Right::Items) {
            return Err("it hasn't the right to what's in bags");
        }
        if take.len() + give.len() > THINGS {
            return Err("that's too many things at once");
        }
        let i = self.player_of(it, player).ok_or("they aren't here")?;
        if !self.survives(i) {
            return Err("they have no bag");
        }
        let life = self.life(i).ok_or("they have no bag")?;
        let mut bag = life.bag.clone();
        for Thing { what, count } in take {
            let taken = match colour::by_name(what) {
                Some(c) => bag.take(c, *count),
                None => bag.take_part(what, *count),
            };
            if taken < *count {
                return Err("they haven't got that");
            }
        }
        for Thing { what, count } in give {
            if *count > ROOM {
                return Err("there's no room for that");
            }
            let mut got = self.as_bag(what, *count).ok_or("there's no such thing")?;
            got.sort();
            bag.take_from(&self.reg, &mut got);
            if !got.is_empty() {
                return Err("there's no room for that");
            }
        }
        if let Some(life) = self.life(i) {
            life.bag = bag;
        }
        self.lives.unsaved = true;
        self.clients[i].at_work.tell_bag();
        let (pack, name) = (&it.code.pack, &self.clients[i].name);
        log::debug!("mod {pack} took {take:?} from {name}, and gave {give:?}");
        it.did.given += u32::from(!give.is_empty());
        it.did.collected += u32::from(!take.is_empty());
        Ok(())
    }

    /// Put a player where `it` wants them, if that's in land that's loaded and
    /// they'd not be stuck there.
    pub(super) fn mod_moves(&mut self, it: &mut Mod, player: u64, to: DVec3) {
        if !self.has(it, Right::Move) {
            return;
        }
        let Some(i) = self.player_of(it, player) else {
            return;
        };
        let at = to.floor().as_i64vec3();
        let there = to.is_finite() && exists(at) && exists(at - 100) && exists(at + 100);
        let round = || WorldBox {
            min: at - 50,
            max: at + 50,
        };
        if !there || !self.alive(i) || self.spectates(i) {
            return;
        }
        if !self.has_land(round()) || self.is_in_rock(to) {
            return it.log(self.ticks, "a player can't be put there");
        }
        let id = self.clients[i].id;
        self.release(id);
        let now = self.ticks;
        let c = &mut self.clients[i];
        c.at_work.is_moved(to, now);
        c.send(ServerMsg::Place(to));
        log::debug!("mod {} moved {} to {to:.0}", it.code.pack, c.name);
        it.did.moved += 1;
        self.moved(i, to);
    }

    /// Keep `value` for `it`, if there's room.
    pub(super) fn keep(&mut self, it: &mut Mod, key: String, value: Vec<u8>) {
        if !fits(it, &key, &value) {
            return it.log(self.ticks, "there's no room to save that: it's lost");
        }
        let all = &mut it.kept.all;
        if value.is_empty() {
            if let Some(v) = all.remove(&key) {
                it.size -= key.len() + v.len();
                it.unsaved = true;
            }
            return;
        }
        let was = all.get(&key).map_or(0, |v| key.len() + v.len());
        it.size = it.size - was + key.len() + value.len();
        it.kept.all.insert(key, value);
        it.kept.version.clone_from(&it.code.version);
        it.unsaved = true;
    }
}

/// Whether `it` may keep `value` as `key`, with what it has.
fn fits(it: &Mod, key: &str, value: &[u8]) -> bool {
    let all = &it.kept.all;
    let was = all.get(key).map_or(0, |v| key.len() + v.len());
    let more = key.len() <= KEY
        && value.len() <= PIECE
        && (was > 0 || all.len() < PIECES)
        && it.size - was + key.len() + value.len() <= KEPT;
    value.is_empty() || more
}

/// `it` is to hear what became of a wish of its own. (More may wait than of
/// what others do: a trade it hears nothing of would leave it in doubt.)
fn say(it: &mut Mod, event: Event) {
    if it.waiting.len() < ANSWERS {
        it.waiting.push_back((None, event));
    }
}

/// A line of `it`'s, which nobody can take for another's or the game's.
fn signed(it: &Mod, line: &str) -> String {
    format!("[mod {}] {}", it.code.pack, one_line(line, LINE))
}

/// Whether `it` may say something that takes so much.
fn talks(it: &mut Mod, now: u64, takes: u32) -> bool {
    let may = it.talk >= takes;
    if !may {
        it.log(now, "it says too much: some of it is left out");
    }
    it.talk -= if may { takes } else { 0 };
    may
}

/// Whether `it` may show something at `at`.
fn shows(it: &mut Mod, at: DVec3) -> bool {
    let may = it.shows > 0 && at.is_finite() && exists(at.as_i64vec3());
    it.shows -= may as u32;
    may
}
