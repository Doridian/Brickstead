//! Code in the world's packs (docs/mods.md): which of it an op lets run, and
//! what it keeps with the world. A mod is a stranger's. It runs by itself in
//! an engine (`mods/engine.rs`) that lets it at nothing but what it's given,
//! in a share of the tick (`mods/run.rs`). It hears what happens, asks
//! (`mods/asks.rs`), and says what it wants done (`mods/wishes.rs`), which is
//! then done or not as if a player had asked.

mod asks;
#[cfg(not(target_arch = "wasm32"))]
mod engine;
#[cfg(target_arch = "wasm32")]
#[path = "mods/no_engine.rs"]
mod engine;
mod run;
mod wishes;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use brickstead_common::auth;
use brickstead_common::pack::{Hash, hash, is_name};
use brickstead_common::protocol::{PlayerId, ServerMsg};
use brickstead_common::world::Brick;
use brickstead_mod::wire::{Block, Event, Wish};

use crate::saving::{Saves, read_saved_as};
use crate::{Server, TICK_HZ};
use engine::{Machine, Pool};

/// The largest module that's read.
pub(crate) const MODULE: usize = 2 << 20;
/// What it may keep with the world: in all, in one piece, and how many.
const KEPT: usize = 1 << 20;
const PIECE: usize = 64 << 10;
const PIECES: usize = 4096;
/// Events wait for a mod that's behind, as many as that.
const WAITING: usize = 1024;
/// But of who comes and goes, and commands, so many: one player who builds fast
/// mustn't keep a mod from hearing of those.
const WAITING_AT_MOST: usize = 2 * WAITING;
/// It pauses once it's gone wrong so often in `LATELY` ticks, counted three
/// times if it wasn't over something a player did: who did won't be heard by it
/// for as long. (Off for good, anybody who finds what it goes wrong on a little
/// later would have turned it off for all.)
const STRIKES: u32 = 9;
const LATELY: u64 = 600 * TICK_HZ as u64;
/// The first pause, in ticks. Each is twice the last one.
const PAUSE: u64 = 10 * TICK_HZ as u64;
const PAUSE_AT_MOST: u64 = 600 * TICK_HZ as u64;
/// How many lines it may write to the log in a minute, and how long.
const LOGGED: u32 = 20;
const LOG_LINE: usize = 300;

/// What a mod may only do if it says so, and an op lets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Right {
    Players,
    Build,
    Items,
    Move,
    Chat,
    Show,
}

/// Each, how it's written and what it's told as.
const RIGHTS: [(Right, &str, &str); 6] = [
    (
        Right::Players,
        "players",
        "see who plays, where they are and what they build or use",
    ),
    (Right::Build, "build", "place bricks, and take any away"),
    (
        Right::Items,
        "items",
        "see what's in players' bags, put things in and take them out",
    ),
    (Right::Move, "move", "move players"),
    (Right::Chat, "chat", "write in the chat"),
    (
        Right::Show,
        "show",
        "make sounds, and bolts that do no harm",
    ),
];

impl Right {
    pub fn by_name(name: &str) -> Option<Self> {
        Some(RIGHTS.iter().find(|r| r.1 == name)?.0)
    }

    fn of(self) -> &'static (Self, &'static str, &'static str) {
        let all = RIGHTS.iter();
        all.into_iter().find(|r| r.0 == self).unwrap_or(&RIGHTS[0])
    }
}

/// A mod as its pack has it.
#[derive(Clone, Debug)]
pub struct Code {
    pub pack: String,
    pub version: String,
    pub wasm: Arc<[u8]>,
    pub of: Hash,
    pub rights: Vec<Right>,
}

/// What a mod keeps with the world, and which version of it did.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
struct Kept {
    version: String,
    all: BTreeMap<String, Vec<u8>>,
}

impl Kept {
    fn size(&self) -> usize {
        self.all.iter().map(|(k, v)| k.len() + v.len()).sum()
    }
}

/// What an op has allowed: these rights, and to which module. To whatever
/// module is in the pack if they said `always`.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
struct Leave {
    rights: Vec<String>,
    of: Option<Hash>,
}

/// What's kept of all mods: those that may run, by the names of their packs.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
struct Allowed {
    /// What players' ids in mods are made with, so that two worlds' mods can't
    /// find out that they have the same players.
    secret: [u8; 16],
    all: BTreeMap<String, Leave>,
}

const ALLOWED_FILE: &str = "mods.bin";
const ALLOWED_MAGIC: &[u8] = b"SBM1";
const KEPT_MAGIC: &[u8] = b"SBK1";

