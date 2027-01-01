//! Goals (docs/progression.md §3): things to do in survival, each leading
//! to the next. The first teach the game, the rest lead outwards, down, up,
//! and into building and machines. None has to be done, nor in any order:
//! one that comes later counts as soon as it's done.
//!
//! The server says what somebody did ([`Feat`]), and [`Progress`] what comes
//! of it.

use std::collections::BTreeMap;

use crate::colour::{self, *};
use crate::fauna::Species;
use crate::shape::Colour;
use crate::survival::bag::Bag;
use crate::survival::gear;
use crate::survival::material::Material;

/// What goals are about; each is a tree of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Branch {
    Start,
    Gear,
    Far,
    Below,
    Above,
    Building,
    Machines,
    /// Only where there are any (`Rules::foes`).
    Foes,
}

pub const BRANCHES: [Branch; 8] = [
    Branch::Start,
    Branch::Gear,
    Branch::Far,
    Branch::Below,
    Branch::Above,
    Branch::Building,
    Branch::Machines,
    Branch::Foes,
];

impl Branch {
    pub fn title(self) -> &'static str {
        match self {
            Branch::Start => "First steps",
            Branch::Gear => "Better gear",
            Branch::Far => "Far and wide",
            Branch::Below => "Down below",
            Branch::Above => "Up above",
            Branch::Building => "Building",
            Branch::Machines => "Machines",
            Branch::Foes => "Foes",
        }
    }
}

/// Somewhere worth getting to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Sea,
    Volcano,
    /// In sight of one that erupts.
    Eruption,
    Cave,
    Deep,
    Hell,
    Ruins,
    /// A sky island, and a city on one.
    Sky,
    Heaven,
    /// Near a sky whale.
    Whale,
    /// Out in a thunderstorm.
    Storm,
    /// Where nothing weighs anything, over the islands.
    Space,
    /// Under hell, and ten storeys down in there.
    Backrooms,
    FarDown,
}

/// So many pieces make a plan worth a goal.
const A_PLAN: u32 = 10;

/// What somebody did, or where they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Feat<'a> {
    Mined(Colour),
    /// A piece built by hand.
    Built {
        shape: &'a str,
        colour: Colour,
    },
    /// A part made, by its name.
    Made(&'a str),
    /// A bed's theirs.
    Rested,
    /// An animal had a word.
    Greeted,
    Switched,
    /// So many metres in what they drive: through the air, by jet.
    Drove {
        metres: u32,
        air: bool,
        jet: bool,
    },
    Glided(u32),
    /// So many metres from where the world begins.
    Away(u32),
    /// In a biome, by its place among them all.
    Biome(u8),
    At(Place),
    /// Something built stands so many metres over the land.
    Tall(u32),
    /// A plan was built, of so many bricks.
    PlanBuilt(u32),
    /// A foe beaten, and how strong a one of its kind (0 the usual).
    Beat(Species, u8),
    /// The danger of where they are.
    Danger(u8),
}

/// What it takes: how often, or how much, is in [`Goal::many`].
#[derive(Clone, Copy, Debug)]
enum What {
    Mine(fn(Colour) -> bool),
    /// Any piece built, or one whose name starts so.
    Build,
    BuildOf(&'static [&'static str]),
    /// Pieces in so many different colours.
    Colours,
    /// A part made or built, by what its name starts with.
    Have(&'static [&'static str]),
    /// All three of a grade.
    Set(u8),
    Rest,
    Greet,
    Switch,
    Drive,
    Fly,
    Jet,
    Glide,
    Away,
    Biomes,
    At(Place),
    Tall,
    Plan,
    Beat(Option<Species>),
    /// One stronger than usual.
    BeatStrong,
    Danger,
}

#[derive(Debug)]
pub struct Goal {
    /// What it's saved by, for good.
    pub name: &'static str,
    pub title: &'static str,
    /// What to do, and how if that isn't plain.
    pub how: &'static str,
    pub branch: Branch,
    /// The one it comes after on the tree, of the same branch.
    pub after: Option<&'static str>,
    what: What,
    pub many: u32,
    pub stuff: &'static [(Colour, u32)],
    pub parts: &'static [(&'static str, u32)],
    /// Others are told of it.
    pub big: bool,
    /// The piece it's shown as.
    pub icon: (&'static str, Colour),
}

