//! The weather as the client sees it: the server's weather field
//! (`superbrick_worldgen::weather`) around the camera, eased so it changes
//! gently, whether it snows, lightning and thunder, and how high the
//! roofs are around the camera so rain and snow stay outside.
//!
//! What it works out goes to the renderer as a [`View`]: the clouds
//! (`clouds.wgsl`) read the field from a grid of looks around the camera,
//! so a storm can be seen coming; rain and snow (`weather.wgsl`) fall in a
//! box around the camera, stopped by the roof heights.

use glam::{DVec3, IVec3, Vec3};
use superbrick_common::lattice::SectionPos;
use superbrick_common::quick::{Map, Set};
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::Weather;
use superbrick_common::world::World;
use superbrick_worldgen::realms;
use superbrick_worldgen::weather::{self, Look};

use crate::peaks::Plume;
use crate::sound::{Ambience, Mix, Sound};
use crate::storm::{Heard, Seen as Lightning, Storm};

/// Looks along each side of the grid around the camera, and units
/// between them.
pub const GRID: usize = 8;
pub const GRID_STEP: f64 = 12_000.0;
/// Roof cells along each side of the heightmap, and units across one.
pub const ROOF_CELLS: usize = 160;
pub const ROOF_CELL: i64 = 20;
/// Seconds the local weather takes to come most of the way to the
/// field's.
const EASE: f64 = 6.0;
/// Seconds the ground takes to get wet in heavy rain, and to dry.
const SOAK: f64 = 14.0;
const DRY: f64 = 90.0;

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
    /// Grid looks (cover, rain, snow, storm), row by row in z, and the
    /// world position of the grid's first point.
    pub grid: [[f32; 4]; GRID * GRID],
    pub grid_origin: DVec3,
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

/// What a section was when its roof heights were found: address,
/// version and brick count (as `power::Seen`).
type Seen = (usize, u64, usize);

