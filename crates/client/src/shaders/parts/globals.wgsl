// What every shader starts with: the frame's values, the palette and the
// draws' places (`Shared` in renderer/shared.rs), and constants that
// more than one part goes by.

// How much ambient occlusion (ao.wgsl) darkens the fragment last coloured:
// all it finds, or less where it glows or the sun shines on it. The opaque scene's alpha.
var<private> shaded: f32 = 1.0;
// What's left of it on a lamp: enough to see its shape by.
const GLOW_SHADED = 0.25;

// How many waves the swell has (`swell::COUNT`).
const SWELL_WAVES = 6;
// The first of its long waves (`swell::is_long`), and how many points along
// a side we know the waves' sizes at (`swell::SIZES`).
const LONG_WAVES = 4;
const SWELL_SIZES = 4;

// How many lines of text there are: as in renderer/hud.rs.
const TEXT_ROWS = 28u;

struct Globals {
    view_proj: mat4x4<f32>,
    // Camera-relative position to the sun's shadow map (clip space).
    shadow_proj: mat4x4<f32>,
    // The same for the far one.
    far_shadow_proj: mat4x4<f32>,
    // xyz: towards the sun, scaled by its strength; or by night the moon. w: ambient light level.
    sun: vec4<f32>,
    // rgb: sky colour, also used for fog. a: fog density per unit.
    sky: vec4<f32>,
    // x, y: distance (units) where studs start shrinking and are gone.
    // z: 1 for bricks among the menus, seen from straight before them.
    // w: 1 for less detail (`cheaply`).
    stud_fade: vec4<f32>,
    // xy: size in pixels of what's drawn into. z: 1 to leave out the crosshair.
    // w: 1 when the ghost's piece doesn't fit where it is.
    screen: vec4<f32>,
    // Hotbar: selected slot, colour index, slot count, selected yaw.
    hud: vec4<f32>,
    // Per hotbar slot: studs in x and z, 1 for a plate, 1 for a slope.
    slots: array<vec4<f32>, 9>,
    // Clip space to camera-relative position.
    inv_view_proj: mat4x4<f32>,
    // xyz: towards the sun, unscaled. w: how far the sky has turned.
    sun_dir: vec4<f32>,
    // The overlay's pixel font: two words a glyph, rows 0-3 then 4-7, five
    // bits a row.
    font: array<vec4<u32>, 48>,
    // Text lines: glyph indices, four to a word, 96 a line. The chat's 12,
    // bottom first, then 8 name tags and 8 debug lines.
    text: array<vec4<u32>, 168>,
    // Per text line: opacity, length, and past the chat's lines where its
    // top left corner is on screen.
    text_lines: array<vec4<f32>, TEXT_ROWS>,
    // x: seconds, for waves (wraps). yz: the camera's x and z, wrapped to
    // WAVE_PERIOD. w: 1 when the camera is under water.
    water: vec4<f32>,
    // x: 1 when `scene_colour` holds the scene behind the water. y: the
    // camera's y, wrapped to WAVE_PERIOD. z: how many times as bright as
    // their colour things that glow are drawn. w: 1 when the clouds have been
    // found as they're seen from under water.
    refract: vec4<f32>,
    // Ripples on the water: camera-relative x and z, age (seconds), and
    // strength (0 for none).
    ripples: array<vec4<f32>, 16>,
    // Full detail gives way to far terrain between distances x and y
    // (units), dithered; z: 1 to blend at all.
    lod_fade: vec4<f32>,
    // The weather here (weather.rs): cloud cover, rain, share of it
    // falling as snow, and lightning's flash.
    weather: vec4<f32>,
    // The sky's colour, and the fog's density per unit, in the air: as `sky`,
    // but under water too.
    over: vec4<f32>,
    // y: the camera's height (world units), for the clouds. x and z: the
    // wind that drives snow (units a second). w: seconds, which wrap at 40
    // pi.
    cloud_cam: vec4<f32>,
    // xy: the wind by the ground that drives the rain (x, z, units a
    // second). z: how far rain has drifted along z (wrapped to its box). w:
    // how hard it blows, in gusts, 0 to 1.
    rain: vec4<f32>,
    // The camera's position wrapped to the rain's box. w: how far snow
    // has drifted along z (wrapped to it).
    precip: vec4<f32>,
    // How far rain and snow have fallen, and drifted with the wind, each
    // wrapped to the box.
    fall: vec4<f32>,
    // The roof heights: first cell's corner (camera-relative x, z), units
    // across a cell, cells along a side.
    roofs: vec4<f32>,
    // The swell's waves (swell.rs): wave vector (x, z), height as a part of
    // the waves' size, and phase at the camera.
    swell: array<vec4<f32>, SWELL_WAVES>,
    // How high (units) those the wind raises and the long ones are about
    // here (swell::Sizes): along x, then z, two points in each. Then the
    // first point (camera-relative x, z) and units between points.
    sizes: array<vec4<f32>, 8>,
    sized: vec4<f32>,
    // Wakes and splashes (waves.rs): the patch's corner (camera-relative x,
    // z), units across a cell, and 1 if there's a patch.
    waves: vec4<f32>,
    // The rivers' current grid (water::Currents): its first point
    // (camera-relative x, z), units between points, and 1 if there's one.
    currents: vec4<f32>,
    // x: the sea's level, camera-relative. y: the mist's density there. z:
    // the lava sea's. w: how much daylight there is about the eye, 0 to 1.
    shore: vec4<f32>,
    // How far the camera is into the realms over and under the world
    // (`realms` in worldgen), 0 to 1. x: the sky islands. y: the depths. z:
    // how far it's under the ground, in the dark. w: how many lights there are
    // in people's hands.
    realm: vec4<f32>,
    // Who's walking through the grass (feet, camera-relative; w: how hard
    // they push it aside, 0 to 1), then where they just were.
    walkers: array<vec4<f32>, 16>,
    // rgb: the colour of the sun's light. w: how much of the low sun's
    // colours the sky has.
    sunset: vec4<f32>,
    // rgb: the colour of what shines (`sun`): the sun, or by night the moon.
    shine: vec4<f32>,
    // xyz: towards the moon. w: how much of its face is lit.
    moon: vec4<f32>,
    // x: how wet the ground is. y: how thick (per unit) a snowstorm is, z:
    // how hard it blows (0 to 1). w: what of
    // (`weather::Grit`): 0 snow, 1 sand, 2 embers, 3 ash.
    wet: vec4<f32>,
    // The nearest volcano's crater, full of melt: its middle (camera-
    // relative) and radius, 0 for none.
    crater: vec4<f32>,
    // The time of year (`season::Year`), 0 to 1 each: how cold it is, how
    // far leaves have turned, how withered they are, how much blossom.
    year: vec4<f32>,
    // The grid of climates (`seasons.rs`): its first point (camera-relative
    // x, z), units between points, and 1 if there's one.
    climes: vec4<f32>,
    // How warm it is at each, eight along x in each row.
    warmth: array<vec4<f32>, 16>,
    // The lights in people's hands and on vehicles (`hand_lights`): camera-
    // relative, and how far they reach; their colours, and how far off half of
    // it is left; which way they shine, and 1 for a beam, or less than 0 for
    // how much of it goes that way.
    hand_at: array<vec4<f32>, 12>,
    hand_colour: array<vec4<f32>, 12>,
    hand_dir: array<vec4<f32>, 12>,
    // Where from their maps of what they see are (camera-relative), and 1 if
    // there's one; and which way.
    seen_from: array<vec4<f32>, 12>,
    seen_along: array<vec4<f32>, 12>,
    // How far out the camera is, 0 to 1. x: in space, over the islands. y: in
    // the backrooms, under the depths. z: how far under level the world's
    // edge is, seen from space (as a part of 1 straight down). w: how wet the
    // floors are where the camera is, indoors (damp.rs).
    beyond: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
// Linear RGB per colour index.
@group(0) @binding(1) var<storage, read> colours: array<vec4<f32>>;

// Whether to do with less, where it's hardly missed (`Graphics::detail`).
fn cheaply() -> bool {
    return g.stud_fade.w > 0.5;
}

// Per draw: where its mesh's origin is relative to the camera, a scale
// (`origin.w`: cell size for far terrain, else 1) and a rotation (a unit
// quaternion; identity except for falling constructs).
struct Draw {
    origin: vec4<f32>,
    rot: vec4<f32>,
    // What light it has (`origin_of`), and where its own is (`part_of`).
    light: f32,
    lit_at: u32,
    lit_size: u32,
    unused: u32,
};
@group(0) @binding(2) var<storage, read> offsets: array<Draw>;

// World distance (units) after which the wave pattern repeats; the
// camera's position comes wrapped to it, so wave vectors are whole
// multiples of 2π/WAVE_PERIOD.
const WAVE_PERIOD = 6400.0;
const TAU = 6.283185307;
// The palette's water colour (`colour::WATER`).
const WATER_COLOUR = 11u;
// The other fluids' (`colour::LAVA`, `colour::AETHER`).
const LAVA_COLOUR = 75u;
const AETHER_COLOUR = 76u;
const ICE_COLOUR = 24u;
// Half-molten rock (`colour::MAGMA`).
const MAGMA_COLOUR = 42u;

// `g.water.x` wraps after this many seconds: what moves does so a whole
// number of times in it.
const CLOCK = 1000.0;

// Whether the palette entry `c` is crystal's (`palette` in renderer/shared.rs marks them so).
fn is_crystal(c: vec4<f32>) -> bool {
    return c.a > 2.5;
}

// View depth (units) of a reversed infinite depth value (NEAR is 1).
fn view_depth(z: f32) -> f32 {
    return 1.0 / max(z, 1e-7);
}

// The way from the eye through `uv` of the picture (0 to 1, down), as long as
// gets one a unit deep into the view: what's there is that times its
// `view_depth`. (The eye is where camera-relative places start, so that's all
// there is to `inv_view_proj`, but for a product less.)
fn ray_through(uv: vec2<f32>) -> vec3<f32> {
    return g.inv_view_proj[0].xyz * (uv.x * 2.0 - 1.0)
        + g.inv_view_proj[1].xyz * (1.0 - uv.y * 2.0)
        + g.inv_view_proj[3].xyz;
}

// The placement preview's outline: green where the piece fits, red where
// it doesn't.
fn outline_colour() -> vec3<f32> {
    if g.screen.w > 0.5 {
        return vec3(1.0, 0.18, 0.12);
    }
    return vec3(0.25, 1.0, 0.3);
}