const fn goal(
    branch: Branch,
    after: Option<&'static str>,
    (name, title, how): (&'static str, &'static str, &'static str),
    (what, many): (What, u32),
    icon: (&'static str, Colour),
) -> Goal {
    Goal {
        name,
        title,
        how,
        branch,
        after,
        what,
        many,
        stuff: &[],
        parts: &[],
        big: false,
        icon,
    }
}

impl Goal {
    const fn stuff(mut self, stuff: &'static [(Colour, u32)]) -> Self {
        self.stuff = stuff;
        self
    }

    const fn parts(mut self, parts: &'static [(&'static str, u32)]) -> Self {
        self.parts = parts;
        self
    }

    const fn big(mut self) -> Self {
        self.big = true;
        self
    }

    /// What's given for it.
    pub fn gift(&self) -> Bag {
        Bag {
            stuff: self.stuff.iter().map(|&(c, n)| (c.0, n)).collect(),
            parts: (self.parts.iter())
                .map(|&(p, n)| (p.to_string(), n))
                .collect(),
        }
    }
}

fn wood(c: Colour) -> bool {
    Material::of(c) == Material::Wood
}

fn rock(c: Colour) -> bool {
    matches!(
        Material::of(c),
        Material::Stone | Material::DeepStone | Material::HardStone
    )
}

fn iron(c: Colour) -> bool {
    c == IRON_ORE
}

fn gold(c: Colour) -> bool {
    c == GOLD_ORE
}

fn obsidian(c: Colour) -> bool {
    c == OBSIDIAN
}

const HEARTSTONE: &str = crate::survival::bag::HEARTSTONE;