pub struct WeatherState {
    seed: u64,
    here: Option<[f32; 4]>,
    grid: [[f32; 4]; GRID * GRID],
    grid_origin: DVec3,
    /// Seconds until the grid is worked out again.
    grid_in: f64,
    storm: Storm,
    /// How hard the ground shook last, and seconds until a volcano is
    /// heard again.
    shook: f32,
    boom: f64,
    /// How much of what's overhead is roof (0 to 1), and as it's heard,
    /// easing over to that.
    roofed: f32,
    muffled: f32,
    /// Each section's highest solid tops per roof cell column (units up
    /// from its origin; -1 for none), and what it was then.
    tops: Map<SectionPos, (Seen, Box<[i16]>)>,
    /// The cell the heightmap was centred on and when.
    roofs_at: Option<(i64, i64)>,
    /// As last worked out (`View::roofs`).
    tops_now: Option<(DVec3, Vec<f32>)>,
    roofs_in: f64,
    secs: f64,
    snowed: [f64; 3],
    gust: f32,
    /// How shut in the player is, 0 to 1: as last looked, and easing over
    /// to that; and seconds until the next look.
    shut: [f32; 2],
    shut_in: f64,
    wet: Option<f64>,
    /// How hard sand, and embers, blow and how much ash falls, eased.
    grits: Option<[f32; 3]>,
    peaks: crate::peaks::Peaks,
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

/// Dev aid: SUPERBRICK_MURK=0..1 sets how murky it is.
#[cfg(not(target_arch = "wasm32"))]
static FORCED_MURK: std::sync::LazyLock<Option<f32>> =
    std::sync::LazyLock::new(|| std::env::var("SUPERBRICK_MURK").ok()?.parse().ok());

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
        |b: &superbrick_common::world::Brick| reg.get(b.kind.shape).is_some_and(|s| !s.is_soft());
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

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Longest a frame spends finding the roofs of sections.
const ROOFS_BUDGET: std::time::Duration = std::time::Duration::from_millis(1);
/// How far round (roof cells) a roof matters to how rain is heard.
const ROOFED: i64 = 4;

/// Cells across a section.
const SECTION_CELLS: usize = (superbrick_common::lattice::SECTION_SIZE as i64 / ROOF_CELL) as usize;

impl WeatherState {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            here: None,
            grid: [[0.0; 4]; GRID * GRID],
            grid_origin: DVec3::ZERO,
            grid_in: 0.0,
            storm: Storm::default(),
            shook: 0.0,
            boom: 4.0,
            roofed: 0.0,
            muffled: 0.0,
            tops: Map::default(),
            roofs_at: None,
            tops_now: None,
            roofs_in: 0.0,
            secs: 0.0,
            snowed: [0.0; 3],
            gust: 0.0,
            shut: [0.0; 2],
            shut_in: 0.0,
            wet: None,
            grits: None,
            peaks: Default::default(),
        }
    }

    /// The world whose weather it is.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    fn look(&self, p: DVec3, clock: (f64, Option<Weather>)) -> [f32; 4] {
        let Look { cover, rain, storm } = weather::at(self.seed, p.x, p.z, clock.0, clock.1);
        [cover, rain, weather::snow(self.seed, p, clock.1), storm]
    }

    /// Move on by `dt` seconds with the camera at `cam` and the server's
    /// weather clock (if joined). Returns the sounds to play, with their
    /// volumes.
    pub fn update(
        &mut self,
        dt: f64,
        cam: DVec3,
        clock: Option<(f64, Option<Weather>)>,
        world: Option<(&ShapeRegistry, &World)>,
    ) -> (View, Vec<Heard>) {
        let mut sounds = Vec::new();
        self.secs += dt;
        let clock = clock.unwrap_or((0.0, Some(Weather::Clear)));
        let target = self.look(cam, clock);
        let here = match self.here {
            None => target,
            Some(h) => {
                let k = 1.0 - (-dt / EASE).exp() as f32;
                std::array::from_fn(|i| h[i] + (target[i] - h[i]) * k)
            }
        };
        self.here = Some(here);
        self.grid_in -= dt;
        if self.grid_in <= 0.0 {
            self.grid_in = 0.5;
            let half = (GRID as f64 - 1.0) / 2.0;
            let snap = |v: f64| (v / GRID_STEP).round() * GRID_STEP - half * GRID_STEP;
            self.grid_origin = DVec3::new(snap(cam.x), 0.0, snap(cam.z));
            for j in 0..GRID {
                for i in 0..GRID {
                    let p = self.grid_origin
                        + DVec3::new(i as f64 * GRID_STEP, 0.0, j as f64 * GRID_STEP);
                    self.grid[j * GRID + i] = self.look(p, clock);
                }
            }
        }
        // None of it in the realms, to see or to hear.
        let left = realms::weather(cam.y);
        // (There's no land to have them under the ground.)
        let (caps, plumes) = if realms::depth(cam.y).1 > 0.0 {
            (Vec::new(), Vec::new())
        } else {
            (
                self.peaks.caps(self.seed, cam, clock.0),
                crate::peaks::plumes(self.seed, cam, clock.0),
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
        let to = [sand, fire, ash];
        let k = (1.0 - (-dt / EASE).exp()) as f32;
        let was = self.grits.unwrap_or(to);
        let grits: [f32; 3] = std::array::from_fn(|i| was[i] + (to[i] - was[i]) * k);
        self.grits = Some(grits);
        let sand = shelter([0.0, grits[0], 0.0, 0.0], cam.y)[1];
        let fire = grits[1] * deep;
        let ash = 0.4 * grits[2] * deep;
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
        let blows = [speed * turn.cos(), speed * turn.sin()];
        self.snowed[1] += dt * blows[0];
        self.snowed[2] += dt * blows[1];
        let rain = (dry[1] * (1.0 - dry[2])).clamp(0.0, 1.0) as f64;
        let wet = self.wet.unwrap_or(rain.min(1.0 / SOAK) * SOAK);
        let wet = (wet + dt * (rain / SOAK - (1.0 - rain) / DRY)).clamp(0.0, 1.0);
        self.wet = Some(wet);
        let roofs = world.and_then(|(reg, w)| self.roofs(dt, cam, reg, w));
        if roofs.is_some() {
            self.tops_now.clone_from(&roofs);
        }
        self.shut_in -= dt;
        if self.shut_in < 0.0 {
            self.shut_in = 0.25;
            self.shut[0] = world.map_or(0.0, |(reg, w)| shut_in(reg, w, cam));
        }
        self.shut[1] += (self.shut[0] - self.shut[1]) * (1.0 - (-dt / 0.3).exp()) as f32;
        self.muffled += (self.roofed - self.muffled) * (1.0 - (-dt / 0.4).exp()) as f32;
        let mut lightning = self.storm.seen(cam);
        lightning.light *= left;
        (
            View {
                here,
                grid: self.grid,
                grid_origin: self.grid_origin,
                clock: clock.0,
                lightning,
                roofs,
                secs: self.secs,
                snowed: self.snowed,
                blows: blows.map(|v| v as f32),
                gust: self.gust,
                // (It's the land that's wet: not what's up in the realms.)
                wet: wet as f32 * left,
                murk: murk(clock.0, here, wet as f32) * left,
                blizzard,
                grit,
                caps,
                plumes,
                quake,
            },
            sounds,
        )
    }

    /// How high what stands at (x, z) reaches, if that's near the camera.
    pub fn top(&self, x: f64, z: f64) -> Option<f64> {
        let (from, tops) = self.tops_now.as_ref()?;
        let cell = |v: f64| {
            let c = (v / ROOF_CELL as f64).floor();
            (0.0..ROOF_CELLS as f64).contains(&c).then_some(c as usize)
        };
        let top = tops[cell(z - from.z)? * ROOF_CELLS + cell(x - from.x)?];
        (top > f32::MIN).then_some(top as f64)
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
    }

    /// How shut in the player is, 0 to 1: walls and a roof all round keep
    /// sound out.
    pub fn shut_in(&self) -> f32 {
        self.shut[1]
    }

    /// How much of what's overhead is roof, 0 to 1.
    pub fn under_roof(&self) -> f32 {
        self.muffled
    }

    /// Lightning in stormy weather nearby and in volcanoes' smoke, and the
    /// thunder heard.
    fn lightning(&mut self, dt: f64, cam: DVec3, here: [f32; 4], smoke: &[Plume]) -> Vec<Heard> {
        // How stormy it is about: here, or in the grid's stormiest look.
        // (Snowstorms have none.)
        let bolts = |g: &[f32; 4]| g[3] * (1.0 - g[2]);
        let most = self.grid.iter().map(bolts).fold(bolts(&here), f32::max);
        let mut storm = std::mem::take(&mut self.storm);
        let ground = |x, z| {
            superbrick_worldgen::biome::natural_height(self.seed, x, z)
                .max(superbrick_worldgen::SEA_LEVEL as f64)
        };
        let heard = storm.step(dt, cam, most, |p| self.storm_at(p), ground, smoke);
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
            self.boom = 14.0 + 30.0 * any;
            let loud = 0.9 / (1.0 + (p.at.distance(cam) / 12_000.0).powi(2));
            if loud > 0.05 {
                to.push((Sound::Eruption, loud as f32, p.at));
            }
        }
    }

    /// How stormy (with lightning) the grid says it is at `p`.
    fn storm_at(&self, p: DVec3) -> f32 {
        let i = ((p.x - self.grid_origin.x) / GRID_STEP).round() as i64;
        let j = ((p.z - self.grid_origin.z) / GRID_STEP).round() as i64;
        if (0..GRID as i64).contains(&i) && (0..GRID as i64).contains(&j) {
            let g = self.grid[j as usize * GRID + i as usize];
            g[3] * (1.0 - g[2])
        } else {
            0.0
        }
    }

    /// The roof heights around the camera, when they need rebuilding:
    /// when the camera has moved a few cells, or a while has passed (for
    /// building and newly loaded sections).
    fn roofs(
        &mut self,
        dt: f64,
        cam: DVec3,
        reg: &ShapeRegistry,
        world: &World,
    ) -> Option<(DVec3, Vec<f32>)> {
        let cell = (
            (cam.x / ROOF_CELL as f64).floor() as i64,
            (cam.z / ROOF_CELL as f64).floor() as i64,
        );
        self.roofs_in -= dt;
        let moved = self
            .roofs_at
            .is_none_or(|(x, z)| (x - cell.0).abs().max((z - cell.1).abs()) > 8);
        if !moved && self.roofs_in > 0.0 {
            return None;
        }
        self.roofs_in = 0.5;
        self.roofs_at = Some(cell);
        let n = ROOF_CELLS as i64;
        let (x0, z0) = (cell.0 - n / 2, cell.1 - n / 2);
        let mut out = vec![f32::MIN; ROOF_CELLS * ROOF_CELLS];
        let size = superbrick_common::lattice::SECTION_SIZE as i64;
        let sc = SECTION_CELLS as i64;
        let (sx0, sx1) = ((x0).div_euclid(sc), (x0 + n - 1).div_euclid(sc));
        let (sz0, sz1) = ((z0).div_euclid(sc), (z0 + n - 1).div_euclid(sc));
        let mut keep = Set::default();
        let start = web_time::Instant::now();
        for (pos, section) in world.sections() {
            let p = pos.0;
            if !(sx0..=sx1).contains(&(p.x as i64)) || !(sz0..=sz1).contains(&(p.z as i64)) {
                continue;
            }
            // (Under a roof as high as the depths', it's what's over the
            // camera's head that matters.)
            if realms::depth(cam.y).1 > 0.5 && (p.y as i64 * size) as f64 > cam.y + 400.0 {
                continue;
            }
            keep.insert(pos);
            let seen = (
                section as *const Section as usize,
                section.version(),
                section.len(),
            );
            let tops = match self.tops.get(&pos) {
                Some((s, t)) if *s == seen => t,
                // Many are new after moving fast: the rest next frame.
                _ if start.elapsed() > ROOFS_BUDGET => {
                    self.roofs_in = 0.0;
                    self.roofs_at = None;
                    return None;
                }
                _ => {
                    let t = section_tops(reg, section);
                    &self.tops.entry(pos).insert_entry((seen, t)).into_mut().1
                }
            };
            let base = p.y as i64 * size;
            for cz in 0..sc {
                let z = p.z as i64 * sc + cz - z0;
                if !(0..n).contains(&z) {
                    continue;
                }
                for cx in 0..sc {
                    let x = p.x as i64 * sc + cx - x0;
                    if !(0..n).contains(&x) {
                        continue;
                    }
                    let top = tops[(cz * sc + cx) as usize];
                    if top >= 0 {
                        let o = &mut out[(z * n + x) as usize];
                        *o = o.max((base + top as i64) as f32);
                    }
                }
            }
        }
        self.tops.retain(|p, _| keep.contains(p));
        // Over the few metres round the camera.
        let (mut over, mut all) = (0.0, 0.0);
        for dz in -ROOFED..=ROOFED {
            for dx in -ROOFED..=ROOFED {
                let (x, z) = (cell.0 - x0 + dx, cell.1 - z0 + dz);
                all += 1.0;
                over += (out[(z * n + x) as usize] as f64 > cam.y) as i32 as f32;
            }
        }
        self.roofed = over / all;
        Some((
            DVec3::new((x0 * ROOF_CELL) as f64, 0.0, (z0 * ROOF_CELL) as f64),
            out,
        ))
    }
}

