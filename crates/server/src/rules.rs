//! The world's rules (docs/survival.md §1): kept with it, told to players,
//! and changed by `/rule`.

use superbrick_common::protocol::ServerMsg;
use superbrick_common::rules::Rules;

use crate::Server;
use crate::saving::{RULES_FILE, Saves};

/// Those kept in `saves`, if there are any.
pub(crate) fn load(saves: Option<&mut Box<dyn Saves>>) -> Option<Rules> {
    match saves?.load_rules() {
        Ok(text) => Some(Rules::from_text(&String::from_utf8_lossy(&text?))),
        Err(err) => {
            log::error!("reading {RULES_FILE}: {err}");
            Some(Rules::default())
        }
    }
}

impl Server {
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// The rules a new world was made with, for one that has none yet.
    pub fn made_with(&mut self, rules: Rules) {
        if !self.has_rules {
            self.set_rules(rules);
        }
    }

    /// Go by `rules` from here on, and tell everyone.
    pub fn set_rules(&mut self, rules: Rules) {
        if rules == self.rules && self.has_rules {
            return;
        }
        self.has_rules = true;
        let begins = rules.survival() && !self.rules.survival();
        if self.rules.survival() && !rules.survival() {
            self.end_survival();
        }
        self.rules = rules;
        if let Some(saves) = &mut self.saves
            && let Err(err) = saves.save_rules(rules.to_text().as_bytes())
        {
            log::error!("saving {RULES_FILE}: {err}");
        }
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(ServerMsg::Rules(rules));
            }
        }
        if begins {
            self.begin_survival();
        }
    }

    /// `/rule`, by itself, with a rule's name, or to set it too (as `by`,
    /// one who may, asks): what to say back.
    pub(crate) fn rule(&mut self, by: Option<&str>, args: &[&str]) -> String {
        let shown = |r: &Rules, n: &str| Some(format!("{n} is {}", r.get(n)?));
        match (args, by) {
            ([], _) => {
                let all = Rules::NAMES.iter().filter_map(|n| shown(&self.rules, n));
                format!("the rules here: {}", all.collect::<Vec<_>>().join(", "))
            }
            ([name], _) => shown(&self.rules, name)
                .unwrap_or_else(|| format!("the rules are {}", Rules::NAMES.join(", "))),
            (_, None) => "only ops can change the rules".into(),
            ([name, value, ..], Some(by)) => {
                let mut rules = self.rules;
                if let Err(why) = rules.set(name, value) {
                    return format!("{name}: {why}");
                }
                self.set_rules(rules);
                let said = shown(&rules, name).unwrap_or_default();
                self.chat(format!("{by} changed the rules: {said}"));
                said
            }
        }
    }
}