/// All of them: those of a branch together, each after the one it follows.
/// (Their numbers are only for the wire: they're saved by name.)
#[rustfmt::skip]
pub static GOALS: &[Goal] = {
    use Branch::*;
    use What::*;
    &[
        goal(Start, None, ("wood", "Timber", "Mine 5 pieces of wood: hold the left button (or Break) on a tree."), (Mine(wood), 5), ("trunk_2x2", BARK)),
        goal(Start, Some("wood"), ("build", "Brick by brick", "Build 20 pieces. What you mine is what you build with."), (Build, 20), ("brick_2x4", PLANKS)).stuff(&[(RED, 240), (WHITE, 240), (YELLOW, 120)]),
        goal(Start, Some("wood"), ("torch", "Light in the dark", "Make a torch on the Make page: it takes one wood."), (Have(&["torch"]), 1), ("torch", DARK_GREY)).parts(&[("torch", 6)]),
        goal(Start, Some("build"), ("bed", "A bed of one's own", "Build a bed, look at it and use it: you'll get up there if you die."), (Rest, 1), ("bed_2x6", RED)).stuff(&[(GLASS, 96)]),
        goal(Start, Some("torch"), ("stone", "Down to the rock", "Mine 25 pieces of stone."), (Mine(rock), 25), ("brick_2x4", ROCK)).parts(&[("compass", 1)]),
        goal(Start, Some("stone"), ("iron", "Something shiny", "Find iron ore in a cave's walls, and mine it: there's metal and copper in it."), (Mine(iron), 1), ("brick_2x2", IRON_ORE)).stuff(&[(METAL, 24)]),
        goal(Start, Some("bed"), ("friend", "Making friends", "Use an animal near by to give it something to eat: some come to stay."), (Greet, 1), ("fern", LEAF)),

        goal(Gear, None, ("iron_tools", "Better tools", "Make iron tools on the Make page. They're used by themselves."), (Have(&["iron_tools"]), 1), ("iron_tools", METAL)).stuff(&[(METAL, 24)]),
        goal(Gear, Some("iron_tools"), ("iron_set", "Clad in iron", "Have iron tools, an iron sword and iron armour."), (Set(1), 3), ("iron_armour", METAL)).stuff(&[(GOLD, 16)]),
        goal(Gear, Some("iron_set"), ("crystal_tools", "A finer edge", "Make crystal tools: crystals of any colour do."), (Have(&["crystal_tools"]), 1), ("crystal_tools", METAL)).stuff(&[(CRYSTAL_BLUE, 48)]),
        goal(Gear, Some("crystal_tools"), ("crystal_set", "Glittering", "Have all three of crystal."), (Set(2), 3), ("crystal_armour", METAL)).stuff(&[(GOLD, 48)]),
        goal(Gear, Some("crystal_set"), ("obsidian_set", "Forged in fire", "Have all three of obsidian."), (Set(3), 3), ("obsidian_armour", METAL)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Gear, Some("obsidian_set"), ("heartstone_set", "Heart of stone", "Have all three of heartstone."), (Set(4), 3), ("heartstone_armour", METAL)).stuff(&[(GOLD, 480)]).big(),

        goal(Far, None, ("away_1", "Out of sight", "Get 500 m from where the world begins."), (Away, 500), ("compass", DARK_GREY)).parts(&[("glider", 1)]),
        goal(Far, Some("away_1"), ("away_2", "Beyond the hills", "Get 2500 m from where the world begins."), (Away, 2500), ("wheel", BLACK)).stuff(&[(GOLD, 32)]),
        goal(Far, Some("away_2"), ("away_3", "The far lands", "Get 10 km from where the world begins."), (Away, 10_000), ("jet_engine", LIGHT_GREY)).parts(&[(HEARTSTONE, 2)]).big(),
        goal(Far, Some("away_1"), ("biomes_1", "A change of scene", "See 4 kinds of land."), (Biomes, 4), ("cactus_2x2", CACTUS)).stuff(&[(METAL, 48)]),
        goal(Far, Some("biomes_1"), ("biomes_2", "Well travelled", "See 9 kinds of land."), (Biomes, 9), ("palm_leaf", LEAF)).stuff(&[(GOLD, 48)]),
        goal(Far, Some("biomes_2"), ("biomes_3", "All there is", "See every kind of land: 15 in all, the city among them."), (Biomes, 15), ("dome_4x4", MEDIUM_BLUE)).parts(&[(HEARTSTONE, 2)]).big(),
        goal(Far, Some("away_1"), ("sea", "The open sea", "Get out on the sea."), (At(Place::Sea), 1), ("coral_fan", CORAL)).stuff(&[(GLASS, 96)]),
        goal(Far, Some("sea"), ("storm", "Weathering it", "Be out in a thunderstorm."), (At(Place::Storm), 1), ("daylight_sensor", DARK_GREY)).stuff(&[(COPPER, 48)]),
        goal(Far, Some("storm"), ("volcano", "Playing with fire", "Climb a volcano up to its crater."), (At(Place::Volcano), 1), ("cone_2x2", BASALT)).stuff(&[(OBSIDIAN, 120)]),
        goal(Far, Some("volcano"), ("eruption", "Front row", "See a volcano erupt from near by: /find volcano says when it does."), (At(Place::Eruption), 1), ("brick_2x2", LAVA_CRUST)).parts(&[(HEARTSTONE, 1)]),

        goal(Below, None, ("cave", "Underground", "Get 20 m below the land."), (At(Place::Cave), 1), ("stalagmite_2x2", ROCK)).parts(&[("flashlight", 1)]),
        goal(Below, Some("cave"), ("gold", "Gold rush", "Mine 5 pieces of gold ore."), (Mine(gold), 5), ("gold_bar", GOLD)).stuff(&[(METAL, 48)]),
        goal(Below, Some("cave"), ("crystals", "It glows", "Mine 5 crystals. They grow in deep caves and magic woods."), (Mine(colour::is_crystal), 5), ("crystal_2x2", CRYSTAL_AMETHYST)).stuff(&[(LAMP, 48)]),
        goal(Below, Some("crystals"), ("deep", "The hard rock", "Get down into the deep, under all the caves: dig, or find a way."), (At(Place::Deep), 1), ("brick_2x2", DEEP_ROCK)).stuff(&[(CRYSTAL_RUBY, 72)]),
        goal(Below, Some("deep"), ("hell", "The bottom of everything", "Get down to hell, under the deep."), (At(Place::Hell), 1), ("brick_2x2", MAGMA)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Below, Some("hell"), ("ruins", "Burnt streets", "Find one of hell's ruined cities."), (At(Place::Ruins), 1), ("rebar_bent", RUST)).parts(&[(HEARTSTONE, 1)]),
        goal(Below, Some("hell"), ("obsidian", "Black glass", "Mine 20 pieces of obsidian: volcanoes have it too."), (Mine(obsidian), 20), ("brick_2x2", OBSIDIAN)).stuff(&[(MAGMA, 96)]),
        goal(Below, Some("hell"), ("backrooms", "Under the bottom", "There are small yellow houses in hell. Go in, and down the stairs."), (At(Place::Backrooms), 1), ("brick_2x2", WALLPAPER)).parts(&[("flashlight", 1), (HEARTSTONE, 1)]).big(),
        goal(Below, Some("backrooms"), ("far_down", "No way this goes on", "Get ten storeys down in the backrooms. Keep to the light."), (At(Place::FarDown), 1), ("brick_2x2", POOL_TILE)).stuff(&[(GOLD, 96)]).parts(&[(HEARTSTONE, 1)]),

        goal(Above, None, ("glide", "Free fall", "Glide 200 m in all: take a glider in hand and jump off something high."), (Glide, 200), ("glider", ORANGE)).stuff(&[(METAL, 48)]),
        goal(Above, Some("glide"), ("fly", "Off the ground", "Fly 500 m in something you drive."), (Fly, 500), ("propeller", LIGHT_GREY)).parts(&[("motor", 2)]),
        goal(Above, Some("fly"), ("jet", "Full throttle", "Fly 5 km by jet."), (Jet, 5000), ("jet_engine", LIGHT_GREY)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Above, Some("fly"), ("sky", "Over the clouds", "Set foot on a sky island, far above the clouds."), (At(Place::Sky), 1), ("brick_2x2", LAVENDER)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Above, Some("sky"), ("heaven", "White and gold", "Find a heavenly city."), (At(Place::Heaven), 1), ("cone_1x1", GOLD)).stuff(&[(GOLD, 96)]),
        goal(Above, Some("sky"), ("whale", "Sky whales", "Get near a whale between the islands."), (At(Place::Whale), 1), ("round_brick_2x2", MEDIUM_BLUE)).parts(&[(HEARTSTONE, 1)]),
        goal(Above, Some("sky"), ("space", "Weightless", "Fly on up from the sky islands, till nothing weighs anything."), (At(Place::Space), 1), ("brick_2x2", METAL)).parts(&[(HEARTSTONE, 1)]).big(),

        goal(Building, None, ("bricks_1", "A start", "Build 200 pieces."), (Build, 200), ("brick_2x2", RED)).stuff(&[(BLUE, 240), (GREEN, 240)]),
        goal(Building, Some("bricks_1"), ("bricks_2", "Builder", "Build 2000 pieces."), (Build, 2000), ("brick_2x4", RED)).stuff(&[(GLASS, 480), (GOLD, 96)]),
        goal(Building, Some("bricks_2"), ("bricks_3", "Master builder", "Build 10000 pieces."), (Build, 10_000), ("brick_2x6", GOLD)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Building, Some("bricks_1"), ("colours", "Colourful", "Build in 12 colours."), (Colours, 12), ("tulip", YELLOW)).stuff(&[(MAGENTA, 120), (LIME, 120), (TEAL, 120)]),
        goal(Building, Some("bricks_1"), ("tower_1", "Up and up", "Build something that stands 20 m over the land."), (Tall, 20), ("round_brick_2x2", TAN)).stuff(&[(LIGHT_GREY, 480)]),
        goal(Building, Some("tower_1"), ("tower_2", "Touching the clouds", "Build something that stands 100 m over the land."), (Tall, 100), ("cone_4x4", LIGHT_GREY)).stuff(&[(GOLD, 96)]).big(),
        goal(Building, Some("colours"), ("plan", "By the book", "Have a plan of 10 pieces or more, from your library or copied, set down and built."), (Plan, 1), ("tile_2x2", MEDIUM_BLUE)).stuff(&[(WHITE, 480)]),

        goal(Machines, None, ("switch", "On and off", "Build a switch and use it. With a battery and a lamp on it, there's light."), (Switch, 1), ("switch_off", DARK_GREY)).stuff(&[(COPPER, 48), (LAMP, 24)]),
        goal(Machines, Some("switch"), ("power", "Sunshine", "Build a solar panel."), (BuildOf(&["solar_"]), 1), ("solar_panel_2x2", DARK_BLUE)).parts(&[("battery_2x2", 1)]),
        goal(Machines, Some("power"), ("logic", "It thinks", "Build 5 logic gates."), (BuildOf(&["gate_"]), 5), ("gate_and", DARK_GREY)).stuff(&[(COPPER, 48), (GOLD, 24)]),
        goal(Machines, Some("switch"), ("motor", "It turns", "Build a motor."), (BuildOf(&["motor"]), 1), ("motor", DARK_GREY)).parts(&[("axle_2", 4)]),
        goal(Machines, Some("motor"), ("wheels", "Four of them", "Build 4 wheels."), (BuildOf(&["wheel", "small_wheels"]), 4), ("wheel", BLACK)).parts(&[("motor", 1)]),
        goal(Machines, Some("wheels"), ("drive_1", "A drive", "Drive 200 m: build a seat on it, and use that."), (Drive, 200), ("seat_2x2", BLACK)).stuff(&[(METAL, 96)]),
        goal(Machines, Some("drive_1"), ("drive_2", "On the road", "Drive 10 km."), (Drive, 10_000), ("small_wheels", BLACK)).stuff(&[(METAL, 240), (GOLD, 48)]),

        goal(Foes, None, ("foe", "Standing up to it", "Beat a foe. They're in hell, on sky islands and far out on the land."), (Beat(None), 1), ("iron_sword", METAL)).stuff(&[(METAL, 48)]),
        goal(Foes, Some("foe"), ("foes", "Not to be trifled with", "Beat 25 foes."), (Beat(None), 25), ("crystal_sword", METAL)).stuff(&[(GOLD, 96)]),
        goal(Foes, Some("foe"), ("wrecker", "The bigger they are", "Beat a wrecker."), (Beat(Some(Species::Wrecker)), 1), ("brick_2x4", RUST)).parts(&[(HEARTSTONE, 1)]).big(),
        goal(Foes, Some("wrecker"), ("witch", "Spellbreaker", "Beat a witch or a wizard."), (Beat(Some(Species::Witch)), 1), ("cone_2x2", PURPLE)).stuff(&[(CRYSTAL_AMETHYST, 72)]),
        goal(Foes, Some("foes"), ("danger", "Where it's dangerous", "Go where the danger is 3."), (Danger, 3), ("rebar", RUST)).stuff(&[(GOLD, 48)]),
        goal(Foes, Some("danger"), ("danger_most", "As far as it goes", "Go where the danger is 5, the most there is."), (Danger, 5), ("obsidian_sword", METAL)).parts(&[(HEARTSTONE, 2)]).big(),
        goal(Foes, Some("danger"), ("strong", "One of the strong ones", "Beat a hardened or a dread foe: they wear a crest or a crown."), (BeatStrong, 1), ("heartstone_sword", METAL)).parts(&[(HEARTSTONE, 1)]).big(),
    ]
};

