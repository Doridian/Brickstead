//! The weather as the client sees it: the server's weather field
//! (`brickstead_worldgen::weather`) around the camera, eased so it changes
//! gently, whether it snows, and lightning and thunder.
//!
//! What it works out goes to the renderer as a [`View`]: the clouds
//! (`clouds.wgsl`) read it from a map of what's round the camera
//! (`airmap.rs`), so a storm can be seen coming; rain and snow (`weather.wgsl`) fall in a
//! box around the camera, stopped by the roofs (`weather/roofs.rs`).

use std::sync::Arc;

use brickstead_common::shape::ShapeRegistry;
use brickstead_common::weather::{Forced, Weather};
use brickstead_common::world::World;
use brickstead_worldgen::WorldGen;
use brickstead_worldgen::noise::smoothstep;
use brickstead_worldgen::realms;
use brickstead_worldgen::weather::whirl::{self, Twister};
use brickstead_worldgen::weather::{self, air, lift};
use glam::DVec3;

use crate::airmap::{AirMap, Map as Airs};
use crate::peaks::Plume;
use crate::sound::{Ambience, Mix, Sound};
use crate::storm::{Heard, Seen as Lightning, Storm};

mod foot;
mod roofs;
mod sky;

use foot::Feet;
pub use foot::Foot;
use roofs::Roofs;
pub use roofs::{ROOF_CELL, ROOF_CELLS};
pub use sky::{firelight, realm_sky, sky, wind};

/// Seconds the local weather takes to come most of the way to the
/// field's.
const EASE: f64 = 6.0;

/// What's drawn falling and blowing as snow is. (Numbered as in
/// `weather.wgsl`.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grit {
    Snow = 0,
    Sand = 1,
    Ember = 2,
    Ash = 3,
}

/// What the renderer needs.
#[derive(Clone, Debug)]
pub struct View {
    /// Here: cover, rain, snow (share of the rain falling as snow) and
    /// storm.
    pub here: [f32; 4],
    /// How thick the high veil of cloud is here, and how much of an omen
    /// there is of a tornado, 0 to 1 each.
    pub veil: f32,
    pub omen: f32,
    /// The wind by the ground here, units a second along x and z, and how
    /// far rain has been carried by it.
    pub wind: [f32; 2],
    pub rained: [f64; 2],
    /// The weather round about, and how far (units) into the map the camera
    /// is.
    pub airs: Arc<Airs>,
    pub airs_off: [f32; 2],
    /// Which way the wind up there goes (a unit long), and how far it has
    /// carried the clouds.
    pub way: (f64, f64),
    pub gone: (f64, f64),
    /// Tornadoes near, and what each stands on.
    pub twisters: Vec<(Twister, Foot)>,
    /// Seconds on the weather's clock, for the clouds to drift by.
    pub clock: f64,
    pub lightning: Lightning,
    /// Roof heights (units, world) over the camera's surroundings, and
    /// the world position of the first cell's corner, when rebuilt.
    pub roofs: Option<(DVec3, Vec<f32>)>,
    /// Seconds, for the rain to fall by.
    pub secs: f64,
    /// How far (units) the snow has fallen and been blown.
    /// East and south.
    pub snowed: [f64; 3],
    /// The wind that blows it, in units a second along x and z.
    pub blows: [f32; 2],
    /// How hard a gust is on, 0 to 1.
    pub gust: f32,
    /// How wet the ground is, 0 to 1.
    pub wet: f32,
    /// How murky it is, 0 to 1: fog, and cloud hanging low.
    pub murk: f32,
    /// How hard a snowstorm blows here, 0 to 1.
    pub blizzard: f32,
    /// What blows in it, or falls as snow does.
    pub grit: Grit,
    /// Smooth clouds over mountain tops, nearest first.
    pub caps: Vec<crate::peaks::Cap>,
    /// Volcanoes' smoke.
    pub plumes: Vec<Plume>,
    /// How hard the ground shakes, 0 to 1.
    pub quake: f32,
}

/// Seconds on the weather's clock, and the weather forced, if any.
pub type Clock = (f64, Option<Forced>);

/// `now` brought by `ease` of the way to `to`; or all of it, the first time.
fn eased<const N: usize>(now: &mut Option<[f32; N]>, to: [f32; N], ease: f32) -> [f32; N] {
    let was = now.unwrap_or(to);
    *now.insert(std::array::from_fn(|i| was[i] + (to[i] - was[i]) * ease))
}

