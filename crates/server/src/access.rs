//! Who may join a server and who runs it (§7.6): ops, bans and the
//! allowlist, all by player id, and whose each name is. A dedicated server
//! keeps them as JSON in its world folder, to be edited while it's stopped.
//!
//! Without accounts a player's id is their key's, and anyone can make a new
//! key: bans keep out who they name but not who starts over. The allowlist
//! does, as nobody can make a key for an id on it.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv6Addr};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use brickstead_common::auth::{self, Player};
use brickstead_common::protocol::PlayerId;
use brickstead_common::protocol::running::Show;
use brickstead_common::rules::Mode;
use serde::{Deserialize, Serialize};

/// A player's id, written as a UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct Id(PlayerId);

impl From<Id> for String {
    fn from(id: Id) -> String {
        auth::uuid(&id.0)
    }
}

impl TryFrom<String> for Id {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        auth::parse_uuid(&s)
            .map(Id)
            .ok_or(format!("{s:?} isn't a UUID"))
    }
}

/// Someone on a list. The name is as it was when they were put there, for
/// people to read: it's the id that counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: Id,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ban {
    id: Id,
    name: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    by: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IpBan {
    ip: IpAddr,
    #[serde(default)]
    by: String,
}

/// Someone who plays by another mode than the world's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Moded {
    id: Id,
    name: String,
    /// `Mode::name`.
    mode: String,
    /// They chose it themselves: it's theirs for as long as they may.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    chosen: bool,
}

/// `access.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Lists {
    /// Only those in `allowed` (and ops) get in.
    allowlist: bool,
    allowed: Vec<Entry>,
    ops: Vec<Entry>,
    banned: Vec<Ban>,
    banned_ips: Vec<IpBan>,
    /// (Left out when there are none: servers before 0.2.7 can't read it.)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    modes: Vec<Moded>,
}

#[derive(Default)]
pub struct Access {
    lists: Lists,
    /// Everyone who has visited, by the name they last had
    /// (`names.json`).
    names: BTreeMap<Id, String>,
    /// Goes up with each change.
    changes: u64,
    #[cfg(not(target_arch = "wasm32"))]
    dir: Option<PathBuf>,
}

/// An address as whoever is behind it: for IPv6 all of its /64, which is
/// one household's.
pub fn network_of(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let net = u128::from(v6) >> 64 << 64;
            IpAddr::V6(Ipv6Addr::from(net))
        }
        v4 => v4,
    }
}

/// A network, by its first address and how many bits of it count.
pub type Network = (IpAddr, u8);

/// How much more than one household's /64 a /48 may do.
const WIDE: usize = 8;

/// The networks `ip` counts towards, each with how many times one address's
/// allowance it has. One IPv6 line can come with 65,536 networks as big as a
/// household's (a /48), so together those have a limit too.
pub fn networks_of(ip: IpAddr) -> impl Iterator<Item = (Network, usize)> {
    let one = network_of(ip);
    let wide = match one {
        IpAddr::V6(v6) => {
            let net = Ipv6Addr::from(u128::from(v6) >> 80 << 80);
            Some(((net.into(), 48), WIDE))
        }
        IpAddr::V4(_) => None,
    };
    std::iter::once(((one, 64), 1)).chain(wide)
}

/// Whether `ip` is out on the internet, not on a network of someone's own
/// or special in some way.
pub fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            // Global unicast, but for documentation, and the ways to write
            // an IPv4 address in it (6to4, Teredo).
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && s[1] == 0xdb8)
                && !(s[0] == 0x2001 && s[1] == 0)
                && s[0] != 0x2002
        }
    }
}