/// Kept instead of how far it's got.
const DONE: u32 = u32::MAX;

/// What a feat does for a goal.
enum Counts {
    /// So much more; at least so much; or one of several, by number.
    More(u32),
    Most(u32),
    One(u8),
}

impl What {
    /// What `feat` does for it, if anything.
    fn counts(self, feat: &Feat) -> Option<Counts> {
        let once = |yes: bool| yes.then_some(Counts::More(1));
        let starts = |all: &[&str], name: &str| all.iter().any(|a| name.starts_with(a));
        match (self, *feat) {
            (What::Mine(of), Feat::Mined(c)) => once(of(c)),
            (What::Build, Feat::Built { .. }) => once(true),
            (What::BuildOf(all) | What::Have(all), Feat::Built { shape, .. }) => {
                once(starts(all, shape))
            }
            (What::Have(all), Feat::Made(name)) => once(starts(all, name)),
            // (More colours than there are bits: they share, which only a
            // few of them mind.)
            (What::Colours, Feat::Built { colour, .. }) => Some(Counts::One((colour.0 % 31) as u8)),
            (What::Set(grade), Feat::Made(name)) => {
                let (piece, of) = gear::of(name)?;
                (of == grade).then_some(Counts::One(piece as u8))
            }
            (What::Rest, Feat::Rested)
            | (What::Greet, Feat::Greeted)
            | (What::Switch, Feat::Switched) => once(true),
            (What::Plan, Feat::PlanBuilt(n)) => once(n >= A_PLAN),
            (What::Drive, Feat::Drove { metres, air, .. }) => {
                (!air).then_some(Counts::More(metres))
            }
            (What::Fly, Feat::Drove { metres, air, .. }) => air.then_some(Counts::More(metres)),
            (What::Jet, Feat::Drove { metres, air, jet }) => {
                (air && jet).then_some(Counts::More(metres))
            }
            (What::Glide, Feat::Glided(m)) => Some(Counts::More(m)),
            (What::Away, Feat::Away(m)) | (What::Tall, Feat::Tall(m)) => Some(Counts::Most(m)),
            (What::Biomes, Feat::Biome(b)) => Some(Counts::One(b)),
            (What::At(a), Feat::At(b)) => once(a == b),
            (What::Beat(None), Feat::Beat(..)) => once(true),
            (What::Beat(Some(a)), Feat::Beat(b, _)) => once(a == b),
            (What::BeatStrong, Feat::Beat(_, grade)) => once(grade > 0),
            (What::Danger, Feat::Danger(d)) => Some(Counts::Most(d as u32)),
            _ => None,
        }
    }
}

