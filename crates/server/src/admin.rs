//! Running a server (§7.6): letting proven players in, and the commands
//! that ops, and whoever has the server's console, have for keeping
//! order.

use std::net::IpAddr;
use std::sync::mpsc::{Receiver, TryRecvError};

use superbrick_common::auth::{self, Player};
use superbrick_common::protocol::{self, ClientEnd, ServerMsg};

use crate::Server;
use crate::access::is_account;
use crate::players::Client;

/// Looks up an account by name at the hub, answering later.
pub type Lookup = Box<dyn Fn(&str) -> Receiver<Result<Option<Player>, String>> + Send>;

/// Something done to a player.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Deed {
    Op,
    Deop,
    Ban { reason: String },
    Pardon,
    Allow,
    Disallow,
}

/// A deed waiting for the hub to say who's meant.
pub(crate) struct Pending {
    deed: Deed,
    name: String,
    by: By,
    answer: Receiver<Result<Option<Player>, String>>,
}

/// Who gives a command.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum By {
    Console,
    /// A client, by its id, and its name.
    Client(u32, String),
}

impl By {
    pub(crate) fn name(&self) -> &str {
        match self {
            By::Console => "console",
            By::Client(_, name) => name,
        }
    }
}

const ADMIN_HELP: &str = "for ops: /kick NAME [why], /ban NAME [why], /pardon NAME, /bans, \
    /ban-ip NAME or IP, /pardon-ip IP, /allowlist [on|off], /allow NAME, /disallow NAME, \
    /op NAME, /deop NAME, /ops, /forget NAME (free it for another), /rule NAME VALUE, /gamemode creative|survival|spectator|world [NAME]. A player's id does for NAME";

impl Server {
    /// Let `player`, who has proved who they are, in from `ip`, or say why
    /// not.
    pub fn join(&mut self, player: Player, ip: IpAddr) -> Result<ClientEnd, String> {
        let refused = |why: String| {
            log::info!(
                "{} ({}) from {ip} was refused: {why}",
                player.name,
                auth::uuid(&player.id)
            );
            why
        };
        self.access.check(&player, ip).map_err(refused)?;
        // Again, from somewhere else: the new one stays.
        let id = player.id;
        let here = |c: &&mut Client| c.proven.as_ref().is_some_and(|p| p.id == id);
        if let Some(old) = self.clients.iter_mut().filter(|c| !c.gone).find(here) {
            old.kick("you joined from somewhere else");
        }
        let playing = self.clients.iter().filter(|c| !c.gone).count();
        if playing >= self.max_players && !self.access.is_op(&player.id) {
            return Err(refused("the server is full".into()));
        }
        // (The host has no id here to go by, only a name.)
        let taken = |c: &&Client| {
            !c.gone && c.proven.is_none() && c.name.eq_ignore_ascii_case(&player.name)
        };
        if self.clients.iter().any(|c| taken(&c)) {
            return Err(refused(format!(
                "someone else goes by {} on this server: pick another name",
                player.name
            )));
        }
        self.access.claim_name(&player).map_err(refused)?;
        log::info!(
            "{} ({}) joins from {ip}",
            player.name,
            auth::uuid(&player.id)
        );
        let (client, server) = protocol::in_process();
        self.add_client(server, Some((player, ip)));
        Ok(client)
    }

    /// Whether whoever's own computer this is, is still playing.
    pub fn has_host(&self) -> bool {
        self.clients.iter().any(|c| !c.gone && c.proven.is_none())
    }

    /// Call the host `name`, for others to know them by.
    pub fn name_host(&mut self, name: &str) {
        let mut names = Vec::new();
        for c in self.clients.iter_mut().filter(|c| c.proven.is_none()) {
            c.name = name.into();
            names.push((c.id, c.name.clone()));
        }
        for c in &mut self.clients {
            c.send(ServerMsg::Names(names.clone()));
        }
    }

    /// Hang up on everyone, saying why.
    pub fn close(&mut self, why: &str) {
        for c in self.clients.iter_mut().filter(|c| !c.gone) {
            c.kick(why);
        }
    }

    /// Players in the game.
    pub fn players(&self) -> usize {
        let playing = |c: &&Client| c.player.is_some() && !c.gone;
        self.clients.iter().filter(playing).count()
    }

