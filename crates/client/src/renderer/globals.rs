//! What all the shaders are told of a frame (`Globals` in parts/globals.wgsl):
//! the camera, the sky and fog, the sea, the weather and the interface.

use brickstead_common::water::Fluid;
use brickstead_worldgen::{realms, swell};
use glam::{DVec3, Mat4, Vec3};

use super::Renderer;
use super::hud::{TEXT_ROWS, TEXT_VECS};
use crate::camera::Camera;
use crate::sight::{Look, MOST as LIGHTS};
use crate::tools::light::{Shines, Source};

/// Moonlight is the sun's off grey rock, but looks bluish to an eye used to
/// the dark.
const MOON_COLOUR: [f32; 4] = [0.82, 0.92, 1.15, 0.0];

/// Studs shrink into the surface between these camera distances (units).
const STUD_FADE: [f32; 2] = [1200.0, 1800.0];
/// The same without fine detail.
const LIGHT_STUD_FADE: [f32; 2] = [600.0, 1000.0];

/// Fog density per unit: about 50% at the 5-section full-detail radius.
const FOG_DENSITY: f32 = 0.00003;
/// And how thick the snow is in the worst of a snowstorm: ten metres off
/// there's little left to see.
const BLIZZARD: f32 = 1.0 / 420.0;
/// Under water: the fog's colour (at full daylight) and density per unit.
const WATER_FOG: Vec3 = Vec3::new(0.08, 0.28, 0.42);
const UNDERWATER_FOG: f32 = 0.0012;
/// How many times as bright as their colour lamps and the like are drawn.
const GLOW: f32 = 2.2;
/// Inside the other fluids.
const LAVA_FOG: Vec3 = Vec3::new(0.95, 0.24, 0.03);
const IN_LAVA_FOG: f32 = 0.03;
const AETHER_FOG: Vec3 = Vec3::new(0.42, 0.34, 0.78);
const IN_AETHER_FOG: f32 = 0.0035;