/// The number of the goal called `name`.
pub fn by_name(name: &str) -> Option<usize> {
    GOALS.iter().position(|g| g.name == name)
}

/// A goal has got on: which, how it's kept, and whether it's done by that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub goal: usize,
    pub kept: u32,
    pub done: bool,
}

/// How far somebody's got, by goals' names. What's of a later version's
/// goals stays as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress(pub BTreeMap<String, u32>);

impl Progress {
    /// `feat` was done: what's got on by it.
    pub fn did(&mut self, feat: &Feat) -> Vec<Step> {
        let mut out = Vec::new();
        for (goal, g) in GOALS.iter().enumerate() {
            let Some(counts) = g.what.counts(feat) else {
                continue;
            };
            let was = self.0.get(g.name).copied().unwrap_or(0);
            if was == DONE {
                continue;
            }
            let now = match counts {
                Counts::More(n) => was.saturating_add(n).min(g.many),
                Counts::Most(n) => was.max(n).min(g.many),
                Counts::One(k) => was | 1 << k.min(30),
            };
            if now == was {
                continue;
            }
            let done = got(g, now) >= g.many;
            let kept = if done { DONE } else { now };
            self.0.insert(g.name.into(), kept);
            out.push(Step { goal, kept, done });
        }
        out
    }

