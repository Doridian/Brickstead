//! How foes behave: that they find, warn, strike and can be got away from.

use super::super::tests::{ME, NOON};
use super::super::way::Map;
use super::super::way::tests::land;
use super::*;
use brickstead_common::lattice::SECTION_SIZE;
use brickstead_common::layer::Layer;
use brickstead_common::protocol::HandLight;

mod dark;
mod land;
mod rooms;

/// Foes on made land and one player there, who stands where `feet` says.
struct Fighting {
    f: Fauna,
    now: Now,
    feet: DVec3,
    prey: bool,
    yaw: f64,
    danger: u8,
    light: HandLight,
    deeds: Vec<(u64, Deed)>,
}

impl Fighting {
    fn new(map: Map, feet: DVec3) -> Self {
        let mut f = Fauna::new(5, None);
        (f.on, f.wild, f.map) = (true, false, map);
        f.have_foes(true, false);
        let now = Now {
            tick: 0,
            seed: 5,
            day: NOON,
            year: Default::default(),
        };
        let mut s = Self {
            f,
            now,
            feet,
            prey: true,
            yaw: 0.0,
            danger: 0,
            light: HandLight::None,
            deeds: Vec::new(),
        };
        s.step();
        s
    }

    fn step(&mut self) {
        self.now.tick += 1;
        let mut w = Fauna::watcher(1, ME, self.feet, self.yaw);
        (w.prey, w.danger, w.light) = (self.prey, self.danger, self.light);
        self.f.see(w, 1.0 / 30.0, self.now.tick);
        self.f.tick(self.now);
        let tick = self.now.tick;
        let new = std::mem::take(&mut self.f.foes.deeds);
        self.deeds.extend(new.into_iter().map(|d| (tick, d)));
    }

    fn run(&mut self, secs: usize) {
        for _ in 0..secs * TICK_HZ as usize {
            self.step();
        }
    }

    fn put(&mut self, species: Species, p: DVec3) -> u16 {
        (self.f.settle(self.now, species, 0, p)).expect("there's room")
    }

    /// The first of group `g`, if there's any left.
    fn first(&self, g: u16) -> Option<&Animal> {
        let id = self.f.groups.get(&g)?.members.first()?;
        Some(&self.f.animals[self.f.slots[id]])
    }

    /// Those hits there were: when, and how hard.
    fn hurt(&self) -> Vec<(u64, u8)> {
        let one = |(t, d): &(u64, Deed)| match d {
            Deed::Hurt { halves, .. } => Some((*t, *halves)),
            _ => None,
        };
        self.deeds.iter().filter_map(one).collect()
    }
}

fn plain() -> Map {
    land(|_, _| (0, None))
}

const FOES: [Species; 11] = [
    Species::RustHound,
    Species::Cinder,
    Species::Wrecker,
    Species::Witch,
    Species::Bramble,
    Species::Scarecrow,
    Species::Snowman,
    Species::Colossus,
    Species::Grin,
    Species::Wireman,
    Species::Papercut,
];

/// Whoever stands there is found, warned and then hit: never without at
/// least half a second in which it can be seen coming.
#[test]
fn they_find_somebody_and_show_it_before_they_strike() {
    for species in FOES {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        s.put(species, DVec3::new(0.0, 0.0, 900.0));
        let mut shown: Vec<u64> = Vec::new();
        let mut before: HashMap<u16, Act> = HashMap::new();
        while s.hurt().is_empty() {
            s.step();
            assert!(s.now.tick < 90 * 30, "{species:?} never came");
            for a in &s.f.animals {
                let was = before.insert(a.id, a.act);
                let winds = |act| matches!(act, Act::Cast | Act::Smash | Act::Warn);
                let has = a.fight.as_ref().unwrap().strike.is_some();
                if has && winds(a.act) && was != Some(a.act) {
                    shown.push(s.now.tick);
                }
            }
        }
        let hit = s.hurt()[0].0;
        let warned = shown.iter().any(|&t| hit - t >= 15 && hit - t < 150);
        assert!(warned, "{species:?}: {shown:?}, {hit}");
    }
}