fn kept_file(pack: &str) -> String {
    format!("mod.{pack}.bin")
}

/// Whether `name` is a file in which something of mods is kept.
pub(crate) fn is_file(name: &str) -> bool {
    let pack = name
        .strip_prefix("mod.")
        .and_then(|n| n.strip_suffix(".bin"));
    name == ALLOWED_FILE || pack.is_some_and(is_name)
}

enum Is {
    /// No op has let it run.
    Asking,
    /// It's being read, for the how manieth time of all.
    Loading(u64),
    Runs(Box<Machine>),
    /// It's gone wrong too often, last over this, and begins again after a
    /// while (`Mod::paused`).
    Waits(String),
    Off(String),
}

/// A call a mod's in: what it was told, who by, and how much fuel it's had.
#[derive(Default)]
struct Call {
    told: Vec<u8>,
    by: Vec<PlayerId>,
    used: i64,
}

/// How often it changed something of late, for the log.
#[derive(Debug, Default, PartialEq)]
struct Deeds {
    placed: u32,
    taken: u32,
    given: u32,
    collected: u32,
    moved: u32,
}

/// A mod in this world.
struct Mod {
    code: Code,
    is: Is,
    kept: Kept,
    /// How much that is.
    size: usize,
    unsaved: bool,
    /// What it hasn't been told yet, and who did it.
    waiting: VecDeque<(Option<PlayerId>, Event)>,
    call: Call,
    wishes: VecDeque<Wish>,
    fuel: i64,
    /// It wants to hear of each tick.
    ticks: bool,
    wakes: Vec<(u64, u32)>,
    /// When it went wrong, and how much that counts.
    strikes: Vec<(u64, u32)>,
    /// Till when it pauses, or last did, and how many times in a row it has.
    paused: (u64, u32),
    /// Till then it's told one thing at a time, to find what it goes wrong on.
    careful: u64,
    /// Whom it doesn't hear till when, and whom it owes an answer.
    muted: HashMap<PlayerId, u64>,
    asked: HashMap<PlayerId, u64>,
    /// The ids it knows players by.
    ids: HashMap<PlayerId, u64>,
    /// What's left of the lines it may write, in the log and the chat, and of
    /// what it may show; and bricks this tick.
    logged: (u64, u32),
    talk: u32,
    shows: u32,
    bricks: usize,
    did: Deeds,
}

impl Mod {
    fn new(code: Code) -> Self {
        Self {
            code,
            is: Is::Asking,
            kept: Kept::default(),
            size: 0,
            unsaved: false,
            waiting: VecDeque::new(),
            call: Call::default(),
            wishes: VecDeque::new(),
            fuel: 0,
            ticks: false,
            wakes: Vec::new(),
            strikes: Vec::new(),
            paused: (0, 0),
            careful: 0,
            muted: HashMap::new(),
            asked: HashMap::new(),
            ids: HashMap::new(),
            logged: (0, 0),
            talk: 60,
            shows: 0,
            bricks: 0,
            did: Deeds::default(),
        }
    }

    fn may(&self, right: Right) -> bool {
        self.code.rights.contains(&right)
    }

    /// Write a line of its own, or about it, to the log, unless there have been
    /// too many.
    fn log(&mut self, now: u64, line: &str) {
        let minute = now / (60 * TICK_HZ as u64);
        if self.logged.0 != minute {
            self.logged = (minute, 0);
        }
        self.logged.1 += 1;
        let pack = &self.code.pack;
        if self.logged.1 <= LOGGED {
            let line = brickstead_common::hub::one_line(line, LOG_LINE);
            log::info!("mod {pack}: {line}");
        } else if self.logged.1 == LOGGED + 1 {
            log::info!("mod {pack} writes too much: the rest of this minute is left out");
        }
    }

    /// Nothing's left of what it was about.
    fn forget(&mut self) {
        self.waiting.clear();
        self.call = Call::default();
        self.wishes.clear();
        self.wakes.clear();
        self.asked.clear();
        self.ticks = false;
    }

    /// The id it knows `player` by.
    fn id_of(&mut self, secret: &[u8; 16], player: PlayerId) -> u64 {
        let pack = &self.code.pack;
        *self.ids.entry(player).or_insert_with(|| {
            let all = [&secret[..], &player[..], pack.as_bytes()].concat();
            let hash = hash(&all);
            u64::from_le_bytes(std::array::from_fn(|k| hash[k]))
        })
    }

