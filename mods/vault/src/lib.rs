//! A vault, in survival: `/vault put red 50` puts material or parts by,
//! `/vault get red 50` gives them back, and `/vault` says what's there. Nobody
//! else gets at it, and it isn't dropped by who dies.

use std::collections::BTreeMap;

use brickstead_mod::{Event, Mod, Thing, World};

/// Most kinds of things one has in there.
const KINDS: usize = 64;

/// What somebody has in it.
type Has = BTreeMap<String, u32>;

#[derive(Default)]
struct Vault {
    /// The trades it's still to hear of: whose each is, and what they're told
    /// if it's done.
    asked: BTreeMap<u32, (u64, String)>,
    last: u32,
}

impl Vault {
    fn command(&mut self, world: &mut World, player: u64, words: &str) {
        let mut has = load(world, player);
        let words: Vec<&str> = words.split_whitespace().collect();
        let (puts, what, n) = match words[..] {
            [] => return world.tell(player, listed(&has)),
            [way @ ("put" | "get"), what, n] => (way == "put", what.to_lowercase(), n.parse()),
            _ => return world.tell(player, "/vault, /vault put red 50 or /vault get red 50"),
        };
        let Ok(n @ 1..) = n else {
            return world.tell(player, "how many is that?");
        };
        // (What's saved is as it is after this one: two at once would each
        // leave the other out.)
        if self.asked.values().any(|a| a.0 == player) {
            return world.tell(player, "one thing after another, please");
        }
        if world.colour(&what).is_none() && world.shape(&what).is_none() {
            return world.tell(player, format!("there's no {what}"));
        }
        let was = has.get(&what).copied().unwrap_or(0);
        let is = match puts {
            true => was.checked_add(n),
            false => was.checked_sub(n),
        };
        let Some(is) = is else {
            return world.tell(player, format!("there are {was} {what} in your vault"));
        };
        has.insert(what.clone(), is);
        has.retain(|_, n| *n > 0);
        if has.len() > KINDS {
            return world.tell(player, "there are too many kinds of things in your vault");
        }
        self.last = self.last.wrapping_add(1);
        let done = format!("there are {is} {what} in your vault now");
        self.asked.insert(self.last, (player, done));
        let thing = [Thing::new(&what, n)];
        let trade = match puts {
            true => (&thing[..], &[][..]),
            false => (&[][..], &thing[..]),
        };
        world.trade_and_save(self.last, player, trade, &key(player), written(&has));
    }
}

fn key(player: u64) -> String {
    format!("{player:x}")
}

/// A line for each thing.
fn written(has: &Has) -> String {
    has.iter()
        .map(|(what, n)| format!("{what} {n}\n"))
        .collect()
}

fn load(world: &World, player: u64) -> Has {
    let text = world.load(&key(player)).unwrap_or_default();
    let text = String::from_utf8(text).unwrap_or_default();
    let thing = |l: &str| {
        let (what, n) = l.split_once(' ')?;
        Some((what.to_string(), n.parse().ok()?))
    };
    text.lines().filter_map(thing).collect()
}

fn listed(has: &Has) -> String {
    let all: Vec<_> = has.iter().map(|(what, n)| format!("{n} {what}")).collect();
    match all.is_empty() {
        true => "your vault is empty: /vault put red 50".into(),
        false => format!("in your vault: {}", all.join(", ")),
    }
}

impl Mod for Vault {
    fn start(_: &mut World, _saved_by: &str) -> Self {
        Self::default()
    }

    fn hear(&mut self, world: &mut World, event: Event) {
        match event {
            Event::Command { player, words, .. } => self.command(world, player, &words),
            Event::Traded { tag } => {
                if let Some((player, done)) = self.asked.remove(&tag) {
                    world.tell(player, done);
                }
            }
            Event::Refused { tag, why } => {
                if let Some((player, _)) = self.asked.remove(&tag) {
                    world.tell(player, why);
                }
            }
            _ => {}
        }
    }
}

brickstead_mod::run!(Vault);
