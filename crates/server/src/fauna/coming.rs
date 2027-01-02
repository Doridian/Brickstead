//! Which wild animals come to be, where, and in what company; and that
//! they're gone again once nobody's near.

use std::collections::HashSet;

use brickstead_common::fauna::{Act, Species};
use brickstead_common::layer::Layer;
use brickstead_worldgen::realms::Isle;
use brickstead_worldgen::{Biome, SEA_LEVEL, biome};
use glam::DVec3;

use super::body::Fit;
use super::kinds::Kind;
use super::needs::Needs;
use super::pets::saved;
use super::way::{self, Map, Spot, tile_of};
use super::*;

impl Fauna {
    fn wild_count(&self) -> usize {
        self.animals.iter().filter(|a| a.is_wild()).count()
    }

    /// How many wild ones there are round whichever player's nearest `p`.
    fn round_player(&self, p: DVec3) -> usize {
        let far = |w: &&Watcher| w.feet.distance_squared(p) as i64;
        let Some(w) = self.watchers.iter().min_by_key(far) else {
            return 0;
        };
        let near = |a: &&Animal| a.is_wild() && a.at.distance_squared(w.feet) < GONE * GONE;
        self.animals.iter().filter(near).count()
    }

    /// Whether `more` may come to be near `p`.
    pub(super) fn room(&self, p: DVec3, more: usize) -> bool {
        let wild = self.wild_count() + more;
        let Limits { total, per_player } = self.limits;
        // Once half of all there can be are about, everyone gets a share.
        let most = if wild > total / 2 {
            (total / self.watchers.len().max(1)).clamp(16, per_player)
        } else {
            per_player
        };
        wild <= total && self.round_player(p) + more <= most
    }

    /// Have some animals come to be somewhere round a player, if there's
    /// room for them.
    pub(super) fn populate(&mut self, now: Now) {
        let i = (now.tick / 2) as usize % self.watchers.len();
        let w = self.watchers[i].clone();
        let filling = now.tick < w.since + FILLING;
        let every = if filling { 2 } else { 16 };
        if !now.tick.is_multiple_of(every)
            || w.speed > PASSING
            || self.round_player(w.feet) >= ENOUGH
        {
            return;
        }
        let (from, to) = if filling { (FIRST, APPEAR.1) } else { APPEAR };
        let dir = self.rng.way();
        // As likely anywhere.
        let k = self.rng.unit();
        let r = (from * from + (to * to - from * from) * k).sqrt();
        let p = w.feet + dir * r;
        if !filling && r < UNSEEN && dir.dot(way::ahead(w.yaw)) > 0.4 {
            return;
        }
        // Not where another player's standing.
        if (self.watchers.iter()).any(|o| (o.feet - p).with_y(0.0).length() < from.min(1500.0)) {
            return;
        }
        let Some(s) = self.map.at(p) else {
            return;
        };
        if (s.ground - w.feet.y).abs() > 2500.0 {
            return;
        }
        let p = p.with_y(s.ground);
        let Some((species, variant)) = self.suited(now, p, &s) else {
            return;
        };
        // One lot of a kind about, or two of small fry.
        let about = (self.groups.values())
            .filter(|g| g.species == species && g.goal.distance(p) < 4500.0)
            .count();
        if about < species.ways().lots {
            self.settle(now, species, variant, p);
        }
    }

