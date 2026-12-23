// The light that reaches a surface: its section's (light.rs, gi.rs) and the
// sun's, by its shadow map.

// Light from lamps and from glowing crystals at full strength.
const LAMP_LIGHT = vec3(1.0, 0.72, 0.4) * 1.5;
const CRYSTAL_LIGHT = vec3(0.75, 0.55, 1.0) * 1.2;
// And from lava, which reaches twice as far: a lake of it lights the cave
// it's in.
const LAVA_LIGHT = vec3(1.0, 0.23, 0.03) * 8.0;
// Faint light everywhere, so the darkest cave still shows its shapes.
const DARK = 0.025;

// A section's light (light.rs): sky, lamp, crystal and lava light per
// 20-unit cell, of those cells its mesh is in and beside; then what's round
// them (gi.rs), as more such boxes of cells along z ("slabs").
@group(1) @binding(3) var light_tex: texture_3d<f32>;
@group(1) @binding(4) var light_sampler: sampler;
const LIGHT_CELL = 20.0;

// Where a draw is, and which light it has: its first cell (6 bits an axis,
// from the one before the section's), and above that one of these, or which
// slabs there are: 1 for daylight's and 2 for the glow's, two each.
const DAYLIGHT = 4u;
const GLOOM = 5u;
fn origin_of(d: Draw) -> vec4<f32> {
    return vec4(d.origin.xyz, d.light.x);
}

// Sky, lamp, crystal and lava light (0..1) by a surface at `rel` (camera-
// relative) facing `n`, in a draw whose origin and light are `origin`
// (`origin_of`): sampled half a cell out from it, in the open.
fn light_at(rel: vec3<f32>, n: vec3<f32>, origin: vec4<f32>) -> vec4<f32> {
    let which = u32(origin.w);
    let kind = which >> 18u;
    if kind == DAYLIGHT {
        round_day = OPEN_DAY;
        round_sky = OPEN_SKY;
        round_glow = vec3(0.0);
        round_lamps = vec3(0.0);
        return vec4(1.0, 0.0, 0.0, 0.0);
    }
    round_day = vec4(0.0);
    round_sky = vec4(0.0);
    round_glow = vec3(0.0);
    round_lamps = vec3(0.0);
    if kind == GLOOM {
        return vec4(0.0);
    }
    let first = vec3(f32(which & 63u), f32((which >> 6u) & 63u), f32((which >> 12u) & 63u));
    let size = vec3<f32>(textureDimensions(light_tex));
    let day = f32(kind & 1u);
    let glows = f32(kind >> 1u);
    let deep = size.z / (1.0 + 2.0 * day + 2.0 * glows);
    let cell = (rel - origin.xyz + n * (LIGHT_CELL * 0.5)) / LIGHT_CELL + 1.0 - first;
    // (Not over the edge into the next slab.)
    let at = vec3(cell.xy, clamp(cell.z, 0.5, deep - 0.5)) / size;
    let slab = deep / size.z;
    if day > 0.0 {
        let off_bricks = light_texel(at, slab);
        round_day = vec4(off_bricks.rgb * off_bricks.rgb, off_bricks.a * 2.0 - 1.0);
        let sky = light_texel(at, 2.0 * slab);
        round_sky = vec4(sky.xyz * 2.0 - 1.0, sky.a * sky.a);
    }
    if glows > 0.0 {
        let glow = light_texel(at, (2.0 * day + 1.0) * slab).rgb;
        round_glow = glow * glow * GLOW_MOST;
        round_lamps = light_texel(at, (2.0 * day + 2.0) * slab).xyz * 2.0 - 1.0;
    }
    return light_texel(at, 0.0);
}

fn light_texel(at: vec3<f32>, along: f32) -> vec4<f32> {
    return textureSampleLevel(light_tex, light_sampler, vec3(at.xy, at.z + along), 0.0);
}

// What light there is round a surface, from its section's light (gi.rs), as
// `light_at` last found it. Off bricks, in daylight (w: how much of it from
// above, -1 to 1) and from lamps; the sky (which way, and how much of all
// round); and which way lamps are. As in the open until then.
const OPEN_DAY = vec4(0.065, 0.085, 0.055, -0.5);
const OPEN_SKY = vec4(0.0, 0.5, 0.0, 0.5);
var<private> round_day: vec4<f32> = OPEN_DAY;
var<private> round_glow: vec3<f32> = vec3(0.0);
var<private> round_sky: vec4<f32> = OPEN_SKY;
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

// The sun's shadow map (renderer/shadow.rs), for the passes that light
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
    // Fade out over the outer tenth of the map, and past its depth.
    let edge = max(abs(p.x), abs(p.y));
    let fade = smoothstep(0.9, 1.0, edge) + select(0.0, 1.0, p.z > 1.0);
    if fade >= 1.0 {
        return 1.0;
    }
    let uv = p.xy * vec2(0.5, -0.5) + 0.5;
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    // Nine bilinear comparisons a texel apart: a soft 4×4-texel
    // footprint, so a shadow edge fades over a few texels.
    var lit = 0.0;
    if cheaply() {
        // Four, spread as wide.
        for (var i = 0; i < 4; i++) {
            let o = (vec2(f32(i % 2), f32(i / 2)) * 1.5 - 0.75) * texel;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + o, p.z);
        }
        return mix(0.25 * lit, 1.0, clamp(fade, 0.0, 1.0));
    }
    for (var i = 0; i < 9; i++) {
        let o = vec2(f32(i % 3) - 1.0, f32(i / 3) - 1.0) * texel;
        lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + o, p.z);
    }
    lit *= 1.0 / 9.0;
    return mix(lit, 1.0, clamp(fade, 0.0, 1.0));
}