    /// In words, for ops.
    fn told(&self) -> String {
        let is = match &self.is {
            Is::Asking => format!("doesn't run till an op says /mods allow {}", self.code.pack),
            Is::Loading(_) => "is being read".into(),
            Is::Runs(_) => "runs".into(),
            Is::Waits(why) => format!("keeps going wrong, and begins again soon: {why}"),
            Is::Off(why) => format!("is off: {why}"),
        };
        format!("{} {} {is}", self.code.pack, self.code.version)
    }

    fn rights(&self) -> String {
        let all: Vec<_> = self.code.rights.iter().map(|r| r.of().2).collect();
        match all.is_empty() {
            true => "nothing but look at bricks, keep notes and answer its command".into(),
            false => all.join("; "),
        }
    }
}

/// A module that's been read, or what's wrong with it.
type Read = (u64, Result<Machine, String>);

/// All mods of the world.
pub(crate) struct Mods {
    all: Vec<Mod>,
    /// What those keep whose packs are gone, and whether that's unsaved: they
    /// may be back.
    gone: BTreeMap<String, (Kept, bool)>,
    allowed: Allowed,
    unsaved: bool,
    /// What players did since mods were last told.
    heard: Vec<(PlayerId, Event)>,
    /// The memory they have between them.
    pool: Pool,
    read: (Sender<Read>, Receiver<Read>),
    reads: u64,
}

impl Mods {
    pub fn load(saves: &mut Option<Box<dyn Saves>>) -> Self {
        let allowed = read_saved_as(saves, ALLOWED_FILE, ALLOWED_MAGIC);
        Self {
            all: Vec::new(),
            gone: BTreeMap::new(),
            unsaved: false,
            allowed: allowed.unwrap_or_else(|| Allowed {
                secret: auth::random(),
                all: BTreeMap::new(),
            }),
            heard: Vec::new(),
            pool: Pool::default(),
            read: channel(),
            reads: 0,
        }
    }

    /// Whether an op has let `code` do all it wants to. (A name's anybody's:
    /// another module by it has to ask for itself.)
    fn allows(&self, code: &Code) -> bool {
        self.allowed.all.get(&code.pack).is_some_and(|leave| {
            let may = |r: &Right| leave.rights.iter().any(|a| a == r.of().1);
            leave.of.is_none_or(|of| of == code.of) && code.rights.iter().all(may)
        })
    }

    /// Have `it` read, on a thread of its own, if it may run.
    fn begin(&mut self, it: &mut Mod) {
        self.reads += 1;
        let n = self.reads;
        let is = if self.allows(&it.code) {
            let (wasm, send) = (it.code.wasm.clone(), self.read.0.clone());
            let pool = self.pool.clone();
            let read = move || {
                let _ = send.send((n, Machine::new(&wasm, asks::QUESTIONS, &pool)));
            };
            match std::thread::Builder::new().name("mod".into()).spawn(read) {
                Ok(_) => Is::Loading(n),
                Err(e) => Is::Off(format!("there's no thread to read it on: {e}")),
            }
        } else {
            Is::Asking
        };
        Self::turn(it, is);
        it.forget();
    }

    /// `it` is this from here on. (Giving back what a machine has
    /// takes too long for a tick, so that's done elsewhere.)
    fn turn(it: &mut Mod, is: Is) {
        if let Is::Runs(machine) = std::mem::replace(&mut it.is, is) {
            let drop_it = move || drop(machine);
            // (If there's no thread for it, it's dropped here.)
            let _ = std::thread::Builder::new()
                .name("mod".into())
                .spawn(drop_it);
        }
    }

    /// Whether any runs, or is about to.
    fn any(&self) -> bool {
        let runs = |m: &Mod| matches!(m.is, Is::Runs(_) | Is::Loading(_));
        self.all.iter().any(runs)
    }

    /// Whether `/name` is for a mod.
    pub fn has_command(&self, name: &str) -> bool {
        let is = |m: &Mod| matches!(m.is, Is::Runs(_) | Is::Loading(_) | Is::Waits(_));
        let runs = |m: &Mod| m.code.pack == name && is(m);
        self.all.iter().any(runs)
    }

    /// What the mod of `pack` keeps.
    #[cfg(test)]
    pub fn kept_by(&self, pack: &str) -> &BTreeMap<String, Vec<u8>> {
        let it = self.all.iter().find(|m| m.code.pack == pack);
        &it.expect("such a mod").kept.all
    }