    /// What would live at `p`, one of those that would.
    fn suited(&mut self, now: Now, p: DVec3, s: &Spot) -> Option<(Species, u8)> {
        use Species::*;
        let seed = now.seed;
        let b = biome::biome(seed, p.x, p.z);
        let night = now.night();
        match tile_of(p).0 {
            Layer::Sky => return self.suited_up_there(now, p, s),
            // (No animals: see `foes/`.)
            Layer::Hell | Layer::Rooms(_) => return None,
            _ => {}
        }
        if let Some(level) = s.water {
            let sea = level == SEA_LEVEL as f64;
            let vast = biome::vastness(seed, p.x, p.z);
            if s.depth() < 14.0 {
                return None;
            }
            let banks = [(260.0, 0.0), (-260.0, 0.0), (0.0, 260.0), (0.0, -260.0)];
            let shore = banks.iter().any(|&(x, z)| {
                let b = self.map.at(p + DVec3::new(x, 0.0, z));
                b.is_some_and(|b| b.water.is_none())
            });
            // (On the sea, and well out on lakes that large.)
            if !b.frozen() && (sea || !shore) && self.gulls_like(p, SEA_LEVEL as f64) {
                return Some((Gull, 0));
            }
            if shore && !b.frozen() && !b.sandy() && vast < 0.3 && self.rng.chance(0.5) {
                return Some((Duck, 0));
            }
            // (Fish and such come in shoals, and so do crabs: `bands/`.)
            return None;
        }
        if s.roof - s.ground < 40.0 {
            return None;
        }
        let sea = SEA_LEVEL as f64;
        if !b.frozen() && s.ground < sea + 400.0 && self.gulls_like(p, sea) {
            return Some((Gull, 0));
        }
        // Up in the mountains there are the cats that climb.
        if s.ground > HIGH && self.rng.chance(0.12) {
            let cold = brickstead_worldgen::weather::snow(seed, p, &Default::default(), None) > 0.5;
            return Some(if cold { (SnowLeopard, 0) } else { (Cougar, 0) });
        }
        let list: &[(Species, u8, u32)] = match b {
            Biome::Temperate => &[
                (Deer, 0, 3),
                (Fox, 0, 2),
                (Squirrel, 1, 3),
                (Songbird, 0, 3),
                (Butterfly, 0, 3),
                (Bee, 0, 2),
                (Cat, 0, 1),
                (Raccoon, 0, 2),
                (Crow, 0, 2),
                (Rabbit, 0, 3),
                (Hedgehog, 0, 2),
                (Skunk, 0, 1),
            ],
            Biome::Forest => &[
                (Bear, 1, 2),
                (Bear, 0, 1),
                (Wolf, 0, 2),
                (Fox, 0, 2),
                (Raccoon, 0, 2),
                (Squirrel, 0, 4),
                (Deer, 0, 2),
                (Songbird, 1, 3),
                (Bee, 0, 1),
                (Cat, 0, 1),
                (Cougar, 0, 1),
                (Rabbit, 0, 1),
                (Hedgehog, 0, 1),
                (Skunk, 0, 2),
            ],
            Biome::Autumn => &[
                (Bear, 0, 2),
                (Squirrel, 0, 5),
                (Raccoon, 0, 3),
                (Deer, 0, 2),
                (Fox, 0, 2),
                (Songbird, 0, 2),
                (Crow, 0, 3),
                (Rabbit, 0, 2),
                (Hedgehog, 0, 3),
                (Skunk, 0, 1),
            ],
            Biome::Meadow => &[
                (Butterfly, 0, 5),
                (Butterfly, 2, 3),
                (Bee, 0, 5),
                (Deer, 0, 2),
                (Songbird, 2, 3),
                (Fox, 0, 1),
                (Crow, 0, 2),
                (Rabbit, 0, 4),
                (Hedgehog, 0, 1),
            ],
            Biome::Taiga => &[
                (Bear, 0, 2),
                (Wolf, 0, 3),
                (Deer, 2, 3),
                (Squirrel, 0, 3),
                (Fox, 1, 1),
                (Cougar, 0, 1),
            ],
            Biome::Snowy => &[
                (Wolf, 1, 3),
                (Deer, 2, 3),
                (Fox, 1, 2),
                (Bear, 2, 1),
                (Rabbit, 1, 2),
                (SnowLeopard, 0, 1),
            ],
            Biome::Arctic => &[(Bear, 2, 3), (Fox, 1, 3), (Wolf, 1, 1), (Rabbit, 1, 1)],
            Biome::Jungle | Biome::Rainforest => &[
                (Parrot, 0, 3),
                (Parrot, 1, 2),
                (Parrot, 2, 3),
                (Tiger, 0, 1),
                (Panther, 0, 1),
                (Panther, 2, 1),
                (Cat, 1, 2),
                (Butterfly, 1, 4),
            ],
            Biome::Tropical => &[
                (Parrot, 0, 3),
                (Parrot, 1, 2),
                (Butterfly, 0, 4),
                (Cat, 1, 1),
                (Panther, 1, 1),
            ],
            Biome::Desert => &[(Fox, 2, 3), (Cat, 2, 3), (Coyote, 1, 3), (Rabbit, 2, 2)],
            Biome::Badlands => &[(Fox, 2, 6), (Cat, 2, 6), (Coyote, 1, 6), (Cougar, 0, 1)],
            Biome::Steppe => &[
                (Deer, 0, 4),
                (Wolf, 0, 1),
                (Coyote, 0, 3),
                (Lion, 0, 1),
                (Cheetah, 0, 1),
                (Crow, 0, 2),
                (Fox, 0, 2),
                (Rabbit, 0, 2),
                (Skunk, 0, 1),
                (Songbird, 2, 3),
                (Butterfly, 2, 2),
            ],
            Biome::City => &[
                (Cat, 0, 5),
                (Raccoon, 0, 3),
                (Squirrel, 1, 3),
                (Songbird, 0, 4),
                (Crow, 0, 4),
                (Fox, 0, 1),
                (Hedgehog, 0, 2),
                (Skunk, 0, 1),
                (Butterfly, 0, 1),
            ],
            Biome::Magical => &[
                (Butterfly, 1, 6),
                (Deer, 0, 2),
                (Squirrel, 1, 2),
                (Fox, 0, 1),
            ],
        };
        let warm = biome::temperature(seed, p.x, p.z);
        let winter = brickstead_common::season::colder(&now.year, warm) > 0.15;
        self.one_of(list, night, winter)
    }

