//! What's heard of the land about: birds in the woods by day and crickets
//! by night, the sea, streams, falls, caves and the realms over and under
//! the world ([`Ambience`]), and now and then a call from afar: an owl, a
//! woodpecker, a drop falling somewhere in the dark. (Weather's own sounds
//! are in `weather`.)

use brickstead_common::colour;
use brickstead_common::water::Fluid;
use brickstead_worldgen::biome::{self, Biome};
use brickstead_worldgen::realms::rooms::Kind;
use brickstead_worldgen::{SEA_LEVEL, realms};
use glam::DVec3;

use crate::sound::{Ambience, Mix, Rng, Sound};
use crate::terrain::Terrain;

/// Seconds between looks round, and how long the sounds take to follow.
const LOOK: f64 = 0.5;
const FOLLOW: f64 = 1.5;

/// The time and the weather.
pub struct Out {
    /// Time of day, 0 to 1 from midnight.
    pub hour: f64,
    pub rain: f32,
    /// How much of what's overhead is roof, 0 to 1.
    pub roofed: f32,
    /// How far it's winter here, 0 to 1.
    pub winter: f32,
}

/// What there is about the player, 0 to 1 each.
#[derive(Clone, Debug, Default)]
struct Around {
    /// The biomes, and how much of the land each is.
    land: Vec<(Biome, f32)>,
    /// How near they are.
    sea: f32,
    stream: f32,
    falls: f32,
    lava: f32,
    /// How far into the ground, off the ground, and into the sky and the
    /// depths.
    deep: f32,
    high: f32,
    sky: f32,
    hell: f32,
    /// How near a heavenly city is.
    heaven: f32,
    /// How near a chimney of the deep is, whose fire's heard through the
    /// rock.
    warm: f32,
    under: bool,
    /// How far out in space, where there's no air for any sound.
    out: f32,
    /// In the backrooms: what they're like here, and whether it's lit.
    rooms: Option<(Kind, bool)>,
}

#[derive(Default)]
pub struct Soundscape {
    around: Around,
    look: f64,
    /// `Around::warm`, eased: it's seen as haze as well.
    warm: f32,
    /// How much water is coming where there was none, 0 to 1.
    rushing: f32,
    /// Seconds, for what's alive to grow louder and softer by.
    secs: f64,
    now: Mix,
    calls: Vec<(Sound, f32, f32)>,
    rng: Rng,
}

fn smooth(from: f64, to: f64, x: f64) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// How much of a day it is at `hour`: 0 by night, 1 by day.
fn daylight(hour: f64) -> f32 {
    smooth(0.21, 0.29, hour) * (1.0 - smooth(0.73, 0.81, hour))
}

/// Whether it's bare rock or snow at (x, z), as high in the mountains:
/// whatever grows round them, nothing there does.
fn bare(terrain: &Terrain, x: f64, z: f64) -> bool {
    use brickstead_worldgen::relief::ROCK_LINE;
    let h = terrain.ground(x, z) as i64;
    let what = biome::top_colour(terrain.seed(), x as i64, z as i64, h, h >= ROCK_LINE);
    matches!(
        what,
        colour::SNOW
            | colour::ROCK
            | colour::ROCK_LIGHT
            | colour::DARK_GREY
            | colour::BASALT
            | colour::OBSIDIAN
            | colour::ASH
            | colour::CINDER
            | colour::SCORCHED
    )
}

/// How loud `jets` (their nozzles) are at `at`, all of them: each a good way
/// off, and more behind it than before it.
pub fn jets(at: DVec3, jets: impl Iterator<Item = (DVec3, DVec3)>) -> f32 {
    let loud: f32 = jets
        .map(|(nozzle, out)| {
            let to = at - nozzle;
            let behind = to.normalize_or_zero().dot(out) as f32;
            (near(to.length(), 500.0) * (0.75 + 0.25 * behind)).powi(2)
        })
        .sum();
    0.8 * loud.sqrt().min(1.0)
}

/// The same of `pumps`, which are only heard close by.
pub fn pumps(at: DVec3, pumps: impl Iterator<Item = DVec3>) -> f32 {
    let loud: f32 = pumps
        .map(|p| near(at.distance(p), 45.0))
        .filter(|n| *n > 0.02)
        .map(|n| n * n)
        .sum();
    0.5 * loud.sqrt().min(1.0)
}

