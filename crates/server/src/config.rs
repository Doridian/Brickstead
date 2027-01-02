//! A dedicated server's settings (§7.6): `server.toml` in the world folder,
//! written with everything explained the first time. Arguments override it.

use std::net::SocketAddr;
use std::path::Path;

use anyhow::{Context, ensure};
use brickstead_common::auth;
use brickstead_common::hub::{self, one_line};
use brickstead_common::rules::Rules;
use serde::Deserialize;

use crate::upkeep::Upkeep;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub name: String,
    pub description: String,
    pub port: u16,
    pub max_players: u16,
    /// Announced on the local network.
    pub lan: bool,
    /// Listed by the hub.
    pub public: bool,
    /// `host:port` others reach it at, if not simply where it is.
    pub address: Option<String>,
    pub hub: Option<String>,
    /// Only players with an account at the hub get in; unless
    /// said, so if there is one.
    pub accounts: Option<bool>,
    /// Where to serve how the server's doing (`metrics.rs`), if at all.
    pub metrics: Option<SocketAddr>,
    /// Whether changes to the world's packs count at once.
    pub packs_watch: bool,
    /// What players have to know to get in; nothing if it's empty.
    pub password: String,
    /// The world's rules to hold to, by name, whatever it was made with.
    pub rules: toml::Table,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: format!("A {} server", brickstead_common::GAME_NAME),
            description: String::new(),
            port: 4433,
            max_players: 16,
            lan: true,
            public: false,
            address: None,
            hub: hub::DEFAULT_URL.map(str::to_string),
            accounts: None,
            metrics: None,
            packs_watch: false,
            password: String::new(),
            rules: toml::Table::new(),
        }
    }
}

const TEMPLATE: &str = r#"# Settings of the server for this world; restart it after changing them.

name = "A Brickstead server"
description = ""
port = 4433
max_players = 16

# Announce the server on the local network, where the game finds it by
# itself.
lan = true

# List the server for everyone on the hub. It has to be reachable
# from outside: forward the port (UDP) if it's behind a router.
public = false

# Where others reach it, if that isn't simply where it is.
# address = "bricks.example.org:4433"

# The hub, which keeps accounts and the public list.
# hub = "https://hub.example.org"

# Whether players need an account there: if so, everyone's name is theirs
# alone, and bans stick. If not, players are known by a key their game
# makes, which nobody else can use either; but anyone can make another one,
# so to keep people out use the allowlist (/allowlist on). Without this
# line: only if a hub is set.
# accounts = false

# Serve how the server's doing (how long ticks take, how many play and so on)
# for Prometheus or an OpenTelemetry collector, at http://ADDRESS:PORT/metrics.
# Whoever can reach that can read it: 127.0.0.1 is for this computer alone.
# metrics = "127.0.0.1:9433"

# Whether changes to the packs in the world's folder (docs/packs.md) count as
# soon as they're made, or only once an op says /packs reload.
# packs_watch = false

# A password that players have to type to join. Their game remembers it. With
# the allowlist on nobody's asked for it: those on the list get in without,
# and others don't get in.
password = ""

# The world's rules, set each time the server starts; those not given stay
# as they were (creative, with nothing damaged, in a new world). /rule
# changes them until then.
[rules]
# mode = "creative"       # or "survival"
# breaking = false        # whether machines come apart when hit hard
# toughness = 1.0         # how much their joints hold: 0.25 to 4
# collapse = false        # whether builds break under their own weight
# crashes = "nothing"     # what those damage: or "builds", "everything"
# storms = "push"         # tornadoes and hurricanes: or "off", "damage"
# eruptions = "spare"     # volcanoes: or "off", "damage"
# death = "keep"          # the bag of whoever dies: or "drop"
# fighting = false        # whether players can hurt each other
# hostiles = false        # whether there are foes, in survival
# ravages = "nothing"     # what those break: or "builds", "everything"
# danger = false          # whether foes are on the land too, more and stronger
#                         # ones the further out one goes, and finds better
# spectating = false      # whether everybody may fly about unseen and look
#                         # (/gamemode spectator), or only ops
# cheers = true           # whether everybody's told of the big goals others reach
# debris = "stays"        # loose bits of up to 12 bricks: or after how many
#                         # hours they're cleared away if nobody touches them
"#;

/// Longest name and description shown.
pub const NAME_MAX: usize = 48;
pub const DESCRIPTION_MAX: usize = 120;