    /// The same on an island in the sky, where there's no winter.
    fn suited_up_there(&mut self, now: Now, p: DVec3, s: &Spot) -> Option<(Species, u8)> {
        use Species::*;
        if s.water.is_some() || s.roof - s.ground < 60.0 {
            return None;
        }
        let list: &[(Species, u8, u32)] = match self.map.tiles.get(&tile_of(p))?.isle? {
            Isle::Meadow => &[
                (Unicorn, 0, 4),
                (Unicorn, 1, 1),
                (Fairy, 0, 5),
                (Moth, 0, 2),
                (Butterfly, 1, 2),
                (Butterfly, 2, 2),
                (Songbird, 1, 1),
                (Rabbit, 1, 2),
            ],
            Isle::City => &[
                (Unicorn, 0, 2),
                (Unicorn, 1, 2),
                (Fairy, 0, 4),
                (Moth, 0, 3),
                (Butterfly, 1, 3),
                (Songbird, 1, 3),
                (Rabbit, 1, 1),
            ],
            Isle::Autumn => &[
                (Unicorn, 1, 4),
                (Fairy, 1, 3),
                (Moth, 2, 2),
                (Butterfly, 0, 2),
                (Songbird, 0, 2),
                (Squirrel, 0, 2),
            ],
            Isle::Crystal => &[
                (Unicorn, 2, 3),
                (Fairy, 3, 4),
                (Moth, 1, 4),
                (Butterfly, 1, 3),
            ],
            Isle::Ruins => &[
                (Unicorn, 0, 2),
                (Unicorn, 2, 2),
                (Fairy, 2, 3),
                (Moth, 0, 3),
                (Butterfly, 2, 3),
                (Songbird, 2, 1),
            ],
        };
        let found = self.one_of(list, now.night(), false)?;
        // (The smallest are no place for a herd.)
        let there = |k: u32| {
            let q = p + way::ahead(k as f64 * 0.785) * 260.0;
            self.map
                .at(q)
                .is_some_and(|q| (q.ground - s.ground).abs() < 200.0)
        };
        let wide = found.0 != Unicorn || (0..8).filter(|&k| there(k)).count() > 5;
        wide.then_some(found)
    }