/// Per-frame values shared by all passes. Matches `Globals` in the shaders.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Globals {
    /// For a camera at the origin: geometry is drawn camera-relative.
    pub(super) view_proj: [[f32; 4]; 4],
    /// Camera-relative position to the shadow map's clip space.
    pub(super) shadow_proj: [[f32; 4]; 4],
    /// The same for the far one (`far_shadow.rs`).
    pub(super) far_shadow_proj: [[f32; 4]; 4],
    pub(super) sun: [f32; 4],
    pub(super) sky: [f32; 4],
    pub(super) stud_fade: [f32; 4],
    pub(super) screen: [f32; 4],
    /// Hotbar: selected slot, colour index, slot count, selected yaw.
    pub(super) hud: [f32; 4],
    /// Per hotbar slot: studs in x and z, 1 for a plate.
    pub(super) slots: [[f32; 4]; crate::build::CELLS],
    /// Clip space to camera-relative position, for the sky.
    pub(super) inv_view_proj: [[f32; 4]; 4],
    /// Towards the sun, unscaled; w: how far the sky has turned.
    pub(super) sun_dir: [f32; 4],
    /// The overlay's pixel font (see `font::packed`).
    pub(super) font: [[u32; 4]; crate::ui::font::FONT_VECS],
    /// Text lines: glyph indices, four to a word. The chat's lines, bottom
    /// first, then name tags.
    pub(super) text: [[u32; 4]; TEXT_VECS],
    /// Per text line: opacity, length, and past the chat's lines where its
    /// top left corner is on screen, in pixels.
    pub(super) text_lines: [[f32; 4]; TEXT_ROWS],
    /// Seconds (wrapping), the camera's x and z wrapped to the wave period,
    /// and 1 under water.
    pub(super) water: [f32; 4],
    /// x: 1 when the water can see the scene behind it (`scene_copy`).
    pub(super) refract: [f32; 4],
    /// Ripples: camera-relative x and z, age in seconds, strength.
    pub(super) ripples: [[f32; 4]; MAX_RIPPLES],
    /// Where full detail gives way to far terrain: distances (units) where
    /// the dithered blend starts and ends; z is 1 when blending at all. w: how
    /// warm the sea looks.
    pub(super) lod_fade: [f32; 4],
    /// The weather (see parts/globals.wgsl and `weather::View`).
    pub(super) weather: [f32; 4],
    pub(super) over: [f32; 4],
    pub(super) cloud_cam: [f32; 4],
    pub(super) rain: [f32; 4],
    pub(super) precip: [f32; 4],
    pub(super) fall: [f32; 4],
    pub(super) roofs: [f32; 4],
    /// The swell's waves (see `swell.rs`): wave vector (x, z), height as a
    /// part of the waves' size, and phase at the camera.
    pub(super) swell: [[f32; 4]; swell::COUNT],
    /// How high those are about here (`swell::Sizes`): the wind's and the
    /// long ones, two points in each; and the first point (camera-relative x
    /// and z) and units between points.
    pub(super) sizes: [[f32; 4]; swell::SIZES * swell::SIZES / 2],
    pub(super) sized: [f32; 4],
    /// Wakes and splashes (`waves.rs`): the patch's corner (camera-
    /// relative x and z), units across a cell, and 1 if there's a patch.
    pub(super) waves: [f32; 4],
    /// The rivers' current grid (`water::Currents`): its first point
    /// (camera-relative x and z), units between points, and 1 if there's
    /// a grid.
    pub(super) currents: [f32; 4],
    /// x: the sea's level, camera-relative. y: the mist's density there
    /// (per unit). z: the lava sea's level. w: how much daylight there is
    /// about the eye.
    pub(super) shore: [f32; 4],
    /// How far into the sky islands' realm and the depths the camera is, and
    /// how far under the ground.
    pub(super) realm: [f32; 4],
    /// Who's walking through the grass (see `set_walkers`): feet, camera-
    /// relative, and how hard they push it aside.
    pub(super) walkers: [[f32; 4]; MAX_WALKERS],
    /// The sun's light's colour, and how much of the low sun's colours the
    /// sky has.
    pub(super) sunset: [f32; 4],
    /// The colour of what shines (`sun`), be it the sun or the moon.
    pub(super) shine: [f32; 4],
    /// Towards the moon, and how much of its face is lit.
    pub(super) moon: [f32; 4],
    /// x: how wet the ground is. y: how thick (per unit) a snowstorm is.
    /// z: how hard it blows.
    pub(super) wet: [f32; 4],
    /// The nearest volcano's crater, full of melt (its middle, camera-
    /// relative, and radius; 0 for none).
    pub(super) crater: [f32; 4],
    /// The time of year, and the climates round about (`seasons::Told`).
    pub(super) year: [f32; 4],
    pub(super) climes: [f32; 4],
    pub(super) warmth: [[f32; 4]; 16],
    /// Lights in people's hands and on vehicles (see `set_hand_lights`):
    /// where they are, camera-relative, and how far they reach; their
    /// colours, and how far off half of it is left; which way they shine, and
    /// 1 for a beam, or less than 0 for how much of it goes that way.
    pub(super) hand_at: [[f32; 4]; LIGHTS],
    pub(super) hand_colour: [[f32; 4]; LIGHTS],
    pub(super) hand_dir: [[f32; 4]; LIGHTS],
    /// Where from their maps of what they see were traced (camera-relative),
    /// and 1 if there's one; and which way.
    pub(super) seen_from: [[f32; 4]; LIGHTS],
    pub(super) seen_along: [[f32; 4]; LIGHTS],
    /// How far out in space the camera is, how far in the backrooms;
    /// how far under level the world's edge is from there; and how wet the
    /// floors are about it.
    pub(super) beyond: [f32; 4],
}

/// How many things can push plants aside at once.
pub const MAX_WALKERS: usize = 16;
/// Between these distances (units) plants on the ground thin out to none:
/// `GRASS_FADE` in free.wgsl.
pub(super) const GRASS_FADE: [f32; 2] = [1400.0, 2000.0];

/// `Globals::beyond` at height `y`, where floors are so wet.
fn beyond(y: f64, damp: f32) -> [f32; 4] {
    use realms::{rooms, space};
    [space::out(y), rooms::inside(y), space::dip(y), damp]
}

