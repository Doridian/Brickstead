// Shared prelude, prepended to each pass's shader source.

// How much ambient occlusion (ao.wgsl) darkens the fragment last coloured:
// all it finds, or less where it glows. The opaque scene's alpha.
var<private> shaded: f32 = 1.0;
// What's left of it on a lamp: enough to see its shape by.
const GLOW_SHADED = 0.25;

// How many waves the swell has (`swell::COUNT`).
const SWELL_WAVES = 6;

struct Globals {
    view_proj: mat4x4<f32>,
    // Camera-relative position to the sun's shadow map (clip space).
    shadow_proj: mat4x4<f32>,
    // xyz: towards the sun, scaled by its strength. w: ambient light level.
    sun: vec4<f32>,
    // rgb: sky colour, also used for fog. a: fog density per unit.
    sky: vec4<f32>,
    // x, y: distance (units) where studs start shrinking and are gone.
    stud_fade: vec4<f32>,
    // xy: framebuffer size in pixels. z: 1 to leave out the crosshair.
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
    // bottom first, then 8 name tags and 6 debug lines.
    text: array<vec4<u32>, 156>,
    // Per text line: opacity, length, and past the chat's lines where its
    // top left corner is on screen.
    text_lines: array<vec4<f32>, 26>,
    // x: seconds, for waves (wraps). yz: the camera's x and z, wrapped to
    // WAVE_PERIOD. w: 1 when the camera is under water.
    water: vec4<f32>,
    // x: 1 when `scene_colour` holds the scene behind the water. y: the
    // camera's y, wrapped to WAVE_PERIOD. z: how many times as bright as
    // their colour things that glow are drawn.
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
    // The sky's colour over the water, seen from under it.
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
    // The swell's waves (swell.rs): wave vector (x, z), height (units) and
    // phase at the camera.
    swell: array<vec4<f32>, SWELL_WAVES>,
    // Wakes and splashes (waves.rs): the patch's corner (camera-relative x,
    // z), units across a cell, and 1 if there's a patch.
    waves: vec4<f32>,
    // The rivers' current grid (water::Currents): its first point
    // (camera-relative x, z), units between points, and 1 if there's one.
    currents: vec4<f32>,
    // x: the sea's level, camera-relative. z: the lava sea's.
    shore: vec4<f32>,
    // How far the camera is into the realms over and under the world
    // (`realms` in worldgen), 0 to 1. x: the sky islands. y: the depths.
    realm: vec4<f32>,
    // Who's walking through the grass (feet, camera-relative; w: how hard
    // they push it aside, 0 to 1), then where they just were.
    walkers: array<vec4<f32>, 16>,
    // rgb: the colour of the sun's light. w: how much of the low sun's
    // colours the sky has.
    sunset: vec4<f32>,
    // xyz: towards the moon. w: how much of its face is lit.
    moon: vec4<f32>,
    // x: how wet the ground is. y: how thick (per unit) a snowstorm is, z:
    // how hard it blows (0 to 1). w: what of
    // (`weather::Grit`): 0 snow, 1 sand, 2 embers, 3 ash.
    wet: vec4<f32>,
    // The nearest volcano's crater, full of melt: its middle (camera-
    // relative) and radius, 0 for none.
    crater: vec4<f32>,
};

// What the light of the sky is tinted by in the realms.
fn realm_tint() -> vec3<f32> {
    return mix(mix(vec3(1.0), vec3(0.92, 0.88, 1.12), g.realm.x), vec3(1.25, 0.62, 0.42), g.realm.y);
}

// Light from lamps and from glowing crystals at full strength.
const LAMP_LIGHT = vec3(1.0, 0.72, 0.4) * 1.5;
const CRYSTAL_LIGHT = vec3(0.75, 0.55, 1.0) * 1.2;
// And from lava, which reaches twice as far: a lake of it lights the cave
// it's in.
const LAVA_LIGHT = vec3(1.0, 0.23, 0.03) * 8.0;
// Faint light everywhere, so the darkest cave still shows its shapes.
const DARK = 0.025;

// A section's light (light.rs): sky, lamp, crystal and lava light per
// 20-unit cell, with a border of one cell. Draws without their own see daylight.
@group(1) @binding(3) var light_tex: texture_3d<f32>;
@group(1) @binding(4) var light_sampler: sampler;
const LIGHT_CELL = 20.0;
const LIGHT_DIM = 34.0;

// Sky, lamp, crystal and lava light (0..1) by a surface at `rel` (camera-
// relative) facing `n`, in a draw whose origin is at `origin`: sampled half
// a cell out from it, in the open.
fn light_at(rel: vec3<f32>, n: vec3<f32>, origin: vec3<f32>) -> vec4<f32> {
    let p = rel - origin + n * (LIGHT_CELL * 0.5);
    let uvw = (p / LIGHT_CELL + 1.0) / LIGHT_DIM;
    // (Not over the edge into the next cube of cells.)
    let q = vec3(uvw.xy, clamp(uvw.z, 0.5 / LIGHT_DIM, 1.0 - 0.5 / LIGHT_DIM));
    let slabs = f32(textureDimensions(light_tex).z) / LIGHT_DIM;
    round_day = vec4(0.0);
    round_sky = vec4(0.0);
    round_glow = vec3(0.0);
    round_lamps = vec3(0.0);
    if slabs > 2.0 {
        let day = light_slab(q, 1.0, slabs);
        round_day = vec4(day.rgb * day.rgb, day.a * 2.0 - 1.0);
        let sky = light_slab(q, 2.0, slabs);
        round_sky = vec4(sky.xyz * 2.0 - 1.0, sky.a * sky.a);
    }
    if slabs > 4.0 {
        let glow = light_slab(q, 3.0, slabs).rgb;
        round_glow = glow * glow * GLOW_MOST;
        round_lamps = light_slab(q, 4.0, slabs).xyz * 2.0 - 1.0;
    }
    return light_slab(q, 0.0, slabs);
}

fn light_slab(uvw: vec3<f32>, slab: f32, slabs: f32) -> vec4<f32> {
    return textureSampleLevel(light_tex, light_sampler, vec3(uvw.xy, (uvw.z + slab) / slabs), 0.0);
}

// What light there is round a surface, from its section's light (gi.rs), as
// `light_at` last found it. Off bricks, in daylight (w: how much of it from
// above, -1 to 1) and from lamps; the sky (which way, and how much of all
// round); and which way lamps are. As in the open until then.
var<private> round_day: vec4<f32> = vec4(0.065, 0.085, 0.055, -0.5);
var<private> round_glow: vec3<f32> = vec3(0.0);
var<private> round_sky: vec4<f32> = vec4(0.0, 0.5, 0.0, 0.5);
var<private> round_lamps: vec3<f32> = vec3(0.0);
// The brightest of `round_glow` there can be (gi.rs).
const GLOW_MOST = 8.0;

// How bright the day is, for what bricks send back of it: the sky's part of
// it and the sun's.
fn day_round() -> vec3<f32> {
    return 0.4 * g.sun.w * realm_tint() + 0.65 * length(g.sun.xyz) * g.sunset.rgb;
}

// What lamps, crystals and lava give by `light` (`light_at`).
fn glow_of(light: vec4<f32>) -> vec3<f32> {
    return LAMP_LIGHT * light.y * light.y + CRYSTAL_LIGHT * light.z * light.z + LAVA_LIGHT * light.w * light.w;
}

@group(0) @binding(0) var<uniform> g: Globals;
// Linear RGB per colour index.
@group(0) @binding(1) var<storage, read> colours: array<vec4<f32>>;
// Per draw: where its mesh's origin is relative to the camera, a scale
// (`origin.w`: cell size for far terrain, else 1) and a rotation (a unit
// quaternion; identity except for falling constructs).
struct Draw {
    origin: vec4<f32>,
    rot: vec4<f32>,
};
@group(0) @binding(2) var<storage, read> offsets: array<Draw>;
// The wave patch's cells, rows along z (`Patch::texels`): height, height
// smoothed, slope along x and z. After them, the rivers' current grid's
// points (water::Currents): current x and z, foam by falls, spring; and
// after those, its shore (x: 1 by the sea).
@group(0) @binding(3) var<storage, read> wave_cells: array<vec4<f32>>;
const WAVE_SIDE = 160;
const CURRENT_SIDE = 128;