    /// One of a `list` of kinds, their looks, and how likely each is by day.
    fn one_of(
        &mut self,
        list: &[(Species, u8, u32)],
        night: bool,
        winter: bool,
    ) -> Option<(Species, u8)> {
        use Species::*;
        // Day's animals aren't out at night, but some do sleep in sight.
        // And some sleep all winter, or fly off.
        let weight = |&(s, v, w): &(Species, u8, u32)| match s {
            Butterfly | Bee | Hedgehog | Skunk if winter => 0,
            // (Not the polar ones.)
            Bear if winter && v < 2 => 0,
            Butterfly | Bee | Songbird | Crow if night => 0,
            Wolf | Coyote | Raccoon | Hedgehog | Skunk | Moth if night => 3 * w,
            Moth => 0,
            _ => w,
        };
        let all: u32 = list.iter().map(weight).sum();
        let mut k = self.rng.below(all.max(1) as usize) as u32;
        for l in list {
            if k < weight(l) {
                return Some((l.0, l.1));
            }
            k -= weight(l);
        }
        None
    }

    /// A group of `species` comes to be at `p`, if it suits them there.
    pub fn settle(&mut self, now: Now, species: Species, variant: u8, p: DVec3) -> Option<u16> {
        use Species::*;
        let rng = &mut self.rng;
        let two = |rng: &mut Rng, lo: usize, hi: usize| lo + rng.below(hi - lo + 1);
        // The old ones' variants, and how many young.
        let (old, young): (Vec<u8>, usize) = match species {
            Bear if rng.chance(0.4) => (vec![variant], two(rng, 1, 2)),
            Bear | Cat => (vec![variant], 0),
            Wolf => (vec![variant; two(rng, 3, 5)], 0),
            // A pride: lionesses, their cubs, and a lion.
            Lion if variant == 0 => (vec![1, 1, 0], two(rng, 0, 2)),
            Lion => (vec![1, 1, 1, 0], 0),
            // The others by themselves, or with their young.
            Cougar | SnowLeopard | Cheetah | Tiger if rng.chance(0.25) => {
                (vec![variant], two(rng, 1, 2))
            }
            Cougar | SnowLeopard | Cheetah | Tiger | Panther => (vec![variant], 0),
            // By themselves, in twos, and in small packs.
            Coyote => match rng.below(6) {
                0 | 1 => (vec![variant], 0),
                2 | 3 => (vec![variant; 2], 0),
                4 => (vec![variant; 2], two(rng, 2, 3)),
                _ => (vec![variant; two(rng, 3, 4)], 0),
            },
            Fox => match rng.below(3) {
                0 => (vec![variant], two(rng, 2, 3)),
                1 => (vec![variant; 2], 0),
                _ => (vec![variant], 0),
            },
            Raccoon if rng.chance(0.6) => (vec![variant], two(rng, 2, 4)),
            Raccoon => (vec![variant; 2], 0),
            Squirrel => (vec![variant; two(rng, 1, 3)], 0),
            Rabbit => (vec![variant; two(rng, 3, 5)], two(rng, 0, 2)),
            Hedgehog => (vec![variant], 0),
            Skunk if rng.chance(0.4) => (vec![variant], two(rng, 2, 4)),
            Skunk => (vec![variant], 0),
            Deer => {
                // One stag, last; variants come in pairs.
                let mut v = vec![variant & !1; two(rng, 2, 4)];
                v.push(variant | 1);
                (v, two(rng, 0, 2))
            }
            Duck => match rng.below(4) {
                // Someone still to find somebody.
                0 => (vec![rng.below(2) as u8], 0),
                1 => (vec![0, 1], 0),
                _ => (vec![0, 1], two(rng, 3, 6)),
            },
            Parrot => (vec![variant; two(rng, 2, 4)], 0),
            Songbird => (vec![variant; two(rng, 3, 6)], 0),
            Crow => (vec![variant; two(rng, 2, 5)], 0),
            Gull => (vec![variant; two(rng, 3, 6)], two(rng, 0, 2)),
            Bee | Hive => (vec![0; two(rng, 4, 6)], 0),
            Butterfly => (vec![variant; two(rng, 2, 4)], 0),
            // (In bands: `summon_band` and `summon_flight`.)
            Sea | Flock => return None,
            RustHound => (vec![variant; two(rng, 3, 4)], 0),
            Cinder => (vec![variant; two(rng, 1, 3)], 0),
            Wrecker | Witch | Colossus | Wireman | Papercut | BathDuck => (vec![variant], 0),
            // (It hasn't got anything yet.)
            Snatchbox => (vec![0], 0),
            Grin => (vec![variant; two(rng, 2, 3)], 0),
            Bramble | Snowman => (vec![variant; two(rng, 2, 3)], 0),
            Scarecrow => (vec![variant; two(rng, 1, 3)], 0),
            Moth => (vec![variant; two(rng, 3, 6)], 0),
            // One in a while is of another colour.
            Unicorn => {
                let mut v = vec![variant; two(rng, 2, 4)];
                if rng.chance(0.3) {
                    v[1] = rng.below(3) as u8;
                }
                (v, two(rng, 0, 2))
            }
            Fairy => {
                let many = two(rng, 3, 6);
                ((0..many).map(|k| (variant + k as u8) % 4).collect(), 0)
            }
        };
        let hive = matches!(species, Bee | Hive);
        let many = old.len() + young + hive as usize;
        let room = if species.hostile() {
            self.room_for_foes(species, p, many)
        } else {
            self.room(p, many)
        };
        if !room {
            return None;
        }
        // Those that need a tree or flowers want them near.
        let trees = |map: &Map, far: f64| {
            let near = |t: &&(glam::I64Vec3, i64)| t.0.as_dvec3().distance(p) < far;
            let all = map.near(p, 2).flat_map(|t| t.trunks.iter());
            all.filter(near)
                .min_by_key(|t| t.0.as_dvec3().distance(p) as i64)
                .copied()
        };
        let flowers = |map: &Map, far: f64| {
            let all = map.near(p, 1).flat_map(|t| t.flowers.iter());
            all.filter(|f| f.as_dvec3().distance(p) < far).count()
        };
        let mut home = p;
        let species = if hive { Bee } else { species };
        match species {
            Squirrel => home = trees(&self.map, 900.0)?.0.as_dvec3(),
            Bee => {
                let (foot, bare) = trees(&self.map, 1200.0)?;
                if flowers(&self.map, 900.0) < 3 {
                    return None;
                }
                let up = (bare as f64 - 14.0).clamp(12.0, 46.0);
                home = foot.as_dvec3() + DVec3::new(0.0, up, 14.0);
            }
            Butterfly | Moth if flowers(&self.map, 700.0) < 2 => return None,
            Fairy if flowers(&self.map, 500.0) < 4 => return None,
            Parrot => {
                let all = self.map.near(p, 2).flat_map(|t| t.perches.iter());
                home = all
                    .map(|q| q.as_dvec3())
                    .min_by_key(|q| (*q - p).with_y(0.0).length() as i64)?;
            }
            _ => {}
        }
        let g = self.new_group(now, species, home);
        if hive {
            let id = self.add(now, Hive, 0, false, home, g)?;
            let i = self.slots[&id];
            self.animals[i].yaw = std::f64::consts::PI;
        }
        // (Deer's variants come in pairs, hind and stag; the young are like
        // their mothers.)
        let child = match species {
            Deer => variant & !1,
            Duck => 0,
            Lion => 1,
            _ => variant,
        };
        for (k, v) in (old.iter().map(|&v| (v, false)))
            .chain((0..young).map(|_| (child, true)))
            .enumerate()
        {
            // Close together, wherever there's room.
            let m = medium(species);
            let mut at = home;
            for _ in 0..12 {
                let d = self.rng.way() * self.rng.range(0.2, 1.0) * (20.0 + 14.0 * k as f64);
                if let Some(s) = self.map.at(home + d)
                    && m.holds(&s)
                    && (s.ground - home.y).abs() < 60.0
                {
                    at = (home + d).with_y(surface(species, &s));
                    break;
                }
            }
            self.add(now, species, v.0, v.1, at, g);
        }
        self.has_others(g, variant, now);
        Some(g)
    }