/// The highest top of anything in each roof cell column of `section`,
/// in units up from its origin, or -1.
fn section_tops(reg: &ShapeRegistry, section: &Section) -> Box<[i16]> {
    let n = SECTION_CELLS;
    let mut tops = vec![-1i16; n * n].into_boxed_slice();
    let c = ROOF_CELL as i32;
    for (_, b) in section.iter() {
        // (Grass and flowers keep nothing off.)
        let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
            continue;
        };
        let size = shape.placed_bounds(b.orient).max;
        let lo: IVec3 = b.pos.get();
        let hi = lo + size;
        let top = hi.y.min(superbrick_common::lattice::SECTION_SIZE) as i16;
        let (x0, x1) = ((lo.x.max(0)) / c, ((hi.x - 1).min(n as i32 * c - 1)) / c);
        let (z0, z1) = ((lo.z.max(0)) / c, ((hi.z - 1).min(n as i32 * c - 1)) / c);
        for z in z0..=z1 {
            for x in x0..=x1 {
                let t = &mut tops[z as usize * n + x as usize];
                *t = (*t).max(top);
            }
        }
    }
    tops
}

/// The sky as the weather leaves it: overcast greys it and dims the sun,
/// rain hazes the distance, and lightning lights everything for a moment.
/// Returns the sky and how much thicker the fog is.
pub fn sky(mut sky: crate::sky::Sky, view: &View) -> (crate::sky::Sky, f32) {
    let [cover, rain, _, _] = view.here;
    let overcast = smoothstep(0.45, 1.0, cover as f64) as f32;
    let grey = Vec3::splat(sky.colour.dot(Vec3::new(0.3, 0.5, 0.2)));
    sky.colour = sky.colour.lerp(grey * 0.85, overcast * 0.8);
    sky.sun *= 1.0 - 0.8 * overcast;
    sky.ambient *= 1.0 - 0.25 * overcast;
    // The low sun's colours are over the clouds, and shine through gaps.
    sky.dusk *= 1.0 - 0.9 * overcast * overcast;
    sky.light = sky.light.lerp(Vec3::ONE, 0.7 * overcast * overcast);
    // In a snowstorm all there is to see is snow.
    // (Or sand.)
    let white = match view.grit {
        Grit::Sand => Vec3::new(0.60, 0.37, 0.17),
        _ => Vec3::new(0.72, 0.76, 0.82),
    } * sky.ambient.powi(2);
    sky.colour = sky.colour.lerp(white, 0.85 * view.blizzard);
    sky.sun *= 1.0 - view.blizzard;
    sky.dusk *= 1.0 - 0.8 * view.blizzard;
    let f = view.lightning.light;
    sky.colour += Vec3::new(0.55, 0.6, 0.8) * f * 0.6;
    sky.ambient += f * 0.8;
    (sky, 1.0 + 3.0 * rain + 9.0 * view.murk)
}

