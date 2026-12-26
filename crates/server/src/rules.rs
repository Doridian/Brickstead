//! The world's rules (docs/survival.md §1): kept with it, told to players,
//! and changed by `/rule`. With them those only the server goes by
//! (`upkeep.rs`).

use brickstead_common::rules::Rules;

use crate::Server;
use crate::saving::{RULES_FILE, Saves};
use crate::upkeep::Upkeep;

/// Those kept in `saves`, if there are any.
pub(crate) fn load(saves: Option<&mut Box<dyn Saves>>) -> Option<(Rules, Upkeep)> {
    match saves?.load_rules() {
        Ok(text) => {
            let text = String::from_utf8_lossy(&text?).into_owned();
            Some((Rules::from_text(&text), Upkeep::from_text(&text)))
        }
        Err(err) => {
            log::error!("reading {RULES_FILE}: {err}");
            Some(Default::default())
        }
    }
}

/// The names of all of them.
fn names() -> impl Iterator<Item = &'static str> {
    Rules::NAMES.into_iter().chain([Upkeep::NAME])
}

/// Set the one called `name`; the error says what's wrong.
pub(crate) fn set(
    rules: &mut Rules,
    upkeep: &mut Upkeep,
    name: &str,
    value: &str,
) -> Result<(), String> {
    if let Some(set) = upkeep.set(name, value) {
        return set;
    }
    if !Rules::NAMES.contains(&name) {
        return Err(format!("the rules are {}", list(names())));
    }
    rules.set(name, value)
}

fn list(all: impl Iterator<Item = impl Into<String>>) -> String {
    all.map(Into::into).collect::<Vec<String>>().join(", ")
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
        self.change_modes(|s| s.rules = rules);
        self.comings += 1;
        self.save_rules();
    }

    fn save_rules(&mut self) {
        let text = self.rules.to_text() + &self.upkeep.to_text();
        if let Some(saves) = &mut self.saves
            && let Err(err) = saves.save_rules(text.as_bytes())
        {
            log::error!("saving {RULES_FILE}: {err}");
        }
    }

    pub fn upkeep(&self) -> Upkeep {
        self.upkeep
    }

    /// Clear away by `upkeep` from here on.
    pub fn set_upkeep(&mut self, upkeep: Upkeep) {
        if upkeep != self.upkeep {
            self.upkeep = upkeep;
            self.has_rules = true;
            self.save_rules();
        }
    }

    /// `/rule`, by itself, with a rule's name, or to set it too (as `by`,
    /// one who may, asks): what to say back.
    pub(crate) fn rule(&mut self, by: Option<&str>, args: &[&str]) -> String {
        let shown = |s: &Self, n: &str| {
            let is = s.rules.get(n).or_else(|| s.upkeep.get(n));
            Some(format!("{n} is {}", is?))
        };
        match (args, by) {
            ([], _) => {
                let all = names().filter_map(|n| shown(self, n));
                format!("the rules here: {}", list(all))
            }
            ([name], _) => {
                shown(self, name).unwrap_or_else(|| format!("the rules are {}", list(names())))
            }
            (_, None) => "only ops can change the rules".into(),
            ([name, value, ..], Some(by)) => {
                let (mut rules, mut upkeep) = (self.rules, self.upkeep);
                if let Err(why) = set(&mut rules, &mut upkeep, name, value) {
                    return format!("{name}: {why}");
                }
                self.set_rules(rules);
                self.set_upkeep(upkeep);
                let said = shown(self, name).unwrap_or_default();
                self.chat(format!("{by} changed the rules: {said}"));
                said
            }
        }
    }
}
