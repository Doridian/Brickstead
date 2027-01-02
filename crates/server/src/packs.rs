//! What the packs in the world's folder add (docs/packs.md): read from there
//! (`packs/read.rs`), told to players as they join, and sent to those who ask
//! for the files. They can change while the world runs, all but what things
//! there are and what those are made with: that's in registries that many
//! threads have.

#[cfg(not(target_arch = "wasm32"))]
mod model;
#[cfg(not(target_arch = "wasm32"))]
mod read;
#[cfg(not(target_arch = "wasm32"))]
mod watch;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use brickstead_common::hub::one_line;
use brickstead_common::pack::{Hash, Held, PIECE, Sounds};
use brickstead_common::protocol::ServerMsg;

use crate::Server;

/// The packs of a world, read.
#[derive(Clone, Default)]
pub struct Packs {
    pub things: Vec<Held>,
    pub files: HashMap<Hash, Arc<[u8]>>,
    /// Their code, and the sounds it may make, each `pack:sound`.
    pub mods: Vec<crate::mods::Code>,
    pub sounds: Vec<(String, Sounds)>,
    /// A line for each pack.
    about: Vec<String>,
    /// What's wrong with those left out.
    pub wrong: Vec<String>,
}

impl Packs {
    /// Which of the sounds mods make is this one of `pack`'s.
    pub(crate) fn sound(&self, pack: &str, name: &str) -> Option<u8> {
        let of = |s: &(String, Sounds)| s.0.split_once(':') == Some((pack, name));
        u8::try_from(self.sounds.iter().position(of)?).ok()
    }

    /// What's to be told of the sounds, if there are any.
    pub(crate) fn told_sounds(&self) -> Option<ServerMsg> {
        let all = self.sounds.iter().map(|s| s.1.clone()).collect();
        (!self.sounds.is_empty()).then_some(ServerMsg::PackSounds(all))
    }
}

/// A world's packs, and where new ones come from.
#[derive(Default)]
pub(crate) struct Desk {
    pub now: Packs,
    news: Option<Receiver<Packs>>,
    /// Asks for them to be read again.
    #[cfg(not(target_arch = "wasm32"))]
    again: Option<std::sync::mpsc::Sender<()>>,
}

impl Desk {
    pub fn new(now: Packs) -> Self {
        for line in &now.about {
            log::info!("pack {line}");
        }
        for line in &now.wrong {
            log::error!("pack left out: {line}");
        }
        Self {
            now,
            ..Default::default()
        }
    }
}

/// Most characters of what `/packs` says.
const TOLD: usize = 4000;

/// A file somebody's getting, and how much of it they've been sent.
pub(crate) type Getting = (Hash, usize);

/// Ticks from one piece to the next: 245 kB a second.
const BETWEEN: u64 = 2;

impl Server {
    /// Look for changes to the packs in `dir`, now and then (`watches`) or only
    /// when an op says so.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn watch_packs(&mut self, dir: std::path::PathBuf, watches: bool) {
        let (news, again) = watch::start(dir, watches);
        (self.packs.news, self.packs.again) = (Some(news), Some(again));
    }

    /// `/packs`; what to say about it.
    pub(crate) fn tell_packs(&mut self, args: &[&str]) -> String {
        match args {
            [] => {
                let p = &self.packs.now;
                let wrong = p.wrong.iter().map(|w| format!("left out: {w}"));
                let all: Vec<String> = p.about.iter().cloned().chain(wrong).collect();
                match all.is_empty() {
                    true => "no packs: they go in the folder packs in the world's".into(),
                    false => one_line(&all.join("; "), TOLD),
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ["reload"]
                if self
                    .packs
                    .again
                    .as_ref()
                    .is_some_and(|a| a.send(()).is_ok()) =>
            {
                "reading the packs again".into()
            }
            ["reload"] => "this world has no folder to read packs from".into(),
            _ => crate::help::usage("packs"),
        }
    }

    /// Tell those who run the server.
    pub(crate) fn tell_ops(&mut self, line: &str) {
        let line = one_line(line, TOLD);
        log::info!("{line}");
        for i in 0..self.clients.len() {
            if self.clients[i].player.is_some() && !self.clients[i].gone && self.may_run(i) {
                self.clients[i].send(ServerMsg::Chat(line.clone()));
            }
        }
    }

    /// Take the packs as they are now, if they've changed.
    fn renew_packs(&mut self) {
        let Some(new) = self.packs.news.as_ref().and_then(|n| n.try_recv().ok()) else {
            return;
        };
        if !new.wrong.is_empty() {
            let wrong = new.wrong.join("; ");
            return self.tell_ops(&format!("the packs stay as they were: {wrong}"));
        }
        let same = |a: &Held, b: &Held| a.name == b.name && a.recipe == b.recipe;
        let (was, is) = (&self.packs.now.things, &new.things);
        if was.len() != is.len() || !was.iter().zip(is).all(|(a, b)| same(a, b)) {
            return self.tell_ops(
                "the packs have other things in them, or other recipes: that takes a restart",
            );
        }
        self.packs.now = new;
        let sounds = self.packs.now.told_sounds();
        for c in self.clients.iter_mut().filter(|c| c.player.is_some()) {
            c.send(ServerMsg::Packs(self.packs.now.things.clone()));
            c.out.extend(sounds.clone());
        }
        self.renew_mods();
        self.tell_ops("the packs are as they are in their folder now");
    }

    /// Send those who want files the next piece of theirs, once they have the
    /// last one and the land they've been sent.
    pub(crate) fn send_packs(&mut self) {
        self.renew_packs();
        if !self.ticks.is_multiple_of(BETWEEN) {
            return;
        }
        for c in &mut self.clients {
            let Some((of, at)) = c.getting.filter(|_| !c.has_any_to_take()) else {
                continue;
            };
            let Some(file) = self.packs.now.files.get(&of) else {
                c.getting = None;
                continue;
            };
            let end = (at + PIECE).min(file.len());
            c.getting = (end < file.len()).then_some((of, end));
            c.send(ServerMsg::Piece {
                of,
                at: at as u32,
                all: file.len() as u32,
                bytes: file[at..end].to_vec(),
            });
        }
    }

    /// Client `i` wants the file that's `of`. (One that isn't there any more is
    /// of packs that have changed: they'll hear.)
    pub(crate) fn wants(&mut self, i: usize, of: Hash) {
        let there = self.packs.now.files.contains_key(&of);
        self.clients[i].getting = there.then_some((of, 0));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod hostile;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
