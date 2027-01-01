//! A world's rules: what kind of game it is, and what can be hurt or
//! broken there (docs/survival.md §1). Written and read by name, in the
//! world's own file, a server's settings and `/rule`.

/// Something with a few values, each with a name.
macro_rules! choice {
    ($(#[$about:meta])* $name:ident { $($(#[$doc:meta])* $value:ident = $text:literal),+ $(,)? }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
        pub enum $name { $($(#[$doc])* $value),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$value),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$value => $text),+ }
            }

            pub fn by_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|v| v.name() == name)
            }
        }
    };
}

choice! {
    Mode {
        /// Flying, everything to build with, and nothing hurts.
        Creative = "creative",
        Survival = "survival",
        /// Flying about to look, unseen by who plays, and touching nothing:
        /// a player's own mode, never a world's.
        Spectator = "spectator",
    }
}

impl Mode {
    /// Those a world can have.
    pub const OF_WORLDS: &[Self] = &[Self::Creative, Self::Survival];

    /// The one a world has that's called `name`.
    pub fn of_world(name: &str) -> Option<Self> {
        Self::by_name(name).filter(|m| Self::OF_WORLDS.contains(m))
    }
}

choice! {
    /// What crashes, or foes, break of what stands in the world.
    Crashes {
        Nothing = "nothing",
        /// What players built.
        Builds = "builds",
        /// The land too, but for bedrock.
        Everything = "everything",
    }
}

choice! {
    /// What tornadoes and hurricanes do.
    Storms {
        Off = "off",
        Push = "push",
        /// They break things too, as far as `Crashes` lets them.
        Damage = "damage",
    }
}

choice! {
    /// What volcanoes do that erupt (docs/tech-design.md).
    Eruptions {
        /// They only smoke.
        Off = "off",
        /// Lava runs and goes cold, but not by what's built.
        Spare = "spare",
        /// Lava and rocks break what's built.
        Damage = "damage",
    }
}