impl Access {
    /// The lists in folder `dir`, kept there from now on. Ones that can't
    /// be read are an error, not empty: that would let the banned in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        Ok(Self {
            lists: read(&dir.join("access.json"))?,
            names: read(&dir.join("names.json"))?,
            changes: 0,
            dir: Some(dir.to_path_buf()),
        })
    }

    fn save(&mut self) {
        self.changes += 1;
        self.write();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn write(&self) {
        let Some(dir) = &self.dir else { return };
        for result in [
            write(&dir.join("access.json"), &self.lists),
            write(&dir.join("names.json"), &self.names),
        ] {
            if let Err(err) = result {
                log::error!("saving who may join: {err:#}");
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn write(&self) {}

    /// Whether `player` may join from `ip`, or why not.
    pub fn check(&self, player: &Player, ip: IpAddr) -> Result<(), String> {
        let id = Id(player.id);
        if let Some(ban) = self.lists.banned.iter().find(|b| b.id == id) {
            return Err(match ban.reason.as_str() {
                "" => "you are banned from this server".into(),
                why => format!("you are banned from this server: {why}"),
            });
        }
        let ip = network_of(ip);
        if self.lists.banned_ips.iter().any(|b| network_of(b.ip) == ip) {
            return Err("you are banned from this server".into());
        }
        if self.lists.allowlist
            && !self.is_op(&player.id)
            && !self.lists.allowed.iter().any(|e| e.id == id)
        {
            return Err(format!(
                "you aren't on this server's allowlist. Its admin can add you by your id: {}",
                auth::uuid(&player.id)
            ));
        }
        Ok(())
    }

    /// Note that `player` goes by their name here. A name belongs to
    /// whoever first used it, but one with an account (the hub
    /// sees to those) goes to the account's.
    pub fn claim_name(&mut self, player: &Player) -> Result<(), String> {
        let id = Id(player.id);
        let holder = self.holder(&player.name);
        if let Some(holder) = holder.filter(|h| *h != id) {
            if !is_account(&player.id) {
                return Err(format!(
                    "someone else goes by {} on this server: pick another name",
                    player.name
                ));
            }
            self.names.remove(&holder);
        }
        if self.names.get(&id) != Some(&player.name) {
            self.names.insert(id, player.name.clone());
            // Those put on a list by id alone get their name there now.
            let lists = [&mut self.lists.ops, &mut self.lists.allowed];
            for e in lists.into_iter().flatten().filter(|e| e.id == id) {
                e.name = player.name.clone();
            }
            self.save();
        }
        Ok(())
    }

    fn holder(&self, name: &str) -> Option<Id> {
        self.names
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(name))
            .map(|(id, _)| *id)
    }

    /// Free the name `name` for someone else to use.
    pub fn forget_name(&mut self, name: &str) -> bool {
        let Some(id) = self.holder(name) else {
            return false;
        };
        self.names.remove(&id);
        self.save();
        true
    }

    /// The visitor called `name`, or with that UUID (then perhaps not one
    /// who has visited).
    pub fn find(&self, name: &str) -> Option<Player> {
        let id = match auth::parse_uuid(name) {
            Some(id) => Id(id),
            None => self.holder(name)?,
        };
        Some(Player {
            id: id.0,
            name: self.name_of(id),
        })
    }

    fn name_of(&self, id: Id) -> String {
        self.names.get(&id).cloned().unwrap_or_default()
    }

    pub fn is_op(&self, id: &PlayerId) -> bool {
        self.lists.ops.iter().any(|e| e.id.0 == *id)
    }

    /// The mode player `id` plays by, if it's their own.
    pub fn mode_of(&self, id: &PlayerId) -> Option<Mode> {
        let own = self.lists.modes.iter().find(|m| m.id.0 == *id)?;
        Mode::by_name(&own.mode)
    }

    /// Whether that mode is one they chose themselves.
    pub fn chose_mode(&self, id: &PlayerId) -> bool {
        self.lists.modes.iter().any(|m| m.id.0 == *id && m.chosen)
    }

    /// Have player `id` play by `mode`, or as the world does: `chosen` by
    /// themselves, or for them.
    pub fn set_mode(&mut self, id: PlayerId, name: &str, mode: Option<Mode>, chosen: bool) {
        self.lists.modes.retain(|m| m.id.0 != id);
        self.lists.modes.extend(mode.map(|mode| Moded {
            id: Id(id),
            name: name.to_string(),
            mode: mode.name().into(),
            chosen,
        }));
        self.save();
    }

    /// Make `player` an op or not. False if they (weren't or) were already.
    pub fn set_op(&mut self, player: &Player, on: bool) -> bool {
        let changed = put(&mut self.lists.ops, player, on);
        self.save();
        changed
    }

    pub fn set_allowed(&mut self, player: &Player, on: bool) -> bool {
        let changed = put(&mut self.lists.allowed, player, on);
        self.save();
        changed
    }

    pub fn ban(&mut self, player: &Player, reason: &str, by: &str) {
        let id = Id(player.id);
        self.lists.banned.retain(|b| b.id != id);
        self.lists.banned.push(Ban {
            id,
            name: player.name.clone(),
            reason: reason.into(),
            by: by.into(),
        });
        self.save();
    }

    pub fn pardon(&mut self, id: &PlayerId) -> bool {
        let before = self.lists.banned.len();
        self.lists.banned.retain(|b| b.id.0 != *id);
        self.save();
        self.lists.banned.len() != before
    }

    pub fn ban_ip(&mut self, ip: IpAddr, by: &str) -> IpAddr {
        let ip = network_of(ip);
        self.pardon_ip(ip);
        self.lists.banned_ips.push(IpBan { ip, by: by.into() });
        self.save();
        ip
    }

    pub fn pardon_ip(&mut self, ip: IpAddr) -> bool {
        let ip = network_of(ip);
        let before = self.lists.banned_ips.len();
        self.lists.banned_ips.retain(|b| network_of(b.ip) != ip);
        self.save();
        self.lists.banned_ips.len() != before
    }

    pub fn is_ip_banned(&self, ip: IpAddr) -> bool {
        let ip = network_of(ip);
        self.lists.banned_ips.iter().any(|b| network_of(b.ip) == ip)
    }

    pub fn set_allowlist(&mut self, on: bool) {
        self.lists.allowlist = on;
        self.save();
    }

    /// How often anything here has changed.
    pub(crate) fn changes(&self) -> u64 {
        self.changes
    }

    /// Those on one of the lists, or everyone there's any note of: their ids,
    /// and names where known.
    pub(crate) fn listed(&self, show: Show) -> Vec<(PlayerId, &str)> {
        let names = || self.names.iter().map(|(id, n)| (*id, n.as_str()));
        let of = |list: &'_ [Entry]| -> Vec<Id> { list.iter().map(|e| e.id).collect() };
        let bans = || self.lists.banned.iter().map(|b| b.id);
        let ids: Vec<Id> = match show {
            Show::Here => Vec::new(),
            Show::One(id) => vec![Id(id)],
            Show::Ops => of(&self.lists.ops),
            Show::Allowed => of(&self.lists.allowed),
            Show::Banned => bans().collect(),
            Show::All => {
                let others = of(&self.lists.ops)
                    .into_iter()
                    .chain(of(&self.lists.allowed));
                (others.chain(bans()))
                    .chain(self.lists.modes.iter().map(|m| m.id))
                    .filter(|id| !self.names.contains_key(id))
                    .collect::<BTreeSet<Id>>()
                    .into_iter()
                    .chain(names().map(|n| n.0))
                    .collect()
            }
        };
        ids.into_iter()
            .map(|id| (id.0, self.known_as(id)))
            .collect()
    }

    /// What `id` is called: here, or by whoever put them on a list.
    fn known_as(&self, id: Id) -> &str {
        let entries = self.lists.ops.iter().chain(&self.lists.allowed);
        let noted = || {
            (entries.map(|e| (e.id, &e.name)))
                .chain(self.lists.banned.iter().map(|b| (b.id, &b.name)))
                .chain(self.lists.modes.iter().map(|m| (m.id, &m.name)))
                .find(|(who, name)| *who == id && !name.is_empty())
                .map(|(_, name)| name)
        };
        (self.names.get(&id).or_else(noted)).map_or("", String::as_str)
    }

    pub(crate) fn is_allowed(&self, id: &PlayerId) -> bool {
        self.lists.allowed.iter().any(|e| e.id.0 == *id)
    }

    /// Why `id` is kept out, and who did that, if they are.
    pub(crate) fn ban_of(&self, id: &PlayerId) -> Option<(&str, &str)> {
        let ban = self.lists.banned.iter().find(|b| b.id.0 == *id)?;
        Some((&ban.reason, &ban.by))
    }

    pub(crate) fn banned_ips(&self) -> impl Iterator<Item = IpAddr> + '_ {
        self.lists.banned_ips.iter().map(|b| b.ip)
    }

    pub(crate) fn has_allowlist(&self) -> bool {
        self.lists.allowlist
    }

    /// The lists, for people to read.
    pub fn describe_ops(&self) -> String {
        describe("ops", self.lists.ops.iter().map(|e| shown(&e.name, e.id)))
    }

    pub fn describe_allowed(&self) -> String {
        let on = if self.lists.allowlist { "on" } else { "off" };
        describe(
            &format!("allowlist ({on})"),
            self.lists.allowed.iter().map(|e| shown(&e.name, e.id)),
        )
    }

    pub fn describe_bans(&self) -> String {
        let players = self.lists.banned.iter().map(|b| match b.reason.as_str() {
            "" => shown(&b.name, b.id),
            why => format!("{} ({why})", shown(&b.name, b.id)),
        });
        let ips = self.lists.banned_ips.iter().map(|b| b.ip.to_string());
        describe("banned", players.chain(ips))
    }
}

/// Whether `id` is an account's, not one that follows from a key.
pub fn is_account(id: &PlayerId) -> bool {
    id[6] >> 4 == 4
}

fn put(list: &mut Vec<Entry>, player: &Player, on: bool) -> bool {
    let id = Id(player.id);
    let there = list.iter().any(|e| e.id == id);
    list.retain(|e| e.id != id);
    if on {
        list.push(Entry {
            id,
            name: player.name.clone(),
        });
    }
    there != on
}

fn shown(name: &str, id: Id) -> String {
    if name.is_empty() {
        auth::uuid(&id.0)
    } else {
        name.to_string()
    }
}

fn describe(what: &str, who: impl Iterator<Item = String>) -> String {
    let who: Vec<String> = who.collect();
    if who.is_empty() {
        format!("{what}: nobody")
    } else {
        format!("{what}: {}", who.join(", "))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn read<T: Default + serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    use anyhow::Context;
    match std::fs::read(path) {
        Ok(data) => {
            serde_json::from_slice(&data).with_context(|| format!("reading {}", path.display()))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
    }
}

/// Written beside, then moved over: never half there.
#[cfg(not(target_arch = "wasm32"))]
fn write(path: &Path, value: &impl Serialize) -> anyhow::Result<()> {
    let new = path.with_extension("json.new");
    std::fs::write(&new, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&new, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(n: u8, name: &str) -> Player {
        Player {
            id: auth::offline_id(&[n; 32]),
            name: name.into(),
        }
    }

    const HOME: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

    #[test]
    fn the_banned_and_the_unlisted_stay_out() {
        let mut a = Access::default();
        let (bob, eve) = (player(1, "Bob"), player(2, "Eve"));
        assert!(a.check(&eve, HOME).is_ok());
        a.ban(&eve, "griefing", "Bob");
        assert!(a.check(&eve, HOME).unwrap_err().contains("griefing"));
        assert!(a.pardon(&eve.id) && !a.pardon(&eve.id));
        assert!(a.check(&eve, HOME).is_ok());

        a.set_allowlist(true);
        let refused = a.check(&bob, HOME).unwrap_err();
        assert!(refused.contains(&auth::uuid(&bob.id)), "says what to add");
        let unnamed = Player {
            name: String::new(),
            ..bob.clone()
        };
        assert!(a.set_allowed(&unnamed, true) && !a.set_allowed(&unnamed, true));
        a.claim_name(&bob).unwrap();
        assert_eq!(a.lists.allowed[0].name, "Bob");
        assert!(a.check(&bob, HOME).is_ok());
        assert!(a.check(&eve, HOME).is_err());
        // By id: calling yourself Bob isn't enough.
        assert!(a.check(&player(2, "Bob"), HOME).is_err());
        a.set_op(&eve, true);
        assert!(a.check(&eve, HOME).is_ok(), "ops needn't be on it");
    }

    /// (A server from before there were any refuses a file with them in it.)
    #[test]
    fn modes_are_kept_and_left_out_when_there_are_none() {
        let mut a = Access::default();
        let bob = player(1, "Bob");
        let text = |a: &Access| serde_json::to_string(&a.lists).unwrap();
        a.set_mode(bob.id, "Bob", Some(Mode::Creative), false);
        assert!(!text(&a).contains("chosen"));
        let read = Access {
            lists: serde_json::from_str(&text(&a)).unwrap(),
            ..Default::default()
        };
        assert_eq!(read.mode_of(&bob.id), Some(Mode::Creative));
        a.set_mode(bob.id, "Bob", None, false);
        assert!(a.mode_of(&bob.id).is_none() && !text(&a).contains("modes"));
    }

    #[test]
    fn addresses_are_banned_however_written() {
        let mut a = Access::default();
        let eve = player(2, "Eve");
        a.ban_ip("10.0.0.1".parse().unwrap(), "");
        let check = |a: &Access, ip: &str| a.check(&eve, ip.parse().unwrap()).is_ok();
        assert!(!check(&a, "10.0.0.1") && !check(&a, "::ffff:10.0.0.1"));
        assert!(check(&a, "10.0.0.2"));
        a.ban_ip("2001:db8:0:1::5".parse().unwrap(), "");
        assert!(!check(&a, "2001:db8:0:1:ffff::9") && check(&a, "2001:db8:0:2::5"));
        assert!(a.pardon_ip("2001:db8:0:1::7".parse().unwrap()));
        assert!(check(&a, "2001:db8:0:1::5"));
    }

    #[test]
    fn names_are_whose_they_were_first() {
        let mut a = Access::default();
        a.claim_name(&player(1, "Bob")).unwrap();
        assert!(a.claim_name(&player(2, "bob")).is_err());
        assert_eq!(a.find("BOB"), Some(player(1, "Bob")));
        // Taking a new name frees the old one.
        a.claim_name(&player(1, "Robert")).unwrap();
        a.claim_name(&player(2, "bob")).unwrap();
        // The account called that has it before anyone without one.
        let account = Player {
            id: auth::new_account_id(),
            name: "Robert".into(),
        };
        a.claim_name(&account).unwrap();
        assert_eq!(a.find("robert"), Some(account));
        assert!(a.claim_name(&player(1, "Robert")).is_err());
        assert!(a.forget_name("bob") && a.find("bob").is_none());
    }

    #[test]
    fn lists_are_kept_and_never_ignored() {
        let dir =
            std::env::temp_dir().join(format!("sb-access-{}", auth::hex(&auth::random::<8>())));
        std::fs::create_dir_all(&dir).unwrap();
        let eve = player(2, "Eve");
        let mut a = Access::load(&dir).unwrap();
        a.claim_name(&eve).unwrap();
        a.ban(&eve, "", "console");
        a.set_allowlist(true);
        let b = Access::load(&dir).unwrap();
        assert_eq!((&a.lists, &a.names), (&b.lists, &b.names));
        std::fs::write(dir.join("access.json"), "{\"baned\": []}").unwrap();
        assert!(Access::load(&dir).is_err(), "a misspelt list isn't no list");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
