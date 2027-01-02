//! What players ask for in the chat: `/help` and the rest. (Ops' commands
//! are in `admin.rs`.)

use brickstead_common::protocol::ServerMsg;
use brickstead_common::season::{SEASON, Season};
use brickstead_common::weather::{Forced, Weather};
use brickstead_worldgen::realms;
use brickstead_worldgen::weather;

use crate::admin::By;
use crate::{FORCED_SECS, Server, TICK_HZ, help};

impl Server {
    /// Carry out a chat command from client `i`.
    pub(crate) fn command(&mut self, i: usize, command: &str) {
        let name = self.clients[i].name.clone();
        let op = self.may_run(i);
        let mut words = command.split_whitespace();
        let reply = match (words.next(), words.next()) {
            (Some("help"), None) => help::list(op),
            (Some("help"), Some(name)) => {
                help::about(name, op).unwrap_or_else(|| help::unknown(name, op))
            }
            (Some("who"), _) => self.who(),
            (Some("pet" | "pets"), first) => {
                let args: Vec<&str> = first.into_iter().chain(words).collect();
                self.fauna.pet_command(self.clients[i].id, &args)
            }
            (Some("animal"), _) if !op => "only ops can call up animals".into(),
            (Some("animal"), what) => {
                let what: Vec<&str> = what.into_iter().chain(words).collect();
                let now = self.fauna_now();
                self.fauna.summon(self.clients[i].id, &what.join(" "), now)
            }
            (Some("rule" | "rules"), first) => {
                let args: Vec<&str> = first.into_iter().chain(words).collect();
                self.rule(op.then_some(name.as_str()), &args)
            }
            (Some("gamemode"), mode) if !op => self.choose_mode(i, mode),
            (Some("find"), what) => self.find(i, what),
            (Some("time" | "weather" | "season"), Some(_)) if !op => {
                "only ops can change that: ask one, or whoever runs the server".into()
            }
            (Some("time"), None) => {
                let minutes = (self.day() * 24.0 * 60.0) as u32;
                format!("it is {:02}:{:02}", minutes / 60, minutes % 60)
            }
            (Some("time"), Some(when)) => {
                let to = match when {
                    "midnight" => Some(0.0),
                    "dawn" => Some(0.25),
                    "noon" => Some(0.5),
                    "dusk" => Some(0.75),
                    n => n.parse::<f64>().ok().filter(|d| (0.0..=1.0).contains(d)),
                };
                match to {
                    Some(to) => {
                        self.day_shift += to - self.day();
                        self.send_day();
                        self.chat(format!("{name} set the time to {when}"));
                        return;
                    }
                    None => help::usage("time"),
                }
            }
            (Some("season"), _) if !self.rules.seasons => {
                "this world has no seasons (/rule seasons on)".into()
            }
            (Some("season"), None) => {
                let left = SEASON - self.days().rem_euclid(SEASON);
                format!(
                    "it is {}, for {left:.1} more days",
                    Season::at(self.days()).name()
                )
            }
            (Some("season"), Some(which)) => match Season::by_name(which) {
                Some(s) => {
                    self.day_shift += s.after(self.days());
                    self.send_day();
                    self.chat(format!("{name} made it {}", s.name()));
                    return;
                }
                None => help::usage("season"),
            },
            (Some("weather"), None) => {
                let at = self.clients[i].pos.unwrap_or_default();
                if realms::weather(at.y) < 0.5 {
                    let forced = self.forced.map(|f| f.0);
                    let secs = self.weather_secs();
                    match weather::depths(self.seed, at.x, at.z, secs, forced) {
                        _ if realms::depth(at.y).1 < 0.5 => "there's no weather here".into(),
                        (fire, _) if fire > 0.4 => "the weather here is firestorm".into(),
                        (_, ash) if ash > 0.4 => "ash is falling here".into(),
                        _ => "it's quiet here, for down here".into(),
                    }
                } else {
                    let (secs, forced) = (self.weather_secs(), self.forced.map(|f| f.0));
                    let here = weather::told(self.seed, at, secs, &self.year(), forced);
                    match self.told_of_volcanoes(at) {
                        Some(more) => format!("{here}; {more}"),
                        None => here,
                    }
                }
            }
            (Some("weather"), Some("eruption")) => match self.have_erupt(i) {
                Ok(()) => {
                    self.chat(format!("{name} woke the volcano near by"));
                    return;
                }
                Err(why) => why,
            },
            (Some("weather"), Some(kind)) => match Weather::by_name(kind) {
                Some(w) => {
                    // Everywhere, for a while; then as it comes again.
                    let at = self.clients[i].pos.unwrap_or_default();
                    let forced = Forced {
                        kind: w,
                        x: at.x,
                        z: at.z,
                        since: self.weather_secs(),
                    };
                    let secs = match w {
                        // (It takes a while to pass over.)
                        Weather::Hurricane => 2 * FORCED_SECS,
                        _ => FORCED_SECS,
                    };
                    self.forced = Some((forced, self.ticks + secs * TICK_HZ as u64));
                    self.send_weather();
                    self.chat(format!("{name} made the weather {kind} for a while"));
                    let whirls = w.is_local();
                    match self.rules.storms_spare().filter(|_| whirls) {
                        Some(why) => why.into(),
                        None => return,
                    }
                }
                None => help::usage("weather"),
            },
            (Some(other), first) if self.mods.has_command(other) && !help::is_ours(other) => {
                let words: Vec<&str> = first.into_iter().chain(words).collect();
                return self.command_mod(i, other, words.join(" "));
            }
            (Some(other), first) => {
                let args: Vec<&str> = first.into_iter().chain(words).collect();
                let by = By::Client(self.clients[i].id, name);
                let unknown = help::unknown(other, op);
                // Those not ops needn't know which there are.
                if op {
                    self.admin(&by, other, &args).unwrap_or(unknown)
                } else {
                    unknown
                }
            }
            (None, _) => "try /help".into(),
        };
        self.clients[i].send(ServerMsg::Chat(reply));
    }