    /// Carry out `line` from the server's console; what to say back.
    pub fn console(&mut self, line: &str) -> String {
        let line = line.trim();
        let line = line.strip_prefix('/').unwrap_or(line);
        let mut words = line.split_whitespace();
        match words.next() {
            None => String::new(),
            Some("help") => ADMIN_HELP.into(),
            Some("who") => self.who(),
            Some("rule" | "rules") => self.rule(Some("console"), &words.collect::<Vec<_>>()),
            Some(verb) => self
                .admin(&By::Console, verb, &words.collect::<Vec<_>>())
                .unwrap_or_else(|| format!("unknown command {verb}; try help")),
        }
    }

    pub(crate) fn who(&self) -> String {
        let names: Vec<&str> = self
            .clients
            .iter()
            .filter(|c| c.player.is_some() && !c.gone)
            .map(|c| c.name.as_str())
            .collect();
        format!("here: {}", names.join(", "))
    }

    /// Whether client `i` may give the commands that change things for
    /// others: ops, and whoever's own computer this is.
    pub(crate) fn may_run(&self, i: usize) -> bool {
        match &self.clients[i].proven {
            Some(p) => self.access.is_op(&p.id),
            None => true,
        }
    }

    /// Make `player` an op or not: false if they were already. (What modes
    /// they may play by goes with it.)
    fn set_op(&mut self, player: &Player, on: bool) -> bool {
        let mut changed = false;
        self.change_modes(|s| changed = s.access.set_op(player, on));
        changed
    }