    /// Whether anything's still to be had from being at `place`.
    pub fn wants(&self, place: Place) -> bool {
        let of = |g: &Goal| matches!(g.what, What::At(p) if p == place);
        GOALS.iter().any(|g| of(g) && !self.is_done(g))
    }

    pub fn is_done(&self, goal: &Goal) -> bool {
        self.0.get(goal.name) == Some(&DONE)
    }

    /// How much of `goal.many` there is.
    pub fn got(&self, goal: &Goal) -> u32 {
        got(goal, self.0.get(goal.name).copied().unwrap_or(0))
    }

    /// What's told of all of it: goals' numbers, with how they're kept.
    pub fn told(&self) -> Vec<(u16, u32)> {
        let one = |(k, g): (usize, &Goal)| Some((k as u16, *self.0.get(g.name)?));
        GOALS.iter().enumerate().filter_map(one).collect()
    }

    /// As it's been told of goal number `k`.
    pub fn hear(&mut self, k: u16, kept: u32) {
        if let Some(g) = GOALS.get(k as usize) {
            self.0.insert(g.name.into(), kept);
        }
    }

    /// Whether the one before it on the tree is done, or there's none.
    pub fn is_open(&self, goal: &Goal) -> bool {
        let before = goal.after.and_then(by_name);
        before.is_none_or(|k| self.is_done(&GOALS[k]))
    }