// The wave patch at camera-relative `xz`, interpolated between cells'
// middles (zero off it).
fn waves_at(xz: vec2<f32>) -> vec4<f32> {
    if g.waves.w == 0.0 {
        return vec4(0.0);
    }
    let f = (xz - g.waves.xy) / g.waves.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(wave_cell(i), wave_cell(i + vec2(1, 0)), t.x);
    let b = mix(wave_cell(i + vec2(0, 1)), wave_cell(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn wave_cell(i: vec2<i32>) -> vec4<f32> {
    if any(i < vec2(0)) || any(i >= vec2(WAVE_SIDE)) {
        return vec4(0.0);
    }
    return wave_cells[i.y * WAVE_SIDE + i.x];
}

// The rivers' current at camera-relative `xz` (see `wave_cells`),
// interpolated between points, fading out towards the grid's edge.
fn current_at(xz: vec2<f32>) -> vec4<f32> {
    if g.currents.w == 0.0 {
        return vec4(0.0);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(current_point(i), current_point(i + vec2(1, 0)), t.x);
    let b = mix(current_point(i + vec2(0, 1)), current_point(i + vec2(1, 1)), t.x);
    let edge = min(min(f.x, f.y), min(f32(CURRENT_SIDE - 1) - f.x, f32(CURRENT_SIDE - 1) - f.y));
    return mix(a, b, t.y) * smoothstep(0.0, 8.0, edge);
}

fn current_point(i: vec2<i32>) -> vec4<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec4(0.0);
    }
    return wave_cells[WAVE_SIDE * WAVE_SIDE + i.y * CURRENT_SIDE + i.x];
}

// How much of the sea is near camera-relative `xz` (`current_at`'s grid).
fn shore_at(xz: vec2<f32>) -> f32 {
    return shore_grid(xz).x;
}

// How much camera-relative `xz` is where the sea freezes over (calm).
fn ice_at(xz: vec2<f32>) -> f32 {
    return shore_grid(xz).y;
}

fn shore_grid(xz: vec2<f32>) -> vec2<f32> {
    if g.currents.w == 0.0 {
        return vec2(0.0);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(shore_point(i), shore_point(i + vec2(1, 0)), t.x);
    let b = mix(shore_point(i + vec2(0, 1)), shore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn shore_point(i: vec2<i32>) -> vec2<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec2(0.0);
    }
    let p = wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].xy;
    // (How far off the land it is goes with the ice.)
    return vec2(p.x, p.y - 2.0 * floor(0.5 * p.y));
}

// How far (units, up to 400) the sea at camera-relative `xz` is off the
// land; 0 off the grid.
fn offshore(xz: vec2<f32>) -> f32 {
    if g.currents.w == 0.0 {
        return 0.0;
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(offshore_point(i), offshore_point(i + vec2(1, 0)), t.x);
    let b = mix(offshore_point(i + vec2(0, 1)), offshore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn offshore_point(i: vec2<i32>) -> f32 {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return 0.0;
    }
    return floor(0.5 * wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].y);
}

// The waves that roll in to the shore at camera-relative `xz`: how high
// (units) they raise the sea, and how foamy they are (0 to 1). Each comes
// up steep in front, breaks as it nears the land and runs on in as foam
// that thins out behind it. Only seen: what floats rides the swell alone.
fn breakers(xz: vec2<f32>) -> vec2<f32> {
    let near = 1.0 - smoothstep(1300.0, 1800.0, length(xz));
    if near <= 0.0 {
        return vec2(0.0);
    }
    let off = offshore(xz);
    if off <= 20.0 || off >= 395.0 {
        return vec2(0.0);
    }
    // Not in one line all along the shore: some of it's earlier, and
    // some hardly has any, by turns.
    let p = (xz + g.water.yz) * (TAU / WAVE_PERIOD);
    let along = sin(dot(p, vec2(5.0, 3.0))) + sin(dot(p, vec2(-4.0, 9.0)) + 1.7);
    let turn = 0.6 + 0.4 * sin(dot(p, vec2(7.0, -6.0)) + g.water.x * TAU / 40.0);
    // One every 5 s, 230 units apart. (Whole numbers of them in CLOCK.)
    let u = fract(off / 230.0 + g.water.x / 5.0 + 0.4 * along);
    let most = swell_most();
    let strong = near * turn * (1.0 - ice_at(xz));
    let ridge = smoothstep(0.0, 0.24, u) * (1.0 - smoothstep(0.24, 0.8, u));
    let high = (3.0 + 0.4 * min(most, 26.0)) * smoothstep(40.0, 130.0, off) * (1.0 - smoothstep(230.0, 390.0, off));
    let broken = 1.0 - smoothstep(120.0, 240.0, off);
    let foam = smoothstep(0.08, 0.2, u) * (1.0 - smoothstep(0.22, 0.95, u)) * broken
        * smoothstep(20.0, 50.0, off) * mix(0.65, 1.0, smoothstep(6.0, 20.0, most));
    return vec2(high * ridge, foam) * strong;
}

// How foamy the open sea is at camera-relative `xz`: in a wind the highest
// crests break, and leave foam behind them.
fn whitecaps(xz: vec2<f32>) -> f32 {
    let most = swell_most();
    let wind = smoothstep(0.3, 1.0, g.weather.y);
    if wind <= 0.0 {
        return 0.0;
    }
    let back = normalize(g.swell[0].xy);
    let height = swell_height(xz);
    let crest = height / most;
    let passed = swell_height(xz + back * (160.0 + 1.6 * most)) / most;
    var white = wind * max(smoothstep(0.12, 0.6, crest), 0.6 * smoothstep(0.15, 0.7, passed));
    // Where a great ocean's crests break they're white all over, and streaked
    // with foam all round.
    let great = smoothstep(BREAKS.x, BREAKS.y, most);
    if great > 0.0 {
        white = max(white * (1.0 - 0.35 * great), great * max(smoothstep(0.3, 0.5, crest), 0.3));
    }
    // Not all along a crest at once.
    let at = xz + g.water.yz;
    let here = 0.6 * tiled_noise(at, 26.0) + 0.4 * tiled_noise(at, 90.0);
    return white * smoothstep(0.3, 0.62, here + 0.12 * great) * (1.0 - ice_at(xz));
}

// How foamy the sea is at camera-relative `xz` for the land being near,
// where it has `part` of the swell: waves too high for the water they've
// come into break, all along their crests, and what runs up against
// rocks is white.
fn surf(xz: vec2<f32>, part: f32) -> f32 {
    let most = swell_most();
    let high = smoothstep(12.0, 30.0, most) * (1.0 - ice_at(xz));
    if high <= 0.0 {
        return 0.0;
    }
    let crest = swell_height(xz) / most;
    let shoal = (1.0 - smoothstep(0.45, 0.95, part)) * smoothstep(0.1, 0.45, crest);
    var slap = 0.0;
    if shore_at(xz) > 0.0 {
        slap = (1.0 - smoothstep(30.0, 130.0, offshore(xz))) * smoothstep(-0.25, 0.3, crest);
    }
    return high * max(0.85 * shoal, 0.9 * slap);
}

// Foam `much` of it (0 to 1) as lace: all of it where there's most, broken
// up into strings and bubbles where there's less. (`footprint`: units a
// pixel covers.)
fn lace(at: vec2<f32>, much: f32, footprint: f32) -> f32 {
    if much <= 0.01 {
        return 0.0;
    }
    let drawn = (at + 9.0 * vec2(sin(at.y * 0.021), sin(at.x * 0.017)));
    let web = abs(foam_noise(drawn * 0.055) - 0.5) * 2.0;
    let fine = foam_noise(drawn * 0.21);
    // (Too far off to see it's lace, it's as white as it's all together.)
    let far = smoothstep(3.0, 11.0, footprint);
    let n = 1.0 - 0.7 * web - 0.45 * fine;
    let near = smoothstep(1.0 - much, 1.35 - 0.8 * much, n + 0.1 * much);
    return mix(near, 0.6 * much * much, far);
}

// The highest the swell can raise the sea.
fn swell_most() -> f32 {
    var most = 0.0;
    for (var i = 0; i < SWELL_WAVES; i++) {
        most += g.swell[i].z;
    }
    return most;
}

// Wave `w` of the swell at camera-relative `xz`: how high it is there (far
// off, where the sea's drawn in pieces too big for it, less and less) and
// its phase.
fn swell_wave(w: vec4<f32>, xz: vec2<f32>) -> vec2<f32> {
    let off = length(xz) * length(w.xy) / TAU;
    return vec2(w.z * (1.0 - smoothstep(4.0, 9.0, off)), dot(w.xy, xz) + w.w);
}

// How far the swell raises open water at camera-relative `xz`.
fn swell_height(xz: vec2<f32>) -> f32 {
    var h = 0.0;
    for (var i = 0; i < SWELL_WAVES; i++) {
        let w = swell_wave(g.swell[i], xz);
        h += w.x * cos(w.y);
    }
    return h;
}

// And its slope there.
fn swell_slope(xz: vec2<f32>) -> vec2<f32> {
    var s = vec2(0.0);
    for (var i = 0; i < SWELL_WAVES; i++) {
        let w = swell_wave(g.swell[i], xz);
        s -= w.x * sin(w.y) * g.swell[i].xy;
    }
    return s;
}

// ---------------------------------------------------------------------------
// Water's surface, shared by the water itself and the film the sea washes
// up its beaches with (`swash`).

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
// How far (units) red, green and blue light get through the water before
// most of it is gone.
const WATER_CLEAR = vec3(45.0, 110.0, 170.0);
// Light scattered back out of deep water.
const WATER_DEEP = vec3(0.015, 0.09, 0.13);

// As that's here: greener in a warm ocean, dark and grey in a cold one.
fn water_deep() -> vec3<f32> {
    let warm = g.lod_fade.w;
    let other = select(vec3(0.016, 0.050, 0.072), vec3(0.008, 0.150, 0.165), warm > 0.0);
    return mix(WATER_DEEP, other, abs(warm));
}
// How far (units along the view ray) the nearest water surface is at
// each pixel, and how much of what's behind it it lets show besides what
// the water takes out (the water pass writes them; far, and all, where
// there's none).
@group(3) @binding(2) var water_near: texture_2d<f32>;

// The scene as it was before what's see-through (water, glass) was drawn.
@group(3) @binding(1) var scene_colour: texture_2d<f32>;
// And how deep.
@group(3) @binding(0) var scene_depth: texture_depth_2d;
// How deep the nearest glass is.
@group(3) @binding(3) var glass_depth: texture_depth_2d;

// How much of glass at camera-relative `rel`, drawn at pixel `pix`, shows
// through the water in front of it (glass is drawn after the water, so
// the water can't tint it): all of it if none is.
fn through_water(rel: vec3<f32>, pix: vec2<f32>) -> f32 {
    let near = textureLoad(water_near, vec2<i32>(pix), 0).rg;
    let thick = length(rel) - near.x;
    if thick <= 0.0 {
        return 1.0;
    }
    let t = min(exp(-thick / WATER_CLEAR), SHALLOW);
    return (t.x + t.y + t.z) / 3.0 * max(near.y, 0.0);
}

// The most light even the shallowest water lets through, so a puddle a
// unit deep still looks like water, not a pane of glass.
const SHALLOW = vec3(0.72, 0.84, 0.88);
// The surface's slope (d height / dx, d height / dz) at world `xz`, for a
// pixel that covers `footprint` units.
fn wave_slope(xz: vec2<f32>, t: f32, footprint: f32) -> vec2<f32> {
    // (wave numbers in whole periods, slope amplitude).
    var waves = array<vec3<f32>, 12>(
        vec3(23.0, -11.0, 0.06),
        vec3(-17.0, 29.0, 0.05),
        vec3(47.0, 31.0, 0.045),
        vec3(-61.0, 73.0, 0.04),
        vec3(97.0, -83.0, 0.035),
        vec3(-131.0, -149.0, 0.035),
        vec3(181.0, 67.0, 0.03),
        vec3(-211.0, 193.0, 0.03),
        vec3(293.0, -241.0, 0.025),
        vec3(-353.0, -317.0, 0.025),
        vec3(463.0, 151.0, 0.02),
        vec3(-547.0, 499.0, 0.02),
    );
    var slope = vec2(0.0);
    // Pushed about, so that from high up, where only the longest are left,
    // their crests don't cross in a grid. (Whole turns in WAVE_PERIOD.)
    let p = xz * (TAU / WAVE_PERIOD);
    let bent = xz + 46.0 * vec2(
        sin(dot(p, vec2(3.0, 11.0)) + 1.7 * sin(dot(p, vec2(7.0, -4.0)))),
        sin(dot(p, vec2(-10.0, 5.0)) + 1.9 * sin(dot(p, vec2(3.0, 8.0)) + 2.0)),
    );
    // And the longest are lost sooner.
    let calm = 1.0 - 0.7 * smoothstep(4.0, 30.0, footprint);
    for (var i = 0; i < 12; i++) {
        let k = waves[i].xy * (TAU / WAVE_PERIOD);
        let kl = length(k);
        // Gone before a wave is under about three pixels long.
        let fade = clamp((TAU / kl / footprint - 3.0) / 4.0, 0.0, 1.0);
        // Deep-water waves: speed from their length (gravity toned down
        // for toy-sized water).
        let omega = sqrt(500.0 * kl);
        // Sharper crests than a sine: a touch of the second harmonic.
        let ph = dot(k, bent) - omega * t;
        let shape = cos(ph) + 0.3 * cos(2.0 * ph + 1.0);
        slope += calm * fade * waves[i].z * (k / kl) * shape;
    }
    return slope;
}

// The sun in water whose waves reflect it towards the eye along `refl`, at
// `xz` (wrapped world units) for a pixel `footprint` units across. Where
// waves are too fine to draw one by one, it's spread as they all together
// spread it, broken up into sparkles.
fn sun_on_water(refl: vec3<f32>, xz: vec2<f32>, footprint: f32) -> vec3<f32> {
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let towards = max(dot(refl, sun_dir), 0.0);
    let far = smoothstep(2.5, 14.0, footprint);
    var glint = pow(towards, 900.0) * 10.0 * (1.0 - far) + pow(towards, 60.0) * 0.2;
    if far > 0.0 && towards > 0.8 {
        // (Drifting, two sizes of them.)
        let t = g.water.x * 6.4;
        let a = tiled_noise(xz + vec2(t, 0.4 * t), 480.0);
        let b = tiled_noise(xz - vec2(0.5 * t, t), 190.0);
        let bits = smoothstep(0.35, 0.95, 0.5 * a + 0.5 * b) * 2.2;
        // (Evened out again once they're finer than a pixel.)
        glint += far * pow(towards, 140.0) * 1.5 * mix(bits, 0.75, smoothstep(12.0, 45.0, footprint));
    }
    return glint * length(g.sun.xyz) * g.sunset.rgb;
}

// Rings spreading from where something disturbed the water.
fn ripple_slope(rel_xz: vec2<f32>) -> vec2<f32> {
    var slope = vec2(0.0);
    for (var i = 0; i < 16; i++) {
        let r = g.ripples[i];
        if r.w <= 0.0 {
            continue;
        }
        let d = rel_xz - r.xy;
        let dist = max(length(d), 1e-3);
        let front = 90.0 * r.z;
        let width = 12.0 + 20.0 * r.z;
        let band = exp(-pow((dist - front) / width, 2.0));
        let amp = r.w * exp(-1.3 * r.z) * band / (1.0 + dist * 0.01);
        slope += (d / dist) * amp * 0.35 * cos(TAU * (dist - front) / 22.0);
    }
    return slope;
}

// The sky seen along `dir`: paler and brighter at the horizon.
fn sky_along(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let horizon = mix(g.sky.rgb, vec3(1.0), 0.3 * (1.0 - g.sunset.w));
    let zenith = g.sky.rgb * vec3(0.55, 0.7, 1.0);
    return dusky(mix(horizon, zenith, sqrt(up)), dir);
}

// The sky's colour `base` along `dir` with what a low sun does to it: red
// and gold over where it is, through rose to violet higher up; and away
// from it the rose band over the earth's own blue shadow.
fn dusky(base: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if g.sunset.w <= 0.0 {
        return base;
    }
    let up = clamp(dir.y, 0.0, 1.0);
    // Which way round from the sun, 1 to 0: neither, looking straight up.
    let level = max(length(dir.xz), 1e-4);
    let round = dot(dir.xz / level, normalize(g.sun_dir.xz)) * 0.5 * smoothstep(0.0, 0.5, level) + 0.5;
    let near = round * round * round;
    // All of it dimmer the further down the sun is.
    let bright = 0.16 + 0.84 * smoothstep(-0.24, 0.06, g.sun_dir.y);
    var warm = mix(vec3(1.25, 0.42, 0.05), vec3(1.02, 0.22, 0.10), smoothstep(0.0, 0.14, up));
    warm = mix(warm, vec3(0.50, 0.15, 0.32), smoothstep(0.10, 0.38, up));
    let cool = mix(vec3(0.20, 0.21, 0.36), vec3(0.52, 0.29, 0.38), smoothstep(0.02, 0.13, up));
    let off = (up - 0.1) / 0.16;
    let band = exp(-off * off) * (1.0 - near);
    var col = mix(base, cool * bright, 0.75 * band * g.sunset.w);
    col = mix(col, warm * bright, exp(-up * 2.8) * (0.10 + 0.90 * near) * g.sunset.w);
    return col;
}

// What far off things fade into, looking along `rel`.
fn haze_colour(rel: vec3<f32>) -> vec3<f32> {
    // (Under water it's the water, whatever the sky's like.)
    if g.sunset.w <= 0.0 || g.water.w > 0.5 {
        return g.sky.rgb;
    }
    return dusky(g.sky.rgb, vec3(rel.x, 0.0, rel.z) / max(length(rel.xz), 1e-4));
}

// The slope raindrops landing give water at `xz` (wrapped world units):
// rings running out from where each hit. `footprint`: units a pixel
// covers.
fn drop_rings(xz: vec2<f32>, footprint: f32) -> vec2<f32> {
    let seen = 1.0 - smoothstep(0.7, 3.5, footprint);
    if seen <= 0.0 {
        return vec2(0.0);
    }
    var slope = vec2(0.0);
    // Squares with a drop in each, over and over; three lots of them. (Whole
    // numbers of squares in WAVE_PERIOD and of drops in CLOCK.)
    var many = array<vec2<f32>, 3>(vec2(256.0, 1700.0), vec2(200.0, 1300.0), vec2(320.0, 2100.0));
    for (var i = 0; i < 3; i++) {
        let n = many[i].x;
        let side = WAVE_PERIOD / n;
        let p = xz / side + f32(i) * 0.37;
        let cell = floor(p);
        let id = cell - n * floor(cell / n) + f32(i) * 331.0;
        let beat = g.water.x * many[i].y / CLOCK + cell_hash(id);
        let turn = floor(beat);
        let age = beat - turn;
        let at = vec2(cell_hash(id + vec2(turn, 17.0)), cell_hash(id + vec2(29.0, turn)));
        let off = (p - cell - (0.36 + 0.28 * at)) * side;
        let d = max(length(off), 1e-3);
        let front = age * 0.36 * side;
        let ring = (d - front) / 1.5;
        slope += off / d * sin(ring * 2.2) * exp(-ring * ring) * (1.0 - age) * (1.0 - age);
    }
    return slope * seen;
}

// How much `flat_n` at `rel` in light `sky` (0 to 1) is wet by rain (x),
// and stands under a puddle (y).
fn wetness(rel: vec3<f32>, flat_n: vec3<f32>, sky: f32) -> vec2<f32> {
    // Only out in the open, and little under overhangs.
    // Walls get some of what runs down and blows against them, also where
    // they see only part of the sky.
    let up = smoothstep(0.1, 0.7, flat_n.y);
    let open = mix(smoothstep(0.3, 0.75, sky), smoothstep(0.8, 0.98, sky), up);
    let out = g.wet.x * open * mix(0.14 * smoothstep(-0.5, -0.1, flat_n.y), 1.0, up);
    if out <= 0.0 {
        return vec2(0.0);
    }
    var pool = 0.0;
    if flat_n.y > 0.95 {
        let xz = rel.xz + g.water.yz;
        let low = 0.62 * tiled_noise(xz, 71.0) + 0.38 * tiled_noise(xz, 233.0);
        pool = smoothstep(0.0, 0.07, low - mix(0.8, 0.6, out)) * out;
    }
    return vec2(out, pool);
}

// At the least, how high (units) the sea surges up a beach at its
// highest, however calm. (As `SURGE` in swell.rs.)
const SURGE = 7.0;
// (As in swell.rs.)
const DEEP_HIGH = 350.0;
const BREAKS = vec2(110.0, 260.0);

// How much the swell is made more of: at least a `SURGE` at its highest.
fn surge_scale() -> f32 {
    let most = swell_most();
    return max(1.0, SURGE / max(most, 0.1));
}

// How much of the swell the sea has where its share of it is `share` (0 at
// a beach, 1 out in deep water or under a high cliff): no higher than it's
// deep, nor (but for a `SURGE`) than the land beside it, so a storm doesn't
// lift it off the beach. (As `Sea::part` in swell.rs.)
fn surge_part(share: f32) -> f32 {
    let scale = surge_scale();
    let most = max(swell_most() * scale, 0.1);
    return scale * min(max(SURGE, DEEP_HIGH * share * share) / most, 1.0);
}

// How far above (or below) its level the sea stands at camera-relative
// `xz`, where it has `share` of the swell: at the shore (0) running up the
// beach and back.
fn surge(xz: vec2<f32>, share: f32) -> f32 {
    // Not by ice: open water there lies level with it.
    return swell_height(xz) * surge_part(share) * (1.0 - ice_at(xz));
}

// How far the surface of water at camera-relative `rel` rides the sea's
// surge (0 to 1): all of it at the sea's level; by the sea (`shore_at`),
// water standing within the surge's reach of that level too (a spill
// over the beach), so it moves with the sea beside it as one; nothing
// elsewhere (a pond up a hill). A function of where it is alone, so tops
// and the walls beside them agree.
fn rides_surge(rel: vec3<f32>) -> f32 {
    let above = abs(rel.y - g.shore.x);
    if above < 0.5 {
        return 1.0;
    }
    let reach = SURGE;
    return shore_at(rel.xz) * (1.0 - smoothstep(reach, reach + 4.0, above));
}

// Land by the sea, lit colour `lit` (before fog) at camera-relative
// `rel` facing `n`, as the sea washes over it: up to where it reaches now
// under a film of water drawn as the water itself is (the same waves,
// sky and sun reflected, absorbed over its depth), foam along its edge,
// and wet (darker) up to where it reaches at most. Streamed terrain only
// (`side` 1), not what floats or moves. `footprint`: units a pixel covers.
fn swash(lit: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, side: f32, footprint: f32) -> vec3<f32> {
    if side < 0.5 {
        return lit;
    }
    let m = shore_at(rel.xz);
    if m <= 0.0 {
        return lit;
    }
    let reach = SURGE;
    let above = rel.y - g.shore.x;
    // Only round the sea's level: deeper down the sea itself covers it.
    if above > reach + 2.0 || above < -reach - 6.0 {
        return lit;
    }
    let depth = surge(rel.xz, 0.0) - above;
    let xz = rel.xz + g.water.yz;
    var c = lit * (1.0 - 0.3 * m * (1.0 - smoothstep(reach - 1.0, reach + 2.0, above)));
    let film = smoothstep(-0.3, 0.3, depth) * m * (1.0 - smoothstep(reach, reach + 6.0, -above));
    if film > 0.0 {
        let to_eye = normalize(-rel);
        let s = ripple_slope(rel.xz) + wave_slope(xz, g.water.x, footprint);
        let wn = normalize(vec3(-s.x, 1.0, -s.y));
        let cos_v = clamp(dot(wn, to_eye), 0.0, 1.0);
        let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
        let refl = reflect(-to_eye, wn);
        let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
        let towards = max(dot(refl, sun_dir), 0.0);
        let glint = (pow(towards, 900.0) * 10.0 + pow(towards, 60.0) * 0.2) * length(g.sun.xyz)
            * sunlight(rel, vec3(0.0, 1.0, 0.0));
        // Through the film to the land, along the view.
        let thick = max(depth, 0.0) / max(abs(to_eye.y), 0.15);
        let through = min(exp(-thick / WATER_CLEAR), SHALLOW);
        let body = c * through + water_deep() * (g.sun.w * 1.5) * (1.0 - through);
        c = mix(c, body * (1.0 - fresnel) + sky_along(refl) * fresnel + glint * g.sunset.rgb, film);
    }
    // Foam along its edge, on what faces up.
    let froth = (1.0 - smoothstep(0.0, 1.2, abs(depth - 0.5))) * m * smoothstep(0.5, 0.9, n.y)
        * smoothstep(0.4, 0.75, foam_noise(xz * 0.15 + vec2(0.0, 0.4 * g.water.x)) * 0.6 + foam_noise(xz * 0.6) * 0.4);
    return mix(c, vec3(0.9) * (g.sun.w + 0.3), froth * 0.6);
}

// Smooth value noise, 0 to 1, about one feature a unit of `p`.
fn foam_noise(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let t = p - c;
    let u = t * t * (3.0 - 2.0 * t);
    return mix(
        mix(cell_hash(c), cell_hash(c + vec2(1.0, 0.0)), u.x),
        mix(cell_hash(c + vec2(0.0, 1.0)), cell_hash(c + vec2(1.0, 1.0)), u.x),
        u.y,
    );
}

fn cell_hash(c: vec2<f32>) -> f32 {
    let k = vec2<u32>(vec2<i32>(c));
    var h = (k.x * 0x8da6b343u) ^ (k.y * 0xd8163841u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = h ^ (h >> 12u);
    return f32(h & 0xffffu) / 65535.0;
}

// ---------------------------------------------------------------------------
// Lava, shared by the lava itself, far terrain's seas of it, and the film
// it laps over the rocks with (`lapped`).

// Noise like `foam_noise`, `n` features across every WAVE_PERIOD units of
// `xz` and the same in each, so it doesn't jump as the camera wraps.
fn tiled_noise(xz: vec2<f32>, n: f32) -> f32 {
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    let t = p - c;
    let u = t * t * (3.0 - 2.0 * t);
    let a = c - n * floor(c / n);
    let b = (c + 1.0) - n * floor((c + 1.0) / n);
    return mix(
        mix(cell_hash(a), cell_hash(vec2(b.x, a.y)), u.x),
        mix(cell_hash(vec2(a.x, b.y)), cell_hash(b), u.x),
        u.y,
    );
}

// How far (units) lava is taken to be from the rock at most.
const LAVA_OPEN = 400.0;
// The most `lava_rise` can be.
const LAVA_REACH = 7.8;
// `g.water.x` wraps after this many seconds: what moves does so a whole
// number of times in it.
const CLOCK = 1000.0;

// At camera-relative `xz`: how much of the lava sea is near (0 to 1), and
// how far (units) the nearest rock standing in it is.
fn lava_shore(xz: vec2<f32>) -> vec2<f32> {
    if g.currents.w == 0.0 || g.realm.y == 0.0 {
        return vec2(0.0, LAVA_OPEN);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(lava_shore_point(i), lava_shore_point(i + vec2(1, 0)), t.x);
    let b = mix(lava_shore_point(i + vec2(0, 1)), lava_shore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn lava_shore_point(i: vec2<i32>) -> vec2<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec2(0.0, LAVA_OPEN);
    }
    return wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].zw;
}

// The lava's slow swell at `xz` (wrapped world units), `off` units from the
// rock: slope (xy) and height (z). Long and heavy out at sea; by the rock,
// laps of it run in and pile up.
fn lava_swell(xz: vec2<f32>, off: f32) -> vec3<f32> {
    // (Waves in WAVE_PERIOD, times in CLOCK), and heights.
    var waves = array<vec4<f32>, 4>(
        vec4(6.0, -4.0, 62.0, 2.2),
        vec4(-5.0, 10.0, 83.0, 1.5),
        vec4(14.0, 7.0, 101.0, 1.0),
        vec4(-19.0, -16.0, 131.0, 0.6),
    );
    var out = vec3(0.0);
    for (var i = 0; i < 4; i++) {
        let w = waves[i];
        let k = w.xy * (TAU / WAVE_PERIOD);
        let a = dot(k, xz) - w.z * TAU / CLOCK * g.water.x;
        out += w.w * vec3(k * cos(a), sin(a));
    }
    return out + vec3(0.0, 0.0, 2.5 * lava_lap(xz, off));
}

// The laps running in to the rock, -1 to 1: gone further out.
fn lava_lap(xz: vec2<f32>, off: f32) -> f32 {
    // Not all along the shore at once.
    let late = 5.0 * tiled_noise(xz, 24.0);
    return sin(off * TAU / 190.0 + 115.0 * TAU / CLOCK * g.water.x + late) * exp(-off / 150.0);
}

// How far the lava sea stands over its level at camera-relative `xz`.
fn lava_rise(xz: vec2<f32>) -> f32 {
    return lava_swell(xz + g.water.yz, lava_shore(xz).y).z;
}

// The waves of aether's surface at `xz` (wrapped world units), which hangs
// under it: slope (xy) and height (z), about -26 to 14. Livelier than water:
// swells cross each other, their crests drawn out to points hanging down,
// and rings bloom here and there and run out.
fn aether_swell(xz: vec2<f32>) -> vec3<f32> {
    // (Waves in WAVE_PERIOD, times in CLOCK), and heights.
    var waves = array<vec4<f32>, 5>(
        vec4(14.0, 8.0, 210.0, 8.5),
        vec4(-18.0, 13.0, 290.0, 7.0),
        vec4(9.0, -29.0, 390.0, 4.5),
        vec4(-35.0, -21.0, 520.0, 2.4),
        vec4(46.0, -18.0, 670.0, 1.3),
    );
    let turn = TAU / CLOCK * g.water.x;
    // Pushed about, so the crests curl rather than run straight.
    let bend = vec2(sin(xz.y * TAU * 7.0 / WAVE_PERIOD + 90.0 * turn), sin(xz.x * TAU * 8.0 / WAVE_PERIOD - 110.0 * turn)) * 34.0;
    var out = vec3(0.0);
    for (var i = 0; i < 5; i++) {
        let w = waves[i];
        let k = w.xy * (TAU / WAVE_PERIOD);
        let a = dot(k, xz + bend) - w.z * turn;
        let crest = exp(1.4 * (sin(a) - 1.0));
        out -= w.w * vec3(k * 1.4 * cos(a) * crest, crest - 0.38);
    }
    // A ring in each square of the plane, over and over, somewhere else in
    // time than its neighbours'.
    let side = WAVE_PERIOD / 10.0;
    let cell = floor(xz / side);
    let own = cell - 10.0 * floor(cell / 10.0);
    let late = cell_hash(own + 3.0);
    let age = fract(g.water.x * (120.0 + floor(late * 5.0) * 20.0) / CLOCK + late);
    let off = xz - (cell + 0.5) * side;
    let far = max(length(off), 1.0);
    let front = far - age * 0.5 * side;
    let tall = 11.0 * exp(-front * front / 3000.0) * sin(age * TAU * 0.5) * (1.0 - smoothstep(0.35 * side, 0.5 * side, far));
    let wave = front * TAU / 130.0;
    out -= tall * vec3(off / far * (-sin(wave) * TAU / 130.0 - cos(wave) * front / 1500.0), cos(wave));
    return out;
}

// How high that is as it's drawn: straight between the points of the grid its
// quads are cut along, so small ones meet big ones without a crack.
fn aether_rise(xz: vec2<f32>) -> f32 {
    let p = xz / 40.0;
    let c = floor(p);
    let t = p - c;
    let at = array<f32, 4>(
        aether_swell(c * 40.0).z,
        aether_swell((c + vec2(1.0, 0.0)) * 40.0).z,
        aether_swell((c + vec2(0.0, 1.0)) * 40.0).z,
        aether_swell((c + vec2(1.0, 1.0)) * 40.0).z,
    );
    return mix(mix(at[0], at[1], t.x), mix(at[2], at[3], t.x), t.y);
}

// What lava glows at heat `h`: nearly black, deep red, orange, and yellow
// going white.
fn lava_glow(h: f32) -> vec3<f32> {
    var c = mix(vec3(0.012, 0.004, 0.003), vec3(0.30, 0.012, 0.002), smoothstep(0.05, 0.38, h));
    c = mix(c, vec3(1.0, 0.13, 0.006), smoothstep(0.3, 0.62, h));
    c = mix(c, vec3(1.25, 0.47, 0.03), smoothstep(0.58, 0.82, h));
    c = mix(c, vec3(1.45, 0.9, 0.16), smoothstep(0.8, 1.05, h));
    // Far brighter than what's lit, the hotter it is (post.wgsl).
    return c * mix(1.0, 1.6 * g.refract.z, smoothstep(0.45, 0.95, h));
}

// The crust's plates at `xz`, `n` of them across a WAVE_PERIOD: how far
// (in plates) from the seam with the next (x), and the plate's own number
// (y, 0 to 1). They jostle slowly.
fn plates(xz: vec2<f32>, n: f32) -> vec2<f32> {
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    let f = p - c;
    var near = 9.0;
    var next = 9.0;
    var id = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = vec2(f32(i), f32(j));
            let cell = c + o - n * floor((c + o) / n);
            let h = vec2(cell_hash(cell), cell_hash(cell + 811.0));
            let sway = 0.32 * sin(TAU * h.yx + (40.0 + floor(h * 30.0)) * TAU / CLOCK * g.water.x);
            let d = length(o + 0.5 + (h - 0.5) * 0.35 + sway - f);
            if d < near {
                next = near;
                near = d;
                id = h.x;
            } else if d < next {
                next = d;
            }
        }
    }
    return vec2(next - near, id);
}

// The bubble in cell `c` of the lava (one in each, `LAVA_CELLS` a side): its
// middle, how big it gets (0 for none), and its age, 0 to 1.
const LAVA_CELLS = 80.0;
fn lava_bubble(c: vec2<f32>) -> vec4<f32> {
    let n = LAVA_CELLS;
    let side = WAVE_PERIOD / n;
    let own = c - n * floor(c / n);
    // (A whole number of them in CLOCK.)
    let late = cell_hash(own + 401.0);
    let turns = g.water.x * (170.0 + floor(late * 160.0)) / CLOCK + late;
    // Somewhere else each time, and not every time.
    let which = own + 37.0 * vec2(floor(turns), floor(turns) + 5.0);
    if cell_hash(which + 77.0) > 0.6 {
        return vec4(0.0);
    }
    let big = mix(4.0, 23.0, pow(cell_hash(which + 19.0), 1.3));
    let room = side - 3.4 * big;
    let mid = 1.7 * big + room * vec2(cell_hash(which), cell_hash(which + 211.0));
    return vec4(c * side + mid, big, fract(turns));
}

// The biggest of its bubbles stand up out of it as domes before they burst.
// Which of them the view meets on its way down to the surface at `xz`
// (carried with it): the way it faces there, and how hot it is; or 0 for
// none. `to_eye`: the way back up.
const DOME = 11.0;
fn lava_dome(xz: vec2<f32>, to_eye: vec3<f32>) -> vec4<f32> {
    let side = WAVE_PERIOD / LAVA_CELLS;
    // Along the view, by how high it is over the surface.
    let k = to_eye.xz / max(to_eye.y, 0.02);
    let way = select(vec2(-1.0), vec2(1.0), k >= vec2(0.0));
    let each = side / max(abs(k), vec2(1e-4));
    var c = floor(xz / side);
    var next = ((c + max(way, vec2(0.0))) * side - xz) * way / max(abs(k), vec2(1e-4));
    var best = vec4(0.0);
    var most = 0.0;
    for (var i = 0; i < 9; i++) {
        let b = lava_bubble(c);
        let bursts = 0.6;
        // (Torn open from the top once it bursts, and sinking back.)
        let torn = clamp((b.w - bursts) / 0.07, 0.0, 1.0);
        if b.z > DOME && torn < 1.0 {
            let grown = min(b.w / bursts, 1.0);
            let r = b.z * sqrt(grown);
            let tall = r * mix(0.25, 1.15, grown);
            let cut = select(tall, tall * 0.9 * (1.0 - torn), torn > 0.0);
            let p = xz - b.xy;
            let qa = dot(k, k) / (r * r) + 1.0 / (tall * tall);
            let qb = dot(p, k) / (r * r);
            let qc = dot(p, p) / (r * r) - 1.0;
            let root = qb * qb - qa * qc;
            if root > 0.0 {
                var y = (-qb + sqrt(root)) / qa;
                var inside = false;
                if y > cut {
                    // In through the hole, to the far wall.
                    y = (-qb - sqrt(root)) / qa;
                    inside = true;
                }
                if y > most && y <= cut {
                    most = y;
                    let q = p + k * y;
                    var n = normalize(vec3(q.x / (r * r), y / (tall * tall), q.y / (r * r)));
                    let high = y / tall;
                    // Skin drawn thin over the melt: dark in patches that
                    // slide off it, and brighter as it's about to go.
                    let round = vec2(q.x, q.y) * (1.0 + 0.6 * high) + b.xy;
                    let skin = tiled_noise(round, 700.0) * 0.6 + tiled_noise(round + 50.0, 1500.0) * 0.4;
                    var heat = 0.3 + 0.5 * exp(-5.0 * high) + 0.55 * (skin - 0.5) + 0.32 * smoothstep(0.7, 1.0, grown);
                    if inside {
                        n = -n;
                        heat = 0.95 - 0.2 * high;
                    } else if torn > 0.0 {
                        heat = max(heat, 0.95 - 0.5 * (cut - y) / tall);
                    }
                    best = vec4(n, clamp(heat, 0.12, 0.97));
                }
            }
        }
        // On to the next cell, unless the view's over all of them by there.
        let up = min(next.x, next.y);
        if up > 27.0 {
            break;
        }
        if next.x < next.y {
            c.x += way.x;
            next.x += each.x;
        } else {
            c.y += way.y;
            next.y += each.y;
        }
    }
    return best;
}

// Bubbles coming up through lava at `xz` (carried with it): each swells
// under the skin, bursts, and leaves a hole of bare melt that closes. How
// the surface slopes (xy), how much of it's a bubble's (z) and how hot that
// is (w).
fn lava_bubbles(xz: vec2<f32>) -> vec4<f32> {
    let b = lava_bubble(floor(xz * LAVA_CELLS / WAVE_PERIOD));
    let big = b.z;
    let age = b.w;
    if big <= 0.0 {
        return vec4(0.0);
    }
    let off = xz - b.xy;
    let d = length(off);
    let bursts = 0.6;
    if age < bursts {
        // Swelling, the skin stretched thin and glowing round its foot.
        let r = big * sqrt(age / bursts);
        if d > r * 1.3 {
            return vec4(0.0);
        }
        // (`lava_dome` draws a big one itself.)
        let in_it = select(1.0 - smoothstep(0.92 * r, r, d), 0.0, big > DOME);
        let slope = -off / max(r, 0.5) * 1.5 * in_it;
        let foot = exp(-pow((d - r) / max(0.16 * r, 0.6), 2.0));
        let thin = smoothstep(0.75, 1.0, age / bursts) * in_it * 0.3;
        return vec4(slope, max(in_it, foot), 0.34 + 0.5 * foot + thin);
    }
    // Burst: the hole runs out and skins over.
    let gone = (age - bursts) / (1.0 - bursts);
    let r = big * (1.0 + 0.7 * sqrt(gone));
    let hole = (1.0 - smoothstep(0.7 * r, r, d)) * (1.0 - smoothstep(0.15, 1.0, gone));
    let ring = exp(-pow((d - r) / 2.2, 2.0)) * (1.0 - gone);
    return vec4(off / max(d, 0.5) * ring * 0.9, max(hole, 0.7 * ring), 0.98 - 0.3 * gone);
}

// Lava's surface at camera-relative `rel`, before fog. `contact`: 1 right
// against rock, to 0. `footprint`: units a pixel covers.
fn lava_surface(rel: vec3<f32>, contact: f32, footprint: f32) -> vec3<f32> {
    let t = g.water.x;
    let at = rel.xz + g.water.yz;
    let off = lava_shore(rel.xz).y;
    let swell = lava_swell(at, off);
    let lap = lava_lap(at, off);

    // Carried along slowly, and drawn into swirls.
    let turn = vec2(tiled_noise(at + vec2(0.0, 6.4 * t), 40.0), tiled_noise(at - vec2(6.4 * t, 0.0), 43.0)) - 0.5;
    let curl = vec2(tiled_noise(at + vec2(6.4 * t, 0.0), 130.0), tiled_noise(at + vec2(0.0, 6.4 * t), 137.0)) - 0.5;
    let xz = at + vec2(6.4, -6.4) * t + turn * 130.0 + curl * 26.0;

    // Where it's hot enough to lie open: in broad patches, where the swell
    // lifts and stretches the crust, and where it breaks on the rock.
    let patches = 0.65 * tiled_noise(xz - turn * 60.0, 17.0) + 0.35 * tiled_noise(xz, 47.0);
    var hot = smoothstep(0.36, 0.68, patches + 0.022 * swell.z);
    let shore = min(1.6 * exp(-off / 75.0), 1.0);
    hot = clamp(hot + shore * (0.72 + 0.28 * lap), 0.0, 1.0);

    let big = plates(xz, 128.0);
    let small = plates(xz + 300.0, 260.0);
    // Units from the nearest seam: small plates only break up where it's
    // warm.
    let seam = min(big.x * 50.0, small.x * 25.0 + 9.0 * (1.0 - hot));
    let open = mix(1.2, 19.0, hot * hot);
    // Too fine to see from afar: evened out to what it comes to there.
    let fine = 1.0 - smoothstep(5.0, 26.0, footprint);
    let edge = max(1.5, footprint);
    let bare = mix(mix(0.12, 0.8, hot), 1.0 - smoothstep(open - edge, open + edge, seam), fine);

    // The melt: streaks of it brighter, brightest in the middle of a seam.
    let streak = tiled_noise(xz + curl * 40.0, 330.0) * 0.6 + tiled_noise(xz + turn * 90.0, 151.0) * 0.4;
    let deep = clamp(1.0 - seam / max(open, 1.0), 0.0, 1.0);
    let melt = min(0.55 + 0.12 * hot + 0.55 * (mix(0.5, streak, fine) - 0.5) + 0.12 * deep * fine + 0.012 * swell.z, 0.94);

    // The crust: it glows dully by its seams, and each plate lies its own
    // way, on the swell and wrinkled, catching the light.
    let halo = exp(-max(seam - open, 0.0) / mix(5.0, 11.0, hot)) * fine;
    let warm = 0.07 + 0.2 * hot + 0.34 * halo;
    let wrinkle = vec2(
        tiled_noise(xz + vec2(2.0, 0.0), 520.0) - tiled_noise(xz - vec2(2.0, 0.0), 520.0),
        tiled_noise(xz + vec2(0.0, 2.0), 520.0) - tiled_noise(xz - vec2(0.0, 2.0), 520.0),
    ) * (1.0 - smoothstep(1.5, 6.0, footprint));
    let tilt = vec2(cos(big.y * 40.0), sin(big.y * 40.0)) * 0.16 * fine;
    var bubble = vec4(0.0);
    let clear = (1.0 - smoothstep(2.0, 7.0, footprint)) * smoothstep(0.1, 0.4, hot);
    if clear > 0.0 {
        bubble = lava_bubbles(at + vec2(6.4, -6.4) * t) * vec4(1.0, 1.0, clear, 1.0);
    }
    let n = normalize(vec3(-swell.xy * 7.0 - (wrinkle * 0.55 - tilt) * (1.0 - bubble.z) - bubble.xy * clear, 1.0).xzy);
    let to_eye = normalize(-rel);
    let sheen = pow(1.0 - clamp(dot(n, to_eye), 0.0, 1.0), 4.0);
    let key = max(dot(n, normalize(vec3(0.55, 0.6, 0.35))), 0.0);
    let crust = vec3(0.05, 0.03, 0.026) * (0.2 + 1.2 * key * key)
        + mix(vec3(0.5, 0.2, 0.1), g.sky.rgb, 0.5) * sheen * 0.22
        + lava_glow(warm);

    var col = mix(crust, lava_glow(melt), bare);
    // (A bubble's skin catches the light too.)
    col = mix(col, lava_glow(bubble.w) + vec3(0.5, 0.25, 0.12) * (sheen + 0.5 * key * key) * 0.35, bubble.z);
    // The big ones, standing over it.
    let dist = length(rel);
    if rel.y < 0.0 && dist < 2600.0 {
        let dome = lava_dome(at + vec2(6.4, -6.4) * t, to_eye);
        if dome.w > 0.0 {
            let shine = pow(1.0 - clamp(dot(dome.xyz, to_eye), 0.0, 1.0), 3.0);
            let side = max(dot(dome.xyz, normalize(vec3(0.55, 0.6, 0.35))), 0.0);
            let skin = lava_glow(dome.w) * (0.75 + 0.35 * side)
                + vec3(0.5, 0.25, 0.12) * (0.5 * shine + 0.35 * pow(side, 6.0));
            col = mix(col, skin, 1.0 - smoothstep(1700.0, 2600.0, dist));
        }
    }
    // Hot where it touches rock (hotter, not lighter: a blend with the crust
    // would come out pale).
    return max(col, lava_glow(contact * (0.78 + 0.1 * lap + 0.14 * streak)));
}

// Rock by the lava sea, `lit` (before fog) at camera-relative `rel`, as
// the lava laps over it: under it up to where it reaches now, and still
// glowing from it for a little above. Streamed terrain only (`side` 1).
fn lapped(lit: vec3<f32>, rel: vec3<f32>, side: f32, footprint: f32) -> vec3<f32> {
    let above = rel.y - g.shore.z;
    if side < 0.5 || g.realm.y == 0.0 || above > LAVA_REACH + 8.0 || above < -LAVA_REACH - 6.0 {
        return lit;
    }
    let near = lava_shore(rel.xz).x * (1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel)));
    if near <= 0.0 {
        return lit;
    }
    let depth = lava_rise(rel.xz) - above;
    let film = smoothstep(-0.25, 0.25, depth) * near;
    // Lit by it from below, and hot where it's just been.
    let lick = exp(min(depth, 0.0) / 3.0) * near;
    var c = lit + vec3(0.55, 0.09, 0.008) * lick;
    if film > 0.0 {
        c = mix(c, lava_surface(rel, 0.0, footprint), film);
        shaded *= 1.0 - film;
    }
    return c;
}