/// How near something `far` units off is, half at `half`.
fn near(far: f64, half: f64) -> f32 {
    (1.0 / (1.0 + (far / half).powi(2))) as f32
}

/// How near `at` is to a heavenly city: 1 in its streets.
fn heaven(seed: u64, at: DVec3) -> f32 {
    use realms::{Isle, isles_round};
    (isles_round(seed, (at.x, at.z), 4000.0).into_iter())
        .filter(|i| i.0 == Isle::City)
        .map(|(_, ground, r)| {
            // (`ground` is half way out from its middle, so it's not from
            // there that it's measured but by the city's own reach.)
            let off = (ground.with_y(0.0).distance(at.with_y(0.0)) - r).max(0.0);
            let up = ((at.y - ground.y).abs() - 600.0).max(0.0);
            near(off.hypot(up), 500.0)
        })
        .fold(0.0, f32::max)
}

impl Ambience {
    /// What's alive isn't always as loud: how much of it there is after
    /// `secs`. At times the crickets all but stop.
    fn drift(self, secs: f64) -> f32 {
        let least = match self {
            Self::Crickets => 0.1,
            Self::Woods | Self::Jungle | Self::JungleNight | Self::City => 0.45,
            _ => return 1.0,
        };
        let t = secs * std::f64::consts::TAU;
        let wave = 0.5 + 0.3 * (t / 47.0).sin() + 0.2 * (t / 19.0 + self as u8 as f64).sin();
        least + (1.0 - least) * wave as f32
    }
}

impl Around {
    fn look(at: DVec3, falls: &[DVec3], terrain: &Terrain) -> Self {
        let wg = terrain.generated();
        let mut a = Self {
            under: crate::water::under(terrain, at) == Some(Fluid::Water),
            ..Self::default()
        };
        (a.sky, a.hell) = realms::depth(at.y);
        a.out = realms::space::out(at.y);
        a.rooms = realms::rooms::Floor::at(terrain.seed(), at.y as i64)
            .map(|f| (f.kind, !f.is_dark(at.x, at.z) && !terrain.is_cut_off(at)));
        let lava = |x: f64, z: f64| {
            let at = at + DVec3::new(x, 0.0, z);
            Some((at.with_y(terrain.lava_top(at)?) - at).length() + x.hypot(z))
        };
        let spots = [
            (0.0, 0.0),
            (250.0, 0.0),
            (-250.0, 0.0),
            (0.0, 250.0),
            (0.0, -250.0),
        ];
        let lava = spots.iter().filter_map(|&(x, z)| lava(x, z));
        a.lava = lava.min_by(f64::total_cmp).map_or(0.0, |d| near(d, 250.0));
        a.warm = wg.chimney_warmth(at) as f32;
        if a.sky > 0.0 && a.out < 1.0 {
            a.heaven = heaven(terrain.seed(), at);
        }
        if a.sky.max(a.hell) >= 1.0 {
            return a;
        }
        if realms::buried(at.y) >= 1.0 {
            // (Nothing of the land is heard down there.)
            a.deep = 1.0;
            return a;
        }
        let ground = terrain.ground(at.x, at.z).max(SEA_LEVEL as f64);
        a.deep = smooth(30.0, 200.0, ground - at.y);
        a.high = smooth(300.0, 5000.0, at.y - ground);
        for (x, z) in spots {
            let (x, z) = (at.x + 3.0 * x, at.z + 3.0 * z);
            // Nothing lives on open water, whatever the shore's like; and
            // ice is ice.
            let b = if terrain.ground(x, z) >= SEA_LEVEL as f64 {
                let b = wg.biome(x as i64, z as i64);
                if b != Biome::City && bare(terrain, x, z) {
                    Biome::Snowy
                } else {
                    b
                }
            } else if biome::icebound(terrain.seed(), x, z) {
                Biome::Arctic
            } else {
                continue;
            };
            match a.land.iter_mut().find(|l| l.0 == b) {
                Some(l) => l.1 += 0.2,
                None => a.land.push((b, 0.2)),
            }
        }
        // Water, here and in rings further and further out.
        for (k, far) in [0.0, 120.0, 300.0, 700.0, 1400.0, 2400.0]
            .into_iter()
            .enumerate()
        {
            for i in 0..8 {
                let angle = (i as f64 + 0.5 * k as f64) * std::f64::consts::TAU / 8.0;
                let (x, z) = (at.x + far * angle.cos(), at.z + far * angle.sin());
                let (bx, bz) = (x as i64, z as i64);
                if biome::icebound(terrain.seed(), x, z) {
                    continue;
                }
                let off = |level: f64| far.hypot(at.y - level);
                if let Some(r) = wg.river(bx, bz).filter(|r| r.off < r.width) {
                    // (Slow water's silent.)
                    let runs = smooth(5.0, 60.0, r.speed);
                    a.stream = a.stream.max(runs * near(off(r.level as f64), 220.0));
                } else if terrain.ground(x, z) < SEA_LEVEL as f64 - 20.0 {
                    a.sea = a.sea.max(near(off(SEA_LEVEL as f64), 900.0));
                }
                if far == 0.0 {
                    break;
                }
            }
        }
        // (Out on the ice there are no waves, and they don't reach far
        // under its edge.)
        if ground == SEA_LEVEL as f64 && biome::icebound(terrain.seed(), at.x, at.z) {
            a.sea = 0.5 * a.sea * a.sea;
        }
        // (It's the shore that's heard, not the open sea.)
        if terrain.ground(at.x, at.z) < SEA_LEVEL as f64 - 600.0 {
            a.sea *= 0.6;
        }
        a.falls = (falls.iter())
            .map(|f| near(f.distance(at), 260.0))
            .fold(0.0, f32::max);
        a
    }