choice! {
    /// What becomes of a bag when its owner dies.
    Death {
        Keep = "keep",
        Drop = "drop",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Rules {
    pub mode: Mode,
    /// Whether machines come apart when hit hard.
    pub breaking: bool,
    /// How much more than usual their joints hold, and builds'.
    pub toughness: f32,
    /// Whether builds break under their own weight, where they jut out too
    /// far; `toughness` says how far that is.
    pub collapse: bool,
    pub crashes: Crashes,
    pub storms: Storms,
    pub eruptions: Eruptions,
    pub death: Death,
    /// Whether players can hurt each other.
    pub fighting: bool,
    /// Whether there are seasons (`season`), or it's always summer.
    pub seasons: bool,
    /// Whether there are foes: in survival only, as nothing hurts in a
    /// creative world.
    pub hostiles: bool,
    /// What foes break of what stands in the world.
    pub ravages: Crashes,
    /// Whether there are more and stronger foes the further out one goes, on
    /// the land too, and better to be found there; without it, as many and
    /// as strong everywhere, in hell and the sky alone.
    pub danger: bool,
    /// Whether everybody may be a spectator, or only ops.
    pub spectating: bool,
    /// Whether everybody's told when somebody reaches one of the big goals
    /// (`goals.rs`).
    pub cheers: bool,
}

const TOUGHNESS: std::ops::RangeInclusive<f32> = 0.25..=4.0;

impl Default for Rules {
    /// Those of a world that doesn't say: one from before there were any.
    fn default() -> Self {
        Self {
            mode: Mode::Creative,
            breaking: false,
            toughness: 1.0,
            collapse: false,
            crashes: Crashes::Nothing,
            storms: Storms::Push,
            eruptions: Eruptions::Spare,
            death: Death::Keep,
            fighting: false,
            seasons: true,
            hostiles: false,
            ravages: Crashes::Nothing,
            danger: false,
            spectating: false,
            cheers: true,
        }
    }
}

fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> String {
    let all: Vec<_> = all.iter().map(|v| name(*v)).collect();
    all.join(", ")
}

fn switch(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The most letters the server list keeps of [`Rules::told`].
pub const TOLD_MAX: usize = 80;

impl Rules {
    pub const NAMES: [&str; 15] = [
        "mode",
        "breaking",
        "toughness",
        "collapse",
        "crashes",
        "storms",
        "eruptions",
        "death",
        "fighting",
        "seasons",
        "hostiles",
        "ravages",
        "danger",
        "spectating",
        "cheers",
    ];

    /// Those a new world of this mode starts with.
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            breaking: true,
            collapse: mode == Mode::Survival,
            hostiles: mode == Mode::Survival,
            danger: mode == Mode::Survival,
            ..Self::default()
        }
    }

    /// What somebody looking for a server wants to know of them, in short.
    pub fn told(&self) -> String {
        let mut out = self.mode.name().to_string();
        let ravaged = self.foes() && self.ravages != Crashes::Nothing;
        let broken = self.storms_break() || self.eruptions == Eruptions::Damage;
        if self.crashes != Crashes::Nothing || broken || ravaged {
            out += ", builds can be damaged";
        }
        if self.survival() && self.fighting {
            out += ", players can fight";
        }
        if self.foes() {
            out += ", hostiles";
        }
        if self.wilds() {
            out += ", harder far out";
        }
        out
    }

    /// Whether storms break what's built. (The land itself only if `crashes`
    /// has everything break.)
    pub fn storms_break(&self) -> bool {
        self.storms == Storms::Damage
    }

    /// Why storms break nothing here, and what would have them do so: for
    /// those who'd wonder.
    pub fn storms_spare(&self) -> Option<&'static str> {
        match self.storms {
            Storms::Off => Some("Storms do nothing here, as the rule storms is off."),
            Storms::Push => Some("Storms break nothing here: that takes the rule storms (damage)."),
            Storms::Damage => None,
        }
    }

    /// Whether there are any that mean harm.
    pub fn foes(&self) -> bool {
        self.survival() && self.hostiles
    }

    /// Whether it's more dangerous the further out one goes. (Not without
    /// foes: there's nothing to fear then.)
    pub fn wilds(&self) -> bool {
        self.foes() && self.danger
    }

    pub fn spectator(&self) -> bool {
        self.mode == Mode::Spectator
    }

    pub fn survival(&self) -> bool {
        self.mode == Mode::Survival
    }

    pub fn get(&self, name: &str) -> Option<String> {
        Some(match name {
            "mode" => self.mode.name().into(),
            "breaking" => switch(self.breaking).into(),
            "toughness" => self.toughness.to_string(),
            "collapse" => switch(self.collapse).into(),
            "crashes" => self.crashes.name().into(),
            "storms" => self.storms.name().into(),
            "eruptions" => self.eruptions.name().into(),
            "death" => self.death.name().into(),
            "fighting" => switch(self.fighting).into(),
            "seasons" => switch(self.seasons).into(),
            "hostiles" => switch(self.hostiles).into(),
            "ravages" => self.ravages.name().into(),
            "danger" => switch(self.danger).into(),
            "spectating" => switch(self.spectating).into(),
            "cheers" => switch(self.cheers).into(),
            _ => return None,
        })
    }

    /// Set one; the error says what it could have been.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        fn pick<T: Copy>(
            to: &mut T,
            found: Option<T>,
            all: &[T],
            name: fn(T) -> &'static str,
        ) -> Result<(), String> {
            *to = found.ok_or_else(|| format!("it can be {}", names(all, name)))?;
            Ok(())
        }
        fn flip(to: &mut bool, value: &str) -> Result<(), String> {
            *to = match value {
                "on" | "true" => true,
                "off" | "false" => false,
                _ => return Err("it can be on or off".into()),
            };
            Ok(())
        }
        match name {
            "mode" => pick(
                &mut self.mode,
                Mode::of_world(value),
                Mode::OF_WORLDS,
                Mode::name,
            ),
            "breaking" => flip(&mut self.breaking, value),
            "toughness" => {
                let v = value.parse().ok().filter(|v| TOUGHNESS.contains(v));
                self.toughness = v.ok_or("it can be from 0.25 to 4")?;
                Ok(())
            }
            "collapse" => flip(&mut self.collapse, value),
            "crashes" => pick(
                &mut self.crashes,
                Crashes::by_name(value),
                Crashes::ALL,
                Crashes::name,
            ),
            "storms" => pick(
                &mut self.storms,
                Storms::by_name(value),
                Storms::ALL,
                Storms::name,
            ),
            "eruptions" => pick(
                &mut self.eruptions,
                Eruptions::by_name(value),
                Eruptions::ALL,
                Eruptions::name,
            ),
            "death" => pick(
                &mut self.death,
                Death::by_name(value),
                Death::ALL,
                Death::name,
            ),
            "fighting" => flip(&mut self.fighting, value),
            "seasons" => flip(&mut self.seasons, value),
            "hostiles" => flip(&mut self.hostiles, value),
            "ravages" => pick(
                &mut self.ravages,
                Crashes::by_name(value),
                Crashes::ALL,
                Crashes::name,
            ),
            "danger" => flip(&mut self.danger, value),
            "spectating" => flip(&mut self.spectating, value),
            "cheers" => flip(&mut self.cheers, value),
            _ => Err(format!("the rules are {}", Self::NAMES.join(", "))),
        }
    }

    /// As kept in a world's file: a line each.
    pub fn to_text(&self) -> String {
        let line = |n: &&str| format!("{n}={}\n", self.get(n).expect("a rule"));
        Self::NAMES.iter().map(line).collect()
    }

    /// Those in `text`. A line that isn't one, or can't be read, leaves
    /// that rule as it is by default.
    pub fn from_text(text: &str) -> Self {
        let mut rules = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let _ = rules.set(name.trim(), value.trim());
        }
        rules
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_written_and_read_back() {
        let mut rules = Rules::new(Mode::Survival);
        for (name, value) in [
            ("toughness", "2.5"),
            ("collapse", "off"),
            ("crashes", "everything"),
            ("storms", "damage"),
            ("death", "drop"),
            ("fighting", "on"),
            ("seasons", "off"),
            ("hostiles", "off"),
            ("ravages", "builds"),
            ("danger", "off"),
            ("spectating", "on"),
            ("cheers", "off"),
        ] {
            rules.set(name, value).unwrap();
            assert_eq!(rules.get(name).as_deref(), Some(value));
        }
        assert_eq!(Rules::from_text(&rules.to_text()), rules);
    }

    /// A world from before there were rules stays what it was.
    #[test]
    fn a_world_without_rules_is_creative_and_safe() {
        let old = Rules::from_text("name=Home\nseed=7\n");
        assert_eq!(old, Rules::default());
        assert!(
            !old.collapse && !old.survival() && !old.breaking && old.crashes == Crashes::Nothing
        );
        // Nor does one that's survival get foes it never said it wanted.
        let old = Rules::from_text("mode=survival\nfighting=on\n");
        assert!(!old.foes() && old.ravages == Crashes::Nothing);
        assert!(Rules::new(Mode::Survival).foes() && !Rules::new(Mode::Creative).foes());
        // And one with foes keeps those it has, where it has them.
        let old = Rules::from_text("mode=survival\nhostiles=on\nravages=builds\n");
        assert!(old.foes() && !old.wilds());
        assert!(Rules::new(Mode::Survival).wilds() && !Rules::new(Mode::Creative).wilds());
    }

    #[test]
    fn a_wrong_rule_changes_nothing_and_says_what_goes() {
        let mut rules = Rules::default();
        for (name, value) in [
            ("mode", "hard"),
            ("mode", "spectator"),
            ("toughness", "NaN"),
            ("toughness", "90"),
        ] {
            assert!(rules.set(name, value).unwrap_err().starts_with("it can be"));
        }
        assert!(rules.set("gravity", "0").unwrap_err().contains("fighting"));
        assert_eq!(rules, Rules::default());
    }

    #[test]
    fn the_list_says_what_one_risks_on_a_server() {
        let mut rules = Rules::default();
        assert_eq!(rules.told(), "creative");
        rules.mode = Mode::Survival;
        rules.crashes = Crashes::Everything;
        rules.fighting = true;
        rules.danger = true;
        assert!(!rules.wilds());
        rules.hostiles = true;
        let told = "survival, builds can be damaged, players can fight, hostiles, harder far out";
        // (All there can be to say, and the list has room for it.)
        assert!(told.len() <= TOLD_MAX);
        assert_eq!(rules.told(), told);
    }

    #[test]
    fn storms_break_things_whatever_crashes_do() {
        let mut rules = Rules::default();
        assert!(!rules.storms_break());
        for storms in Storms::ALL {
            for crashes in Crashes::ALL {
                (rules.storms, rules.crashes) = (*storms, *crashes);
                let breaks = *storms == Storms::Damage;
                assert_eq!(rules.storms_break(), breaks);
                assert_eq!(rules.storms_spare().is_none(), breaks);
            }
        }
        (rules.storms, rules.crashes) = (Storms::Damage, Crashes::Nothing);
        assert_eq!(rules.told(), "creative, builds can be damaged");
    }
}