// Which side of the blend into far terrain a draw is on, from the mark in
// its rotation's w (renderer.rs): 1 a streamed section, -1 far terrain,
// -2 far terrain standing in for sections not here yet, 0 neither (always
// drawn).
fn blend_side(d: Draw) -> f32 {
    if d.rot.w > 1.5 {
        return 1.0;
    }
    if d.rot.w < -3.0 {
        return -2.0;
    }
    if d.rot.w < -1.5 {
        return -1.0;
    }
    return 0.0;
}

// Whether a fragment of a draw on blend side `side` at camera-relative `rel`
// and pixel `pix` gives way to the other side. Each side's fragments are at
// their own distance, so with one threshold for both, a pixel could be
// given away by both (the sky showing through). Far terrain fades in a
// quarter of the band early instead, so the two overlap; there it's drawn
// a little further back (`lod_depth`), so sections win without z-fighting.
fn blended_out(side: f32, rel: vec3<f32>, pix: vec2<f32>) -> bool {
    if side == 0.0 || side < -1.5 || g.lod_fade.z == 0.0 {
        return false;
    }
    // (Under 0 before the band: far terrain, coarser than what it stands in
    // for, would show round it there.)
    let t = (length(rel.xz) - g.lod_fade.x) / (g.lod_fade.y - g.lod_fade.x);
    // Interleaved gradient noise: a fine, even dither.
    let n = fract(52.9829189 * fract(dot(pix, vec2(0.06711056, 0.00583715))));
    if side > 0.0 {
        return t > n;
    }
    return t + 0.25 <= n;
}

