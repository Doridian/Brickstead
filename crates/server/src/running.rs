//! Running the server from the game's menus (`protocol/running.rs`): the
//! same as the commands of `admin.rs`, `rules.rs` and `gamemode.rs`, which
//! do it all; here is who may, and what the menus are told to show.

use std::net::IpAddr;

use superbrick_common::auth;
use superbrick_common::hub::one_line;
use superbrick_common::protocol::running::{
    Admin, Ban, Listed, Look, PAGE, People, Person, Show, Standing, WHO_MAX, WHY_MAX,
};
use superbrick_common::protocol::{PlayerId, ServerMsg};
use superbrick_common::rules::Mode;

use crate::access::network_of;
use crate::admin::By;
use crate::{CHAT_TICKS, Server};

/// Open lists are looked over this often (ticks).
const LISTS: u64 = 6;
/// So many things may be asked for at once, and then as often as one may
/// chat.
const AT_ONCE: u64 = 8;
/// Longest name listed. (Those in `access.json` can be anything.)
const NAME_MAX: usize = 48;

/// What a client's menus show, and were told.
#[derive(Default)]
pub(crate) struct Desk {
    standing: Option<Standing>,
    look: Option<Look>,
    /// As of when they have the list they look at.
    listed: Option<(u64, u64, bool)>,
    /// Till when what they've asked for counts.
    busy: u64,
}

/// Something listed, before all's looked up about it.
enum Row {
    Player(PlayerId, String),
    Address(String),
}

impl Server {
    /// This is a dedicated server, whose settings set the rules `held` each
    /// time it starts.
    pub fn dedicated(&mut self, held: Vec<String>) {
        self.held = Some(held);
    }

    /// Client `i` asks for something from their menus.
    pub(crate) fn run(&mut self, i: usize, ask: Admin) {
        let now = self.ticks;
        let c = &mut self.clients[i];
        if let Admin::Look(look) = ask {
            // (Answered when it's time, however often they say.)
            c.desk.look = look.map(|l| Look::new(l.show, &l.find, l.from));
            c.desk.listed = None;
            return;
        }
        let from = c.desk.busy.max(now);
        if from >= now + AT_ONCE * CHAT_TICKS {
            return;
        }
        c.desk.busy = from + CHAT_TICKS;
        let by = By::Screen(c.id, c.name.clone());
        let op = self.may_run(i);
        let said = match ask {
            Admin::Look(_) => return,
            Admin::Mode(mode) => {
                let mode = mode.map_or("world", Mode::name);
                if op {
                    self.gamemode(&by, &[mode])
                } else {
                    self.choose_mode(i, Some(mode))
                }
            }
            Admin::Rule { name, value } => {
                let (name, value) = (one_line(&name, WHO_MAX), one_line(&value, WHO_MAX));
                self.rule(op.then_some(by.name()), &[&name, &value])
            }
            _ if !op => "only ops can do that".into(),
            Admin::Allowlist(on) => {
                self.access.set_allowlist(on);
                format!("the allowlist is {}", if on { "on" } else { "off" })
            }
            Admin::PardonIp(ip) => match ip.parse() {
                Ok(ip) => self.pardon_ip(ip),
                Err(_) => "that isn't an address".into(),
            },
            Admin::Do { who, deed } => {
                let who = one_line(&who, WHO_MAX);
                self.deal(&by, &who, deed.tidied())
            }
        };
        self.answer(&by, said);
    }

    fn standing(&self, i: usize) -> Standing {
        Standing {
            op: self.may_run(i),
            may_spectate: self.may_spectate(i),
            own: self.own_mode(i),
            world: self.rules.mode,
            debris: self.upkeep.debris,
        }
    }

    /// Client `i` has just come: what their menus go by.
    pub(crate) fn tell_desk(&mut self, i: usize) {
        self.comings += 1;
        if let Some(held) = self.held.clone() {
            self.clients[i].send(ServerMsg::Dedicated(held));
        }
        self.tell_standing(i);
    }

    /// Tell whoever may do more or less than they last heard.
    pub(crate) fn tell_standings(&mut self) {
        for i in 0..self.clients.len() {
            if self.clients[i].player.is_some() && !self.clients[i].gone {
                self.tell_standing(i);
            }
        }
    }

    fn tell_standing(&mut self, i: usize) {
        let now = self.standing(i);
        let c = &mut self.clients[i];
        if c.desk.standing.replace(now) != Some(now) {
            c.send(ServerMsg::Standing(now));
        }
    }

