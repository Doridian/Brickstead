//! Mods' share of a tick: so much time for all, and so much fuel for each.
//! They take turns, a portion at a time, and one that isn't done by then goes
//! on in the next tick. What a mod wishes for is done once its call is over;
//! if the call goes wrong none of it is, and the mod begins anew from what it
//! had saved.

use std::collections::HashSet;
use std::time::Duration;

use brickstead_common::protocol::PlayerId;
use brickstead_mod::wire::{Event, Record, Wish, read_all};
use web_time::Instant;

use super::engine::PORTION;
use super::{Is, LATELY, Mod, PAUSE, PAUSE_AT_MOST, STRIKES, WAITING};
use crate::{Server, TICK_HZ};

/// What all of them take of a tick at most, give or take a portion.
const SHARE: Duration = Duration::from_millis(3);
/// What each gets a tick, and can save up. (A million is 0.2 ms of
/// sums, and up to 3 of copying and reading all over: see `PORTION`.)
const FUEL: i64 = 2_000_000;
const SAVED_UP: i64 = 20_000_000;
/// The most for one call: over that it's taken to go round in circles.
const LONGEST: i64 = 200_000_000;
/// How long a mod that's stopped has to say what it wants kept.
pub(super) const GOODBYE: Duration = Duration::from_millis(5);
/// The same as the server stops.
const FAREWELL: Duration = Duration::from_millis(50);
/// Most events told in one call, and wishes and bytes of them that it gives.
const TOLD: usize = 64;
const WISHES: usize = 4096;
const WISHED: i64 = 512 << 10;
/// Bricks a mod places and takes in a tick.
const BRICKS: usize = 200;

/// What a mod asks: which of the functions it was given, and its four numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ask(pub usize, pub [i64; 4]);

/// How far a call got.
#[derive(Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", expect(dead_code))]
pub(super) enum Step {
    /// It's over, and gave this.
    Done(u64),
    /// It waits for the answer (`Machine::answer`).
    Asks(Ask),
    /// The fuel's used up.
    Spent,
    /// It went wrong, which is the end of it.
    Dies(String),
}

/// Put in who it was, as this mod knows them.
fn by(event: &mut Event, id: u64) {
    if let Event::Joined { player, .. }
    | Event::Left { player }
    | Event::Placed { player, .. }
    | Event::Broken { player, .. }
    | Event::Used { player, .. }
    | Event::Command { player, .. } = event
    {
        *player = id;
    }
}

impl Server {
    /// The tick's share of mods.
    pub(crate) fn run_mods(&mut self) {
        if self.mods.all.is_empty() {
            return;
        }
        self.take_read();
        self.tell_all();
        // (The server's all at hand for what they ask and wish.)
        let mut all = std::mem::take(&mut self.mods.all);
        let (began, n) = (Instant::now(), all.len());
        let mut go_on = true;
        while go_on {
            go_on = false;
            for k in 0..n {
                let it = &mut all[(self.ticks as usize + k) % n];
                go_on |= self.turn(it);
                if began.elapsed() >= SHARE {
                    go_on = false;
                    break;
                }
            }
        }
        self.mods.all = all;
    }

    /// Those that have been read begin, and those whose pause is over are read
    /// again.
    pub(super) fn take_read(&mut self) {
        for k in 0..self.mods.all.len() {
            let it = &self.mods.all[k];
            if matches!(it.is, Is::Waits(_)) && self.ticks >= it.paused.0 {
                let mut it = self.mods.all.remove(k);
                self.mods.begin(&mut it);
                self.mods.all.insert(k, it);
            }
        }
        while let Ok((n, read)) = self.mods.read.1.try_recv() {
            let waits = |m: &Mod| matches!(m.is, Is::Loading(k) if k == n);
            let Some(it) = self.mods.all.iter_mut().find(|m| waits(m)) else {
                continue;
            };
            match read {
                Ok(machine) => {
                    it.is = Is::Runs(Box::new(machine));
                    it.fuel = FUEL;
                    let saved_by = it.kept.version.clone();
                    it.waiting.push_front((None, Event::Started { saved_by }));
                    let line = format!("mod {}", it.told());
                    log::info!("{line}");
                }
                Err(why) => {
                    it.is = Is::Off(why);
                    let line = format!("mod {}", it.told());
                    self.tell_ops(&line);
                }
            }
        }
    }