// A clip position pushed back half a percent of its distance if it's far
// terrain (reverse depth: smaller is further), so sections it overlaps in
// the blend win without z-fighting.
fn lod_depth(clip: vec4<f32>, side: f32) -> vec4<f32> {
    if side < 0.0 {
        return vec4(clip.x, clip.y, clip.z * 0.995, clip.w);
    }
    return clip;
}

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// How much of a glass face's own colour shows over what's behind it.
const GLASS_ALPHA = 0.22;

const AXES = array<vec3<f32>, 3>(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));

fn unpack_pos(p: u32) -> vec3<f32> {
    return vec3(f32(p & 1023u), f32((p >> 10u) & 1023u), f32((p >> 20u) & 1023u));
}

// Unit normal of a face index (+X, -X, +Y, -Y, +Z, -Z).
fn face_normal(face: u32) -> vec3<f32> {
    let n = AXES[face / 2u];
    return select(n, -n, (face & 1u) == 1u);
}

// The sun's shadow map (see `renderer.rs`), for the passes that light
// things; the shadow pass itself doesn't bind it.
@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;

// How far along its normal a point is pushed before looking it up in the
// shadow map (units), so surfaces don't shadow themselves: about a texel
// facing the sun, and three where the sun only skims it (the lookups
// spread two texels about the point, and a surface the light grazes
// climbs a long way in depth over that: unpushed it shades itself in
// bands, as along a tube).
const SHADOW_NORMAL_OFFSET = 1.5;
const SHADOW_GRAZING_OFFSET = 3.0;

