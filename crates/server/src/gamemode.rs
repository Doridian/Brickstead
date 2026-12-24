//! Playing by another mode than the world's (`/gamemode`): one who builds or
//! looks after a survival world can be in creative there, or the other way
//! round. Their client's told the world's rules with their own mode, and goes
//! by that; it's kept with who may join (`access.rs`).
//!
//! Spectators fly about and look. Only other spectators see them, animals
//! and foes don't notice them, and nothing they ask to do to the world is
//! done. Where they began is kept as where they are, and there they come
//! back to: it's no way to travel. Ops may always; with the rule
//! `spectating` everybody may, for themselves.

use glam::DVec3;
use superbrick_common::protocol::{PlayerId, ServerMsg};
use superbrick_common::rules::{Mode, Rules};

use crate::Server;
use crate::admin::By;

const USAGE: &str =
    "usage: /gamemode creative, survival, spectator or world (as the world is) [NAME]";

impl Server {
    /// Whether client `i` plays for survival.
    pub(crate) fn survives(&self, i: usize) -> bool {
        self.rules_for(i).survival()
    }

    /// Whether client `i` only looks on.
    pub(crate) fn spectates(&self, i: usize) -> bool {
        self.rules_for(i).spectator()
    }

    /// The world's rules as client `i` plays by them.
    pub(crate) fn rules_for(&self, i: usize) -> Rules {
        let may = |id: &PlayerId, mode: &Mode| {
            *mode != Mode::Spectator
                || self.rules.spectating
                || !self.access.chose_mode(id)
                || self.may_run(i)
        };
        let own = (self.clients[i].player)
            .and_then(|id| self.access.mode_of(&id).filter(|mode| may(&id, mode)));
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
            let begins = now.spectator() && !before.spectator();
            if begins || (before.survival() && !now.survival()) {
                self.end_survival(i);
            }
            if begins {
                self.release(self.clients[i].id);
            }
            self.clients[i].send(ServerMsg::Rules(now));
            if before.spectator() && !now.spectator() {
                self.back_to_play(i);
            }
            if now.survival() && !before.survival() {
                self.tell_life(i);
            }
        }
    }

    /// Client `i`, who only looked on, is where they were before that.
    fn back_to_play(&mut self, i: usize) {
        let seen = (self.clients[i].player).and_then(|id| self.seen.get(&id).copied());
        let at = seen.map_or_else(|| self.free_spawn(i), |s| DVec3::from_array(s.pos));
        let at = self.out_of_the_rock(i, at).unwrap_or(at);
        self.clients[i].send(ServerMsg::Place(at));
        self.moved(i, at);
    }

    /// `/gamemode MODE` of client `i`, who's no op: they may look on, if the
    /// rules let them, and play again. What to say back.
    pub(crate) fn choose_mode(&mut self, i: usize, mode: Option<&str>) -> String {
        let Some(id) = self.clients[i].player else {
            return USAGE.into();
        };
        if !self.rules.spectating {
            return "only ops can change that here".into();
        }
        if self.access.mode_of(&id).is_some() && !self.access.chose_mode(&id) {
            return "an op has set your mode: ask one to change it".into();
        }
        let to = match mode {
            Some("spectator") => Some(Mode::Spectator),
            Some("world") => None,
            _ => return "usage: /gamemode spectator or world (as the world is)".into(),
        };
        let by = By::Client(self.clients[i].id, self.clients[i].name.clone());
        self.gamemode(&by, &[to.map_or("world", Mode::name)])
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
        let own = |c: &crate::players::Client| asker(c) && c.player == Some(id);
        let own = self.clients.iter().position(own);
        // (They'd be well again, and not have to go back to their bed.)
        if to == Some(Mode::Spectator) && own.is_some_and(|i| !self.alive(i)) {
            return "get up first".into();
        }
        self.change_modes(|s| s.access.set_mode(id, &name, to, own.is_some()));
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