impl Config {
    /// The settings in world folder `dir`.
    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        let path = dir.join("server.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("in {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::fs::write(&path, TEMPLATE)
                    .with_context(|| format!("writing {}", path.display()))?;
                Ok(Self::default())
            }
            Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Check that the settings go together, and tidy them.
    pub fn checked(mut self) -> anyhow::Result<Self> {
        self.name = one_line(&self.name, NAME_MAX);
        self.description = one_line(&self.description, DESCRIPTION_MAX);
        ensure!(!self.name.is_empty(), "the server needs a name");
        self.password = auth::password(&self.password).unwrap_or_default();
        if let Some(url) = &self.hub {
            self.hub = Some(hub::clean_url(url).map_err(anyhow::Error::msg)?);
        }
        ensure!(
            self.hub.is_some() || !self.public,
            "a public server needs a hub to be listed by"
        );
        ensure!(
            self.hub.is_some() || self.accounts != Some(true),
            "accounts need a hub"
        );
        Ok(self)
    }

    /// `rules` and `upkeep` with those given here.
    pub fn rules(&self, mut rules: Rules, mut upkeep: Upkeep) -> anyhow::Result<(Rules, Upkeep)> {
        for (name, value) in &self.rules {
            let value = match value {
                toml::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            crate::rules::set(&mut rules, &mut upkeep, name, &value)
                .map_err(|why| anyhow::anyhow!("server.toml, [rules], {name}: {why}"))?;
        }
        Ok((rules, upkeep))
    }

    /// The hub whose accounts players need, if they do.
    pub fn accounts_at(&self) -> Option<&str> {
        self.hub
            .as_deref()
            .filter(|_| self.accounts.unwrap_or(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_written_says_the_defaults() {
        let written: Config = toml::from_str(TEMPLATE).unwrap();
        assert_eq!(written, Config::default());
        assert!(toml::from_str::<Config>("pubic = true").is_err());
    }

    #[test]
    fn metrics_are_off_unless_asked_for() {
        assert_eq!(Config::default().metrics, None);
        let read = |s: &str| toml::from_str::<Config>(s).map(|c| c.metrics);
        assert_eq!(read(TEMPLATE).unwrap(), None);
        let asked = TEMPLATE.replace("# metrics =", "metrics =");
        let here = "127.0.0.1:9433".parse().unwrap();
        assert_eq!(read(&asked).unwrap(), Some(here));
        assert!(read("metrics = true").is_err());
        assert!(read("metrics = \"9433\"").is_err());
    }

    #[test]
    fn rules_given_override_the_worlds() {
        let read = |s: &str| toml::from_str::<Config>(s).unwrap();
        let world = Rules::from_text("death=drop");
        let mode = "[rules]\nmode = \"survival\"\nfighting = true\ntoughness = 2";
        let stays = Upkeep::default();
        let (rules, _) = read(mode).rules(world, stays).unwrap();
        assert!(rules.survival() && rules.fighting && rules.toughness == 2.0);
        assert_eq!(rules.get("death").as_deref(), Some("drop"));
        assert_eq!(read(TEMPLATE).rules(world, stays).unwrap(), (world, stays));
        let wrong = read("[rules]\nmode = \"hard\"").rules(world, stays);
        assert!(wrong.is_err());
        let hours = read("[rules]\ndebris = 24").rules(world, stays).unwrap();
        assert_eq!((hours.0, hours.1.debris), (world, Some(24)));
    }

    #[test]
    fn settings_that_cant_work_are_refused() {
        let base = Config {
            hub: None,
            ..Default::default()
        };
        assert_eq!(base.clone().checked().unwrap().accounts_at(), None);
        let public = Config {
            public: true,
            ..base.clone()
        };
        assert!(public.checked().is_err());
        let accounts = Config {
            accounts: Some(true),
            ..base.clone()
        };
        assert!(accounts.checked().is_err());
        let with = Config {
            hub: Some("https://M.example/".into()),
            ..base.clone()
        };
        let with = with.checked().unwrap();
        assert_eq!(with.accounts_at(), Some("https://m.example"));
        let offline = Config {
            accounts: Some(false),
            ..with
        };
        assert_eq!(offline.accounts_at(), None);
        let plain = Config {
            hub: Some("http://m.example".into()),
            ..base
        };
        assert!(plain.checked().is_err());
    }
}
