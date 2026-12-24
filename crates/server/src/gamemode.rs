//! Playing by another mode than the world's (`/gamemode`): one who builds or
//! looks after a survival world can be in creative there, or the other way
//! round. Their client's told the world's rules with their own mode, and goes
//! by that; it's kept with who may join (`access.rs`).

use superbrick_common::protocol::ServerMsg;
use superbrick_common::rules::{Mode, Rules};

use crate::Server;
use crate::admin::By;

const USAGE: &str = "usage: /gamemode creative, survival or world (as the world is) [NAME]";

impl Server {
    /// Whether client `i` plays for survival.
    pub(crate) fn survives(&self, i: usize) -> bool {
        self.rules_for(i).survival()
    }

    /// The world's rules as client `i` plays by them.
    pub(crate) fn rules_for(&self, i: usize) -> Rules {
        let own = (self.clients[i].player).and_then(|id| self.access.mode_of(&id));
        Rules {
            mode: own.unwrap_or(self.rules.mode),
            ..self.rules
        }
    }

    /// Make `change` to what modes go by, and tell everyone whose rules are
    /// others by it.
    pub(crate) fn change_modes(&mut self, change: impl FnOnce(&mut Self)) {
        let all = 0..self.clients.len();
        let before: Vec<Rules> = all.clone().map(|i| self.rules_for(i)).collect();
        change(self);
        for (i, before) in all.zip(before) {
            let now = self.rules_for(i);
            if now == before || self.clients[i].player.is_none() || self.clients[i].gone {
                continue;
            }
            if before.survival() && !now.survival() {
                self.end_survival(i);
            }
            self.clients[i].send(ServerMsg::Rules(now));
            if now.survival() && !before.survival() {
                self.tell_life(i);
            }
        }
    }

    /// `/gamemode MODE [NAME]`, for whoever asks if they name nobody: what to
    /// say back.
    pub(crate) fn gamemode(&mut self, by: &By, args: &[&str]) -> String {
        let to = match args.first() {
            Some(&"world") => None,
            Some(name) => match Mode::by_name(name) {
                Some(mode) => Some(mode),
                None => return USAGE.into(),
            },
            None => return USAGE.into(),
        };
        let here = |c: &crate::players::Client| !c.gone && c.player.is_some();
        let asker = |c: &crate::players::Client| matches!(by, By::Client(id, _) if *id == c.id);
        let of = match args.get(1) {
            None => (self.clients.iter())
                .find(|c| here(c) && asker(c))
                .and_then(|c| Some((c.player?, c.name.clone()))),
            Some(name) => (self.clients.iter())
                .find(|c| here(c) && c.name.eq_ignore_ascii_case(name))
                .and_then(|c| Some((c.player?, c.name.clone())))
                .or_else(|| self.access.find(name).map(|p| (p.id, p.name))),
        };
        let Some((id, name)) = of else {
            return match args.get(1) {
                Some(name) => format!("nobody called {name} has been here"),
                None => USAGE.into(),
            };
        };
        self.change_modes(|s| s.access.set_mode(id, &name, to));
        let said = match to {
            Some(mode) => format!("{name} plays in {} mode", mode.name()),
            None => format!("{name} plays as the world does"),
        };
        log::info!("{}: {said}", by.name());
        // (Whoever it's done to by another hears of it.)
        for c in &mut self.clients {
            if c.player == Some(id) && !c.gone && !matches!(by, By::Client(b, _) if *b == c.id) {
                c.send(ServerMsg::Chat(said.clone()));
            }
        }
        said
    }
}