    /// Tell mods of what `player` did, once it's their turn.
    fn hear(&mut self, player: Option<PlayerId>, event: Event) {
        let room = room_for(&event);
        if let Some(player) = player.filter(|_| self.any() && self.heard.len() < room) {
            self.heard.push((player, event));
        }
    }
}

/// How many may wait already for `event` to do so too.
fn room_for(event: &Event) -> usize {
    match event {
        Event::Joined { .. } | Event::Left { .. } | Event::Command { .. } => WAITING_AT_MOST,
        _ => WAITING,
    }
}

fn block(b: &Brick) -> Block {
    Block {
        shape: b.kind.shape.0,
        colour: b.kind.colour.0,
        orient: b.orient.index(),
        state: b.state,
        pos: b.pos.to_array(),
    }
}

/// What a player did with a brick.
#[derive(Clone, Copy)]
pub(crate) enum Did {
    Placed,
    Broke,
    Used,
}

impl Server {
    /// Mods hear that client `i` did that with `b`. (Who it was is filled in
    /// for each, as all know them by another id.)
    pub(crate) fn mods_hear(&mut self, i: usize, did: Did, b: &Brick) {
        let (player, block) = (0, block(b));
        let event = match did {
            Did::Placed => Event::Placed { player, block },
            Did::Broke => Event::Broken { player, block },
            Did::Used => Event::Used { player, block },
        };
        self.mods.hear(self.clients[i].player, event);
    }

    pub(crate) fn mods_hear_joined(&mut self, i: usize) {
        let name = self.clients[i].name.clone();
        let event = Event::Joined { player: 0, name };
        self.mods.hear(self.clients[i].player, event);
    }

    pub(crate) fn mods_hear_left(&mut self, player: Option<PlayerId>) {
        self.mods.hear(player, Event::Left { player: 0 });
    }

    /// Client `i` wrote `/pack words`, and there's such a mod.
    pub(crate) fn command_mod(&mut self, i: usize, pack: &str, words: String) {
        let Some(player) = self.clients[i].player else {
            return;
        };
        let (now, op) = (self.ticks, self.may_run(i));
        let Some(it) = self.mods.all.iter_mut().find(|m| m.code.pack == pack) else {
            return;
        };
        if it.muted.get(&player).is_some_and(|t| now < *t) {
            let line = format!("{pack} went wrong over what you did, and won't hear you for now");
            return self.clients[i].send(ServerMsg::Chat(line));
        }
        if matches!(it.is, Is::Waits(_)) {
            let secs = it.paused.0.saturating_sub(now) / TICK_HZ as u64 + 1;
            let line = format!("{pack} went wrong, and begins again in {secs} s");
            return self.clients[i].send(ServerMsg::Chat(line));
        }
        let event = Event::Command {
            player: 0,
            op,
            words,
        };
        if it.waiting.len() >= room_for(&event) {
            let line = format!("{pack} is behind with what it has to do: try again in a while");
            return self.clients[i].send(ServerMsg::Chat(line));
        }
        it.asked.insert(player, now + 30 * TICK_HZ as u64);
        it.waiting.push_back((Some(player), event));
    }

    /// The packs are read: run what code they have. What's the same as before
    /// goes on.
    pub(crate) fn renew_mods(&mut self) {
        let new = self.packs.now.mods.clone();
        for k in (0..self.mods.all.len()).rev() {
            let was = &self.mods.all[k].code;
            let same = |c: &&Code| {
                c.pack == was.pack
                    && (c.of, &c.rights, &c.version) == (was.of, &was.rights, &was.version)
            };
            if new.iter().any(|c| same(&c)) {
                continue;
            }
            self.finish_mod(k, run::GOODBYE);
            let was = self.mods.all.remove(k);
            let kept = (was.kept, was.unsaved);
            self.mods.gone.insert(was.code.pack, kept);
            // (By themselves, its notes would be ahead of the world.)
            self.saving = true;
        }
        // (Should one that can't be read be back, it needn't ask again.)
        if self.packs.now.wrong.is_empty() {
            let there = |name: &String| new.iter().any(|c| c.pack == *name);
            let n = self.mods.allowed.all.len();
            self.mods.allowed.all.retain(|name, _| there(name));
            self.mods.unsaved |= self.mods.allowed.all.len() < n;
        }
        for code in new {
            if self.mods.all.iter().any(|m| m.code.pack == code.pack) {
                continue;
            }
            let mut it = Mod::new(code);
            if let Some(was) = self.mods.gone.remove(&it.code.pack) {
                (it.kept, it.unsaved) = was;
            } else {
                let file = kept_file(&it.code.pack);
                it.kept = read_saved_as(&mut self.saves, &file, KEPT_MAGIC).unwrap_or_default();
            }
            it.size = it.kept.size();
            self.mods.begin(&mut it);
            if matches!(it.is, Is::Asking) {
                let other = match self.mods.allowed.all.contains_key(&it.code.pack) {
                    true => ", as it isn't the one that was allowed",
                    false => "",
                };
                let line = format!("mod {}{other}. It wants to: {}", it.told(), it.rights());
                self.tell_ops(&line);
            }
            self.mods.all.push(it);
        }
    }