    /// How much of the land is as `share` has it, by biome.
    fn land(&self, share: impl Fn(Biome) -> f32) -> f32 {
        self.land.iter().map(|&(b, k)| k * share(b)).sum()
    }

    /// How loud each sound is to be.
    fn mix(&self, out: &Out) -> Mix {
        let mut mix = [0.0; Ambience::ALL.len()];
        let mut set = |what: Ambience, v: f32| mix[what as usize] = v;
        if self.under {
            set(Ambience::Underwater, 0.8);
            return mix;
        }
        if let Some((kind, lit)) = self.rooms {
            // The lamps, or in the dark that they aren't, and what it's like.
            // (Steady: any more of it would wear one out.)
            set(Ambience::Hum, if lit { 0.32 } else { 0.04 });
            set(Ambience::Cave, if lit { 0.1 } else { 0.5 });
            match kind {
                Kind::Pools => set(Ambience::Baths, 0.3),
                Kind::Pipes => set(Ambience::Boiler, if lit { 0.34 } else { 0.18 }),
                Kind::Garage => set(Ambience::CarPark, 0.3),
                Kind::Stores => set(Ambience::Depths, 0.1),
                Kind::Lobby | Kind::Hotel => {}
            }
            return mix;
        }
        let world = 1.0 - (self.sky + self.hell).min(1.0);
        let indoors = 1.0 - 0.65 * out.roofed;
        // What's heard only in the open, near the ground, and in the dry.
        let open = world * (1.0 - self.deep) * indoors;
        let life = open * (1.0 - self.high) * (1.0 - 0.8 * out.rain);
        let day = daylight(out.hour);
        let night = 1.0 - day;
        use Biome::*;
        let woods = self.land(|b| match b {
            Forest => 1.0,
            Temperate | Magical => 0.7,
            Autumn | Meadow => 0.5,
            Taiga | City => 0.25,
            _ => 0.0,
        });
        let crickets = self.land(|b| match b {
            Temperate | Forest | Meadow | Autumn | Steppe | Magical => 1.0,
            Desert | Badlands | City => 0.4,
            _ => 0.0,
        });
        let jungle = self.land(|b| match b {
            Jungle | Rainforest => 1.0,
            Tropical => 0.4,
            _ => 0.0,
        });
        let desert = self.land(|b| match b {
            Desert | Badlands => 1.0,
            _ => 0.0,
        });
        let bare = self.land(|b| match b {
            Arctic => 1.0,
            Snowy | Taiga => 0.6,
            _ => 0.0,
        });
        let city = self.land(|b| if b == City { 1.0 } else { 0.0 });
        set(
            Ambience::Woods,
            0.28 * woods * day * life * (1.0 - 0.75 * out.winter),
        );
        set(
            Ambience::Crickets,
            0.13 * crickets * night * life * (1.0 - out.winter),
        );
        set(Ambience::Jungle, 0.45 * jungle * day * life);
        set(Ambience::JungleNight, 0.45 * jungle * night * life);
        set(Ambience::Desert, 0.4 * desert * open * (1.0 - self.high));
        set(Ambience::City, 0.4 * city * (0.4 + 0.6 * day) * life);
        // (Up among the islands it's mostly moving air, too; and further up
        // there's none.)
        let aloft = self.sky * (1.0 - 0.6 * self.heaven) * indoors * (1.0 - self.out);
        set(
            Ambience::Breeze,
            0.25 * (1.0 - desert - bare).max(0.0) * open + 0.25 * aloft,
        );
        set(
            Ambience::Wind,
            (0.2 * bare + 0.35 * self.high) * open + 0.2 * aloft,
        );
        set(Ambience::Sea, 0.8 * self.sea * open);
        // (These are loud enough to be heard in caves too.)
        set(Ambience::Stream, 0.6 * self.stream * world * indoors);
        set(Ambience::Waterfall, 0.9 * self.falls);
        set(
            Ambience::Lava,
            (0.7 * self.lava).max(0.25 * self.warm * world),
        );
        set(Ambience::Cave, 0.6 * self.deep * world);
        set(Ambience::Depths, 0.8 * self.hell.max(0.6 * self.warm));
        // (One steady note between 300 and 1300 Hz, where ears are keen: it
        // measures 12 dB(A) over the wind at the same volume, and is a loud hum
        // unless it's kept far behind it.)
        set(Ambience::Heights, 0.07 * aloft);
        set(Ambience::Heaven, 0.45 * self.heaven);
        mix
    }