    /// What to do next: the first that's open, of those there are here.
    pub fn next(&self, foes: bool) -> Option<usize> {
        (GOALS.iter())
            .position(|g| !self.is_done(g) && self.is_open(g) && (foes || g.branch != Branch::Foes))
    }
}

fn got(goal: &Goal, kept: u32) -> u32 {
    match goal.what {
        _ if kept == DONE => goal.many,
        What::Colours | What::Biomes | What::Set(_) => kept.count_ones(),
        _ => kept,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::ShapeRegistry;

    #[test]
    fn the_tree_hangs_together() {
        let reg = ShapeRegistry::builtin();
        assert!((40..=60).contains(&GOALS.len()), "{}", GOALS.len());
        for (k, g) in GOALS.iter().enumerate() {
            assert_eq!(by_name(g.name), Some(k), "{} is there once", g.name);
            if let Some(after) = g.after {
                let before = by_name(after).unwrap_or_else(|| panic!("{after}"));
                assert!(before < k && GOALS[before].branch == g.branch, "{}", g.name);
            }
            assert!(g.many > 0 && !g.how.is_empty());
            assert!(reg.by_name(g.icon.0).is_some(), "{}", g.icon.0);
            for (p, _) in g.parts.iter().filter(|p| p.0 != HEARTSTONE) {
                assert!(reg.by_name(p).is_some(), "{p}");
            }
        }
        for b in BRANCHES {
            let roots = GOALS.iter().filter(|g| g.branch == b && g.after.is_none());
            assert_eq!(roots.count(), 1, "{b:?}");
        }
    }

    /// The best gear can be made where there are no foes to leave any.
    #[test]
    fn far_goals_give_heartstones_enough_without_foes() {
        let all: u32 = (GOALS.iter())
            .filter(|g| g.branch != Branch::Foes)
            .flat_map(|g| g.parts)
            .filter(|p| p.0 == HEARTSTONE)
            .map(|p| p.1)
            .sum();
        assert!(all >= 9, "{all}");
    }

    #[test]
    fn a_goal_is_done_once_and_counts_before_its_turn() {
        let mut p = Progress::default();
        for k in 1..=5 {
            let steps = p.did(&Feat::Mined(BARK));
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].done, k == 5);
        }
        assert!(p.did(&Feat::Mined(BARK)).is_empty());
        assert!(p.did(&Feat::Mined(TURF)).is_empty());
        // Hell first, before any cave.
        let steps = p.did(&Feat::At(Place::Hell));
        assert!(steps.len() == 1 && steps[0].done);
        assert!(!p.wants(Place::Hell) && p.wants(Place::Cave));
        assert_eq!(p.next(true), by_name("build"));
    }

    #[test]
    fn different_ones_count_once_each_and_the_furthest_counts() {
        let mut p = Progress::default();
        let biomes = &GOALS[by_name("biomes_2").unwrap()];
        for b in [0, 3, 3, 14] {
            p.did(&Feat::Biome(b));
        }
        assert_eq!(p.got(biomes), 3);
        p.did(&Feat::Away(400));
        p.did(&Feat::Away(300));
        assert_eq!(p.got(&GOALS[by_name("away_1").unwrap()]), 400);
        p.did(&Feat::Made("iron_sword"));
        p.did(&Feat::Made("iron_tools"));
        let set = &GOALS[by_name("iron_set").unwrap()];
        assert_eq!((p.got(set), p.is_done(set)), (2, false));
        p.did(&Feat::Made("iron_armour"));
        assert!(p.is_done(set) && p.got(set) == 3);
    }

    #[test]
    fn what_is_told_of_it_is_heard_the_same() {
        let mut p = Progress::default();
        p.did(&Feat::Rested);
        p.did(&Feat::Away(123));
        let mut q = Progress::default();
        p.told().into_iter().for_each(|(k, n)| q.hear(k, n));
        q.hear(9999, 1);
        assert_eq!(p, q);
    }
}