// How much sunlight reaches camera-relative `rel` (normal `n`): 0 in
// shadow, 1 in the open or outside the map, faded towards its edges.
fn sunlight(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let facing = clamp(dot(n, g.sun.xyz), 0.0, 1.0);
    let push = SHADOW_NORMAL_OFFSET + SHADOW_GRAZING_OFFSET * (1.0 - facing);
    let p = g.shadow_proj * vec4(rel + n * push, 1.0);
    let uv = p.xy * vec2(0.5, -0.5) + 0.5;
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    // Nine bilinear comparisons a texel apart: a soft 4×4-texel
    // footprint, so a shadow edge fades over a few texels.
    var lit = 0.0;
    for (var i = 0; i < 9; i++) {
        let o = vec2(f32(i % 3) - 1.0, f32(i / 3) - 1.0) * texel;
        lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + o, p.z);
    }
    lit *= 1.0 / 9.0;
    // Fade out over the outer tenth of the map, and past its depth.
    let edge = max(abs(p.x), abs(p.y));
    let fade = smoothstep(0.9, 1.0, edge) + select(0.0, 1.0, p.z > 1.0);
    return mix(lit, 1.0, clamp(fade, 0.0, 1.0));
}

// Simple sun + sky lighting with distance fog. `rel` is camera-relative.
// `light`: sky, lamp and crystal light there (see `light_at`). Sunlight
// needs an open sky as well as the shadow map's say-so, which doesn't reach
// far, so caves stay dark at any distance.
fn shade(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>) -> vec3<f32> {
    return fogged(lit_colour(base, n, rel, light), rel);
}

// How high (units) over the sea the mist lies: it thins by e every so far.
const MIST_HEIGHT = 170.0;

// How much mist there is between the eye and camera-relative `rel`: it
// lies in valleys and over water, thinning with height, in drifting banks.
fn mist(rel: vec3<f32>) -> f32 {
    if g.shore.y <= 0.0 {
        return 0.0;
    }
    // Its density integrated along the way there.
    let eye = max(-g.shore.x, 0.0) / MIST_HEIGHT;
    let there = max(rel.y - g.shore.x, 0.0) / MIST_HEIGHT;
    let rise = there - eye;
    var mean = exp(-0.5 * (eye + there));
    if abs(rise) > 0.02 {
        mean = (exp(-eye) - exp(-there)) / rise;
    }
    let p = (rel.xz + g.water.yz) * (TAU / WAVE_PERIOD);
    let t = 0.02 * g.water.x;
    // (Bent about, or from above their crests would cross in a grid. Whole
    // turns in WAVE_PERIOD.)
    let q = p + 0.13 * vec2(
        sin(dot(p, vec2(2.0, 5.0)) + 0.6 * t + 1.6 * sin(dot(p, vec2(-4.0, 1.0)))),
        sin(dot(p, vec2(-5.0, 3.0)) - 0.5 * t + 1.8 * sin(dot(p, vec2(1.0, 4.0)) + 2.0)),
    );
    let banks = 1.0 + 0.3 * sin(dot(q, vec2(3.0, 5.0)) + t)
        + 0.24 * sin(dot(q, vec2(-7.0, 4.0)) - 1.4 * t)
        + 0.16 * sin(dot(q, vec2(9.0, 13.0)) + 1.7 * t + 2.0 * sin(dot(q, vec2(-6.0, 5.0))));
    return g.shore.y * length(rel) * mean * banks;
}

// What share of what's at camera-relative `rel` is lost in fog and mist.
fn haze(rel: vec3<f32>) -> f32 {
    return 1.0 - exp(-length(rel) * g.sky.w - mist(rel) - snowed_under(length(rel)));
}

// How much blowing snow there is over the first `far` units. (Not in one's
// face, or rooms would be full of it.)
fn snowed_under(far: f32) -> f32 {
    return max(far - 120.0, 0.0) * g.wet.y;
}

// The distance fog over colour `col` at camera-relative `rel`.
fn fogged(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, haze_colour(rel), fog);
}

// The same over something that glows: it shows through fog further than
// what's lit does, but far off it's lost in it too.
fn fogged_glow(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, haze_colour(rel), fog * fog);
}

// The glow of a half-molten rock, from its flat colour `base`: heat moves
// slowly about in it.
fn smoulder(base: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let t = 6.4 * g.water.x;
    let xz = rel.xz + g.water.yz + rel.y + g.refract.y;
    let heat = 0.6 * tiled_noise(xz + vec2(t, 0.0), 71.0) + 0.4 * tiled_noise(xz - vec2(0.0, 2.0 * t), 190.0);
    return mix(base, lava_glow(mix(0.4, 0.74, smoothstep(0.2, 0.85, heat))), 0.8);
}

// Whether the palette entry `c` is crystal's (renderer.rs marks them so).
fn is_crystal(c: vec4<f32>) -> bool {
    return c.a > 2.5;
}

// How bright the shard of a crystal round `q` is (0..1), and what sets it
// apart from others (0..1): it's cut up by three sets of slanting planes.
// (Whole numbers of them in WAVE_PERIOD, so they don't jump.)
fn shard(q: vec3<f32>) -> vec2<f32> {
    let cut = floor(vec3(
        dot(q, vec3(1.0, 1.0, 2.0)) / 64.0,
        dot(q, vec3(2.0, -1.0, 1.0)) / 64.0,
        dot(q, vec3(1.0, 1.0, -2.0)) / 80.0,
    ));
    let k = cut - vec3(100.0, 100.0, 80.0) * floor(cut / vec3(100.0, 100.0, 80.0));
    let a = fract(k.x * 0.618 + k.y * 0.381 + k.z * 0.727);
    return vec2(a, fract(a * 7.13 + k.x * 0.29));
}

// A crystal brick's own light, from its flat colour `base`: the planes
// within it, near its face and deep down, some catching the light and
// twinkling, and the sky on its face. `footprint`: a pixel's size there.
fn gem(base: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, footprint: f32) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let view = normalize(rel);
    let bent = refract(view, n, 0.62);
    let seen = 1.0 - smoothstep(4.0, 14.0, footprint);
    let front = shard(at + bent * 7.0);
    let back = shard(at + bent * 36.0);
    let near = mix(0.5, front.x, seen);
    let deep = mix(0.5, back.x, seen);
    // Deep down only its own colour's left.
    var c = base * base * (0.3 + 1.0 * deep * deep) + base * 0.75 * near * near;
    let phase = TAU * (front.y + g.water.x * (40.0 + floor(front.y * 5.0) * 8.0) / CLOCK);
    let glint = smoothstep(0.86, 0.9, front.x) * seen * (0.55 + 0.45 * sin(phase));
    c += (base + 0.35) * glint;
    let slant = pow(1.0 - abs(dot(view, n)), 4.0);
    c += (sky_along(reflect(view, n)) * 0.6 + 0.1) * slant;
    return c * (0.35 + 0.5 * g.refract.z);
}

// Where on the screen (pixels) camera-relative `rel` is, kept on it.
fn pixel_of(rel: vec3<f32>) -> vec2<i32> {
    let c = g.view_proj * vec4(rel, 1.0);
    let uv = clamp(vec2(c.x, -c.y) / max(c.w, 1.0) * 0.5 + 0.5, vec2(0.0), vec2(0.9999));
    return vec2<i32>(uv * g.screen.xy);
}

// View depth (units) of a reversed infinite depth value (NEAR is 1).
fn view_depth(z: f32) -> f32 {
    return 1.0 / max(z, 1e-7);
}

// The way to look for what's reflected towards `to_eye` by water facing
// `n`: as if its waves were lower than they are, so the shore's reflection
// wavers but holds together, rather than breaking into specks.
fn mirrored(to_eye: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let d = reflect(-to_eye, normalize(vec3(n.x * 0.22, n.y, n.z * 0.22)));
    // Never into the water itself.
    return normalize(vec3(d.x, max(d.y, 0.004), d.z));
}