/// How dense (per unit, at sea level) the mist lying in the low land is,
/// with the sun `sun` up (its height, -1 to 1), to an eye at `y`: thickest
/// about dawn and dusk, some of it all night, a breath of it by day; none
/// down in caves.
fn mist(sun: f32, y: f64) -> f32 {
    let ramp = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let low = (-(sun / 0.22) * (sun / 0.22)).exp();
    let night = ramp(0.1, -0.15, sun);
    let sea = brickstead_worldgen::SEA_LEVEL as f64;
    let out = ramp(-220.0, -30.0, (y - sea) as f32);
    0.00036 * low.max(0.6 * night).max(0.06) * out
}

/// Ripples on the water drawn at once.
pub const MAX_RIPPLES: usize = 16;
/// Matches `WAVE_PERIOD` in parts/globals.wgsl.
pub(crate) const WAVE_PERIOD: f64 = 6400.0;

/// `Globals::sizes` and `sized` for an eye at `eye`.
fn sizes_round(
    sizes: Option<&swell::Sizes>,
    eye: DVec3,
) -> ([[f32; 4]; swell::SIZES * swell::SIZES / 2], [f32; 4]) {
    let Some(s) = sizes else {
        return ([[0.0; 4]; _], [0.0, 0.0, 1.0, 0.0]);
    };
    let of = s.of.as_flattened();
    let pairs = std::array::from_fn(|i| {
        let (a, b) = (of[2 * i], of[2 * i + 1]);
        [a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32]
    });
    let from = |first: i64, eye: f64| ((first * swell::APART) as f64 - eye) as f32;
    let (x, z) = (from(s.first.0, eye.x), from(s.first.1, eye.z));
    (pairs, [x, z, swell::APART as f32, 0.0])
}

/// The colour of what shines. (Neither does as the one takes over from the
/// other.)
fn shine(sky: &crate::sky::Sky) -> [f32; 4] {
    match sky.dir.y > -0.05 {
        true => sky.light.extend(0.0).to_array(),
        false => MOON_COLOUR,
    }
}

/// `Globals::moon`.
fn moon(sky: &crate::sky::Sky) -> [f32; 4] {
    let lit = 0.5 - 0.5 * sky.dir.dot(sky.moon);
    sky.moon.extend(lit).to_array()
}

impl Renderer {
    /// Between which distances (units) studs shrink away.
    pub(super) fn stud_fade(&self) -> [f32; 2] {
        let fade = if self.graphics.detail {
            STUD_FADE
        } else {
            LIGHT_STUD_FADE
        };
        // (Gone by where far terrain, which has none, takes over.)
        let by = (crate::lod::fade().0 as f32 / fade[1]).min(1.0);
        fade.map(|v| v * by)
    }