    pub(crate) fn admin_help(&self) -> &'static str {
        ADMIN_HELP
    }

    /// Carry out command `verb` of those only ops have; none if it isn't
    /// one. (The caller has checked `by` is one.)
    pub(crate) fn admin(&mut self, by: &By, verb: &str, args: &[&str]) -> Option<String> {
        let rest = || args[1..].join(" ");
        let deed = match verb {
            "op" => Deed::Op,
            "deop" => Deed::Deop,
            "ban" => Deed::Ban {
                reason: args.get(1).map_or(String::new(), |_| rest()),
            },
            "pardon" | "unban" => Deed::Pardon,
            "allow" => Deed::Allow,
            "disallow" => Deed::Disallow,
            "gamemode" => return Some(self.gamemode(by, args)),
            "ops" => return Some(self.access.describe_ops()),
            "bans" => return Some(self.access.describe_bans()),
            "allowlist" => {
                match args.first() {
                    None => {}
                    Some(&"on") => self.access.set_allowlist(true),
                    Some(&"off") => self.access.set_allowlist(false),
                    Some(_) => return Some("usage: /allowlist [on|off]".into()),
                }
                return Some(self.access.describe_allowed());
            }
            "kick" => {
                let Some(name) = args.first() else {
                    return Some("usage: /kick NAME [why]".into());
                };
                let Some(i) = self.client_called(name) else {
                    return Some(format!("{name} isn't here"));
                };
                let why = match args.get(1) {
                    Some(_) => format!("you were kicked: {}", rest()),
                    None => "you were kicked".into(),
                };
                let name = self.clients[i].name.clone();
                self.clients[i].kick(&why);
                self.chat(format!("{name} was kicked"));
                return Some(format!("kicked {name}"));
            }
            "ban-ip" => {
                let Some(who) = args.first() else {
                    return Some("usage: /ban-ip NAME or IP".into());
                };
                let ip = who.parse().ok().or_else(|| {
                    let i = self.client_called(who)?;
                    self.clients[i].ip
                });
                let Some(ip) = ip else {
                    return Some(format!("{who} isn't an address or someone here"));
                };
                let ip = self.access.ban_ip(ip, by.name());
                for c in &mut self.clients {
                    if c.ip.is_some_and(|ip| self.access.is_ip_banned(ip)) {
                        c.kick("you are banned from this server");
                    }
                }
                return Some(format!("banned {ip}"));
            }
            "pardon-ip" => {
                let Some(ip) = args.first().and_then(|a| a.parse().ok()) else {
                    return Some("usage: /pardon-ip IP".into());
                };
                return Some(if self.access.pardon_ip(ip) {
                    format!("{ip} may join again")
                } else {
                    format!("{ip} wasn't banned")
                });
            }
            "forget" => {
                let Some(name) = args.first() else {
                    return Some("usage: /forget NAME".into());
                };
                return Some(if self.access.forget_name(name) {
                    format!("{name} is free for whoever takes it next")
                } else {
                    format!("nobody goes by {name}")
                });
            }
            _ => return None,
        };
        let Some(name) = args.first() else {
            return Some(format!("usage: /{verb} NAME"));
        };
        // Someone who has been here, or named by id; or else perhaps an
        // account that hasn't.
        if let Some(player) = self.access.find(name) {
            return Some(self.act(&deed, &player, by.name()));
        }
        match &self.lookup {
            Some(lookup) if auth::valid_name(name) => {
                self.lookups.push(Pending {
                    deed,
                    name: name.to_string(),
                    by: by.clone(),
                    answer: lookup(name),
                });
                Some(format!("looking up {name}..."))
            }
            _ => Some(format!(
                "nobody called {name} has been here: use their id (they see it on being refused, \
                 and in their Account menu)"
            )),
        }
    }

    fn client_called(&self, name: &str) -> Option<usize> {
        self.clients
            .iter()
            .position(|c| !c.gone && c.proven.is_some() && c.name.eq_ignore_ascii_case(name))
    }

    /// Do `deed` to `player`; what to say about it.
    fn act(&mut self, deed: &Deed, player: &Player, by: &str) -> String {
        let name = if player.name.is_empty() {
            auth::uuid(&player.id)
        } else {
            player.name.clone()
        };
        let already = |changed: bool, now: String, was: String| if changed { now } else { was };
        let reply = match deed {
            Deed::Op => {
                let changed = self.set_op(player, true);
                if changed {
                    self.tell(player, "you are now an op: see /help");
                }
                already(
                    changed,
                    format!("{name} is now an op"),
                    format!("{name} is an op already"),
                )
            }
            Deed::Deop => already(
                self.set_op(player, false),
                format!("{name} is no longer an op"),
                format!("{name} isn't an op"),
            ),
            Deed::Ban { .. } if self.access.is_op(&player.id) => {
                format!("{name} is an op: /deop them first")
            }
            Deed::Ban { reason } => {
                self.access.ban(player, reason, by);
                let why = match reason.as_str() {
                    "" => "you are banned from this server".into(),
                    why => format!("you are banned from this server: {why}"),
                };
                let mut there = false;
                for c in &mut self.clients {
                    if !c.gone && c.proven.as_ref().is_some_and(|p| p.id == player.id) {
                        c.kick(&why);
                        there = true;
                    }
                }
                if there {
                    self.chat(format!("{name} was banned"));
                }
                if is_account(&player.id) {
                    format!("banned {name}")
                } else {
                    format!(
                        "banned {name}; without an account they can come back as someone new, \
                         which /ban-ip or /allowlist on stops"
                    )
                }
            }
            Deed::Pardon => already(
                self.access.pardon(&player.id),
                format!("{name} may join again"),
                format!("{name} wasn't banned"),
            ),
            Deed::Allow => already(
                self.access.set_allowed(player, true),
                format!("{name} is on the allowlist"),
                format!("{name} is on the allowlist already"),
            ),
            Deed::Disallow => already(
                self.access.set_allowed(player, false),
                format!("{name} is off the allowlist"),
                format!("{name} wasn't on the allowlist"),
            ),
        };
        log::info!("{by}: {reply}");
        reply
    }

    /// Say `line` to `player`, if they're here.
    fn tell(&mut self, player: &Player, line: &str) {
        for c in &mut self.clients {
            if !c.gone && c.proven.as_ref().is_some_and(|p| p.id == player.id) {
                c.send(ServerMsg::Chat(line.into()));
            }
        }
    }

    /// Do the deeds the hub has now said who they're for.
    pub(crate) fn finish_lookups(&mut self) {
        for p in std::mem::take(&mut self.lookups) {
            let reply = match p.answer.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.lookups.push(p);
                    continue;
                }
                Ok(Ok(Some(player))) => {
                    // They may have been an op when they asked.
                    let still = match &p.by {
                        By::Console => true,
                        By::Client(id, _) => self
                            .clients
                            .iter()
                            .position(|c| c.id == *id && !c.gone)
                            .is_some_and(|i| self.may_run(i)),
                    };
                    if !still {
                        continue;
                    }
                    self.act(&p.deed, &player, p.by.name())
                }
                Ok(Ok(None)) => format!("there's no account called {}", p.name),
                Ok(Err(err)) => format!("couldn't look up {}: {err}", p.name),
                Err(TryRecvError::Disconnected) => format!("couldn't look up {}", p.name),
            };
            match p.by {
                By::Console => log::info!("{reply}"),
                By::Client(id, _) => {
                    if let Some(c) = self.clients.iter_mut().find(|c| c.id == id) {
                        c.send(ServerMsg::Chat(reply));
                    }
                }
            }
        }
    }
}