    pub(super) fn new_group(&mut self, now: Now, species: Species, home: DVec3) -> u16 {
        loop {
            self.next_group = self.next_group.wrapping_add(1);
            if self.next_group != 0 && !self.groups.contains_key(&self.next_group) {
                break;
            }
        }
        let asleep = species.nocturnal() != now.late(species);
        let needs = Needs::new(&mut self.rng, now.tick, asleep);
        let first = self.rng.secs(10.0, 60.0);
        let hardy =
            brickstead_worldgen::weather::snow(now.seed, home, &Default::default(), None) > 0.5;
        self.groups.insert(
            self.next_group,
            Box::new(Group {
                species,
                members: Vec::new(),
                with: None,
                home,
                goal: home,
                mood: Mood::Rest,
                until: 0,
                think_at: 0,
                since: now.tick,
                alarm: None,
                needs,
                hardy,
                water: home,
                hunt: None,
                hunts_at: now.tick + first,
                charge: None,
                calm_until: 0,
                stared: 0,
                treat: None,
                after: None,
            }),
        );
        self.next_group
    }

    /// One more animal, in group `group` (0: none). Its id.
    pub(super) fn add(
        &mut self,
        now: Now,
        species: Species,
        variant: u8,
        young: bool,
        at: DVec3,
        group: u16,
    ) -> Option<u16> {
        // (More than there can be wild: pets come on top.)
        if self.animals.len() >= 4 * self.limits.total {
            return None;
        }
        loop {
            self.next_id = self.next_id.wrapping_add(1);
            if !self.slots.contains_key(&self.next_id) {
                break;
            }
        }
        let id = self.next_id;
        let fight = species.hostile().then(|| {
            let grade = self.grade_at(at, now.seed);
            Box::new(foes::Fight::new(species, grade))
        });
        let mut rank = 0;
        if let Some(g) = self.groups.get_mut(&group) {
            rank = g.members.len() as u8;
            g.members.push(id);
        }
        let yaw = self.rng.range(0.0, std::f64::consts::TAU);
        self.slots.insert(id, self.animals.len());
        self.animals.push(Animal {
            id,
            species,
            variant,
            young,
            at,
            yaw,
            lean: 0.0,
            speed: 0.0,
            act: Act::Idle,
            until: 0,
            // Not all at once.
            think_at: now.tick + id as u64 % 12,
            mode: match species {
                Species::Sea => Mode::Under,
                Species::Bee | Species::Hive | Species::Butterfly => Mode::Air,
                Species::Cinder | Species::Witch => Mode::Air,
                Species::Moth | Species::Fairy => Mode::Air,
                _ => Mode::Foot,
            },
            aim: None,
            pace: 0.0,
            course: yaw,
            side: if id.is_multiple_of(2) { 1.0 } else { -1.0 },
            way: Vec::new(),
            stuck: 0,
            went_at: now.tick,
            rests: None,
            // (Looked at as soon as it's there.)
            fit: (Fit::unknown(), Act::Fly),
            wedged: (0, at),
            dodge: (DVec3::ZERO, 0),
            squeeze: 0,
            afloat: false,
            group,
            rank,
            fright: (at, 0),
            spot: at,
            perched: false,
            count: 0,
            trunk: (at, 0.0),
            born: now.tick,
            after: DVec3::NAN,
            trust: None,
            spent: 0,
            fed: None,
            pet: None,
            stray: (species == Species::Sea).then(Default::default),
            fight,
            rev: 0,
            far: false,
            rough: false,
        });
        Some(id)
    }

