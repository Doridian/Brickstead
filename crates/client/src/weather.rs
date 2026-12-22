//! The weather as the client sees it: the server's weather field
//! (`superbrick_common::weather`) around the camera, eased so it changes
//! gently, whether it snows, lightning and thunder, and how high the
//! roofs are around the camera so rain and snow stay outside.
//!
//! What it works out goes to the renderer as a [`View`]: the clouds
//! (`clouds.wgsl`) read the field from a grid of looks around the camera,
//! so a storm can be seen coming; rain and snow (`weather.wgsl`) fall in a
//! box around the camera, stopped by the roof heights.

use std::collections::HashMap;

use glam::{DVec3, IVec3, Vec3};
use superbrick_common::lattice::SectionPos;
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::{self, Look, Weather};
use superbrick_common::world::World;
use superbrick_common::worldgen::realms;

use crate::sound::{Ambience, Mix, Rng, Sound};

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
/// Speed of sound, in units per second.
const SOUND: f64 = 34_300.0;
/// Furthest a strike is, in units.
const STRIKE_FAR: f64 = 120_000.0;
/// Seconds a strike's flash lasts.
const FLASH: f32 = 0.6;
/// Seconds the ground takes to get wet in heavy rain, and to dry.
const SOAK: f64 = 14.0;
const DRY: f64 = 90.0;

