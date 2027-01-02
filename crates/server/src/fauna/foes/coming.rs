//! Where foes come to be, and when: only where they belong, out of sight and
//! well off, not where anybody has built, and not on top of each other. And
//! how strong they are there.

use super::*;
use crate::fauna::way::tile_of;
use brickstead_common::layer::Layer;
use brickstead_worldgen::{Biome, biome, danger, realms};

/// They come between these distances (units) of a player.
const COME: (f64, f64) = (2000.0, 3300.0);
/// No nearer than this to anybody at all.
const NOBODY: f64 = 1700.0;
/// How far up or down from the player it may be.
const LEVEL: f64 = 600.0;
/// Who's just come here is left alone for so long, and so is who's building
/// (ticks).
const SETTLES: u64 = 40 * TICK_HZ as u64;
const BUILDS: u64 = 60 * TICK_HZ as u64;
/// How often (ticks) somewhere is looked at, for so many players at once.
const EVERY: u64 = 10;
const AT_ONCE: usize = 4;
/// In hell they come where there's this much over them, and so far to go
/// (units) on so many of eight sides: not in a house or a hollow they'd
/// never get out of.
const OPEN: f64 = 150.0;
const WAYS: (f64, usize) = (250.0, 3);
/// Out of a ruined city, and over the sky islands, so many of the places
/// looked at will do.
const RARE: f64 = 0.06;
/// On the land (docs/progression.md §1), by how dangerous it is: how many
/// there may be round one player, and how much longer than elsewhere it's
/// quiet after some have come.
const ON_LAND: [usize; danger::MOST as usize + 1] = [0, 3, 4, 5, 6, ROUND];
const QUIET: [f64; danger::MOST as usize + 1] = [1.0, 3.0, 2.2, 1.6, 1.2, 1.0];
/// From how dangerous on they're about by day too: in the woods, and
/// everywhere.
const BY_DAY: (u8, u8) = (3, 4);
/// So many in a hundred of those there are hardened, and dread ones.
const STRONGER: [(u64, u64); danger::MOST as usize + 1] =
    [(0, 0), (0, 0), (25, 0), (55, 5), (60, 30), (35, 65)];
/// From how dangerous on there's a colossus once in a while.
const COLOSSAL: u8 = 4;
const OF_COLOSSI: f64 = 0.04;

impl Fauna {
    pub(crate) fn foes_about(&self) -> usize {
        self.animals.iter().filter(|a| a.fight.is_some()).count()
    }

    /// All there are go for client `client`, whom they've just seen.
    pub(crate) fn all_set_on(&mut self, client: u32, now: Now) {
        let all: Vec<u16> = self.groups.keys().copied().collect();
        for g in all {
            self.set_on(g, client, now);
        }
    }

    /// Whether `more` foes of a kind may come to be near `p`.
    pub(in super::super) fn room_for_foes(&self, species: Species, p: DVec3, more: usize) -> bool {
        let far = |w: &&Watcher| w.feet.distance_squared(p) as i64;
        let Some(w) = self.watchers.iter().min_by_key(far) else {
            return false;
        };
        // (In the backrooms those who wait in the dark don't count against
        // those who don't mind light, nor the other way round.)
        let rooms = tile_of(w.feet).0.is_rooms();
        let counts = |a: &Animal| !rooms || dark::is_dark(a.species) == dark::is_dark(species);
        let near = |a: &&Animal| a.fight.is_some() && counts(a) && a.at.distance(w.feet) < GONE;
        // (Where nobody has it harder further out they're only called up.)
        let round = match tile_of(w.feet).0 {
            Layer::Ground if self.foes.wilds && w.danger > 0 => ON_LAND[w.danger as usize],
            // (As many as a dev run asks for.)
            _ if self.foes.staged => MOST,
            _ if rooms && !dark::is_dark(species) => dark::BOLD,
            _ => ROUND,
        };
        self.foes_about() + more <= MOST && self.animals.iter().filter(near).count() + more <= round
    }

    /// The grade of one that comes to be at `p`.
    pub(in super::super) fn grade_at(&mut self, p: DVec3, seed: u64) -> u8 {
        if !self.foes.wilds {
            return 0;
        }
        let (hardened, dread) = STRONGER[danger::danger(seed, p).min(danger::MOST) as usize];
        match self.rng.below(100) as u64 {
            k if k < dread => 2,
            k if k < dread + hardened => 1,
            _ => 0,
        }
    }

    /// Whether `p` is in a heavenly city: no foe comes there, nor after
    /// anybody who's there.
    pub fn is_haven(&self, p: DVec3) -> bool {
        let tile = self.map.tiles.get(&tile_of(p));
        tile.is_some_and(|t| t.isle == Some(realms::Isle::City))
    }

    pub(super) fn bring_foes(&mut self, now: Now) {
        if !now.tick.is_multiple_of(EVERY) || self.foes_about() >= MOST {
            return;
        }
        if now.tick.is_multiple_of(600) {
            let here = &self.watchers;
            (self.foes.rest).retain(|c, _| here.iter().any(|w| w.client == *c));
        }
        let many = self.watchers.len();
        let from = (now.tick / EVERY) as usize * AT_ONCE;
        for k in 0..many.min(AT_ONCE) {
            let w = self.watchers[(from + k) % many].clone();
            self.come_near(&w, now);
        }
    }