    /// Take out those `gone` says are.
    pub(super) fn remove(&mut self, gone: impl Fn(&Animal) -> bool) {
        let before = self.animals.len();
        self.animals.retain(|a| !gone(a));
        if self.animals.len() == before {
            return;
        }
        self.leavings += 1;
        self.slots.clear();
        self.slots
            .extend(self.animals.iter().enumerate().map(|(i, a)| (a.id, i)));
        let slots = &self.slots;
        self.groups.retain(|_, g| {
            g.members.retain(|m| slots.contains_key(m));
            !g.members.is_empty()
        });
        self.rank();
    }

    /// Tell each animal its place in its group again.
    pub(super) fn rank(&mut self) {
        for (&id, g) in &self.groups {
            for (k, m) in g.members.iter().enumerate() {
                let a = &mut self.animals[self.slots[m]];
                (a.group, a.rank) = (id, k as u8);
            }
        }
    }

    /// Those nobody's near are gone (a group all together), or away if
    /// they're somebody's.
    pub(super) fn thin_out(&mut self) {
        let near = |p: DVec3, far: f64| {
            (self.watchers.iter()).any(|w| w.feet.distance_squared(p) < far * far)
        };
        let crowding = crowding(self.animals.len());
        let mut kept: HashSet<u16> = HashSet::new();
        for a in &mut self.animals {
            if near(a.at, GONE) && self.map.at(a.at).is_some() {
                kept.insert(a.group);
            }
            a.far = !near(a.at, FAR);
            a.rough = !near(a.at, FAR / crowding);
        }
        let map = &self.map;
        let lost = |a: &Animal| match &a.pet {
            Some(p) => {
                let here = self.watchers.iter().any(|w| w.player == p.owner);
                !(near(a.at, GONE + 300.0) && map.at(a.at).is_some())
                    && (p.stay || !here || !near(a.at, 4.0 * GONE))
            }
            None => !kept.contains(&a.group) || !near(a.at, GONE + 1200.0),
        };
        let lost: HashSet<u16> = (self.animals.iter())
            .filter(|a| lost(a))
            .map(|a| a.id)
            .collect();
        if !lost.is_empty() {
            let away: Vec<_> = (self.animals.iter())
                .filter(|a| lost.contains(&a.id))
                .filter_map(saved)
                .collect();
            self.away.extend(away);
            self.remove(|a| lost.contains(&a.id));
        }
    }