/// A strike of lightning: where it hits, camera-relative, how long ago,
/// and a number to shape its bolt.
#[derive(Clone, Copy, Debug)]
pub struct Strike {
    pub at: DVec3,
    pub age: f32,
    pub seed: f32,
}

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
    /// How bright the latest strike's flash is now, 0 to 1.
    pub flash: f32,
    pub strike: Option<Strike>,
    /// Roof heights (units, world) over the camera's surroundings, and
    /// the world position of the first cell's corner, when rebuilt.
    pub roofs: Option<(DVec3, Vec<f32>)>,
    /// Seconds, for the rain to fall by.
    pub secs: f64,
    /// How far (units) the snow has fallen and been blown.
    pub snowed: [f64; 2],
    /// How wet the ground is, 0 to 1.
    pub wet: f32,
    /// How hard a snowstorm blows here, 0 to 1.
    pub blizzard: f32,
    /// What blows in it, or falls as snow does.
    pub grit: Grit,
    /// Smooth clouds over mountain tops, nearest first.
    pub caps: Vec<crate::peaks::Cap>,
    /// Volcanoes' smoke.
    pub plumes: Vec<crate::peaks::Plume>,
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
    strike: Option<Strike>,
    /// Seconds until the next strike, once stormy.
    next_strike: f64,
    /// Thunder on its way: seconds until it's heard, and how near.
    thunder: Vec<(f64, f32)>,
    /// How much of what's overhead is roof (0 to 1), and as it's heard,
    /// easing over to that.
    roofed: f32,
    muffled: f32,
    rng: Rng,
    /// Each section's highest solid tops per roof cell column (units up
    /// from its origin; -1 for none), and what it was then.
    tops: HashMap<SectionPos, (Seen, Box<[i16]>)>,
    /// The cell the heightmap was centred on and when.
    roofs_at: Option<(i64, i64)>,
    /// As last worked out (`View::roofs`).
    tops_now: Option<(DVec3, Vec<f32>)>,
    roofs_in: f64,
    secs: f64,
    snowed: [f64; 2],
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
            strike: None,
            next_strike: 3.0,
            thunder: Vec::new(),
            roofed: 0.0,
            muffled: 0.0,
            rng: Rng::default(),
            tops: HashMap::new(),
            roofs_at: None,
            tops_now: None,
            roofs_in: 0.0,
            secs: 0.0,
            snowed: [0.0; 2],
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
    ) -> (View, Vec<(Sound, f32)>) {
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
        if left < 0.5 {
            self.strike = None;
            self.thunder.clear();
        } else {
            self.lightning(dt, cam, here, &mut sounds);
        }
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
        self.snowed[1] += dt * weather::WIND.0 * (0.6 + 3.6 * b);
        let rain = (dry[1] * (1.0 - dry[2])).clamp(0.0, 1.0) as f64;
        let wet = self.wet.unwrap_or(rain.min(1.0 / SOAK) * SOAK);
        let wet = (wet + dt * (rain / SOAK - (1.0 - rain) / DRY)).clamp(0.0, 1.0);
        self.wet = Some(wet);
        let roofs = world.and_then(|(reg, w)| self.roofs(dt, cam, reg, w));
        if roofs.is_some() {
            self.tops_now.clone_from(&roofs);
        }
        self.muffled += (self.roofed - self.muffled) * (1.0 - (-dt / 0.4).exp()) as f32;
        let flash = self.strike.map_or(0.0, |s| flash(s.age)) * left;
        // (There's no land to have them under the ground.)
        let (caps, plumes) = if realms::depth(cam.y).1 > 0.0 {
            (Vec::new(), Vec::new())
        } else {
            (
                self.peaks.caps(self.seed, cam, clock.0),
                crate::peaks::plumes(self.seed, cam),
            )
        };
        (
            View {
                here,
                grid: self.grid,
                grid_origin: self.grid_origin,
                clock: clock.0,
                flash,
                strike: self.strike.filter(|s| s.age < FLASH),
                roofs,
                secs: self.secs,
                snowed: self.snowed,
                // (It's the land that's wet: not what's up in the realms.)
                wet: wet as f32 * left,
                blizzard,
                grit,
                caps,
                plumes,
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
        let out = 1.0 - self.muffled;
        mix[Ambience::Patter as usize] += wet.sqrt() * (0.05 + 0.65 * out);
        mix[Ambience::Downpour as usize] += wet * wet * (0.15 + 0.85 * out);
        mix[Ambience::Roof as usize] += wet * 0.9 * self.muffled;
        mix[Ambience::Wind as usize] +=
            (0.6 * white + 0.7 * storm + 0.12 * wet).min(1.0) * (0.35 + 0.65 * out);
    }

    /// How much of what's overhead is roof, 0 to 1.
    pub fn under_roof(&self) -> f32 {
        self.muffled
    }

    /// Strikes in stormy weather nearby, and their thunder.
    fn lightning(&mut self, dt: f64, cam: DVec3, here: [f32; 4], sounds: &mut Vec<(Sound, f32)>) {
        if let Some(s) = &mut self.strike {
            s.age += dt as f32;
        }
        // How stormy it is about: here, or in the grid's stormiest look.
        // (Snowstorms have none.)
        let bolts = |g: &[f32; 4]| g[3] * (1.0 - g[2]);
        let near = self.grid.iter().map(bolts).fold(bolts(&here), f32::max);
        self.next_strike -= dt * near as f64;
        if self.next_strike <= 0.0 {
            self.next_strike = 4.0 + 14.0 * self.rng.next() as f64;
            // Somewhere stormy: try a few places and take the first.
            for _ in 0..8 {
                let a = self.rng.next() as f64 * std::f64::consts::TAU;
                let r = (0.08 + 0.92 * self.rng.next() as f64) * STRIKE_FAR;
                let p = DVec3::new(cam.x + r * a.cos(), 0.0, cam.z + r * a.sin());
                if self.storm_at(p) > 0.5 * self.rng.next() + 0.25 {
                    let ground =
                        superbrick_common::worldgen::biome::natural_height(self.seed, p.x, p.z)
                            .max(superbrick_common::worldgen::SEA_LEVEL as f64);
                    self.strike = Some(Strike {
                        at: DVec3::new(p.x, ground, p.z) - cam,
                        age: 0.0,
                        seed: self.rng.next() * 1000.0,
                    });
                    let near = (1.0 - r / STRIKE_FAR) as f32;
                    self.thunder.push((r / SOUND, near * near));
                    break;
                }
            }
        }
        for t in &mut self.thunder {
            t.0 -= dt;
        }
        self.thunder.retain(|&(t, near)| {
            if t <= 0.0 {
                sounds.push((Sound::Thunder { near }, 0.3 + 0.7 * near));
            }
            t > 0.0
        });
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
        let mut keep = std::collections::HashSet::new();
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

/// A flash's brightness at `age` seconds: a bright flicker or two, then
/// gone.
fn flash(age: f32) -> f32 {
    if !(0.0..FLASH).contains(&age) {
        return 0.0;
    }
    let first = (-age / 0.06).exp();
    let second = if age > 0.18 {
        0.7 * (-(age - 0.18) / 0.1).exp()
    } else {
        0.0
    };
    first.max(second)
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
    let f = view.flash;
    sky.colour += Vec3::new(0.55, 0.6, 0.8) * f * 0.6;
    sky.ambient += f * 0.8;
    (sky, 1.0 + 3.0 * rain)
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
    let flicker = 1.0 + 0.10 * (t * 2.3).sin() * (t * 3.7).cos() + 0.05 * (t * 9.1).sin();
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

    /// In a storm, lightning strikes before long, and its thunder follows
    /// later the further it struck.
    #[test]
    fn storms_strike_and_thunder() {
        let mut w = WeatherState::new(3);
        let storm = Some((0.0, Some(Weather::Storm)));
        let (mut flashes, mut thunder) = (0, 0);
        for _ in 0..(60 * 30) {
            let (view, sounds) = w.update(1.0 / 30.0, DVec3::ZERO, storm, None);
            flashes += (view.flash > 0.9) as u32;
            thunder += sounds
                .iter()
                .filter(|(s, _)| matches!(s, Sound::Thunder { .. }))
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
            assert_eq!(view.flash, 0.0);
            assert!(sounds.is_empty());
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
        assert!(patter < 0.2 && pour < 0.4 && roof > 0.8);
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
                assert!(view.flash == 0.0 && view.strike.is_none(), "at {y}");
                assert!(sounds.is_empty(), "at {y}: {sounds:?}");
                assert_eq!(heard(&w, view.here), [0.0; 4], "at {y}");
            }
        }
    }
}