/// Going sideways at a walk from when it shows is enough.
#[test]
fn a_blow_is_dodged_by_stepping_aside() {
    for species in FOES {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        s.put(species, DVec3::new(0.0, 0.0, 700.0));
        let mut struck = 0;
        for _ in 0..60 * 30 {
            // Square to whatever's coming: a hound that crouches or leaps, a
            // hulk with its arms up, a thing in the air.
            let comes = (s.f.animals.iter())
                .find(|a| a.fight.as_ref().unwrap().strike.is_some())
                .map(|a| a.at);
            let flies = (s.f.foes.bolts.first()).map(|b| b.bolt.at(0.0));
            if let Some(from) = flies.or(comes) {
                let d = (s.feet - from).with_y(0.0).normalize_or(DVec3::X);
                // (From a foot that shakes the ground, off.)
                let foot = species == Species::Colossus && flies.is_none();
                let aside = if foot { d } else { DVec3::new(-d.z, 0.0, d.x) };
                s.feet += aside * 140.0 / TICK_HZ as f64;
                struck += 1;
            }
            // (Never turning round to it, or a scarecrow wouldn't.)
            if let Some(a) = s.f.animals.first() {
                s.yaw = way::towards((s.feet - a.at).with_y(0.0));
            }
            s.step();
        }
        assert!(struck > 60, "{species:?} did try");
        // (Two hounds at once may still get one of them in.)
        let hits = s.hurt().len();
        let most = if species == Species::RustHound { 5 } else { 1 };
        assert!(hits <= most, "{species:?} hit {hits} times: {:?}", s.hurt());
    }
}

#[test]
fn one_gets_away_by_running_and_they_forget() {
    for species in FOES {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        let g = s.put(species, DVec3::new(0.0, 0.0, 800.0));
        s.run(4);
        // (A wireman doesn't hear anybody who stands there.)
        let found = s.f.groups[&g].after.is_some();
        assert!(found || species == Species::Wireman, "{species:?}");
        for _ in 0..25 * 30 {
            s.feet -= DVec3::Z * 224.0 / TICK_HZ as f64;
            s.step();
        }
        assert!(s.f.groups.get(&g).is_none_or(|g| g.after.is_none()));
    }
}

/// Up on something they can't climb those on the ground can't hit anyone,
/// and after a while they leave it.
#[test]
fn whoever_is_up_on_something_is_let_be() {
    let tower = || {
        land(|x, z| {
            let up = x.abs() < 30 && z.abs() < 30;
            (if up { 80 } else { 0 }, None)
        })
    };
    for species in [
        Species::RustHound,
        Species::Wrecker,
        Species::Bramble,
        Species::Scarecrow,
    ] {
        let mut s = Fighting::new(tower(), DVec3::Y * 80.0);
        let g = s.put(species, DVec3::new(0.0, 0.0, 600.0));
        s.run(5);
        assert!(s.f.groups[&g].after.is_some());
        let mut left = false;
        for _ in 0..40 * 30 {
            s.step();
            left |= s.f.groups[&g].after.is_none();
        }
        assert!(left && s.hurt().is_empty(), "{species:?}: {:?}", s.hurt());
    }
}

/// Struck often enough it falls to bits, is gone, and that's told once.
#[test]
fn they_are_beaten_blow_by_blow() {
    for species in FOES {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        let g = s.put(species, DVec3::new(0.0, 0.0, 300.0));
        let id = s.first(g).unwrap().id;
        let mut blows = 0;
        while s.f.slots.contains_key(&id) {
            // (Right by it, wherever it is.)
            s.feet = s.f.animals[s.f.slots[&id]].at - DVec3::Z * 60.0;
            s.step();
            let now = s.now;
            blows += s.f.strike_foe(1, id, 3, 220.0, now) as u32;
            assert!(blows < 30);
        }
        // (A colossus is another matter, and so is paper.)
        let health = nature(species).health as u32;
        if !matches!(species, Species::Colossus | Species::Papercut) {
            assert_eq!(blows, health.div_ceil(3));
        }
        let beaten = |d: &&(u64, Deed)| matches!(d.1, Deed::Beaten { client: 1, .. });
        assert_eq!(s.deeds.iter().filter(beaten).count(), 1);
    }
}

#[test]
fn one_out_of_reach_is_not_struck() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    let g = s.put(Species::Wrecker, DVec3::new(0.0, 0.0, 500.0));
    let (id, now) = (s.first(g).unwrap().id, s.now);
    assert!(!s.f.strike_foe(1, id, 3, 220.0, now));
}

/// The dead, and those in a creative world, are nobody to go for.
#[test]
fn those_who_cannot_be_hurt_are_left_alone() {
    for species in FOES {
        let mut s = Fighting::new(plain(), DVec3::ZERO);
        s.prey = false;
        let g = s.put(species, DVec3::new(0.0, 0.0, 400.0));
        s.run(20);
        assert!(s.deeds.is_empty() && s.f.groups[&g].after.is_none());
    }
}