// What the reflected ray `dir` from camera-relative `rel` meets of the
// scene drawn so far: its colour, and how much to believe it (0 where it
// leaves the screen, meets only sky, or goes behind something). Marched in
// longer and longer steps, then narrowed down. (All pixels step alike:
// starting each somewhere else speckles the edges of what's reflected.)
const SSR_STEPS = 28;
fn reflected_scene(rel: vec3<f32>, d: vec3<f32>) -> vec4<f32> {
    let dist = length(rel);
    let start = 3.0 + dist * 0.004;
    // Out to well past what's in view from here.
    let grow = pow((4000.0 + dist * 6.0) / start, 1.0 / f32(SSR_STEPS));
    var t = start;
    var before = 0.0;
    // How far off what's drawn at the last step is.
    var drawn = SSR_SKY;
    for (var i = 0; i < SSR_STEPS; i++) {
        let at = ssr_look(rel + d * t);
        if at.x < 0.0 {
            return vec4(0.0);
        }
        // How far behind what's drawn there the ray has got.
        var met = at.z > 0.0;
        // Further off now than what it was in front of: it may have gone
        // in behind that and be past its edge already, so look between.
        let depth = at.z + at.w;
        if met || (at.w > depth && depth > drawn) {
            var lo = before;
            var hi = t;
            var uv = at.xy;
            var behind = at.z;
            for (var k = 0; k < 6; k++) {
                let mid = (lo + hi) * 0.5;
                let m = ssr_look(rel + d * mid);
                if m.z > 0.0 {
                    met = true;
                    hi = mid;
                    uv = m.xy;
                    behind = m.z;
                } else if !met && m.w > depth {
                    // Past the edge.
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            // Passing far behind something near isn't meeting it.
            if met && behind < 12.0 + (hi - lo) * 2.0 + hi * 0.04 {
                let edge = min(min(uv.x, 1.0 - uv.x) * 8.0, min(uv.y, 1.0 - uv.y) * 12.0);
                let c = textureLoad(scene_colour, vec2<i32>(uv * g.screen.xy), 0).rgb;
                return vec4(c, clamp(edge, 0.0, 1.0));
            }
        }
        before = t;
        drawn = at.w;
        t *= grow;
    }
    return vec4(0.0);
}

// As far off as sky counts.
const SSR_SKY = 1e7;

// Where on screen (0 to 1) camera-relative `p` is, and how far (units of
// view depth) it's behind what's drawn there, and how far off that is; x
// under 0 off the screen.
fn ssr_look(p: vec3<f32>) -> vec4<f32> {
    let c = g.view_proj * vec4(p, 1.0);
    if c.w <= 1.0 {
        return vec4(-1.0);
    }
    let uv = vec2(c.x, -c.y) / c.w * 0.5 + 0.5;
    if any(uv <= vec2(0.0)) || any(uv >= vec2(1.0)) {
        return vec4(-1.0);
    }
    let z = textureLoad(scene_depth, vec2<i32>(uv * g.screen.xy), 0);
    if z <= 0.0 {
        return vec4(uv, c.w - SSR_SKY, SSR_SKY);
    }
    let far = view_depth(z);
    return vec4(uv, c.w - far, far);
}

// Whether what's drawn at `clip` is the nearest glass there. Glass behind
// other glass is drawn first, not bending anything; the nearest then bends
// all there is behind it, that glass too.
fn nearest_glass(clip: vec4<f32>) -> bool {
    return clip.z * 1.0005 >= textureLoad(glass_depth, vec2<i32>(clip.xy), 0);
}

// Glass whose own colour (lit, fogged) is `c` at camera-relative `rel`, over
// what's drawn behind it (premultiplied): it bends that, the more the closer
// to a brick's edge (`edge`: units from it, `out` the way that lies), and
// reflects what's round and the sky. `light`: `light_at` there. `bends`:
// `nearest_glass`.
fn glass(c: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, edge: f32, out: vec3<f32>, light: vec4<f32>, pix: vec2<f32>, bends: bool) -> vec4<f32> {
    let dist = length(rel);
    let view = rel / max(dist, 1e-3);
    let clear = 1.0 - haze(rel);
    // Rounded off at the edges, and never quite flat.
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let up = vec2(at.x + at.z, at.y);
    let wavy = vec2(tiled_noise(up, 170.0), tiled_noise(up + 900.0, 170.0)) - 0.5;
    let near = 1.0 - smoothstep(500.0, 1500.0, dist);
    let nn = normalize(n + out * 0.55 * (1.0 - smoothstep(0.0, 2.2, edge)) * near
        + (vec3(wavy.x, wavy.y, -wavy.x) * 0.035) * near);
    let bent = refract(view, nn, 0.67);
    let own = vec2<i32>(pix);
    let shift = pixel_of(rel + bent * 14.0) - pixel_of(rel + view * 14.0);
    let to = clamp(own + shift, vec2(0), vec2<i32>(g.screen.xy) - 1);
    let straight = textureLoad(scene_colour, own, 0).rgb;
    var behind = straight;
    // (Not what's in front of it.)
    let far = textureLoad(scene_depth, to, 0);
    let here = (g.view_proj * vec4(rel, 1.0)).w;
    if bends && (far <= 0.0 || view_depth(far) > here) {
        behind = textureLoad(scene_colour, to, 0).rgb;
    }
    let slant = pow(clamp(1.0 - abs(dot(view, nn)), 0.0, 1.0), 5.0);
    let mirror = (0.06 + 0.94 * slant) * clear;
    let refl = reflect(view, nn);
    var seen = sky_along(refl) * light.x * light.x * (0.35 + 0.65 * smoothstep(-0.2, 0.3, refl.y));
    if mirror > 0.02 && dist < 4000.0 {
        let met = reflected_scene(rel + n, refl);
        seen = mix(seen, met.rgb, met.a);
    }
    var lit = vec3(0.0);
    if dot(n, g.sun.xyz) > 0.0 && light.x > 0.6 {
        lit = 5.0 * pow(max(dot(refl, normalize(g.sun_dir.xyz)), 0.0), 900.0) * g.sunset.rgb
            * length(g.sun.xyz) * sunlight(rel, n) * clear;
    }
    let keep = (1.0 - GLASS_ALPHA) * (1.0 - mirror);
    let over = c * GLASS_ALPHA * (1.0 - mirror) + seen * mirror + lit + (behind - straight) * keep * 0.9 * scene_beyond(rel, pix).y;
    let shown = through_water(rel, pix);
    return vec4(over * shown, (1.0 - keep) * shown);
}

// Crystal seen up close, as glass: what's behind it bent and tinted by it,
// split a little into colours; planes within it catching the light; and the
// sky off its face. `ridge`: how much of an edge of it this is, `pix` the
// pixel it's drawn at. Before fog.
fn crystal(base: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, ridge: f32, footprint: f32, pix: vec2<f32>) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let view = normalize(rel);
    let seen = 1.0 - smoothstep(4.0, 14.0, footprint);
    // Its face isn't quite flat: each shard lies its own way.
    let front = shard(at);
    let tilt = vec3(front.x, front.y, fract(front.x * 5.3 + front.y)) - 0.5;
    // Grown in fine steps along it, with milky veins and specks inside.
    let up = vec2(at.x + at.z, at.y);
    let fine = 1.0 - smoothstep(0.4, 2.0, footprint);
    let steps = tiled_noise(vec2(9.0 * up.x, up.y), 420.0) - 0.5;
    let rough = tiled_noise(up, 900.0) - 0.5;
    let nn = normalize(n + tilt * 0.34 * seen + vec3(steps, 0.4 * rough, -steps) * 0.16 * fine);
    let bent = refract(view, nn, 0.64);
    let inside = up + vec2(bent.x + bent.z, bent.y) * 9.0;
    let warp = vec2(tiled_noise(inside, 130.0), tiled_noise(inside + 700.0, 130.0)) * 40.0;
    let vein = (1.0 - smoothstep(0.0, 0.05, abs(tiled_noise(inside + warp, 210.0) - 0.5))) * smoothstep(0.35, 0.75, tiled_noise(inside, 95.0));
    let milk = smoothstep(0.55, 0.95, tiled_noise(inside - warp, 160.0));
    let specks = smoothstep(0.93, 0.99, tiled_noise(inside, 2600.0)) * fine;
    // Where the view comes out again, by colour.
    let deep = mix(16.0, 34.0, front.y);
    let behind = vec3(
        textureLoad(scene_colour, pixel_of(rel + bent * deep * 0.9), 0).r,
        textureLoad(scene_colour, pixel_of(rel + bent * deep), 0).g,
        textureLoad(scene_colour, pixel_of(rel + bent * deep * 1.1), 0).b,
    );
    let hue = base / max(max(base.r, max(base.g, base.b)), 1e-3);
    // Some shards are thicker than others: deeper coloured, and darker.
    let thick = mix(0.7, 0.4 + 1.3 * front.y, seen);
    var c = behind * pow(max(hue, vec3(0.03)), vec3(thick)) * 1.05;
    // The planes at its back, broken by the ones in front, glow from inside:
    // enough to see by in the dark.
    let back = shard(at + bent * deep);
    let plane = mix(0.5, back.x, seen);
    let phase = TAU * (back.y + g.water.x * (40.0 + floor(back.y * 5.0) * 8.0) / CLOCK);
    let glint = smoothstep(0.93, 0.96, back.x) * seen * (0.5 + 0.5 * sin(phase));
    c += base * (0.05 + 0.42 * plane * plane * plane) * (0.55 + 0.4 * g.refract.z) + (base + 0.12) * glint * 0.45;
    let clouded = clamp(0.42 * vein + 0.34 * milk, 0.0, 1.0) * seen;
    c = mix(c, (base * 0.75 + 0.18) * (0.25 + 0.75 * g.refract.z), clouded * 0.55) + (base + 0.3) * specks * 0.4;
    c *= 1.0 + 0.22 * steps * fine;
    // The sky off its face, and a bright streak or two as from windows.
    let slant = 0.05 + 0.95 * pow(1.0 - abs(dot(view, nn)), 5.0);
    let refl = reflect(view, nn);
    c = c * (1.0 - slant) + sky_along(refl) * slant;
    let lit = 0.12 + 0.6 * g.sun.w;
    let pane = smoothstep(0.42, 0.46, refl.y) * (1.0 - smoothstep(0.60, 0.64, refl.y));
    c += vec3(0.32) * pane * seen * lit * (0.3 + 0.7 * front.x);
    let sun = normalize(g.sun_dir.xyz);
    c += vec3(1.6) * pow(max(dot(refl, sun), 0.0), 180.0) * length(g.sun.xyz);
    c += (base * 0.5 + 0.12) * ridge * 0.4;
    // Water in front of it has the scene's say.
    let here = textureLoad(scene_colour, vec2<i32>(pix), 0).rgb;
    return mix(here, c, through_water(rel, pix));
}

// Ice, near and far the same: frosted in patches, with pale cracks through
// it, and shining. The alpha is how much of it shows over what's under it:
// all of it by where far terrain takes over, which shows nothing below.
// The plate of ice (x, z) is in: two numbers of its own, and how near it is
// to the line where it meets the next, 0 to 1.
fn plates_of_ice(xz: vec2<f32>) -> vec3<f32> {
    let n = 420.0;
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    var near = 9.0;
    var next = 9.0;
    var own = vec2(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = c + vec2(f32(i), f32(j));
            let cell = o - n * floor(o / n);
            let h = vec2(cell_hash(cell + 7.0), cell_hash(cell + 91.0));
            let d = length(o + h - p);
            if d < near {
                next = near;
                near = d;
                own = h;
            } else if d < next {
                next = d;
            }
        }
    }
    return vec3(own, 1.0 - smoothstep(0.0, 0.09, next - near));
}

// How far what's under ice is thrown aside at `rel`, as light to add where
// it's seen through: each of the plates it froze in leans its own way, and
// all of it is wavy.
fn through_ice(rel: vec3<f32>, n: vec3<f32>, footprint: f32, pix: vec2<f32>) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let xz = select(at.xz, vec2(at.x + at.z, at.y), abs(n.y) < 0.5);
    let lean = plates_of_ice(xz).xy - 0.5;
    let e = 3.0;
    let wave = vec2(
        tiled_noise(xz + vec2(e, 0.0), 420.0) - tiled_noise(xz - vec2(e, 0.0), 420.0),
        tiled_noise(xz + vec2(0.0, e), 420.0) - tiled_noise(xz - vec2(0.0, e), 420.0),
    );
    let k = (lean * 0.34 + wave * 0.75) * (1.0 - smoothstep(3.0, 14.0, footprint));
    let tipped = normalize(n + select(vec3(k.x, 0.0, k.y), vec3(k.x, k.y, -k.x), abs(n.y) < 0.5));
    let far = scene_beyond(rel, pix);
    return bent_scene(rel, tipped, min(far.x, 45.0), pix) * far.y;
}

// How far behind `rel` the scene is, and how much of it the water in front
// of that lets through (the scene's as it is without any).
fn scene_beyond(rel: vec3<f32>, pix: vec2<f32>) -> vec2<f32> {
    let dist = length(rel);
    let z = textureLoad(scene_depth, vec2<i32>(pix), 0);
    let end = min(view_depth(z) * dist / (g.view_proj * vec4(rel, 1.0)).w, 1e5);
    return vec2(max(end - dist, 0.0), through_water(rel / max(dist, 1e-3) * end, pix));
}

// What's behind a see-through face, bent by it, over what's there straight
// on (which is what's been drawn). It's `deep` behind.
fn bent_scene(rel: vec3<f32>, n: vec3<f32>, deep: f32, pix: vec2<f32>) -> vec3<f32> {
    let view = normalize(rel);
    let bent = refract(view, n, 0.75);
    let own = vec2<i32>(pix);
    let shift = pixel_of(rel + bent * deep) - pixel_of(rel + view * deep);
    let to = clamp(own + shift, vec2(0), vec2<i32>(g.screen.xy) - 1);
    // (Not what's in front of it.)
    let far = textureLoad(scene_depth, to, 0);
    if far > 0.0 && view_depth(far) <= (g.view_proj * vec4(rel, 1.0)).w {
        return vec3(0.0);
    }
    return textureLoad(scene_colour, to, 0).rgb - textureLoad(scene_colour, own, 0).rgb;
}