    /// Give each what it gets for a tick, and say what's happened.
    fn tell_all(&mut self) {
        let (now, heard) = (self.ticks, std::mem::take(&mut self.mods.heard));
        for it in &mut self.mods.all {
            if !matches!(it.is, Is::Runs(_) | Is::Loading(_)) {
                continue;
            }
            it.fuel = (it.fuel + FUEL).min(SAVED_UP);
            it.talk = (it.talk + 1).min(60);
            it.shows = (it.shows + 4).min(40);
            it.bricks = BRICKS;
            if now.is_multiple_of(60 * TICK_HZ as u64) && it.did != Default::default() {
                let did = std::mem::take(&mut it.did);
                log::info!("mod {}, in the last minute: {did:?}", it.code.pack);
            }
            it.muted.retain(|_, till| now < *till);
            it.asked.retain(|_, till| now < *till);
            if it.may(super::Right::Players) {
                let all = heard.iter().filter(|h| !it.muted.contains_key(&h.0));
                let room = WAITING.saturating_sub(it.waiting.len());
                let some = all.take(room).map(|(p, e)| (Some(*p), e.clone()));
                it.waiting.extend(some);
            }
            // (Those there's no room for yet wait.)
            let mut room = WAITING.saturating_sub(it.waiting.len());
            let due = it.wakes.extract_if(.., |w| {
                let due = w.0 <= now && room > 0;
                room -= due as usize;
                due
            });
            (it.waiting).extend(due.map(|(_, id)| (None, Event::Timer { id })));
            if it.ticks {
                // (One that's behind hears of the last of them.)
                it.waiting.retain(|w| !matches!(w.1, Event::Tick { .. }));
                it.waiting.push_back((None, Event::Tick { now }));
            }
        }
        if heard.iter().any(|h| matches!(h.1, Event::Left { .. })) {
            let here: HashSet<PlayerId> = self.clients.iter().filter_map(|c| c.player).collect();
            for it in &mut self.mods.all {
                it.ids.retain(|p, _| here.contains(p));
            }
        }
    }

    /// `it` gets on with what it's at, for a portion. Whether it could go on.
    fn turn(&mut self, it: &mut Mod) -> bool {
        if !it.wishes.is_empty() {
            return self.grant(it);
        }
        let now = self.ticks;
        let Is::Runs(machine) = &it.is else {
            return false;
        };
        if machine.is_idle() {
            if it.waiting.is_empty() {
                return false;
            }
            self.call(it, if now < it.careful { 1 } else { TOLD });
        }
        let given = it.fuel.min(PORTION as i64);
        if given <= 0 {
            return false;
        }
        let mut left = given;
        let went = loop {
            let Is::Runs(machine) = &mut it.is else {
                return false;
            };
            let (step, rest) = machine.go_on(left as u64);
            left = rest as i64;
            let Step::Asks(ask) = step else {
                break step;
            };
            let (answer, costs) = self.answer_mod(it, ask);
            left -= costs;
            if let Is::Runs(machine) = &mut it.is {
                machine.answer(answer);
            }
            if left <= 0 {
                break Step::Spent;
            }
        };
        it.fuel -= given - left;
        it.call.used += given - left;
        match went {
            // (With less than a portion it may be that its next step takes
            // more than there is.)
            Step::Spent if it.call.used <= LONGEST => return given == PORTION as i64,
            Step::Spent => self.dies(it, "one call took far too long".into()),
            Step::Dies(why) => self.dies(it, why),
            Step::Asks(_) => {}
            Step::Done(n) => match wished(&it.is, n) {
                Ok(wishes) => {
                    it.call = super::Call::default();
                    it.wishes.extend(wishes);
                }
                Err(why) => self.dies(it, why.into()),
            },
        }
        true
    }