    /// Send those with a list open what's changed there.
    pub(crate) fn tell_people(&mut self) {
        if !self.ticks.is_multiple_of(LISTS) {
            return;
        }
        for i in 0..self.clients.len() {
            let c = &self.clients[i];
            let Some(look) = c.desk.look.as_ref().filter(|_| !c.gone) else {
                continue;
            };
            let as_of = (self.access.changes(), self.comings, self.may_run(i));
            if c.desk.listed == Some(as_of) {
                continue;
            }
            let people = self.people(i, look);
            let c = &mut self.clients[i];
            c.desk.listed = Some(as_of);
            c.send(ServerMsg::People(people));
        }
    }

    /// The people client `i` looks for: those who are no ops hear of nobody
    /// but who's here, and nothing but their names. (With 10,000 who have
    /// been here it takes 4 ms to list them all: they're put in order.)
    fn people(&self, i: usize, look: &Look) -> People {
        let op = self.may_run(i);
        let show = if op { look.show } else { Show::Here };
        let here = || {
            let playing = self.clients.iter().filter(|c| !c.gone);
            playing.filter_map(|c| Some((c.player?, c.name.as_str())))
        };
        let mut rows: Vec<(bool, String, Row)> = Vec::new();
        let find = look.find.to_lowercase();
        let mut add = |here: bool, name: &str, row: Row| {
            let key = name.to_lowercase();
            if key.contains(&find) {
                rows.push((!here, key, row));
            }
        };
        let is_here: std::collections::HashSet<PlayerId> = here().map(|p| p.0).collect();
        let shown = |id: &PlayerId, name: &str| match name {
            "" => auth::uuid(id),
            name => one_line(name, NAME_MAX),
        };
        for (id, name) in here() {
            if matches!(show, Show::Here | Show::All) || show == Show::One(id) {
                add(true, name, Row::Player(id, shown(&id, name)));
            }
        }
        for (id, name) in self.access.listed(show) {
            let there = is_here.contains(&id);
            // (Those are in already.)
            if !(there && matches!(show, Show::All | Show::One(_))) {
                let name = shown(&id, name);
                add(there, &name, Row::Player(id, name.clone()));
            }
        }
        if show == Show::Banned {
            for ip in self.access.banned_ips().map(|ip| ip.to_string()) {
                add(false, &ip, Row::Address(ip.clone()));
            }
        }
        rows.sort_unstable_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        // (Who shares an op's address isn't kept out by it.)
        let ops_at: Vec<IpAddr> = (0..self.clients.len())
            .filter(|&k| op && self.may_run(k))
            .filter_map(|k| self.clients[k].ip.map(network_of))
            .collect();
        let page = rows.iter().skip(look.from as usize).take(PAGE);
        let some = page.map(|(_, _, row)| match row {
            Row::Address(ip) => Listed::Address(ip.clone()),
            Row::Player(id, name) => {
                Listed::Player(self.person(i, *id, name, op.then_some(&ops_at)))
            }
        });
        People {
            look: look.clone(),
            count: rows.len() as u32,
            some: some.collect(),
            allowlist: op.then(|| self.access.has_allowlist()),
        }
    }

    /// What client `i` is told of player `id`: next to nothing unless they're
    /// an op, for whom there's where ops are.
    fn person(&self, i: usize, id: PlayerId, name: &str, ops_at: Option<&[IpAddr]>) -> Person {
        let at = (self.clients.iter()).position(|c| !c.gone && c.player == Some(id));
        let you = self.clients[i].player == Some(id);
        let (name, here) = (name.to_string(), at.is_some());
        let Some(ops_at) = ops_at else {
            return Person {
                name,
                here,
                you,
                ..Default::default()
            };
        };
        let host = at.is_some_and(|k| self.clients[k].proven.is_none());
        let ip = at.and_then(|k| self.clients[k].ip).map(network_of);
        let short = |s: &str| one_line(s, WHY_MAX);
        Person {
            name,
            here,
            you,
            id,
            host,
            op: host || self.access.is_op(&id),
            allowed: self.access.is_allowed(&id),
            ban: self.access.ban_of(&id).map(|(why, by)| Ban {
                why: short(why),
                by: short(by),
            }),
            mode: match at {
                Some(k) => self.own_mode(k),
                None => self.access.mode_of(&id),
            },
            can_ban_ip: ip.is_some_and(|ip| !ops_at.contains(&ip)),
        }
    }
}