    /// What may call from afar, and how often in a minute.
    fn calls(&self, out: &Out) -> Vec<(Sound, f32)> {
        if self.under {
            return Vec::new();
        }
        if let Some((kind, lit)) = self.rooms {
            // (Near by one hears the pools' own drops fall: `particles`.)
            let of = |k: Kind, much: f32| if kind == k { much } else { 0.0 };
            let dark = if lit { 0.0 } else { 1.0 };
            let calls = [
                (
                    Sound::Drip,
                    0.6 + of(Kind::Pools, 4.0) + of(Kind::Pipes, 2.0),
                ),
                (Sound::Groan, 0.2 + 1.3 * dark),
                (
                    Sound::PipeKnock,
                    of(Kind::Pipes, 3.0) + of(Kind::Hotel, 0.4),
                ),
                (Sound::Flicker, 1.2 * (1.0 - dark)),
                (Sound::FarDoor, 0.35 - of(Kind::Pools, 0.35)),
            ];
            return calls.into_iter().filter(|c| c.1 > 0.0).collect();
        }
        let world = 1.0 - (self.sky + self.hell).min(1.0);
        let life = world * (1.0 - self.deep) * (1.0 - self.high) * (1.0 - 0.8 * out.rain);
        let day = life * daylight(out.hour);
        let night = life - day;
        let on = |all: &[Biome]| self.land(|b| all.contains(&b) as u8 as f32);
        use Biome::*;
        let trees = on(&[Forest, Temperate, Autumn, Taiga, Magical]);
        // (No birds there are to be seen: those call for themselves, where they
        // are, and one looks for them.)
        let calls = [
            (Sound::Woodpecker, 0.5 * trees * day),
            (Sound::Owl, 1.5 * trees * night),
            (Sound::Coyote, 0.5 * on(&[Desert, Badlands, Steppe]) * night),
            (
                Sound::JungleCall,
                2.0 * on(&[Jungle, Rainforest]) * (day + night),
            ),
            (
                Sound::Cricket,
                9.0 * on(&[Temperate, Forest, Meadow, Autumn, Steppe, Magical])
                    * night
                    * (1.0 - out.winter),
            ),
            (Sound::Dog, 0.6 * on(&[City]) * (day + night)),
            (
                Sound::ShipHorn,
                0.4 * smooth(0.2, 0.6, self.sea as f64) * on(&[City]) * life,
            ),
            (
                Sound::Frog,
                4.0 * smooth(0.2, 0.7, self.stream as f64) * night * (1.0 - out.winter),
            ),
            (Sound::Ice, 0.4 * on(&[Arctic]) * life),
            (
                Sound::Chime,
                1.5 * on(&[Magical]) * life + 0.6 * self.sky * (1.0 - self.out),
            ),
            (Sound::Drip, 7.0 * self.deep * world),
            (Sound::Rockfall, 0.7 * self.deep * world),
            (Sound::Groan, 1.5 * self.hell.max(0.8 * self.warm)),
        ];
        calls.into_iter().filter(|c| c.1 > 0.0).collect()
    }
}