    /// This frame's, for `camera`, whose view is `view_proj` (of what's
    /// relative to it).
    pub(super) fn globals(
        &self,
        camera: &Camera,
        view_proj: Mat4,
        sky: &crate::sky::Sky,
    ) -> Globals {
        let fade = crate::lod::fade();
        let stud_fade = self.stud_fade();
        let (sun, mut colour) = (sky.sun, sky.colour);
        let above_water = sky.colour;
        let inside = self.sea.inside;
        let underwater = inside.is_some();
        let (above, below) = realms::depth(camera.pos.y);
        // Under water, the world fades into murky blue close by.
        let fog_in_air = FOG_DENSITY * self.fog_scale;
        let fog_density = match inside {
            Some(Fluid::Water) => {
                colour = WATER_FOG * (0.25 + 0.75 * sky.ambient);
                UNDERWATER_FOG
            }
            Some(Fluid::Lava) => {
                colour = LAVA_FOG;
                IN_LAVA_FOG
            }
            Some(Fluid::Aether) => {
                colour = AETHER_FOG;
                IN_AETHER_FOG
            }
            None => fog_in_air,
        };
        let shadow_proj = self.shadow.proj(camera.pos);
        // More of it when it's wet.
        let rain_mist = 1.0 + self.weather.as_ref().map_or(0.0, |w| w.here[1]);
        let text = self.text_with_labels(camera, view_proj);
        let seasons = self.climes.told(camera.pos);
        let (sizes, sized) = sizes_round(self.sea.sizes.as_ref(), camera.pos);
        let mut globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            shadow_proj: shadow_proj.to_cols_array_2d(),
            far_shadow_proj: self.shadow.far_proj(camera.pos).to_cols_array_2d(),
            sun: [sun.x, sun.y, sun.z, sky.ambient],
            sky: [colour.x, colour.y, colour.z, fog_density],
            stud_fade: [
                stud_fade[0],
                stud_fade[1],
                0.0,
                !self.graphics.detail as u8 as f32,
            ],
            screen: [
                self.targets.size.width as f32,
                self.targets.size.height as f32,
                if self.hud.crosshair { 0.0 } else { 1.0 },
                if self.world.ghost_fits { 0.0 } else { 1.0 },
            ],
            hud: self.hud.shown.map_or([0.0; 4], |h| {
                [
                    h.selected as f32,
                    h.colour as f32,
                    h.slots.len() as f32,
                    // 4: the bricks are drawn in 3D, not as footprints.
                    (0..4)
                        .find(|&y| brickstead_common::orientation::Orientation::yaw(y) == h.orient)
                        .unwrap_or(0) as f32
                        + if self.hud.hotbar.is_empty() { 0.0 } else { 4.0 },
                ]
            }),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            sun_dir: [sky.dir.x, sky.dir.y, sky.dir.z, sky.angle],
            font: self.hud.font,
            text: text.0,
            text_lines: text.1,
            water: {
                let wrap = |v: f64| v.rem_euclid(WAVE_PERIOD) as f32;
                [
                    self.sea.secs.rem_euclid(1000.0) as f32,
                    wrap(camera.pos.x),
                    wrap(camera.pos.z),
                    underwater as u8 as f32,
                ]
            },
            refract: [
                1.0,
                camera.pos.y.rem_euclid(WAVE_PERIOD) as f32,
                GLOW,
                self.clouds_from_under(camera.pos.y) as u8 as f32,
            ],
            lod_fade: [fade.0 as f32, fade.1 as f32, 1.0, self.sea.warmth],
            weather: [0.0; 4],
            over: above_water.extend(fog_in_air).to_array(),
            cloud_cam: [0.0; 4],
            rain: [0.0; 4],
            precip: [0.0; 4],
            fall: [0.0; 4],
            roofs: [0.0; 4],
            swell: self.sea.swell,
            sizes,
            sized,
            waves: match self.sea.waves {
                Some((x, z)) => [
                    (x - camera.pos.x) as f32,
                    (z - camera.pos.z) as f32,
                    brickstead_worldgen::waves::CELL as f32,
                    1.0,
                ],
                None => [0.0; 4],
            },
            shore: [
                (brickstead_worldgen::SEA_LEVEL as f64 - camera.pos.y) as f32,
                mist(sky.dir.y, camera.pos.y) * (1.0 - above - below) * rain_mist,
                (realms::lava_level(camera.pos.y) as f64 - camera.pos.y) as f32,
                match inside {
                    // (These glow.)
                    Some(Fluid::Lava | Fluid::Aether) => 1.0,
                    _ => self.sea.open.max(above + below).min(1.0),
                },
            ],
            realm: [
                above,
                below,
                self.sea.buried,
                // (Each in a place of its own: the last taken, and one more.)
                (self.world.hand_lights.iter().rposition(Option::is_some))
                    .map_or(0.0, |i| i as f32 + 1.0),
            ],
            walkers: std::array::from_fn(|i| match self.world.walkers.get(i) {
                Some(&(at, hard)) => {
                    let p = (at - camera.pos).as_vec3();
                    [p.x, p.y, p.z, hard]
                }
                None => [0.0; 4],
            }),
            sunset: sky.light.extend(sky.dusk).to_array(),
            shine: shine(sky),
            moon: moon(sky),
            wet: [0.0; 4],
            year: seasons.year,
            climes: seasons.grid,
            warmth: seasons.warmth,
            crater: self.crater.map_or([0.0; 4], |(at, radius)| {
                let p = (at - camera.pos).as_vec3();
                [p.x, p.y, p.z, radius]
            }),
            hand_at: self.hand_lights(|l, _| {
                let reach = l.gives(self.sea.secs).2;
                (l.at - camera.pos).as_vec3().extend(reach).to_array()
            }),
            hand_colour: self.hand_lights(|l, _| {
                let (colour, half, _) = l.gives(self.sea.secs);
                colour.extend(half).to_array()
            }),
            hand_dir: self.hand_lights(|l, _| {
                let how = match l.what {
                    Source::Torch | Source::Glow(..) => 0.0,
                    Source::Flashlight | Source::Beam { .. } => l.edge(),
                    Source::Lamp(_, lean) => -lean,
                };
                l.dir.as_vec3().extend(how).to_array()
            }),
            seen_from: self.hand_lights(|_, look| {
                look.map_or([0.0; 4], |s| {
                    (s.from - camera.pos).as_vec3().extend(1.0).to_array()
                })
            }),
            seen_along: self.hand_lights(|_, look| {
                look.map_or([0.0; 4], |s| s.dir.as_vec3().extend(s.wide).to_array())
            }),
            beyond: beyond(camera.pos.y, self.sea.damp),
            currents: match self.sea.currents {
                Some((x, z)) => [
                    (x - camera.pos.x) as f32,
                    (z - camera.pos.z) as f32,
                    crate::water::CURRENT_CELL as f32,
                    1.0,
                ],
                None => [0.0; 4],
            },
            ripples: {
                let mut out = [[0.0; 4]; MAX_RIPPLES];
                for (o, (at, age, strength)) in out.iter_mut().zip(&self.sea.ripples) {
                    let rel = *at - camera.pos;
                    *o = [rel.x as f32, rel.z as f32, *age, *strength];
                }
                out
            },
            slots: {
                let mut slots = [[0.0; 4]; crate::build::CELLS];
                if let Some(h) = &self.hud.shown {
                    for (out, &(x, z, plate, slope)) in slots.iter_mut().zip(&h.slots) {
                        *out = [x as f32, z as f32, plate as u8 as f32, slope as u8 as f32];
                    }
                }
                slots
            },
        };
        if let Some(w) = &self.weather {
            self.weather_globals(&mut globals, w, camera.pos);
        }
        globals
    }

    /// Whether the clouds are found to be seen from under water.
    pub(super) fn clouds_from_under(&self, y: f64) -> bool {
        self.sea.inside == Some(Fluid::Water) && self.weather.is_some() && realms::buried(y) <= 0.9
    }

    /// Something of each light that moves about.
    fn hand_lights(&self, of: impl Fn(&Shines, Option<Look>) -> [f32; 4]) -> [[f32; 4]; LIGHTS] {
        self.world
            .hand_lights
            .map(|l| l.map_or([0.0; 4], |(l, look)| of(&l, look)))
    }

    /// Fill in the weather's globals for a camera at `cam`.
    fn weather_globals(&self, g: &mut Globals, w: &crate::weather::View, cam: DVec3) {
        use crate::sky_gpu::{PRECIP_BOX, RAIN_SPEED};
        use crate::weather::{ROOF_CELL, ROOF_CELLS};
        let [cover, rain, snow, _] = w.here;
        g.weather = [cover, rain, snow, w.lightning.light];
        // (Wraps where the flakes' swaying does.)
        let sway = w.secs.rem_euclid(20.0 * std::f64::consts::TAU);
        g.cloud_cam = [w.blows[0], cam.y as f32, w.blows[1], sway as f32];
        // Gusts of it, thicker and thinner.
        let gust = 0.55 + 1.1 * w.gust;
        let thick = w.blizzard * w.blizzard * BLIZZARD * gust;
        // (Embers light what they hide.)
        let thick = if w.grit == crate::weather::Grit::Ember {
            0.55 * thick
        } else {
            thick
        };
        g.wet = [w.wet, thick, w.blizzard, w.grit as u8 as f32];
        let wrap = |v: f64, k: usize| v.rem_euclid(PRECIP_BOX[k]) as f32;
        g.precip = [
            wrap(cam.x, 0),
            wrap(cam.y, 1),
            wrap(cam.z, 2),
            wrap(w.snowed[2], 2),
        ];
        let ([x, z], z_gone) = (w.wind, wrap(w.rained[1], 2));
        g.rain = [x, z, z_gone, crate::weather::wind(w)];
        g.fall = [
            wrap(RAIN_SPEED * w.secs, 1),
            wrap(w.snowed[0], 1),
            wrap(w.rained[0], 0),
            wrap(w.snowed[1], 0),
        ];
        let r = self.roofs_origin - cam;
        g.roofs = [r.x as f32, r.z as f32, ROOF_CELL as f32, ROOF_CELLS as f32];
    }
}