/// Those that hover keep out of walls, the ground and a low roof.
#[test]
fn those_in_the_air_go_round_what_stands_there() {
    for species in [Species::Cinder, Species::Witch] {
        let map = land(|x, z| {
            let pillar = x.rem_euclid(400) < 80 && z.rem_euclid(400) < 80;
            (if pillar { 300 } else { 0 }, None)
        });
        let mut s = Fighting::new(map, DVec3::new(200.0, 0.0, 200.0));
        let g = s.put(species, DVec3::new(240.0, 0.0, 900.0));
        for t in 0..40 * 30 {
            let turn = t as f64 / 200.0;
            s.feet = DVec3::new(200.0, 0.0, 200.0 + 400.0 * turn.sin().round());
            s.step();
            for id in &s.f.groups[&g].members {
                let a = &s.f.animals[s.f.slots[id]];
                let spot = s.f.map.at(a.at).unwrap();
                assert!(a.at.y >= spot.ground - 1.0, "{species:?} at {}", a.at);
                // Nor do they go half into it.
                for d in [DVec3::X, -DVec3::X, DVec3::Z, -DVec3::Z] {
                    let beside = s.f.map.at(a.at + d * 9.0).unwrap();
                    assert!(a.at.y >= beside.ground - 8.0, "{species:?} at {}", a.at);
                }
            }
        }
    }
}

/// Over a ledge they stay over it: it's no roof they'd have to be under.
#[test]
fn those_in_the_air_are_not_pulled_down_through_a_ledge() {
    let mut map = plain();
    for (slab, t) in map.tiles.iter_mut() {
        t.roofed(slab.1, |_, z| {
            (-60..0).contains(&z).then_some((72, 76, false))
        });
    }
    for species in [Species::Cinder, Species::Witch] {
        let mut s = Fighting::new(plain(), DVec3::splat(3000.0));
        let g = s.put(species, DVec3::new(5.0, 0.0, 60.0));
        let k = s.f.slots[&s.f.groups[&g].members[0]];
        let a = &mut s.f.animals[k];
        let tall = species.traits().tall;
        (a.at, a.pace) = (DVec3::new(5.0, 90.0, 20.0), 60.0);
        for _ in 0..300 {
            a.aim = Some(DVec3::new(5.0, 90.0, -200.0));
            a.hover(&map, 1.0 / 30.0);
            let ledge = map.at(a.at).unwrap().roof < f64::MAX;
            let through = a.at.y < 76.0 && a.at.y + tall > 72.0;
            assert!(!(ledge && through), "{species:?} at {}", a.at);
        }
        assert!(a.at.z < -100.0, "{species:?} only got to {}", a.at);
    }
}

/// Once the rule's off there are none.
#[test]
fn they_go_when_the_rules_say_so() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.put(Species::RustHound, DVec3::new(0.0, 0.0, 900.0));
    s.f.have_foes(false, false);
    assert!(s.f.animals.is_empty());
}

/// Somebody in a room of four walls, and a wrecker outside: it goes for the
/// wall where it may, and else can't get at them and leaves.
#[test]
fn a_wrecker_goes_for_the_wall_only_where_it_may() {
    let room = || {
        land(|x, z| {
            let out = x.abs().max(z.abs());
            (if (100..130).contains(&out) { 120 } else { 0 }, None)
        })
    };
    for breaks in [true, false] {
        let mut s = Fighting::new(room(), DVec3::ZERO);
        s.f.have_foes(true, breaks);
        let g = s.put(Species::Wrecker, DVec3::new(0.0, 0.0, 420.0));
        // (It's seen them, before they went in.)
        let now = s.now;
        s.f.set_on(g, 1, now);
        s.run(30);
        let at_wall = |d: &(u64, Deed)| match d.1 {
            Deed::Lands { at, strength } => strength > 0.0 && (90.0..140.0).contains(&at.z),
            _ => false,
        };
        assert_eq!(s.deeds.iter().any(at_wall), breaks, "{:?}", s.deeds);
        assert!(s.hurt().is_empty(), "the wall's still between them");
        assert!(breaks || s.f.groups[&g].after.is_none());
    }
}

/// The plain, put down in hell, with somebody standing in it.
fn in_hell() -> (Map, DVec3) {
    in_layer(Layer::Hell)
}

/// The same in hell or the sky.
fn in_layer(layer: Layer) -> (Map, DVec3) {
    let base = match layer {
        Layer::Sky => Layer::Sky.span().0 as i64 * SECTION_SIZE as i64 + 1000,
        _ => brickstead_worldgen::realms::LAVA_LEVEL + 100,
    };
    let mut map = Map::default();
    for ((_, at), mut tile) in plain().tiles {
        tile.base = base;
        map.tiles.insert((layer, at), tile);
    }
    (map, DVec3::Y * base as f64)
}

/// How many came in `secs`, and how near the nearest was as it did.
fn come(s: &mut Fighting, secs: usize) -> (usize, f64) {
    s.f.wild = true;
    let mut known: std::collections::HashSet<u16> = Default::default();
    let mut nearest = f64::MAX;
    for _ in 0..secs * TICK_HZ as usize {
        s.step();
        for a in &s.f.animals {
            assert!(a.fight.is_some(), "a {:?} in hell", a.species);
            if known.insert(a.id) {
                nearest = nearest.min(a.at.distance(s.feet));
            }
        }
        assert!(s.f.animals.len() <= ROUND);
    }
    (known.len(), nearest)
}