/// How hard the wind blows in `view`, 0 to 1, by its clouds, rain and
/// storms; in gusts.
pub fn wind(view: &View) -> f32 {
    let [cover, rain, _, storm] = view.here;
    let blows = 0.10 + 0.16 * cover + 0.2 * rain + 0.5 * storm.max(view.blizzard);
    let t = view.secs as f32;
    let gust = 0.5 + 0.25 * (0.61 * t).sin() + 0.25 * (0.23 * t + 1.7 * (0.11 * t).sin()).sin();
    (blows * (0.55 + 0.8 * gust)).clamp(0.0, 1.0)
}

/// The depths' `sky` in a storm of embers: all aglow, and flickering.
pub fn firelight(mut sky: crate::sky::Sky, view: &View) -> crate::sky::Sky {
    if view.grit != Grit::Ember {
        return sky;
    }
    let t = view.secs as f32;
    // (And it flares up as gusts fan it.)
    let flicker =
        0.8 + 0.7 * view.gust + 0.10 * (t * 2.3).sin() * (t * 3.7).cos() + 0.05 * (t * 9.1).sin();
    let glow = Vec3::new(0.36, 0.065, 0.010) * flicker;
    sky.colour = sky.colour.lerp(glow, 0.9 * view.blizzard);
    sky.ambient *= 1.0 + 0.25 * view.blizzard * flicker;
    sky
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

/// The haze of the sky islands' realm, and of the depths.
const SPACE_HAZE: Vec3 = Vec3::new(0.15, 0.10, 0.30);
const SMOKE: Vec3 = Vec3::new(0.20, 0.03, 0.01);
/// How bright it is under the depths' roof.
const UNDER_ROOF: f32 = 1.9;

/// The sky at height `y`, on into the realms: over the clouds it's
/// always bright enough to see by, however late; down in the depths
/// there's no sun, only the glow of what burns, and thick smoke.
pub fn realm_sky(mut sky: crate::sky::Sky, fog: f32, y: f64) -> (crate::sky::Sky, f32) {
    let (above, below) = realms::depth(y);
    let ease = |from: f32, to: f32, k: f32| from + (to - from) * k;
    sky.colour = sky.colour.lerp(SPACE_HAZE, above).lerp(SMOKE, below);
    // (Under the roof only what's round it lights anything.)
    let roofed = 1.0 - smoothstep(realms::ROOF_TOP, realms::ROOF_TOP + 900.0, y) as f32;
    let deep = ease(0.75, UNDER_ROOF, roofed);
    sky.ambient = ease(ease(sky.ambient, sky.ambient.max(0.7), above), deep, below);
    sky.sun *= 1.0 - below;
    sky.dusk *= (1.0 - above) * (1.0 - below);
    sky.light = sky.light.lerp(Vec3::ONE, above);
    let fog = ease(ease(fog, 0.6 * fog, above), 4.0, below);
    (sky, fog + 3.5 * realms::veil(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A roof over the camera shows in the heightmap; open ground beside
    /// it is lower.
    #[test]
    fn roofs_are_found() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let place = |world: &mut World, x: i64, y: i64, z: i64| {
            world
                .place(
                    &reg,
                    superbrick_common::world::Brick {
                        kind: superbrick_common::shape::BrickKind {
                            shape: reg.by_name("plate_4x4").unwrap(),
                            colour: superbrick_common::colour::RED,
                        },
                        pos: glam::I64Vec3::new(x, y, z),
                        orient: Default::default(),
                        flags: Default::default(),
                        state: 0,
                    },
                )
                .unwrap();
        };
        place(&mut world, 0, 0, 0);
        place(&mut world, 0, 300, 0);
        let mut w = WeatherState::new(1);
        let cam = DVec3::new(15.0, 100.0, 15.0);
        let (view, _) = w.update(0.1, cam, None, Some((&reg, &world)));
        let (origin, h) = view.roofs.expect("built on the first update");
        let at = |x: f64, z: f64| {
            let i = ((x - origin.x) / ROOF_CELL as f64) as usize;
            let j = ((z - origin.z) / ROOF_CELL as f64) as usize;
            h[j * ROOF_CELLS + i]
        };
        assert_eq!(at(15.0, 15.0), 304.0);
        assert_eq!(at(-15.0, 15.0), f32::MIN);
        // Not again straight away.
        assert!(
            w.update(0.1, cam, None, Some((&reg, &world)))
                .0
                .roofs
                .is_none()
        );
    }

    /// Storms come in gusts: slack at times, hard at others, never all at
    /// once.
    #[test]
    fn storms_come_in_gusts() {
        let all: Vec<f64> = (0..6000).map(|i| gusting(i as f64 * 0.05)).collect();
        let part = |f: fn(f64) -> bool| all.iter().filter(|&&g| f(g)).count() as f64 / 6000.0;
        assert!(part(|g| g < 0.2) > 0.1 && part(|g| g > 0.8) > 0.05);
        assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.12));
    }

    /// In a storm, lightning strikes before long, and its thunder follows
    /// later the further it struck.
    #[test]
    fn storms_strike_and_thunder() {
        let mut w = WeatherState::new(3);
        let storm = Some((0.0, Some(Weather::Storm)));
        let (mut flashes, mut thunder) = (0, 0);
        for _ in 0..(60 * 30) {
            let (view, sounds) = w.update(1.0 / 30.0, DVec3::ZERO, storm, None);
            flashes += (!view.lightning.flashes.is_empty()) as u32;
            thunder += sounds
                .iter()
                .filter(|(s, ..)| matches!(s, Sound::Thunder { .. } | Sound::SkyThunder))
                .count();
            assert_eq!(view.here[3], 1.0);
        }
        assert!(flashes >= 3, "{flashes} flashes in a minute");
        assert!(thunder >= 2, "{thunder} thunder in a minute");
        // Clear: none.
        let mut w = WeatherState::new(3);
        let clear = Some((0.0, Some(Weather::Clear)));
        for _ in 0..(60 * 30) {
            let (view, sounds) = w.update(1.0 / 30.0, DVec3::ZERO, clear, None);
            assert_eq!(view.lightning.light, 0.0);
            assert!(
                !sounds
                    .iter()
                    .any(|(s, ..)| matches!(s, Sound::Thunder { .. }))
            );
            assert_eq!(heard(&w, view.here), [0.0; 4]);
        }
    }

    /// How loud the patter, the downpour, the drumming on the roof and the
    /// wind are.
    fn heard(w: &WeatherState, here: [f32; 4]) -> [f32; 4] {
        let mut mix = [0.0; Ambience::ALL.len()];
        w.ambience(here, &mut mix);
        use Ambience::*;
        [Patter, Downpour, Roof, Wind].map(|a| mix[a as usize])
    }

    /// Rain patters and pours, and drums on a roof instead; snow only has
    /// wind.
    #[test]
    fn rain_and_snow_are_heard_apart() {
        let mut w = WeatherState::new(3);
        let [patter, pour, roof, wind] = heard(&w, [1.0, 1.0, 0.0, 0.0]);
        assert!(patter > 0.6 && pour > 0.9 && roof == 0.0 && wind < 0.2);
        let [patter, pour, ..] = heard(&w, [1.0, 0.2, 0.0, 0.0]);
        assert!(patter > 5.0 * pour);
        for snow in [0.5, 1.0] {
            let [patter, pour, _, wind] = heard(&w, [1.0, 1.0, snow, 0.0]);
            assert!(patter == 0.0 && pour == 0.0 && wind > 0.3);
        }
        w.muffled = 1.0;
        let [patter, pour, roof, _] = heard(&w, [1.0, 1.0, 0.0, 0.0]);
        assert!(patter < 0.2 && pour < 0.4 && roof > 0.6);
        assert_eq!(heard(&w, [0.0; 4]), [0.0; 4]);
    }

    /// The realms have no weather, to see or hear, whatever it does in the
    /// world between them.
    #[test]
    fn realms_have_no_weather() {
        let storm = Some((0.0, Some(Weather::Storm)));
        for y in [realms::LAVA_LEVEL as f64 + 100.0, 53_000.0] {
            let mut w = WeatherState::new(3);
            // Thunder and rain on their way as we leave the world.
            for _ in 0..(20 * 30) {
                w.update(1.0 / 30.0, DVec3::ZERO, storm, None);
            }
            for _ in 0..(60 * 30) {
                let (view, sounds) = w.update(1.0 / 30.0, DVec3::Y * y, storm, None);
                assert_eq!(view.here, [0.0; 4], "at {y}");
                assert!(
                    view.lightning.light == 0.0 && view.lightning.flashes.is_empty(),
                    "at {y}"
                );
                assert!(sounds.is_empty(), "at {y}: {sounds:?}");
                assert_eq!(heard(&w, view.here), [0.0; 4], "at {y}");
            }
        }
    }
}