// A stud of ice, lit as `c`: it stands on more ice, which has already hidden
// or bent most of what's under it.
fn ice_stud(c: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, pix: vec2<f32>) -> vec4<f32> {
    let view = normalize(rel);
    let slant = pow(clamp(1.0 - abs(dot(view, n)), 0.0, 1.0), 4.0);
    let a = 0.24 + 0.4 * slant;
    let shown = through_water(rel, pix);
    return vec4(mix(c, sky_along(reflect(view, n)), 0.6 * slant) * a, a) * shown;
}

fn ice(rel: vec3<f32>, light: vec4<f32>, footprint: f32) -> vec4<f32> {
    let xz = rel.xz + g.water.yz;
    let wide = tiled_noise(xz, 37.0);
    let mid = tiled_noise(xz, 110.0);
    // Up close it's grainy: rime, in finer and finer specks.
    let close = 1.0 - smoothstep(0.3, 2.5, footprint);
    let rime = (0.6 * tiled_noise(xz, 1310.0) + 0.4 * tiled_noise(xz, 4270.0) - 0.5) * close;
    let frost = smoothstep(0.42, 0.72, 0.6 * wide + 0.4 * mid + 0.45 * rime);
    // Cracks: where a noise crosses its middle, wandering.
    let warp = vec2(mid, wide) * 90.0;
    let a = abs(tiled_noise(xz + warp, 41.0) - 0.5);
    let b = abs(tiled_noise(xz * 2.0 - warp, 67.0) - 0.5);
    let thin = 0.0012 + 0.0009 * footprint;
    let cracks = max(1.0 - smoothstep(thin, 3.5 * thin, a), 0.6 * (1.0 - smoothstep(thin, 3.0 * thin, b)))
        * 0.55 * (1.0 - smoothstep(10.0, 45.0, footprint));
    // Wavy enough to break up what it mirrors.
    let e = 6.0;
    let bump = vec2(
        tiled_noise(xz + vec2(e, 0.0), 290.0) - tiled_noise(xz - vec2(e, 0.0), 290.0),
        tiled_noise(xz + vec2(0.0, e), 290.0) - tiled_noise(xz - vec2(0.0, e), 290.0),
    ) * 0.10 * (1.0 - smoothstep(8.0, 40.0, footprint)) + (vec2(wide, mid) - 0.5) * 0.05;
    let n = normalize(vec3(bump.x, 1.0, bump.y));
    let body = mix(vec3(0.20, 0.42, 0.55), vec3(0.62, 0.76, 0.84), 0.25 + 0.75 * frost) * (0.85 + 0.3 * mid + 0.35 * rime);
    var c = lit_colour(mix(body, vec3(0.86, 0.93, 0.97), cracks), n, rel, light);
    let view = normalize(rel);
    let refl = reflect(view, n);
    let shine = mix(1.0, 0.35, frost) * light.x * light.x;
    let slant = (0.04 + 0.7 * pow(1.0 - clamp(-dot(view, n), 0.0, 1.0), 4.0)) * shine;
    c = mix(c, sky_along(refl), slant);
    let towards = max(dot(refl, normalize(g.sun_dir.xyz)), 0.0);
    c += (vec3(3.0) * pow(towards, 500.0) + vec3(0.35) * pow(towards, 40.0)) * length(g.sun.xyz) * shine;
    // The plates it froze in, each turned its own way, throw the light about.
    let plate = plates_of_ice(xz);
    let clean = (1.0 - 0.7 * frost) * (1.0 - smoothstep(3.0, 14.0, footprint));
    c *= 1.0 + (0.34 * (plate.x - 0.5) + 0.3 * plate.z) * clean;
    let near = max(0.42 + 0.43 * frost, max(cracks, slant));
    return vec4(c, mix(near, 1.0, nearly_far(rel)));
}

// How close to where far terrain takes over `rel` is: 0 well before it, 1
// there. What far terrain can't have fades out by it.
fn nearly_far(rel: vec3<f32>) -> f32 {
    if g.lod_fade.z == 0.0 {
        return 0.0;
    }
    return smoothstep(0.42, 0.97, length(rel.xz) / g.lod_fade.x);
}

// `shade` without the fog.
// How a brick's surface is moulded here (`colour::Finish`, whose numbers
// come as the palette's alpha, negative): which way it's tipped, how much
// darker than its colour it is, how it shines.
struct Skin {
    // Slope of the relief, along the brick's own axes.
    slope: vec3<f32>,
    tone: f32,
    // How strong the sun's glint is, how tight, and how much of the sky it
    // shows seen face on.
    gloss: f32,
    tight: f32,
    mirror: f32,
    // 1 for metal, whose reflections have its colour.
    metal: f32,
    // 1 for snow, which passes light on through itself, and glitters.
    snow: f32,
    // 1 for ore, with little faces all ways that catch any light.
    glitter: f32,
};

const GRAINY = 1u;
const STONE = 2u;
const BARK = 3u;
const BIRCH = 4u;
const WOOD = 5u;
const TURF = 6u;
const LEAF = 7u;
const METAL = 8u;
const POLISHED = 9u;
const SNOWY = 10u;
const PLASTER = 11u;
const ORE = 12u;

// How much the seams between bricks of finish `kind` show, of plastic's:
// leaves grow over them.
fn seams(kind: u32) -> f32 {
    return select(1.0, 0.16, kind == LEAF);
}

fn finish_of(alpha: f32) -> u32 {
    return select(0u, u32(-alpha + 0.5), alpha < -0.5);
}

