//! The servers listed: those we know and those near by, or the public ones.

use brickstead_common::auth::{self, CertHash, Key as ServerKey};
use brickstead_common::hub::Listed;

use super::Menu;
use crate::net::online::{self, Health};

/// A server in the list.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub(super) name: String,
    pub(super) address: String,
    pub(super) key: Option<ServerKey>,
    pub(super) cert: Option<CertHash>,
    /// Which of the saved ones it is, if any.
    pub(super) saved: Option<usize>,
    /// On the local network.
    pub(super) near: bool,
    /// How it is, if asked.
    pub(super) health: Option<Health>,
    /// The hub says it's one of its own.
    pub(super) official: bool,
    /// What the public list says, for one from there.
    pub(super) listed: Option<Listed>,
}

impl Row {
    /// What tells it from the others: its key, wherever it is, or else its
    /// address.
    pub(super) fn id(&self) -> (String, Option<ServerKey>) {
        match self.key {
            Some(key) => (String::new(), Some(key)),
            None => (self.address.clone(), None),
        }
    }

    /// What's at the right of its row.
    pub(super) fn state(&self) -> String {
        let full = |n: u16, max: u16| format!("{n}/{max}");
        match (&self.listed, &self.health) {
            (Some(l), _) if l.protocol != auth::PROTOCOL => "other version".into(),
            (Some(l), _) => full(l.players, l.max_players),
            (
                None,
                Some(Health::Up {
                    players,
                    max_players,
                    millis,
                    ..
                }),
            ) => format!("{} {millis}ms", full(*players, *max_players)),
            (None, Some(Health::Down(_))) => "offline".into(),
            (None, Some(Health::Asking)) => "...".into(),
            (None, None) => String::new(),
        }
    }

    /// What's said about it when it's picked.
    pub(super) fn about(&self) -> String {
        let place = if self.near {
            format!("{} on the local network.", self.address)
        } else {
            format!("{}.", self.address)
        };
        let place = match self.official {
            true => format!("An official server. {place}"),
            false => place,
        };
        let (description, needs, rules) = match (&self.listed, &self.health) {
            (Some(l), _) => (
                l.description.as_str(),
                (l.accounts, l.password),
                l.rules.as_str(),
            ),
            (
                None,
                Some(Health::Up {
                    description,
                    accounts,
                    password,
                    rules,
                    ..
                }),
            ) => (description.as_str(), (*accounts, *password), rules.as_str()),
            (None, Some(Health::Down(why))) => return format!("{place} Offline: {why}"),
            _ => ("", (false, false), ""),
        };
        let needs = match needs {
            (true, true) => " Needs an account and has a password.",
            (true, false) => " Needs an account.",
            (false, true) => " Has a password.",
            (false, false) => "",
        };
        // As a sentence of its own.
        let mut rules = rules.to_string();
        if let Some(first) = rules.get_mut(..1) {
            first.make_ascii_uppercase();
            rules.insert(0, ' ');
            rules.push('.');
        }
        format!("{place}{rules}{needs} {description}")
    }
}

impl Menu {
    pub(super) fn public_rows(&self) -> Vec<Row> {
        let Some(Ok(list)) = self.online.public() else {
            return Vec::new();
        };
        list.into_iter()
            .map(|l| Row {
                name: l.name.clone(),
                address: l.address.clone(),
                key: Some(l.key),
                cert: Some(l.cert),
                saved: self.saved.iter().position(|s| s.key() == Some(l.key)),
                near: false,
                health: None,
                official: l.official,
                listed: Some(l),
            })
            .collect()
    }

    /// The servers saved, wherever they are now, then those nearby that
    /// aren't.
    pub(super) fn own_rows(&mut self) -> Vec<Row> {
        let near = self.online.near();
        let public = match self.online.public() {
            Some(Ok(list)) => list,
            _ => Vec::new(),
        };
        let official =
            |key: Option<ServerKey>| public.iter().any(|l| l.official && Some(l.key) == key);
        let mut rows = Vec::new();
        for (i, s) in self.saved.iter().enumerate() {
            let now = s
                .key()
                .and_then(|k| online::whereabouts(&k, &near, &public));
            let (address, cert) = now.unwrap_or_else(|| (s.address.clone(), s.cert()));
            rows.push(Row {
                name: s.name.clone(),
                near: near.iter().any(|n| Some(n.key) == s.key()),
                health: self.online.health(&address, s.key()),
                address,
                key: s.key(),
                cert,
                saved: Some(i),
                official: official(s.key()),
                listed: None,
            });
        }
        for n in near {
            if !self.saved.iter().any(|s| s.key() == Some(n.key)) {
                rows.push(Row {
                    name: n.name,
                    health: self.online.health(&n.address, Some(n.key)),
                    address: n.address,
                    key: Some(n.key),
                    cert: None,
                    saved: None,
                    near: true,
                    official: official(Some(n.key)),
                    listed: None,
                });
            }
        }
        rows
    }
}