#[test]
fn they_come_in_hell_from_well_off_and_are_gone_with_everybody() {
    let (map, feet) = in_hell();
    let mut s = Fighting::new(map, feet);
    s.prey = true;
    let (many, nearest) = come(&mut s, 600);
    assert!(many > 0 && nearest > 1600.0, "{many}, {nearest}");
    s.f.keep_clients(|_| false);
    s.f.tick(s.now);
    assert!(s.f.animals.is_empty());
}

/// Neither where somebody's built, nor with the rule off.
#[test]
fn none_come_where_people_live_or_nobody_wants_them() {
    let (mut map, feet) = in_hell();
    for t in map.tiles.values_mut() {
        t.touched = true;
    }
    assert_eq!(come(&mut Fighting::new(map, feet), 300).0, 0);
    let (map, feet) = in_hell();
    let mut s = Fighting::new(map, feet);
    s.f.have_foes(false, false);
    assert_eq!(come(&mut s, 300).0, 0);
}

/// The land is looked over in hell and on the sky islands though no foes
/// come, so `/animal` finds somewhere to put one; it goes for nobody.
#[test]
fn they_can_be_called_up_in_hell_and_the_sky_where_none_come() {
    for layer in [Layer::Hell, Layer::Sky] {
        let (map, feet) = in_layer(layer);
        let mut s = Fighting::new(Map::default(), feet);
        s.f.have_foes(false, false);
        s.prey = false;
        let wanted = s.f.wants(s.now.tick);
        assert!(!wanted.is_empty(), "{layer:?}");
        assert!(wanted.iter().all(|w| w.0 == layer), "{wanted:?}");
        s.f.map = map;
        let said = s.f.summon(1, "cinder", s.now);
        assert!(said.ends_with(": cinder"), "{layer:?}: {said}");
        s.run(20);
        assert!(s.f.foes_about() > 0 && s.hurt().is_empty());
    }
}

/// None come to be in hollows they'd be shut up in, however many there are.
#[test]
fn none_come_where_they_could_not_get_out() {
    let (mut map, feet) = in_hell();
    for (slab, t) in map.tiles.iter_mut() {
        // Walls all over, a few steps apart.
        t.roofed(slab.1, |x, z| {
            let wall = x.rem_euclid(200) < 20 || z.rem_euclid(200) < 20;
            wall.then_some((0, 400, true))
        });
    }
    assert_eq!(come(&mut Fighting::new(map, feet), 300).0, 0);
}

/// On the ground there are none, unless it's harder further out.
#[test]
fn the_ground_is_as_peaceful_as_ever() {
    let mut s = Fighting::new(plain(), DVec3::ZERO);
    s.f.wild = true;
    for _ in 0..300 * TICK_HZ {
        s.step();
        assert!(s.f.foes_about() == 0);
    }
}

/// With everything to be broken, and somebody about whom nothing hurts, they
/// go about between the houses and touch none.
#[test]
fn a_sleeping_town_is_left_alone() {
    for species in FOES {
        let town = land(|x, z| {
            let house = x.rem_euclid(500) < 200 && z.rem_euclid(500) < 200;
            (if house { 150 } else { 0 }, None)
        });
        let mut s = Fighting::new(town, DVec3::new(300.0, 0.0, 300.0));
        (s.prey, s.f.foes.breaks) = (false, true);
        s.put(species, DVec3::new(300.0, 0.0, 800.0));
        s.run(90);
        assert!(s.deeds.is_empty(), "{species:?}: {:?}", s.deeds);
        assert!(!s.f.animals.is_empty(), "{species:?} is still about");
    }
}

/// Over the sky islands they come, but never where there's a heavenly city.
#[test]
fn no_foe_comes_to_a_heavenly_city() {
    use brickstead_worldgen::realms::Isle;
    const SKY: i64 = brickstead_common::layer::SKY_FROM as i64 * 640;
    let come = |isle: Isle| {
        let made = land(|_, _| (0, None));
        let mut map = Map::default();
        for ((_, at), mut tile) in made.tiles {
            (tile.isle, tile.base) = (Some(isle), SKY);
            map.tiles.insert((Layer::Sky, at), tile);
        }
        let mut s = Fighting::new(map, DVec3::new(0.0, SKY as f64, 0.0));
        s.f.wild = true;
        (0..60 * 30 * 30).any(|_| {
            s.step();
            s.f.foes_about() > 0
        })
    };
    assert!(come(Isle::Meadow), "nor do they come elsewhere");
    assert!(!come(Isle::City));
}