pub struct WeatherState {
    seed: u64,
    here: Option<[f32; 4]>,
    airs: AirMap,
    /// How much of the world's weather there is as high up as we are.
    left: f32,
    /// Here, eased as that: the wind, veil, fog and omen.
    more: Option<[f32; 5]>,
    /// How loud the nearest tornado is.
    roar: f32,
    rained: [f64; 2],
    storm: Storm,
    /// How hard the ground shook last, and seconds until a volcano is
    /// heard again.
    shook: f32,
    boom: f64,
    roofs: Roofs,
    /// How much of what's overhead is roof (0 to 1) as it's heard, easing
    /// over to what it is.
    muffled: f32,
    secs: f64,
    snowed: [f64; 3],
    gust: f32,
    /// How shut in the player is, 0 to 1: as last looked, and easing over
    /// to that; and seconds until the next look.
    shut: [f32; 2],
    /// What time of year it is.
    pub year: brickstead_common::season::Year,
    /// Whether tornadoes move nothing here, by the world's rules.
    pub still: bool,
    /// Whether volcanoes erupt here.
    pub erupt: bool,
    shut_in: f64,
    wet: Option<f64>,
    /// How hard sand, and embers, blow and how much ash falls, eased.
    grits: Option<[f32; 4]>,
    peaks: crate::peaks::Peaks,
    feet: Feet,
}

/// The weather `here` with `much` grit in it, blowing as `hard`: as snow, or
/// a snowstorm, instead of any rain.
fn blown(here: [f32; 4], much: f32, hard: f32) -> [f32; 4] {
    [here[0], here[1].max(much), 1.0, here[3].max(hard)]
}

/// How hard it storms with snow (or sand) in the weather `here` (cover, rain, snow,
/// storm).
fn blizzard([_, rain, snow, storm]: [f32; 4]) -> f32 {
    rain * storm * smoothstep(0.3, 0.8, snow as f64) as f32
}

