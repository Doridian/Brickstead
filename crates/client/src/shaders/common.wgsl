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
    // xy: framebuffer size in pixels.
    screen: vec4<f32>,
    // Hotbar: selected slot, colour index, slot count, selected yaw.
    hud: vec4<f32>,
    // Per hotbar slot: studs in x and z, 1 for a plate, 1 for a slope.
    slots: array<vec4<f32>, 8>,
    // x: how many of `lights` are in use.
    light_count: vec4<f32>,
    // Camera-relative lamp positions, nearest first.
    lights: array<vec4<f32>, 32>,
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
    // x: 1 when `scene_colour` holds the scene behind the water.
    refract: vec4<f32>,
    // Ripples on the water: camera-relative x and z, age (seconds), and
    // strength (0 for none).
    ripples: array<vec4<f32>, 16>,
    // Full detail gives way to far terrain between distances x and y
    // (units), dithered; z: 1 to blend at all.
    lod_fade: vec4<f32>,
};

// How far a lamp's light reaches (units), and its colour and strength.
const LAMP_REACH = 500.0;
const LAMP_LIGHT = vec3(1.0, 0.72, 0.4) * 1.6;

// Light from the nearby lamps at camera-relative `rel` with normal `n`.
fn lamplight(rel: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var total = 0.0;
    for (var i = 0u; i < u32(g.light_count.x); i++) {
        let to = g.lights[i].xyz - rel;
        let d = length(to);
        let fall = clamp(1.0 - d / LAMP_REACH, 0.0, 1.0);
        // Half-wrapped, so faces turned partly away still catch some.
        let facing = dot(n, to / max(d, 1e-3)) * 0.5 + 0.5;
        total += fall * fall * facing;
    }
    return LAMP_LIGHT * total;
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
// and pixel `pix` gives way to the other side. The two sides use the same
// threshold, so each pixel of the band shows exactly one of them, without
// gaps or z-fighting where they overlap.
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
    return t <= n;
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
// shadow map (units), so surfaces don't shadow themselves.
const SHADOW_NORMAL_OFFSET = 1.5;

// How much sunlight reaches camera-relative `rel` (normal `n`): 0 in
// shadow, 1 in the open or outside the map, faded towards its edges.
fn sunlight(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = g.shadow_proj * vec4(rel + n * SHADOW_NORMAL_OFFSET, 1.0);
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
fn shade(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    var sun = max(dot(n, g.sun.xyz), 0.0);
    if sun > 0.0 {
        sun *= sunlight(rel, n);
    }
    let sky_light = (0.4 + 0.2 * n.y) * g.sun.w;
    let col = base * (sky_light + 0.85 * sun + lamplight(rel, n));
    let fog = 1.0 - exp(-length(rel) * g.sky.w);
    return mix(col, g.sky.rgb, fog);
}
