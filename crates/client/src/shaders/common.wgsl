// Shared prelude, prepended to each pass's shader source.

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
    // camera's y, wrapped to WAVE_PERIOD.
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
    // The latest strike: where it hit (camera-relative); w: its bolt's
    // seed, 0 when none shows.
    bolt: vec4<f32>,
    // The camera in the clouds' field: x and z drifted with the wind, y
    // its height (world units). w: seconds (wrapping).
    cloud_cam: vec4<f32>,
    // The weather grid: first point (camera-relative x, z), units between
    // points, points along a side.
    grid: vec4<f32>,
    // Its looks: cover, rain, snow, storm.
    cells: array<vec4<f32>, 64>,
    // The camera's position wrapped to the rain's box.
    precip: vec4<f32>,
    // How far rain and snow have fallen, and drifted with the wind, each
    // wrapped to the box.
    fall: vec4<f32>,
    // The roof heights: first cell's corner (camera-relative x, z), units
    // across a cell, cells along a side.
    roofs: vec4<f32>,
    // The swell's waves (swell.rs): wave vector (x, z), height (units) and
    // phase at the camera.
    swell: array<vec4<f32>, 4>,
    // Wakes and splashes (waves.rs): the patch's corner (camera-relative x,
    // z), units across a cell, and 1 if there's a patch.
    waves: vec4<f32>,
    // The rivers' current grid (water::Currents): its first point
    // (camera-relative x, z), units between points, and 1 if there's one.
    currents: vec4<f32>,
    // x: the sea's level, camera-relative.
    shore: vec4<f32>,
    // How far the camera is into the realms over and under the world
    // (`realms` in worldgen), 0 to 1. x: the sky islands. y: the depths.
    realm: vec4<f32>,
};

// What the light of the sky is tinted by in the realms.
fn realm_tint() -> vec3<f32> {
    return mix(mix(vec3(1.0), vec3(0.92, 0.88, 1.12), g.realm.x), vec3(1.25, 0.62, 0.42), g.realm.y);
}

// Light from lamps and from glowing crystals at full strength.
const LAMP_LIGHT = vec3(1.0, 0.72, 0.4) * 1.5;
const CRYSTAL_LIGHT = vec3(0.75, 0.55, 1.0) * 1.2;
// Faint light everywhere, so the darkest cave still shows its shapes.
const DARK = 0.025;

// A section's light (light.rs): sky, lamp and crystal light per 20-unit
// cell, with a border of one cell. Draws without their own see daylight.
@group(1) @binding(3) var light_tex: texture_3d<f32>;
@group(1) @binding(4) var light_sampler: sampler;
const LIGHT_CELL = 20.0;
const LIGHT_DIM = 34.0;

// Sky, lamp and crystal light (0..1) by a surface at `rel` (camera-
// relative) facing `n`, in a draw whose origin is at `origin`: sampled half
// a cell out from it, in the open.
fn light_at(rel: vec3<f32>, n: vec3<f32>, origin: vec3<f32>) -> vec3<f32> {
    let p = rel - origin + n * (LIGHT_CELL * 0.5);
    let uvw = (p / LIGHT_CELL + 1.0) / LIGHT_DIM;
    return textureSampleLevel(light_tex, light_sampler, uvw, 0.0).rgb;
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
    return wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].xy;
}

// How far the swell raises open water at camera-relative `xz`.
fn swell_height(xz: vec2<f32>) -> f32 {
    var h = 0.0;
    for (var i = 0; i < 4; i++) {
        let w = g.swell[i];
        h += w.z * cos(dot(w.xy, xz) + w.w);
    }
    return h;
}