/// Dev aids: `BRICKSTEAD_WEATHER` forces a kind (as `/weather` names them;
/// a tornado or hurricane a minute old, by where the camera starts), and
/// `BRICKSTEAD_WEATHER_SECS` stops the weather's clock at that.
/// `BRICKSTEAD_WEATHER_AT="x,z"` and `BRICKSTEAD_WEATHER_AGE` say where and
/// how old (seconds) a tornado or hurricane is instead.
#[cfg(not(target_arch = "wasm32"))]
pub fn asked_for(clock: Option<Clock>, cam: DVec3) -> Option<Clock> {
    use std::sync::LazyLock;
    fn var(name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    static KIND: LazyLock<Option<Weather>> =
        LazyLock::new(|| Weather::by_name(&var("BRICKSTEAD_WEATHER")?));
    static SECS: LazyLock<Option<f64>> =
        LazyLock::new(|| var("BRICKSTEAD_WEATHER_SECS")?.parse().ok());
    static AGE: LazyLock<f64> = LazyLock::new(|| {
        let age = var("BRICKSTEAD_WEATHER_AGE").and_then(|s| s.parse().ok());
        age.unwrap_or(60.0)
    });
    static FROM: std::sync::OnceLock<(DVec3, f64)> = std::sync::OnceLock::new();
    let (secs, forced) = clock?;
    let secs = SECS.unwrap_or(secs);
    let Some(kind) = *KIND else {
        return Some((secs, forced));
    };
    let (at, since) = *FROM.get_or_init(|| {
        let at = var("BRICKSTEAD_WEATHER_AT").and_then(|at| {
            let (x, z) = at.split_once(',')?;
            Some(DVec3::new(x.parse().ok()?, 0.0, z.parse().ok()?))
        });
        (at.unwrap_or(cam), secs - *AGE)
    });
    let forced = Forced {
        kind,
        x: at.x,
        z: at.z,
        since,
    };
    Some((secs, Some(forced)))
}

/// Something that goes from one number (0 to 1) to another by chance, one
/// for each 1 of `t`. `which` of them: they're all different.
fn wander(t: f64, which: u64) -> f64 {
    let at = |i: f64| {
        let h = (i as i64 as u64 ^ which << 40).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let h = (h ^ h >> 29).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        (h >> 40) as f64 / (1u64 << 24) as f64
    };
    let (i, f) = (t.floor(), t.fract());
    let f = f * f * (3.0 - 2.0 * f);
    at(i) + (at(i + 1.0) - at(i)) * f
}

/// How murky it is at `clock`, 0 to 1: at times when it rains, and for a
/// while after, when the land's still `wet`. Storms blow it away.
fn murk(clock: f64, [_, rain, _, storm]: [f32; 4], wet: f32) -> f32 {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(v) = *FORCED_MURK {
        return v;
    }
    let spell = smoothstep(0.42, 0.72, wander(clock / 240.0, 7)) as f32;
    spell * rain.max(0.6 * wet) * (1.0 - 0.75 * storm)
}

/// Dev aid: BRICKSTEAD_MURK=0..1 sets how murky it is.
#[cfg(not(target_arch = "wasm32"))]
static FORCED_MURK: std::sync::LazyLock<Option<f32>> =
    std::sync::LazyLock::new(|| std::env::var("BRICKSTEAD_MURK").ok()?.parse().ok());

/// How hard a gust is on after `secs`, 0 to 1: mostly it's lighter, and now
/// and then it's hard.
fn gusting(secs: f64) -> f64 {
    let slow = wander(secs / 5.0, 1);
    let quick = wander(secs / 1.3, 2);
    smoothstep(0.25, 0.85, 0.65 * slow + 0.35 * quick)
}

/// How far off (units) walls still shut one in.
const WALLS: f64 = 700.0;

/// How shut in one is at `at`, 0 to 1: by how many ways out there are.
fn shut_in(reg: &ShapeRegistry, world: &World, at: DVec3) -> f32 {
    let firm =
        |b: &brickstead_common::world::Brick| reg.get(b.kind.shape).is_some_and(|s| !s.is_soft());
    let mut hits = 0;
    for i in 0..16 {
        // Level all round, and up all round.
        let turn = (i as f64 + 0.3) * std::f64::consts::TAU / 8.0;
        let up: f64 = if i < 8 { 0.08 } else { 1.0 };
        let dir = DVec3::new(turn.cos(), up, turn.sin()).normalize();
        hits += world.raycast_by(reg, at, dir, WALLS, firm).is_some() as u32;
    }
    smoothstep(0.55, 0.95, hits as f64 / 16.0) as f32
}

impl WeatherState {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            here: None,
            airs: AirMap::new(seed),
            left: 1.0,
            more: None,
            roar: 0.0,
            rained: [0.0; 2],
            storm: Storm::default(),
            shook: 0.0,
            boom: 4.0,
            roofs: Roofs::default(),
            muffled: 0.0,
            secs: 0.0,
            snowed: [0.0; 3],
            gust: 0.0,
            shut: [0.0; 2],
            year: Default::default(),
            still: false,
            erupt: true,
            shut_in: 0.0,
            wet: None,
            grits: None,
            peaks: Default::default(),
            feet: Feet::default(),
        }
    }

    /// The world whose weather it is.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// How the air moves at `p` at `hour` (0 to 1 from midnight), units a
    /// second, for someone on a glider.
    pub fn air(&self, p: DVec3, hour: f64, (secs, forced): Clock) -> DVec3 {
        let left = realms::weather(p.y) as f64;
        let look = weather::at(self.seed, p.x, p.z, secs, forced);
        let now = lift::Now {
            seed: self.seed,
            secs,
            forced,
            hour,
            look,
        };
        let mut wind = weather::wind(self.seed, p, secs, forced);
        if self.still {
            let round = whirl::twisters(self.seed, p.x, p.z, secs, forced);
            wind -= round.iter().map(|t| t.wind(p)).sum::<DVec3>();
        }
        left * wind + DVec3::Y * now.at(p)
    }

    /// Where near `eye` the air rises best at `hour`: the foot of it.
    pub fn best_lift(&self, eye: DVec3, hour: f64, (secs, forced): Clock) -> Option<DVec3> {
        let now = lift::Now {
            seed: self.seed,
            secs,
            forced,
            hour,
            look: weather::at(self.seed, eye.x, eye.z, secs, forced),
        };
        now.thermals(eye.x, eye.z)
            .filter(|t| t.rises > 60.0)
            .max_by(|a, b| a.rises.total_cmp(&b.rises))
            .map(|t| {
                let (x, z) = t.middle(t.ground + 1300.0);
                DVec3::new(x, t.ground, z)
            })
    }

    /// Which way the wind blows by the ground (a unit long).
    pub fn way(&self) -> DVec3 {
        let [x, z, ..] = self.more.unwrap_or_default();
        DVec3::new(x as f64, 0.0, z as f64)
            .try_normalize()
            .unwrap_or(DVec3::X)
    }

    /// How a tornado's wind drags at someone on foot at `p`: not in a house.
    pub fn drags(&self, p: DVec3, (secs, forced): Clock) -> DVec3 {
        if self.still {
            return DVec3::ZERO;
        }
        let shelter = (1.0 - self.shut[1].max(self.muffled)) as f64;
        whirl::twisters(self.seed, p.x, p.z, secs, forced)
            .iter()
            .map(|t| t.wind(p))
            .sum::<DVec3>()
            * shelter
            * realms::weather(p.y) as f64
    }

    /// Move on by `dt` seconds with the camera at `cam` and the server's
    /// weather clock (if joined). Returns the sounds to play, with their
    /// volumes.
    pub fn update(
        &mut self,
        dt: f64,
        cam: DVec3,
        clock: Option<Clock>,
        world: Option<(&ShapeRegistry, &World)>,
        made: Option<&WorldGen>,
    ) -> (View, Vec<Heard>) {
        let mut sounds = Vec::new();
        self.secs += dt;
        let clock = clock.unwrap_or((0.0, Some(Weather::Clear.into())));
        let look = weather::at(self.seed, cam.x, cam.z, clock.0, clock.1);
        let snow = weather::snow(self.seed, cam, &self.year, clock.1);
        let twisters = whirl::twisters(self.seed, cam.x, cam.z, clock.0, clock.1);
        let omen = whirl::omen_at(&twisters, cam.x, cam.z) as f32;
        let ease = (1.0 - (-dt / EASE).exp()) as f32;
        let here = eased(
            &mut self.here,
            [look.cover, look.rain, snow, look.storm],
            ease,
        );
        let [wx, wz] = look.wind;
        let more = eased(&mut self.more, [wx, wz, look.veil, look.fog, omen], ease);
        let wind = [more[0], more[1]];
        for (rained, wind) in self.rained.iter_mut().zip(wind) {
            *rained += dt * wind as f64;
        }
        self.airs.year = self.year;
        let airs = self.airs.step(dt, cam, clock.0, clock.1);
        let loud = |t: &Twister| {
            let far = (t.x - cam.x).hypot(t.z - cam.z);
            (t.down / (1.0 + (far / 4500.0).powi(2))) as f32
        };
        self.roar = twisters.iter().map(loud).fold(0.0, f32::max) * realms::weather(cam.y);
        let twisters = (twisters.into_iter())
            .filter(|t| t.down > 0.0)
            .collect::<Vec<_>>();
        let twisters = (self.feet).under(dt, twisters, |x, z| {
            foot::land(x, z, made?, world, &self.year)
        });
        // None of it in the realms, to see or to hear.
        let left = realms::weather(cam.y);
        self.left = left;
        // (There's no land to have them under the ground.)
        let (caps, plumes) = if realms::buried(cam.y) >= 1.0 {
            (Vec::new(), Vec::new())
        } else {
            (
                self.peaks.caps(self.seed, cam, clock.0),
                crate::peaks::plumes(self.seed, cam, clock, self.erupt),
            )
        };
        if left < 0.5 {
            self.storm.clear();
        } else {
            sounds = self.lightning(dt, cam, here, &plumes);
            self.volcano_sounds(dt, cam, &plumes, &mut sounds);
        }
        let quake = crate::peaks::quake(&plumes, cam, clock.0);
        if quake > 0.0 && self.shook == 0.0 {
            // (It's under one's feet, not to one side.)
            sounds.push((Sound::Quake, 0.4 + 0.6 * quake, cam));
        }
        self.shook = quake;
        let dry = shelter(here, cam.y);
        // Sand blows as snow does, but for its colour.
        // So do embers and ash in the depths.
        let sand = weather::sand(self.seed, cam.x, cam.z, clock.0, clock.1);
        let deep = realms::depth(cam.y).1;
        let (fire, ash) = if deep > 0.0 {
            weather::depths(self.seed, cam.x, cam.z, clock.0, clock.1)
        } else {
            (0.0, 0.0)
        };
        let falls = crate::peaks::ash(&plumes, cam);
        let grits = eased(&mut self.grits, [sand, fire, ash, falls], ease);
        let sand = shelter([0.0, grits[0], 0.0, 0.0], cam.y)[1];
        let fire = grits[1] * deep;
        let ash = (0.4 * grits[2] * deep).max(0.6 * grits[3] * left);
        let (here, grit) = if fire > 0.02 {
            (blown(dry, fire, fire), Grit::Ember)
        } else if ash > 0.02 {
            (blown(dry, ash, 0.0), Grit::Ash)
        } else if sand > 0.01 {
            (blown(dry, sand, sand), Grit::Sand)
        } else {
            (dry, Grit::Snow)
        };
        let blizzard = blizzard(here);
        // Snow comes down softly, or is driven along in a storm.
        let b = blizzard as f64;
        // Embers go up instead.
        let down = if grit == Grit::Ember { -0.9 } else { 1.0 };
        self.snowed[0] += down * dt * crate::sky_gpu::SNOW_SPEED * (1.0 + 1.4 * b);
        // In a storm it comes in gusts, from one side and then another.
        let gust = gusting(self.secs);
        self.gust = gust as f32;
        let speed = weather::WIND.0 * (0.6 + b * (1.0 + 5.4 * gust));
        let turn = b * 2.4 * (wander(self.secs / 11.0, 5) - 0.5);
        // (To one side and the other of where the wind goes.)
        let turn = turn + (wind[1] as f64).atan2(wind[0] as f64);
        let blows = [speed * turn.cos(), speed * turn.sin()];
        self.snowed[1] += dt * blows[0];
        self.snowed[2] += dt * blows[1];
        let rain = (dry[1] * (1.0 - dry[2])).clamp(0.0, 1.0) as f64;
        let wet = brickstead_common::footing::soaked(self.wet, rain, dt);
        self.wet = Some(wet);
        let roofs = world.and_then(|(reg, w)| self.roofs.update(dt, cam, reg, w));
        self.shut_in -= dt;
        if self.shut_in < 0.0 {
            self.shut_in = 0.25;
            self.shut[0] = world.map_or(0.0, |(reg, w)| shut_in(reg, w, cam));
        }
        self.shut[1] += (self.shut[0] - self.shut[1]) * (1.0 - (-dt / 0.3).exp()) as f32;
        self.muffled += (self.roofs.over - self.muffled) * (1.0 - (-dt / 0.4).exp()) as f32;
        let mut lightning = self.storm.seen(cam);
        lightning.light *= left;
        (
            View {
                here,
                veil: more[2] * left,
                omen: more[4] * left,
                wind: wind.map(|v| v * left),
                rained: self.rained,
                airs,
                airs_off: self.airs.off(cam),
                way: air::way(self.seed, clock.0),
                gone: air::gone(self.seed, clock.0),
                twisters,
                clock: clock.0,
                lightning,
                roofs,
                secs: self.secs,
                snowed: self.snowed,
                blows: blows.map(|v| v as f32),
                gust: self.gust,
                // (It's the land that's wet: not what's up in the realms.)
                wet: wet as f32 * left,
                murk: murk(clock.0, here, wet as f32).max(0.8 * more[3]) * left,
                blizzard,
                grit,
                caps,
                plumes,
                quake,
            },
            sounds,
        )
    }

    /// How wet the ground is, 0 to 1.
    pub fn wet(&self) -> f64 {
        self.wet.unwrap_or(0.0)
    }

    /// How high what stands at (x, z) reaches, if that's near the camera.
    pub fn top(&self, x: f64, z: f64) -> Option<f64> {
        self.roofs.top(x, z)
    }

    /// How loud each of the weather's sounds is now, into `mix`: rain by
    /// how hard it falls, drumming on the roof under one, and the wind of
    /// storms and snow. Snow itself makes no sound.
    /// (`here` as in [`View`].)
    pub fn ambience(&self, here: [f32; 4], mix: &mut Mix) {
        let [_, rain, snow, storm] = here;
        // Even a little snow in it is seen as snow.
        let wet = rain * (1.0 - smoothstep(0.1, 0.5, snow as f64) as f32);
        let white = rain - wet;
        let shut = self.shut[1];
        let out = 1.0 - self.muffled.max(shut);
        // Gusts are heard.
        let blows = blizzard(here) * (1.2 * self.gust - 0.4);
        mix[Ambience::Patter as usize] += wet.sqrt() * (0.05 + 0.65 * out);
        mix[Ambience::Downpour as usize] += wet * wet * (0.15 + 0.85 * out);
        mix[Ambience::Roof as usize] += wet * self.muffled * (0.7 - 0.25 * shut);
        mix[Ambience::Wind as usize] += ((0.6 * white + 0.7 * storm + 0.12 * wet).min(1.0) + blows)
            .max(0.0)
            * (0.25 + 0.75 * out);
        // A gale's heard whatever comes with it; but not in the realms.
        let more = self.more.unwrap_or_default().map(|v| v * self.left);
        let gale = smoothstep(250.0, 1100.0, more[0].hypot(more[1]) as f64) as f32;
        let loud = &mut mix[Ambience::Wind as usize];
        *loud = loud.max(0.9 * gale * (0.7 + 0.5 * self.gust) * (0.25 + 0.75 * out));
        // Before a tornado the wind gets up in gusts, and then there's the
        // roar of the thing itself.
        *loud = loud.max(0.9 * more[4] * (0.45 + 0.55 * self.gust) * (0.25 + 0.75 * out));
        mix[Ambience::Waterfall as usize] += self.roar * (0.5 + 0.5 * out);
    }

    /// How shut in the player is, 0 to 1: walls and a roof all round keep
    /// sound out.
    pub fn shut_in(&self) -> f32 {
        self.shut[1]
    }

    /// Whether rain falls here.
    pub fn rains(&self) -> bool {
        (self.here).is_some_and(|[_, rain, snow, _]| rain * (1.0 - snow) > 0.1)
    }

    /// How much of what's overhead is roof, 0 to 1.
    pub fn under_roof(&self) -> f32 {
        self.muffled
    }

    /// Lightning in stormy weather nearby and in volcanoes' smoke, and the
    /// thunder heard.
    fn lightning(&mut self, dt: f64, cam: DVec3, here: [f32; 4], smoke: &[Plume]) -> Vec<Heard> {
        // How stormy it is about: here, or where it's worst on the map.
        // (Snowstorms have none.)
        let most = (here[3] * (1.0 - here[2])).max(self.airs.stormiest());
        let mut storm = std::mem::take(&mut self.storm);
        let ground = |x, z| {
            brickstead_worldgen::biome::natural_height(self.seed, x, z)
                .max(brickstead_worldgen::SEA_LEVEL as f64)
        };
        let heard = storm.step(
            dt,
            cam,
            most,
            |p| self.airs.storm_at(p.x, p.z),
            ground,
            smoke,
        );
        self.storm = storm;
        heard
    }

    /// The nearest raging volcano booms now and then.
    fn volcano_sounds(&mut self, dt: f64, cam: DVec3, plumes: &[Plume], to: &mut Vec<Heard>) {
        let Some(p) = plumes.iter().find(|p| p.fury > 0.7) else {
            return;
        };
        self.boom -= dt;
        if self.boom < 0.0 {
            // (No more even than its smoke.)
            let any = (self.secs * 7.31).rem_euclid(1.0);
            self.boom = if p.erupts > 0.0 {
                3.0 + 6.0 * any
            } else {
                14.0 + 30.0 * any
            };
            let loud = 0.9 / (1.0 + (p.at.distance(cam) / 12_000.0).powi(2));
            if loud > 0.05 {
                to.push((Sound::Eruption, loud as f32, p.at));
            }
        }
    }
}

/// The weather `here` (cover, rain, snow, storm) as it is at height `y`: it
/// goes as that goes into one of the realms.
fn shelter(here: [f32; 4], y: f64) -> [f32; 4] {
    let mut here = here.map(|v| v * realms::weather(y));
    // Rain falls from the clouds.
    let under = 1.0 - smoothstep(6000.0, 8800.0, y) as f32;
    here[1] *= under;
    here[3] *= under;
    here
}

#[cfg(test)]
mod tests;