impl Soundscape {
    /// Water comes where there was none, at `fronts`, heard at `at`: it's
    /// loud as long as it does, `dt` seconds on.
    pub fn rush(&mut self, dt: f64, at: DVec3, fronts: &[crate::glide::Front]) {
        let much: f32 = (fronts.iter())
            .map(|f| f.wide as f32 / 40.0 * near(f.at.distance(at), 250.0))
            .sum();
        // (Up at once; it's told of a few times a second.)
        let fades = (-dt / 0.9).exp() as f32;
        self.rushing = (self.rushing * fades).max(much.min(1.0));
    }

    /// How loud that is, 0 to 1.
    pub fn rushing(&self) -> f32 {
        self.rushing
    }

    /// How near a chimney of the deep is, 0 to 1.
    pub fn warm(&self) -> f32 {
        self.warm
    }

    /// `dt` seconds on, heard at `at`, with the feet of `falls` near by:
    /// how loud each ambience is now.
    pub fn update(
        &mut self,
        dt: f64,
        at: DVec3,
        out: &Out,
        falls: &[DVec3],
        terrain: &Terrain,
    ) -> Mix {
        self.look -= dt;
        self.warm += (self.around.warm - self.warm) * (1.5 * dt as f32).min(1.0);
        if self.look < 0.0 {
            self.look = LOOK;
            self.around = Around::look(at, falls, terrain);
        }
        self.go(dt, out)
    }

    fn go(&mut self, dt: f64, out: &Out) -> Mix {
        let mut to = self.around.mix(out);
        self.secs += dt;
        for what in Ambience::ALL {
            to[what as usize] *= what.drift(self.secs);
        }
        let ease = (1.0 - (-dt / FOLLOW).exp()) as f32;
        for (i, (now, to)) in self.now.iter_mut().zip(to).enumerate() {
            // (Diving, and coming up, is sudden.)
            let under = self.around.under || i == Ambience::Underwater as usize;
            *now += (to - *now) * if under { 1.0 } else { ease };
            if to == 0.0 && *now < 0.004 {
                *now = 0.0;
            }
        }
        for (sound, often) in self.around.calls(out) {
            if self.rng.next() < often / 60.0 * dt as f32 {
                let volume = 0.25 + 0.6 * self.rng.next();
                let way = std::f32::consts::TAU * self.rng.next();
                let volume = volume * (1.0 - 0.6 * out.roofed * (1.0 - self.around.deep));
                self.calls.push((sound, volume, way));
            }
        }
        self.now
    }