    /// Have `it` hear of the first `most` things that wait for it.
    fn call(&mut self, it: &mut Mod, most: usize) {
        it.call = super::Call::default();
        for _ in 0..most {
            let Some((player, mut event)) = it.waiting.pop_front() else {
                break;
            };
            if let Some(player) = player {
                by(&mut event, it.id_of(&self.mods.allowed.secret, player));
                it.call.by.push(player);
            }
            event.put(&mut it.call.told);
        }
        if let Is::Runs(machine) = &mut it.is {
            machine.begin(it.call.told.len() as u32);
        }
    }

    /// `it` went wrong: it begins anew, without what it wished for. If it's done
    /// so too often that's after a pause, and a longer one each time.
    fn dies(&mut self, it: &mut Mod, why: String) {
        let now = self.ticks;
        // (Only if it was told of nothing else is it clear whose doing it is.)
        let blamed = it.call.by.pop().filter(|_| now < it.careful);
        it.strikes.retain(|s| now < s.0 + LATELY);
        it.strikes.push((now, if blamed.is_some() { 1 } else { 3 }));
        if let Some(player) = blamed {
            it.muted.insert(player, now + LATELY);
        }
        it.careful = now + LATELY;
        it.forget();
        let pack = &it.code.pack;
        let why = brickstead_common::hub::one_line(&why, 200);
        if it.strikes.iter().map(|s| s.1).sum::<u32>() < STRIKES {
            self.tell_ops(&format!("mod {pack} went wrong, and begins anew: {why}"));
            return self.mods.begin(it);
        }
        // (Since the last pause it's gone well for long.)
        if now > it.paused.0 + LATELY {
            it.paused.1 = 0;
        }
        let long = (PAUSE << it.paused.1.min(10)).min(PAUSE_AT_MOST);
        it.paused = (now + long, it.paused.1 + 1);
        self.tell_ops(&format!(
            "mod {pack} keeps going wrong, and begins again in {} s: {why}",
            long / TICK_HZ as u64
        ));
        super::Mods::turn(it, Is::Waits(why));
    }

    /// Tell mod `k` that it stops, and give it so long to say what to keep.
    /// Then there's no more of it.
    pub(super) fn finish_mod(&mut self, k: usize, long: Duration) {
        let mut all = std::mem::take(&mut self.mods.all);
        let it = &mut all[k];
        if matches!(it.is, Is::Runs(_)) {
            let (began, mut told) = (Instant::now(), false);
            it.waiting.clear();
            it.fuel = SAVED_UP;
            while began.elapsed() < long {
                // (What it still wants built has to be done now.)
                it.bricks = BRICKS;
                let idle = matches!(&it.is, Is::Runs(m) if m.is_idle()) && it.wishes.is_empty();
                if idle && !std::mem::replace(&mut told, true) {
                    it.waiting.push_back((None, Event::Stopping {}));
                }
                if !self.turn(it) && it.bricks > 0 {
                    break;
                }
            }
            // (Notes are of what was done before them: if that isn't, they
            // aren't kept either.)
            while let Some(Wish::Save { key, value }) = it.wishes.pop_front() {
                self.keep(it, key, value);
            }
        }
        it.forget();
        super::Mods::turn(it, Is::Off("it was stopped".into()));
        self.mods.all = all;
    }

    /// The server stops.
    pub(crate) fn finish_mods(&mut self) {
        for k in 0..self.mods.all.len() {
            self.finish_mod(k, FAREWELL);
        }
    }
}

/// What it wished for in the call that gave `n`.
fn wished(is: &Is, n: u64) -> Result<Vec<Wish>, &'static str> {
    let Is::Runs(machine) = is else {
        return Ok(Vec::new());
    };
    let (at, n) = ((n >> 32) as i64, (n & 0xffff_ffff) as i64);
    if n > WISHED {
        return Err("it wished for more than fits in 512 kB at once");
    }
    let bytes = machine.read(at, n);
    let bytes = bytes.ok_or("what it wished for isn't in its memory")?;
    read_all(bytes, WISHES).map_err(|_| "what it wished for can't be read, or is too much")
}