// Its slope there (d height / dx, d height / dz).
fn swell_slope(xz: vec2<f32>) -> vec2<f32> {
    var s = vec2(0.0);
    for (var i = 0; i < 4; i++) {
        let w = g.swell[i];
        s -= w.z * sin(dot(w.xy, xz) + w.w) * w.xy;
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
// How far (units) red, green and blue light get through the water before
// most of it is gone.
const WATER_CLEAR = vec3(45.0, 110.0, 170.0);
// Light scattered back out of deep water.
const WATER_DEEP = vec3(0.015, 0.09, 0.13);
// How far (units along the view ray) the nearest water surface is at
// each pixel, and how much of what's behind it it lets show besides what
// the water takes out (the water pass writes them; far, and all, where
// there's none).
@group(3) @binding(2) var water_near: texture_2d<f32>;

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
    return (t.x + t.y + t.z) / 3.0 * near.y;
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
    for (var i = 0; i < 12; i++) {
        let k = waves[i].xy * (TAU / WAVE_PERIOD);
        let kl = length(k);
        // Gone before a wave is under about three pixels long.
        let fade = clamp((TAU / kl / footprint - 3.0) / 4.0, 0.0, 1.0);
        // Deep-water waves: speed from their length (gravity toned down
        // for toy-sized water).
        let omega = sqrt(500.0 * kl);
        // Sharper crests than a sine: a touch of the second harmonic.
        let ph = dot(k, xz) - omega * t;
        let shape = cos(ph) + 0.3 * cos(2.0 * ph + 1.0);
        slope += fade * waves[i].z * (k / kl) * shape;
    }
    return slope;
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
    let horizon = mix(g.sky.rgb, vec3(1.0), 0.3);
    let zenith = g.sky.rgb * vec3(0.55, 0.7, 1.0);
    return mix(horizon, zenith, sqrt(up));
}

// At the least, how high (units) the sea surges up a beach at its
// highest, however calm.
const SURGE = 7.0;

// How much the swell is made more of: at least a `SURGE` at its highest.
fn surge_scale() -> f32 {
    var most = 0.0;
    for (var i = 0; i < 4; i++) {
        most += g.swell[i].z;
    }
    return max(1.0, SURGE / max(most, 0.1));
}

// The most `surge` can be.
fn surge_reach() -> f32 {
    var most = 0.0;
    for (var i = 0; i < 4; i++) {
        most += g.swell[i].z;
    }
    return most * surge_scale();
}

// How far above (or below) its level the sea stands at the shore at
// camera-relative `xz`: the swell, made more of, running up the beach and
// back.
fn surge(xz: vec2<f32>) -> f32 {
    // Not by ice: open water there lies level with it.
    return swell_height(xz) * surge_scale() * (1.0 - ice_at(xz));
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
    let reach = surge_reach();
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
    let reach = surge_reach();
    let above = rel.y - g.shore.x;
    // Only round the sea's level: deeper down the sea itself covers it.
    if above > reach + 2.0 || above < -reach - 6.0 {
        return lit;
    }
    let depth = surge(rel.xz) - above;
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
        let body = c * through + WATER_DEEP * (g.sun.w * 1.5) * (1.0 - through);
        c = mix(c, body * (1.0 - fresnel) + sky_along(refl) * fresnel + vec3(glint), film);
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

// Which side of the blend into far terrain a draw is on, from the mark in
// its rotation's w (renderer.rs): 1 a streamed section, -1 far terrain,
// 0 neither (always drawn).
fn blend_side(d: Draw) -> f32 {
    if d.rot.w > 1.5 {
        return 1.0;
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
    if side == 0.0 || g.lod_fade.z == 0.0 {
        return false;
    }
    let t = clamp((length(rel.xz) - g.lod_fade.x) / (g.lod_fade.y - g.lod_fade.x), 0.0, 1.0);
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
fn shade(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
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
    let banks = 1.0 + 0.35 * sin(dot(p, vec2(3.0, 5.0)) + t) + 0.35 * sin(dot(p, vec2(-7.0, 4.0)) - 1.4 * t);
    return g.shore.y * length(rel) * mean * banks;
}

// What share of what's at camera-relative `rel` is lost in fog and mist.
fn haze(rel: vec3<f32>) -> f32 {
    return 1.0 - exp(-length(rel) * g.sky.w - mist(rel));
}

// The distance fog over colour `col` at camera-relative `rel`.
fn fogged(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, g.sky.rgb, fog);
}

// The same over something that glows: it shows through fog further than
// what's lit does, but far off it's lost in it too.
fn fogged_glow(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, g.sky.rgb, fog * fog);
}

// `shade` without the fog.
fn lit_colour(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let sky = light.x;
    var sun = max(dot(n, g.sun.xyz), 0.0) * smoothstep(0.6, 0.95, sky);
    if sun > 0.0 {
        sun *= sunlight(rel, n);
    }
    // In the realms light comes from all round, from under too: off the
    // clouds, or off the lava.
    let round = max(sky, max(0.62 * g.realm.x, 0.5 * g.realm.y));
    let sky_light = (0.4 + 0.2 * n.y) * g.sun.w * round * round * realm_tint();
    // Lamps matter less out in the day, as they do to an eye used to it.
    let washed = 1.0 - 0.75 * g.sun.w * sky;
    let glow = (LAMP_LIGHT * light.y * light.y + CRYSTAL_LIGHT * light.z * light.z) * washed;
    return base * (sky_light + 0.85 * sun + DARK + glow);
}

// The placement preview's outline: green where the piece fits, red where
// it doesn't.
fn outline_colour() -> vec3<f32> {
    if g.screen.w > 0.5 {
        return vec3(1.0, 0.18, 0.12);
    }
    return vec3(0.25, 1.0, 0.3);
}