fn lump(c: vec3<f32>) -> f32 {
    let k = vec3<u32>(vec3<i32>(c));
    var h = (k.x * 0x8da6b343u) ^ (k.y * 0xd8163841u) ^ (k.z * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = h ^ (h >> 12u);
    return f32(h & 0xffffu) / 65535.0;
}

// Smooth lumps a unit across, -1 to 1: x is how high, yzw its slope.
fn lumps(p: vec3<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let a = lump(i);
    let b = lump(i + vec3(1.0, 0.0, 0.0));
    let c = lump(i + vec3(0.0, 1.0, 0.0));
    let d = lump(i + vec3(1.0, 1.0, 0.0));
    let e = lump(i + vec3(0.0, 0.0, 1.0));
    let h = lump(i + vec3(1.0, 0.0, 1.0));
    let k = lump(i + vec3(0.0, 1.0, 1.0));
    let l = lump(i + vec3(1.0, 1.0, 1.0));
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + k;
    let k6 = a - b - e + h;
    let k7 = -a + b + c - d + e - h - k + l;
    let v = a + k1 * u.x + k2 * u.y + k3 * u.z + k4 * u.x * u.y + k5 * u.y * u.z + k6 * u.z * u.x + k7 * u.x * u.y * u.z;
    let s = du * vec3(
        k1 + k4 * u.y + k6 * u.z + k7 * u.y * u.z,
        k2 + k5 * u.z + k4 * u.x + k7 * u.z * u.x,
        k3 + k6 * u.x + k5 * u.y + k7 * u.x * u.y,
    );
    return vec4(2.0 * v - 1.0, 2.0 * s);
}

// How much of relief `size` units across shows where a pixel is `px`.
fn shows(size: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(0.25 * size, 0.7 * size, px);
}

// Leaves overlapping like shingles, `p` across and up a face: xy the slope
// of the one on top, z how dark.
fn leaves(p: vec2<f32>) -> vec3<f32> {
    const WIDE = 3.0;
    const ROW = 1.7;
    let r = floor(p.y / ROW);
    for (var k = 3.0; k >= 1.0; k -= 1.0) {
        let row = r + k;
        // Each hangs from about its row's line, down over the next few.
        let shift = 0.5 * abs(row - 2.0 * floor(row * 0.5));
        let i = floor(p.x / WIDE + shift);
        let h = lump(vec3(i, row, 7.0));
        let h2 = fract(h * 17.0);
        let down = (row * ROW + (h2 - 0.8) * 1.3 - p.y) / (2.6 * ROW);
        if down < 0.0 || down > 1.0 {
            continue;
        }
        // Pointed, and turned a little one way or the other.
        let lean = (h - 0.5) * 1.5 * down;
        let across = (p.x / WIDE + shift - i - 0.5) * 2.0 + lean;
        let half_width = 1.25 * sqrt(down + 0.15) * (1.0 - down * down) * (0.85 + 0.3 * h2);
        if abs(across) < half_width {
            // Folded along its middle.
            let fold = sign(across) * 0.38;
            return vec3(
                fold + (h - 0.5) * 0.9,
                -0.25 - 0.35 * down + (h2 - 0.5) * 0.7,
                1.0 + (fract(h * 41.0) - 0.5) * 0.2 - 0.12 * down,
            );
        }
    }
    return vec3(0.0, 0.0, 0.62);
}

// The finish `kind` at `at` (section-local) on a face whose normal in the
// same frame is `n`; `grain` is the axis its grain runs along (0 y, 1 x,
// 2 z) and `px` a pixel's size there.
fn skin_at(kind: u32, at: vec3<f32>, n: vec3<f32>, grain: u32, px: f32) -> Skin {
    var s = Skin(vec3(0.0), 1.0, 0.0, 20.0, 0.0, 0.0, 0.0, 0.0);
    // Grained ones are worked out as if theirs ran along y.
    var p = at;
    var m = n;
    if grain == 1u {
        p = at.yxz;
        m = n.yxz;
    } else if grain == 2u {
        p = at.xzy;
        m = n.xzy;
    }
    let end = smoothstep(0.7, 0.9, abs(m.y));
    var slope = vec3(0.0);
    switch kind {
        case GRAINY: {
            let a = shows(1.0, px);
            let b = shows(5.0, px);
            if b > 0.0 {
                let fine = lumps(at * 1.3);
                let wide = lumps(at * 0.27 + 40.0);
                slope = fine.yzw * 0.28 * a + wide.yzw * 0.12 * b;
                s.tone = 1.0 + 0.07 * fine.x * a + 0.05 * wide.x * b;
            }
        }
        case STONE: {
            let a = shows(1.6, px);
            let b = shows(7.0, px);
            if b > 0.0 {
                let wide = lumps(at * 0.2);
                // Creased where it crosses nothing: hewn facets.
                let mid = lumps(at * 0.42 + 13.0);
                let fine = lumps(at * 1.1 + 31.0);
                slope = (wide.yzw * 0.5 - sign(mid.x) * mid.yzw * 0.42) * b + fine.yzw * 0.16 * a;
                s.tone = 1.0 + (0.12 * abs(mid.x) - 0.06) * b + 0.05 * fine.x * a;
            }
            s.gloss = 0.05;
            s.tight = 12.0;
        }
        case BARK: {
            let b = shows(2.6, px);
            if b > 0.0 {
                // Long plates between furrows that wander and join.
                let squash = vec3(0.42, 0.075, 0.42);
                let bend = lumps(p * vec3(0.12, 0.09, 0.12) + 9.0).x * 0.9;
                let r = lumps(p * squash + vec3(bend, 0.0, bend));
                let fine = lumps(p * vec3(1.1, 0.22, 1.1) + 21.0);
                let furrow = 1.0 - smoothstep(0.0, 0.32, abs(r.x));
                let side = -sign(r.x) * furrow;
                slope = (-r.yzw * side * 1.9 + fine.yzw * vec3(0.3, 0.1, 0.3)) * b;
                s.tone = 1.0 + (0.04 - 0.2 * furrow + 0.06 * fine.x) * b;
                // Sawn through: its rings, paler.
                s.tone = mix(s.tone, 1.35, end * b);
                slope *= 1.0 - end;
            }
        }
        case BIRCH: {
            let b = shows(1.6, px);
            if b > 0.0 {
                // Short dark scores round the trunk.
                let r = lumps(p * vec3(0.24, 0.95, 0.24) + 5.0);
                let patchy = lumps(p * vec3(0.1, 0.13, 0.1) + 17.0).x;
                let score = smoothstep(0.38, 0.55, r.x + 0.35 * patchy) * (1.0 - end);
                slope = r.yzw * vec3(0.1, 0.3, 0.1) * b;
                s.tone = 1.0 - (0.72 * score - 0.04 * r.x) * b;
            }
            s.gloss = 0.08;
            s.tight = 14.0;
        }
        case WOOD: {
            let b = shows(1.7, px);
            if b > 0.0 {
                let bend = lumps(p * vec3(0.1, 0.035, 0.1)).x * 1.6;
                let r = lumps(p * vec3(0.6, 0.03, 0.6) + vec3(bend, 0.0, bend));
                let fine = lumps(p * vec3(1.9, 0.1, 1.9) + 11.0);
                slope = (r.yzw * 0.2 + fine.yzw * 0.12) * vec3(1.0, 0.3, 1.0) * b;
                s.tone = 1.0 + (0.13 * r.x + 0.08 * fine.x) * b;
            }
            s.gloss = 0.1;
            s.tight = 16.0;
        }
        case TURF: {
            let a = shows(0.9, px);
            let b = shows(6.0, px);
            if b > 0.0 {
                let fine = lumps(at * vec3(1.7, 0.7, 1.7));
                let wide = lumps(at * 0.23 + 3.0);
                slope = fine.yzw * 0.4 * a + wide.yzw * 0.16 * b;
                s.tone = 1.0 + 0.2 * fine.x * a + 0.09 * wide.x * b;
            }
        }
        case LEAF: {
            let b = shows(3.0, px);
            if b > 0.0 {
                // On whichever way the face is nearest to facing.
                let f = abs(n);
                if f.y > max(f.x, f.z) {
                    let l = leaves(at.xz);
                    slope = vec3(-l.x, 0.0, -l.y) * b;
                    s.tone = mix(1.0, l.z, b);
                } else if f.x > f.z {
                    let l = leaves(at.zy);
                    slope = vec3(0.0, -l.y, -l.x) * b;
                    s.tone = mix(1.0, l.z, b);
                } else {
                    let l = leaves(at.xy);
                    slope = vec3(-l.x, -l.y, 0.0) * b;
                    s.tone = mix(1.0, l.z, b);
                }
            }
            s.gloss = 0.12;
            s.tight = 14.0;
        }
        case METAL: {
            let b = shows(0.8, px);
            if b > 0.0 {
                // Brushed.
                slope = lumps(at * vec3(1.6, 0.12, 1.6)).yzw * 0.03 * b;
            }
            s.gloss = 0.9;
            s.tight = 38.0;
            s.mirror = 0.55;
            s.metal = 1.0;
        }
        case POLISHED: {
            s.gloss = 0.8;
            s.tight = 160.0;
            s.mirror = 0.1;
        }
        case SNOWY: {
            let a = shows(1.2, px);
            let b = shows(6.0, px);
            if b > 0.0 {
                let fine = lumps(at * 1.1);
                let wide = lumps(at * 0.2 + 40.0);
                slope = fine.yzw * 0.12 * a + wide.yzw * 0.13 * b;
                s.tone = 1.0 + 0.025 * fine.x * a + 0.02 * wide.x * b;
            }
            s.snow = 1.0;
        }
        case ORE: {
            // Lumps of metal standing out of dark stone. From afar they're
            // all there is to see: it's to be found by them.
            let b = shows(5.0, px);
            var metal = 0.8;
            s.tone = 0.9;
            if b > 0.0 {
                let wide = lumps(at * 0.24 + 60.0);
                let fine = lumps(at * 0.8 + 17.0);
                let high = wide.x + 0.35 * fine.x;
                let m = smoothstep(-0.14, 0.02, high);
                metal = mix(metal, m, b);
                s.tone = mix(0.9, mix(0.13, 1.1 + 0.15 * fine.x, m), b);
                slope = (wide.yzw * 0.4 + fine.yzw * 0.2) * b;
            }
            s.gloss = 0.9 * metal;
            s.tight = 34.0;
            s.mirror = 0.5 * metal;
            s.metal = metal;
            s.glitter = metal;
        }
        case PLASTER: {
            let a = shows(1.0, px);
            let b = shows(5.0, px);
            let c = shows(26.0, px);
            if c > 0.0 {
                // Trowelled, sandy up close, and streaked where rain has run
                // down it.
                let fine = lumps(at * 1.5);
                let wide = lumps(at * vec3(0.33, 0.26, 0.33) + 11.0);
                let run = lumps(at * vec3(0.16, 0.018, 0.16) + 5.0);
                let blot = lumps(at * 0.05 + 23.0);
                slope = fine.yzw * 0.13 * a + wide.yzw * 0.10 * b;
                s.tone = 1.0 + 0.05 * fine.x * a + 0.045 * wide.x * b
                    + (0.05 * blot.x - 0.1 * smoothstep(0.1, 0.75, run.x) * (1.0 - end)) * c;
            }
            s.gloss = 0.1;
            s.tight = 18.0;
        }
        default: {
            // Plain plastic, never moulded quite flat, scuffed here and there.
            let a = shows(1.0, px);
            let b = shows(9.0, px);
            s.gloss = 0.3;
            if b > 0.0 {
                let fine = lumps(at * 1.8);
                let wide = lumps(at * 0.13 + 7.0);
                slope = fine.yzw * 0.035 * a + wide.yzw * 0.045 * b;
                s.tone = 1.0 + 0.02 * fine.x * a + 0.035 * wide.x * b;
                s.gloss = 0.3 - 0.1 * smoothstep(0.0, 0.7, wide.x) * b;
            }
            s.tight = 48.0;
            s.mirror = 0.03;
        }
    }
    if grain == 1u {
        slope = slope.yxz;
    } else if grain == 2u {
        slope = slope.xzy;
    }
    s.slope = slope;
    return s;
}

// Normal `n` tipped by relief sloping `slope` (as drawn).
fn tipped(n: vec3<f32>, slope: vec3<f32>) -> vec3<f32> {
    return normalize(n - (slope - n * dot(slope, n)));
}

// What snow has over other ground: light from the sky and off the snow round
// it, bluer in its shade, and crystals that catch the sun or the moon.
fn snow_light(rel: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, sky: f32, sun: f32, round: f32) -> vec3<f32> {
    let up = clamp(g.sun.y, 0.0, 1.0) * length(g.sun.xyz);
    // The less a face sees of the sky, the more it does of the ground.
    let side = 0.5 - 0.5 * flat_n.y;
    let bounced = (0.10 + 0.34 * side) * round * round * (g.sun.w * vec3(0.82, 0.93, 1.12) + 0.45 * up * g.sunset.rgb * sky);
    let dist = length(rel);
    let near = 1.0 - smoothstep(250.0, 700.0, dist);
    if near <= 0.0 || sky < 0.5 {
        return bounced;
    }
    // Specks the size of a pixel or so, each facing some way of its own:
    // lit when that's half way between the eye and the light.
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let size = exp2(ceil(log2(max(dist * 0.0035, 0.35))));
    // (From just under the surface: faces lie on the grid's lines.)
    let c = floor((at - 0.12 * flat_n) / size);
    let h = lump(c);
    let k = vec3(h, lump(c + 57.0), lump(c + 131.0)) - 0.5;
    let own = normalize(n + 1.5 * k);
    let lit = select(g.moon.xyz * 0.3, normalize(g.sun_dir.xyz), g.sun_dir.y > 0.0);
    let half_way = normalize(normalize(lit) - rel / max(dist, 1e-3));
    let strength = select(0.35 * g.moon.w, 2.6 * sun * length(g.sun.xyz), g.sun_dir.y > 0.0);
    return bounced + vec3(strength * near) * smoothstep(0.965, 0.995, dot(own, half_way));
}

// What ore throws back: all its metal shines, brightest where its relief
// (`n`) is tipped half way between the eye and a light.
fn ore_shine(rel: vec3<f32>, n: vec3<f32>, glow: vec3<f32>, sun: f32) -> vec3<f32> {
    let dist = length(rel);
    let near = 1.0 - smoothstep(900.0, 2200.0, dist);
    if near <= 0.0 {
        return vec3(0.0);
    }
    let eye = -rel / max(dist, 1e-3);
    // Whoever's looking has a bit of light by them, or there'd be no telling
    // ore from rock in the dark.
    let facing = max(dot(n, eye), 0.0);
    var c = vec3(0.03 * facing + 0.14 * pow(facing, 24.0));
    let sure = length(round_lamps);
    if sure > 0.01 {
        let half_way = normalize(round_lamps / sure + eye);
        c += 1.6 * glow * pow(max(dot(n, half_way), 0.0), 30.0);
    }
    if sun > 0.0 {
        let half_way = normalize(normalize(g.sun_dir.xyz) + eye);
        c += 1.8 * sun * g.sunset.rgb * pow(max(dot(n, half_way), 0.0), 40.0);
    }
    return c * near;
}

// How much light off bricks counts for.
const BOUNCE = 1.8;

// The colour `base`, of finish `s`, lit: `n` is the way it faces with its
// relief, `flat_n` without, which is what shadows go by.
fn lit_surface(dry: vec3<f32>, dry_n: vec3<f32>, flat_n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>, skin: Skin) -> vec3<f32> {
    let sky = light.x;
    var base = dry;
    var n = dry_n;
    var s = skin;
    // Wet it's darker, and shines; in a puddle it's level, but for the
    // drops landing.
    let wet = wetness(rel, flat_n, sky);
    if wet.x > 0.0 {
        base *= mix(vec3(1.0), 0.45 + 0.25 * dry, wet.x);
        let rings = drop_rings(rel.xz + g.water.yz, length(rel) * 0.0016) * g.weather.y;
        n = normalize(mix(dry_n, flat_n + vec3(-rings.x, 0.0, -rings.y) * 0.5, 0.35 * wet.x + 0.65 * wet.y));
        s.gloss = max(s.gloss, mix(0.45, 1.0, wet.y) * wet.x);
        s.tight = mix(s.tight, mix(70.0, 400.0, wet.y), wet.x);
        s.mirror = max(s.mirror, (0.03 + 0.2 * wet.y) * wet.x);
    }
    var sun = smoothstep(0.6, 0.95, sky);
    if sun > 0.0 && dot(flat_n, g.sun.xyz) > 0.0 {
        sun *= sunlight(rel, flat_n);
    } else {
        sun = 0.0;
    }
    // In the realms light comes from all round, from under too: off the
    // clouds, or off the lava.
    let round = max(sky, max(0.62 * g.realm.x, 0.5 * g.realm.y));
    // What's seen of the sky from here, the way this faces; at least what
    // the realms have all round.
    let least = (0.4 + 0.2 * n.y) * (round * round - sky * sky);
    let sky_much = max(0.6 * round_sky.w * max(1.0 + 2.0 * dot(round_sky.xyz, n), 0.0), least);
    // Turned to the lamps or from them. (Lit from all round, there's little
    // of that.)
    var facing = 1.0;
    let sure = length(round_lamps);
    if sure > 0.01 {
        // (Relief shows by half of it: all would make dents of every bump.)
        let to = dot(round_lamps / sure, normalize(n + flat_n));
        facing = mix(1.0, 0.3 + 1.05 * smoothstep(-0.7, 1.0, to), smoothstep(0.0, 0.6, sure));
    }
    let sky_light = sky_much * g.sun.w * realm_tint()
        * mix(vec3(1.0), vec3(1.10, 0.90, 0.98), g.sunset.w);
    // Lamps matter less out in the day, as they do to an eye used to it.
    let washed = 1.0 - 0.75 * g.sun.w * sky;
    let glow = glow_of(light) * washed * facing;
    // (Snow has most of this in `snow_light`, near and far.)
    let bounced = BOUNCE * (1.0 - 0.8 * s.snow) * (round_glow * washed
        + round_day.rgb * day_round() * max(1.0 + 2.0 * round_day.w * n.y, 0.0));
    // (Relief faces the lamps, wherever they are, more or less.)
    let relief = 1.0 + 0.5 * (dot(n, flat_n) - 1.0);
    var diffuse = base * s.tone * (sky_light + 0.85 * sun * max(dot(n, g.sun.xyz), 0.0) * g.sunset.rgb + DARK + glow * relief + bounced);
    if s.snow > 0.0 {
        diffuse += base * s.tone * snow_light(rel, n, flat_n, sky, sun, round) * s.snow;
    }
    // Far terrain has no shine to it: gone before it takes over.
    let shine = 1.0 - smoothstep(0.3 * g.lod_fade.x, 0.8 * g.lod_fade.x, length(rel));
    if s.gloss <= 0.0 || shine <= 0.0 {
        return diffuse;
    }
    let view = normalize(rel);
    let refl = reflect(view, n);
    let glint = s.gloss * sun * pow(max(dot(refl, normalize(g.sun_dir.xyz)), 0.0), s.tight) * length(g.sun.xyz);
    let slant = pow(clamp(1.0 - abs(dot(view, n)), 0.0, 1.0), 5.0);
    let seen = (s.mirror + (0.35 * s.gloss + 0.18 * wet.x) * slant) * sky * sky * max(g.sun.w, 0.6 * wet.x);
    let tint = mix(vec3(1.0), base * 1.6, s.metal);
    let around = sky_along(refl) * (0.35 + 0.65 * smoothstep(-0.2, 0.3, refl.y));
    // Lamplight on it, from nowhere in particular.
    var lamps = glow * (0.06 * s.gloss + 0.5 * s.mirror * s.metal + 0.12 * wet.x);
    if sure > 0.01 {
        // And their glint, on metal.
        let to = max(dot(refl, round_lamps / sure), 0.0);
        lamps += glow * s.metal * s.gloss * sure * pow(to, 0.5 * s.tight);
    }
    if s.glitter > 0.0 {
        lamps += ore_shine(rel, n, glow, sun * length(g.sun.xyz)) * s.glitter;
    }
    return diffuse * (1.0 - 0.45 * s.metal * sky) + tint * ((glint * g.sunset.rgb + around * seen) + lamps) * shine;
}

fn lit_colour(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>) -> vec3<f32> {
    return lit_surface(base, n, n, rel, light, Skin(vec3(0.0), 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0));
}

// Which way a drawn vector points in the draw's own frame. (A turn of
// `SECTION_MARK` or `LOD_MARK` is none.)
fn unrotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return rotate(vec4(-q.xyz, q.w), v);
}

// The placement preview's outline: green where the piece fits, red where
// it doesn't.
fn outline_colour() -> vec3<f32> {
    if g.screen.w > 0.5 {
        return vec3(1.0, 0.18, 0.12);
    }
    return vec3(0.25, 1.0, 0.3);
}

// The placement preview, as a mask for its glow (glow.wgsl).
@fragment
fn fs_mask() -> @location(0) vec4<f32> {
    return vec4(1.0);
}