    /// Calls from afar since last taken: how loud, and from which way
    /// round (radians).
    pub fn take_calls(&mut self) -> Vec<(Sound, f32, f32)> {
        std::mem::take(&mut self.calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRY: Out = Out {
        hour: 0.5,
        rain: 0.0,
        roofed: 0.0,
        winter: 0.0,
    };
    const NIGHT: Out = Out { hour: 0.0, ..DRY };

    fn on(land: Biome) -> Around {
        Around {
            land: vec![(land, 1.0)],
            ..Default::default()
        }
    }

    #[test]
    fn birds_sing_by_day_and_crickets_by_night() {
        let wood = on(Biome::Forest);
        let loud = |mix: Mix, what: Ambience| mix[what as usize];
        assert!(loud(wood.mix(&DRY), Ambience::Woods) > 0.15);
        assert_eq!(loud(wood.mix(&DRY), Ambience::Crickets), 0.0);
        assert_eq!(loud(wood.mix(&NIGHT), Ambience::Woods), 0.0);
        assert!(loud(wood.mix(&NIGHT), Ambience::Crickets) > 0.1);
        let heard = |a: &Around, out, s| a.calls(out).iter().any(|c| c.0 == s);
        let winter = Out {
            winter: 1.0,
            ..NIGHT
        };
        assert_eq!(loud(wood.mix(&winter), Ambience::Crickets), 0.0);
        assert!(!heard(&wood, &winter, Sound::Cricket) && heard(&wood, &winter, Sound::Owl));
        assert!(heard(&wood, &NIGHT, Sound::Owl) && !heard(&wood, &DRY, Sound::Owl));
    }

    /// Among the sky islands the air's heard, and the hum of the heights only
    /// faintly behind it.
    #[test]
    fn up_in_the_sky_the_wind_is_over_the_hum() {
        let up = Around {
            sky: 1.0,
            ..on(Biome::Forest)
        };
        let mix = up.mix(&DRY);
        let hum = mix[Ambience::Heights as usize];
        assert!(hum > 0.0 && hum < 0.1, "{hum}");
        assert!(mix[Ambience::Wind as usize] > 2.0 * hum);
        assert!(mix[Ambience::Breeze as usize] > 2.0 * hum);
        assert_eq!(mix[Ambience::Woods as usize], 0.0);
    }

    #[test]
    fn deep_down_only_the_cave_is_heard() {
        let cave = Around {
            deep: 1.0,
            ..on(Biome::Jungle)
        };
        for (what, v) in Ambience::ALL.into_iter().zip(cave.mix(&DRY)) {
            assert_eq!(v > 0.0, what == Ambience::Cave, "{what:?} at {v}");
        }
        let calls = cave.calls(&DRY);
        assert!((calls.iter()).all(|c| matches!(c.0, Sound::Drip | Sound::Rockfall)));
    }

    #[test]
    fn under_water_nothing_else_is_heard() {
        let sea = Around {
            under: true,
            sea: 1.0,
            falls: 1.0,
            ..on(Biome::Tropical)
        };
        assert_eq!(sea.mix(&DRY).iter().filter(|&&v| v > 0.0).count(), 1);
        assert!(sea.calls(&DRY).is_empty());
    }

    /// High on a mountain it's wind and eagles, whatever wood is round its
    /// foot.
    #[test]
    fn no_woods_are_heard_on_bare_mountains() {
        let terrain = Terrain::new(55);
        let at = DVec3::new(42_456.0, 3338.0, 317_309.0);
        let a = Around::look(at, &[], &terrain);
        assert_eq!(a.mix(&DRY)[Ambience::Woods as usize], 0.0, "{a:?}");
        assert!(a.mix(&DRY)[Ambience::Wind as usize] > 0.05, "{a:?}");
        let calls = a.calls(&DRY);
        assert!(!calls.iter().any(|c| c.0 == Sound::Woodpecker));
    }

    /// Out on the ice of a cold lake it's wind and creaking ice: no birds
    /// of the woods on its shores, and hardly a wave.
    #[test]
    fn frozen_lakes_are_quiet() {
        let terrain = Terrain::new(55);
        let a = Around::look(DVec3::new(12_903.0, 10.0, 306_128.0), &[], &terrain);
        let mix = a.mix(&DRY);
        assert_eq!(mix[Ambience::Woods as usize], 0.0, "{a:?}");
        assert!(mix[Ambience::Sea as usize] < 0.05, "{a:?}");
        assert!(mix[Ambience::Wind as usize] > 0.1, "{a:?}");
        let calls = a.calls(&DRY);
        assert!(!calls.iter().any(|c| c.0 == Sound::Woodpecker));
        assert!(calls.iter().any(|c| c.0 == Sound::Ice));
    }

    #[test]
    fn calls_come_now_and_then() {
        let mut s = Soundscape {
            around: on(Biome::Forest),
            ..Default::default()
        };
        for _ in 0..60 * 60 * 10 {
            s.go(1.0 / 60.0, &DRY);
        }
        let n = s.take_calls().len();
        assert!((1..15).contains(&n), "{n} in ten minutes");
    }

    /// Looking round in a real world finds what's there.
    #[test]
    fn the_land_about_is_found() {
        let t = Terrain::new(55);
        let up = |x: f64, z: f64, by: f64| {
            let y = t.ground(x, z).max(SEA_LEVEL as f64);
            Around::look(DVec3::new(x, y + by, z), &[], &t)
        };
        // By the small harbour of a report.
        assert!(up(-117_526.0, 279_672.0, 60.0).sea > 0.4);
        let all: f32 = up(0.0, 0.0, 60.0).land.iter().map(|l| l.1).sum();
        assert!((all - 1.0).abs() < 1e-3);
        assert_eq!(up(0.0, 0.0, 60.0).deep, 0.0);
        assert_eq!(up(0.0, 0.0, -400.0).deep, 1.0);
        assert!(up(0.0, 0.0, 9000.0).high > 0.9);
    }
}