    /// Nobody's here: nor is anything else.
    pub(super) fn put_away_all(&mut self) {
        self.bands.clear();
        if self.animals.is_empty() {
            return;
        }
        self.away.extend(self.animals.iter().filter_map(saved));
        self.animals.clear();
        self.slots.clear();
        self.groups.clear();
        self.told.clear();
    }

    /// `/animal kind`: a group of them in front of player `client` (for
    /// trying things out).
    pub fn summon(&mut self, client: u32, what: &str, now: Now) -> String {
        // (Of any grade, too: "dread wrecker".)
        let (grade, kind) = brickstead_common::fauna::grade_named(what);
        let Some((species, variant)) = Species::by_name(kind) else {
            let all: Vec<_> = (Species::ALL.iter())
                .map(|s| format!("{s:?}").to_lowercase())
                .collect();
            return format!("/animal [{}], or a kind of one", all.join("|"));
        };
        let Some(w) = self.watchers.iter().find(|w| w.client == client).cloned() else {
            return "there are no animals here".into();
        };
        if species == Species::Sea {
            let n = self.summon_band(client, variant.unwrap_or(0), now);
            return n.map_or_else(
                || format!("no place for a {what} in front of you: it takes deep water"),
                |n| format!("{n}: {what}"),
            );
        }
        if species == Species::Flock {
            let n = self.summon_flight(client, variant.unwrap_or(0), now);
            return n.map_or_else(
                || format!("too many flocks already for a {what}"),
                |n| format!("{n}: {what}, before you"),
            );
        }
        let m = medium(species);
        for far in [300.0, 400.0, 220.0, 550.0, 800.0, 1100.0, 1500.0] {
            for turn in [0.0, 0.3, -0.3, 0.7, -0.7] {
                let p = w.feet + way::ahead(w.yaw + turn) * far;
                // (Ducks can be ashore, but live on the water.)
                let suits = |s: &Spot| m.holds(s) && (species != Species::Duck || s.depth() > 12.0);
                let Some(s) = self.map.at(p).filter(suits) else {
                    continue;
                };
                let p = p.with_y(s.ground);
                if let Some(g) = self.settle(now, species, variant.unwrap_or(0), p) {
                    if species.hostile() {
                        self.regrade(g, grade);
                    }
                    let g = &self.groups[&g];
                    let n = g.members.len() + self.others_of(g, now.tick).len();
                    return format!("{n}: {what}");
                }
            }
        }
        format!("no place for a {what} in front of you (or too many animals already)")
    }
}