    /// Have mod `k` run with nothing held against it.
    fn begin_again(&mut self, k: usize) {
        let mut it = self.mods.all.remove(k);
        it.strikes.clear();
        it.paused = (0, 0);
        it.muted.clear();
        self.mods.begin(&mut it);
        self.mods.all.insert(k, it);
    }

    /// `/mods`; what to say about it.
    pub(crate) fn tell_mods(&mut self, by: &str, args: &[&str]) -> String {
        let (what, name) = match args {
            [] if self.mods.all.is_empty() => return "no mods: none of the packs has code".into(),
            [] => {
                let all: Vec<_> = self.mods.all.iter().map(Mod::told).collect();
                return all.join("; ");
            }
            [name] => ("", *name),
            [what @ ("allow" | "stop" | "restart"), name] => (*what, *name),
            ["allow", name, "always"] => ("always", *name),
            _ => return crate::help::usage("mods"),
        };
        let Some(k) = self.mods.all.iter().position(|m| m.code.pack == name) else {
            return format!("there's no mod {name}; /mods lists them");
        };
        match what {
            "allow" | "always" => {
                let it = &self.mods.all[k];
                let rights = it.code.rights.iter().map(|r| r.of().1.to_string());
                let rights = rights.collect();
                let of = (what == "allow").then_some(it.code.of);
                let runs = matches!(it.is, Is::Runs(_) | Is::Loading(_));
                let leave = Leave { rights, of };
                self.mods.allowed.all.insert(name.into(), leave);
                self.mods.unsaved = true;
                if !runs {
                    self.begin_again(k);
                }
                let later = match what {
                    "always" => ". So may whatever its pack has later, without asking",
                    _ => "",
                };
                log::info!("{by} let mod {name} run{later}");
                format!("{name} may: {}{later}", self.mods.all[k].rights())
            }
            "stop" => {
                self.finish_mod(k, run::GOODBYE);
                self.mods.allowed.all.remove(name);
                self.mods.unsaved = true;
                Mods::turn(&mut self.mods.all[k], Is::Asking);
                log::info!("{by} stopped mod {name}");
                format!("{name} doesn't run any more")
            }
            "restart" => {
                self.finish_mod(k, run::GOODBYE);
                self.begin_again(k);
                log::info!("{by} restarted mod {name}");
                format!("mod {}", self.mods.all[k].told())
            }
            _ => {
                let it = &self.mods.all[k];
                format!(
                    "{}. It wants to: {}. It keeps {} kB",
                    it.told(),
                    it.rights(),
                    it.size.div_ceil(1024)
                )
            }
        }
    }

    /// Save what mods keep. Only ever with the rest of the world: it says what
    /// they've done there, and one without the other would be wrong.
    pub(crate) fn save_mods(&mut self) {
        let Some(saves) = self.saves.as_mut() else {
            return;
        };
        let mut save = |file: &str, magic: &[u8], data: Vec<u8>| {
            let saved = saves.save_named(file, &[magic, &data].concat());
            saved.map_err(|e| log::error!("saving {file}: {e}")).is_ok()
        };
        let mods = &mut self.mods;
        if mods.unsaved {
            let data = bitcode::encode(&mods.allowed);
            mods.unsaved = !save(ALLOWED_FILE, ALLOWED_MAGIC, data);
        }
        let all = mods.all.iter_mut();
        let all = all.map(|m| (&m.code.pack, &m.kept, &mut m.unsaved));
        let gone = (mods.gone.iter_mut()).map(|(pack, (kept, unsaved))| (pack, &*kept, unsaved));
        for (pack, kept, unsaved) in all.chain(gone).filter(|m| *m.2) {
            *unsaved = !save(&kept_file(pack), KEPT_MAGIC, bitcode::encode(kept));
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
