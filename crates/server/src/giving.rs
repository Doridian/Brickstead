//! `/give`: ops put material or parts in a bag, in survival.

use brickstead_common::colour::COLOURS;
use brickstead_common::survival::bag::{Bag, ROOM};

use crate::Server;
use crate::admin::By;

const USAGE: &str = "usage: /give WHAT [HOW MANY] [NAME], as /give metal 48 or /give iron_sword";

impl Server {
    /// `/give`; what to say about it. (The caller has checked `by` may.)
    pub(crate) fn give(&mut self, by: &By, args: &[&str]) -> String {
        let Some(what) = args.first().map(|w| w.to_lowercase()) else {
            return USAGE.into();
        };
        let Ok(n) = args.get(1).map_or(Ok(1), |n| n.parse::<u32>()) else {
            return USAGE.into();
        };
        let n = n.clamp(1, ROOM);
        let to = match args.get(2) {
            Some(name) => self
                .clients
                .iter()
                .position(|c| !c.gone && c.player.is_some() && c.name.eq_ignore_ascii_case(name)),
            None => (by.client()).and_then(|id| self.clients.iter().position(|c| c.id == id)),
        };
        let Some(to) = to else {
            return "whom to? /give WHAT HOW MANY NAME, of someone here".into();
        };
        if !self.survives(to) {
            return "they aren't playing survival, and have no bag".into();
        }
        let mut got = Bag::default();
        if let Some(c) = COLOURS.iter().position(|c| c.name == what) {
            got.stuff.insert(c as u16, n);
        } else if self.reg.by_name(&what).is_some() {
            got.parts.insert(what.clone(), n);
        } else {
            return format!("there's no {what}: name a colour or a part");
        }
        self.put_in_bag(to, &mut got);
        let name = &self.clients[to].name;
        log::info!("{} gave {name} {n} {what}", by.name());
        format!("gave {name} {n} {what}")
    }
}