    /// Where the nearest land of the kind called `what` is from client
    /// `i`; or what there is to ask for.
    pub(crate) fn find(&self, i: usize, what: Option<&str>) -> String {
        use brickstead_worldgen::{Biome, biome, eruption, realms};
        /// The burnt cities, down in the depths.
        const RUINS: &str = "ruins";
        /// The cities up on the islands.
        const HEAVEN: &str = "heaven";
        /// A way into the backrooms, down in the depths.
        const BACKROOMS: &str = "backrooms";
        /// The nearest volcano, and when it erupts.
        const VOLCANO: &str = "volcano";
        let at = self.clients[i].pos.unwrap_or_default();
        use biome::Ocean;
        let volcano = (what == Some(VOLCANO))
            .then(|| eruption::nearest(self.seed, at.x, at.z, 120_000))
            .flatten();
        let sea = Ocean::ALL.into_iter().find(|o| Some(o.name()) == what);
        let (name, found) = if let Some(o) = sea {
            (o.name(), o.nearest(self.seed, at.x, at.z))
        } else if what == Some(RUINS) {
            (RUINS, realms::nearest_ruin(self.seed, at.x, at.z))
        } else if what == Some(VOLCANO) {
            (VOLCANO, volcano.map(|v| (v.x as f64, v.z as f64)))
        } else if what == Some(HEAVEN) {
            (HEAVEN, realms::nearest_city(self.seed, at.x, at.z))
        } else if what == Some(BACKROOMS) {
            let way = realms::rooms::entry_near(self.seed, at.x, at.z);
            (BACKROOMS, way.map(|w| w.door()))
        } else if let Some(want) = what.and_then(Biome::by_name) {
            (want.name(), biome::nearest(self.seed, at.x, at.z, want))
        } else {
            let names: Vec<_> = (Biome::ALL.iter().map(|b| b.name()))
                .chain(Ocean::ALL.iter().map(|o| o.name()))
                .chain([RUINS, HEAVEN, BACKROOMS, VOLCANO])
                .collect();
            let here = Ocean::at(self.seed, at.x, at.z)
                .map_or_else(|| biome::biome(self.seed, at.x, at.z).name(), |o| o.name());
            return format!("this is {here}; /find [{}]", names.join("|"));
        };
        let Some((x, z)) = found else {
            return format!("no {name} anywhere near");
        };
        let (dx, dz) = (x - at.x, z - at.z);
        let far = (dx * dx + dz * dz).sqrt() / 100.0;
        let more = volcano.map_or(String::new(), |v| format!("; it {}", self.told_of(&v)));
        if far < 1.0 {
            return format!("this is {name}{more}");
        }
        // North is along -z.
        let turn = dx.atan2(-dz) / std::f64::consts::FRAC_PI_4;
        const WAYS: [&str; 8] = [
            "north",
            "north-east",
            "east",
            "south-east",
            "south",
            "south-west",
            "west",
            "north-west",
        ];
        let way = WAYS[(turn.round() as i64).rem_euclid(8) as usize];
        format!(
            "{name}: {far:.0} m {way}, at x {:.0}, z {:.0}{more}",
            x / 100.0,
            z / 100.0
        )
    }
}