    fn come_near(&mut self, w: &Watcher, now: Now) {
        let layer = tile_of(w.feet).0;
        let rests = self.foes.rest.get(&w.client).is_some_and(|&t| now.tick < t);
        let there = match layer {
            Layer::Hell | Layer::Sky => true,
            Layer::Ground => self.foes.wilds && w.danger > 0,
            Layer::Rooms(_) => true,
            _ => false,
        };
        if !there
            || !w.prey
            || rests
            || w.speed > PASSING
            || w.built_at.is_some_and(|t| now.tick < t + BUILDS)
        {
            return;
        }
        if layer.is_rooms() {
            self.come_in_the_rooms(w, now);
            return;
        }
        if now.tick < w.since + SETTLES {
            return;
        }
        let dir = self.rng.way();
        let r = self.rng.range(COME.0, COME.1);
        let p = w.feet + dir * r;
        let ahead = dir.dot(way::ahead(w.yaw)) > 0.4;
        if ahead && r < UNSEEN || !self.is_wild(p) {
            return;
        }
        if self.is_haven(p) {
            return;
        }
        let Some(s) = self.map.at(p) else { return };
        if (s.ground - w.feet.y).abs() > LEVEL {
            return;
        }
        if layer == Layer::Hell && !self.is_open(p.with_y(s.ground)) {
            return;
        }
        let p = p.with_y(s.ground);
        let one = if layer == Layer::Ground {
            self.who_roams(now, p)
        } else {
            self.who_haunts(now, p, layer).map(|(s, v)| (s, v, false))
        };
        let Some((species, variant, by_night)) = one else {
            return;
        };
        if layer == Layer::Ground && !medium(species).holds(&s) {
            return;
        }
        if let Some(g) = self.settle(now, species, variant, p) {
            let longer = if layer == Layer::Ground {
                QUIET[w.danger.min(danger::MOST) as usize]
            } else {
                1.0
            };
            let quiet = now.tick + self.rng.secs(25.0 * longer, 50.0 * longer);
            self.foes.rest.insert(w.client, quiet);
            for a in self.animals.iter_mut().filter(|a| a.group == g) {
                if let Some(f) = &mut a.fight {
                    f.by_night = by_night;
                }
            }
        }
    }

    /// Which kind roams the land at `p`, if any does at that hour, and
    /// whether it's gone by day.
    fn who_roams(&mut self, now: Now, p: DVec3) -> Option<(Species, u8, bool)> {
        // (Asked last: it's a few noises.)
        let how = danger::danger(now.seed, p);
        if how == 0 || !self.is_open(p) {
            return None;
        }
        let biome = biome::biome(now.seed, p.x, p.z);
        let woods = danger::is_lonely(biome);
        let by_day = how >= if woods { BY_DAY.0 } else { BY_DAY.1 };
        if !now.night() && !by_day {
            return None;
        }
        use Species::{Bramble, Colossus, Scarecrow, Snowman, Witch};
        let cold = matches!(biome, Biome::Snowy | Biome::Arctic | Biome::Taiga);
        let dry = matches!(biome, Biome::Desert | Biome::Steppe | Biome::Badlands);
        if how >= COLOSSAL && self.rng.chance(OF_COLOSSI) {
            let alone = self.peeks.near(Colossus, p, GONE).next().is_none();
            let variant = if cold { 2 } else { dry as u8 };
            return alone.then_some((Colossus, variant, false));
        }
        let fields = matches!(
            biome,
            Biome::Meadow | Biome::Steppe | Biome::Autumn | Biome::Temperate
        );
        let (species, variant) = match biome {
            _ if cold => (Snowman, 0),
            // (Out of their islands, where there's magic.)
            Biome::Magical if how >= 3 => (Witch, self.rng.below(2) as u8),
            _ if fields && self.rng.chance(0.5) => (Scarecrow, 0),
            _ => (Bramble, dry as u8),
        };
        Some((species, variant, !by_day))
    }

    /// Whether whoever's at `p` could get about from there.
    fn is_open(&self, p: DVec3) -> bool {
        let look = Look::new(&self.map, p.y);
        let m = medium(Species::RustHound);
        let out = |k: &i32| {
            let to = p + way::ahead(*k as f64 * std::f64::consts::FRAC_PI_4) * WAYS.0;
            way::straight(&look, &m, p, to, 0.0)
        };
        look.at(p).is_some_and(|s| s.roof - s.ground >= OPEN)
            && (0..8).filter(out).count() >= WAYS.1
    }

    /// Whether nobody's near `p`, nor has built or dug there.
    fn is_wild(&self, p: DVec3) -> bool {
        (self.watchers.iter()).all(|o| (o.feet - p).with_y(0.0).length() > NOBODY)
            && !self.is_built_at(p)
    }

    /// Whether anybody has built or dug by `p`.
    pub(super) fn is_built_at(&self, p: DVec3) -> bool {
        self.map.near(p, 1).any(|t| t.touched)
    }

    fn who_haunts(&mut self, now: Now, p: DVec3, layer: Layer) -> Option<(Species, u8)> {
        if layer == Layer::Sky {
            let one = self.rng.below(2) as u8;
            return self.rng.chance(RARE).then_some((Species::Witch, one));
        }
        let ruins = realms::ruin_at(now.seed, p.x, p.z);
        if !ruins && !self.rng.chance(RARE) {
            return None;
        }
        // (The strong ones stay by their walls.)
        Some(match self.rng.below(if ruins { 10 } else { 8 }) {
            0..5 => (Species::RustHound, 0),
            5..8 => (Species::Cinder, 0),
            _ if self.peeks.near(Species::Wrecker, p, GONE).next().is_some() => return None,
            _ => (Species::Wrecker, 0),
        })
    }
}
