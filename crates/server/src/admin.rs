//! Running a server (§7.6): letting proven players in, and the commands
//! that ops, and whoever has the server's console, have for keeping
//! order.

use std::net::IpAddr;
use std::sync::mpsc::{Receiver, TryRecvError};

use brickstead_common::auth::{self, Player};
use brickstead_common::protocol::running::Deed;
use brickstead_common::protocol::{self, ClientEnd, ServerMsg};
use brickstead_common::rules::Mode;

use crate::Server;
use crate::access::is_account;
use crate::players::Client;

/// Looks up an account by name at the hub, answering later.
pub type Lookup = Box<dyn Fn(&str) -> Receiver<Result<Option<Player>, String>> + Send>;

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
    /// The same, from their menus.
    Screen(u32, String),
}

impl By {
    pub(crate) fn name(&self) -> &str {
        match self {
            By::Console => "console",
            By::Client(_, name) | By::Screen(_, name) => name,
        }
    }

    /// Which client it is, if it's one.
    pub(crate) fn client(&self) -> Option<u32> {
        match self {
            By::Console => None,
            By::Client(id, _) | By::Screen(id, _) => Some(*id),
        }
    }
}

const ADMIN_HELP: &str = "for ops: /kick NAME [why], /ban NAME [why], /pardon NAME, /bans, \
    /ban-ip NAME or IP, /pardon-ip IP, /allowlist [on|off], /allow NAME, /disallow NAME, \
    /op NAME, /deop NAME, /ops, /forget NAME (free it for another), /rule NAME VALUE, /gamemode creative|survival|spectator|world [NAME], /give WHAT [HOW MANY] [NAME] (in survival). A player's id does for NAME";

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
        self.comings += 1;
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
        let rest = || args.get(1..).unwrap_or_default().join(" ");
        let deed = match verb {
            "op" => Deed::Op,
            "deop" => Deed::Deop,
            "ban" => Deed::Ban { why: rest() },
            "pardon" | "unban" => Deed::Pardon,
            "allow" => Deed::Allow,
            "disallow" => Deed::Disallow,
            "forget" => Deed::Forget,
            "kick" => Deed::Kick { why: rest() },
            "ban-ip" => match args.first().map(|a| a.parse()) {
                Some(Ok(ip)) => return Some(self.ban_ip(by, ip)),
                _ => Deed::BanIp,
            },
            "gamemode" => return Some(self.gamemode(by, args)),
            "give" => return Some(self.give(by, args)),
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
            "pardon-ip" => {
                let Some(ip) = args.first().and_then(|a| a.parse().ok()) else {
                    return Some("usage: /pardon-ip IP".into());
                };
                return Some(self.pardon_ip(ip));
            }
            _ => return None,
        };
        let Some(name) = args.first() else {
            return Some(match deed {
                Deed::Kick { .. } => "usage: /kick NAME [why]".into(),
                Deed::BanIp => "usage: /ban-ip NAME or IP".into(),
                _ => format!("usage: /{verb} NAME"),
            });
        };
        Some(self.deal(by, name, deed))
    }

    /// Do `deed` to whoever's called `name`, or has it for an id; what to say
    /// about it. (The caller has checked `by` may.)
    pub(crate) fn deal(&mut self, by: &By, name: &str, deed: Deed) -> String {
        match deed {
            Deed::Kick { why } => return self.kick(name, &why),
            Deed::Mode(mode) => {
                return self.gamemode(by, &[mode.map_or("world", Mode::name), name]);
            }
            Deed::BanIp => {
                let ip = self.client_called(name).and_then(|i| self.clients[i].ip);
                return match ip {
                    Some(ip) => self.ban_ip(by, ip),
                    None => format!("{name} isn't an address or someone here"),
                };
            }
            Deed::Forget => {
                // (Freed by name, whichever they're called by here.)
                let named = self.access.find(name).map(|p| p.name);
                let name = named.filter(|n| !n.is_empty()).unwrap_or(name.into());
                return if self.access.forget_name(&name) {
                    format!("{name} is free for whoever takes it next")
                } else {
                    format!("nobody goes by {name}")
                };
            }
            _ => {}
        }
        // Someone who has been here, or named by id; or else perhaps an
        // account that hasn't.
        if let Some(player) = self.access.find(name) {
            return self.act(&deed, &player, by.name());
        }
        match &self.lookup {
            Some(lookup) if auth::valid_name(name) => {
                self.lookups.push(Pending {
                    deed,
                    name: name.to_string(),
                    by: by.clone(),
                    answer: lookup(name),
                });
                format!("looking up {name}...")
            }
            _ => format!(
                "nobody called {name} has been here: use their id (they see it on being refused, \
                 and in their Account menu)"
            ),
        }
    }

    /// The client called `name`, or with it for an id, who isn't the host.
    fn client_called(&self, name: &str) -> Option<usize> {
        let id = auth::parse_uuid(name);
        let is = |p: &Player| id == Some(p.id) || p.name.eq_ignore_ascii_case(name);
        self.clients
            .iter()
            .position(|c| !c.gone && c.proven.as_ref().is_some_and(is))
    }

    fn kick(&mut self, name: &str, why: &str) -> String {
        let Some(i) = self.client_called(name) else {
            return format!("{name} isn't here");
        };
        let why = match why {
            "" => "you were kicked".into(),
            why => format!("you were kicked: {why}"),
        };
        let name = self.clients[i].name.clone();
        self.clients[i].kick(&why);
        self.chat(format!("{name} was kicked"));
        format!("kicked {name}")
    }

    fn ban_ip(&mut self, by: &By, ip: IpAddr) -> String {
        let ip = self.access.ban_ip(ip, by.name());
        for c in &mut self.clients {
            if c.ip.is_some_and(|ip| self.access.is_ip_banned(ip)) {
                c.kick("you are banned from this server");
            }
        }
        format!("banned {ip}")
    }

    pub(crate) fn pardon_ip(&mut self, ip: IpAddr) -> String {
        if self.access.pardon_ip(ip) {
            format!("{ip} may join again")
        } else {
            format!("{ip} wasn't banned")
        }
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
            Deed::Ban { why } => {
                self.access.ban(player, why, by);
                let why = match why.as_str() {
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
            // (`deal` has seen to those.)
            Deed::Kick { .. } | Deed::BanIp | Deed::Forget | Deed::Mode(_) => String::new(),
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
                    let still = p.by.client().is_none_or(|id| {
                        let i = self.clients.iter().position(|c| c.id == id && !c.gone);
                        i.is_some_and(|i| self.may_run(i))
                    });
                    if !still {
                        continue;
                    }
                    self.act(&p.deed, &player, p.by.name())
                }
                Ok(Ok(None)) => format!("there's no account called {}", p.name),
                Ok(Err(err)) => format!("couldn't look up {}: {err}", p.name),
                Err(TryRecvError::Disconnected) => format!("couldn't look up {}", p.name),
            };
            self.answer(&p.by, reply);
        }
    }

    /// Say `reply` to whoever asked, where they did.
    pub(crate) fn answer(&mut self, by: &By, reply: String) {
        let msg = match by {
            By::Console => return log::info!("{reply}"),
            By::Client(..) => ServerMsg::Chat(reply),
            By::Screen(..) => ServerMsg::Done(reply),
        };
        if let Some(c) = self.clients.iter_mut().find(|c| by.client() == Some(c.id)) {
            c.send(msg);
        }
    }
}
