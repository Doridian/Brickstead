// The light that reaches a surface: its section's (light.rs, gi.rs) and the
// sun's, by its shadow map.

// Light from lamps and from glowing crystals at full strength.
const LAMP_LIGHT = vec3(1.0, 0.72, 0.4) * 1.5;
// And what the backrooms' tubes do.
const TUBE_LIGHT = vec3(1.0, 0.93, 0.74) * 1.25;
const CRYSTAL_LIGHT = vec3(0.75, 0.55, 1.0) * 1.2;
// And from lava, which reaches twice as far: a lake of it lights the cave
// it's in.
const LAVA_LIGHT = vec3(1.0, 0.23, 0.03) * 8.0;
// Faint light everywhere in the open, so the darkest night still shows the
// land's shapes. What's shut in has none (`opened`).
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
// Or that it's all in the light there is at one point (`packed` in
// lit_air.rs): sky and lamp light, 5 bits each, then crystals' and lava's, 4.
const POINT = 6u;
fn origin_of(d: Draw) -> vec4<f32> {
    return vec4(d.origin.xyz, d.light);
}

// Where in the texture, which many draws share, its light is: its first texel
// (10 bits an axis), and how many there are (8 bits, 8 and the rest). Nothing
// may be looked up outside it: that's another draw's.
fn part_of(d: Draw) -> vec2<u32> {
    return vec2(d.lit_at, d.lit_size);
}
fn part_from(part: vec2<u32>) -> vec3<u32> {
    return (vec3(part.x) >> vec3(0u, 10u, 20u)) & vec3(1023u);
}
fn part_size(part: vec2<u32>) -> vec3<u32> {
    return vec3(part.y & 255u, (part.y >> 8u) & 255u, part.y >> 16u);
}

// Sky, lamp, crystal and lava light (0..1) by a surface at `rel` (camera-
// relative) facing `n`, in a draw whose origin and light are `origin`
// (`origin_of`) and `part` (`part_of`): sampled half a cell out from it, in
// the open.
fn light_at(rel: vec3<f32>, n: vec3<f32>, origin: vec4<f32>, part: vec2<u32>) -> vec4<f32> {
    let which = u32(origin.w);
    let kind = which >> 18u;
    if kind == DAYLIGHT {
        round_day = OPEN_DAY;
        round_sky = OPEN_SKY;
        round_glow = vec3(0.0);
        round_lamps = vec3(0.0);
        open_here = 1.0;
        return vec4(1.0, 0.0, 0.0, 0.0);
    }
    round_day = vec4(0.0);
    round_sky = vec4(0.0);
    round_glow = vec3(0.0);
    round_lamps = vec3(0.0);
    if kind == GLOOM {
        open_here = opened(0.0);
        return vec4(0.0);
    }
    if kind == POINT {
        let light = vec4(
            f32(which & 31u) / 31.0,
            f32((which >> 5u) & 31u) / 31.0,
            f32((which >> 10u) & 15u) / 15.0,
            f32((which >> 14u) & 15u) / 15.0,
        );
        let much = light.x * light.x;
        round_day = vec4(OPEN_DAY.rgb * much, OPEN_DAY.w);
        round_sky = vec4(OPEN_SKY.xyz, OPEN_SKY.w * much);
        round_glow = 0.1 * glow_of(light);
        open_here = opened(light.x);
        return light;
    }
    let first = vec3(f32(which & 63u), f32((which >> 6u) & 63u), f32((which >> 12u) & 63u));
    let begin = part_from(part);
    let size = vec3<f32>(part_size(part));
    // From the middle of a texel at its edge to that of one at the other.
    let corner = vec3<f32>(begin);
    let all = vec3<f32>(textureDimensions(light_tex));
    let day = f32(kind & 1u);
    let glows = f32(kind >> 1u);
    let deep = size.z / (1.0 + 2.0 * day + 2.0 * glows);
    let on = (rel - origin.xyz) / LIGHT_CELL + 1.0 - first;
    // (Not over the edge into the next slab.)
    let most = vec3(size.xy, deep) - 0.5;
    var at = (corner + min(max(on + 0.5 * n, vec3(0.5)), most)) / all;
    var light = light_texel(at, 0.0);
    // Out in the open, or where it's all dark, there are no two sides to it.
    if light.x < 0.94 && dot(light, vec4(1.0)) > 0.0 {
        at = (corner + min(max(kept_out(on, n, vec3(size.xy, deep), begin), vec3(0.5)), most)) / all;
        light = light_texel(at, 0.0);
    }
    let slab = deep / all.z;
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
    open_here = opened(light.x);
    return light;
}

// The sky light of cell `at` of the `size` cells from `begin`, in 255ths; light.rs
// marks the cells something solid fills in its last bits (`walled`).
fn sky_in(at: vec3<f32>, size: vec3<f32>, begin: vec3<u32>) -> u32 {
    let i = begin + vec3<u32>(clamp(at, vec3(0.0), size - 1.0));
    return u32(textureLoad(light_tex, i, 0).x * 255.0 + 0.5);
}
fn walled(sky: u32) -> bool {
    return (sky & 3u) == 1u;
}

// `v` with axis `a` first, and back.
fn turned_to(v: vec3<f32>, a: u32) -> vec3<f32> {
    return select(select(v, v.yzx, a == 1u), v.zxy, a == 2u);
}
fn turned_back(v: vec3<f32>, a: u32) -> vec3<f32> {
    return select(select(v, v.zxy, a == 1u), v.yzx, a == 2u);
}

// Where to look for the light of the surface at `on` (in cells) that faces
// `n`: half a cell out from it, but not between a cell that's walled off and
// one that isn't. A wall's own cells have the light of its brighter side, so
// looked up right between the middles of cells a dark room would have
// daylight along its outer walls, and next to a lit room lamplight.
fn kept_out(on: vec3<f32>, n: vec3<f32>, size: vec3<f32>, begin: vec3<u32>) -> vec3<f32> {
    let much = abs(n);
    let a = select(select(2u, 1u, much.y >= much.z), 0u, much.x >= max(much.y, much.z));
    let p = turned_to(on, a);
    var out = turned_to(on + 0.5 * n, a);
    let way = select(-1.0, 1.0, turned_to(n, a).x > 0.0);
    // Its own brick's cell, and the one before it.
    let own = floor(p.x - 0.05 * way);
    var across = floor(out.yz);
    if walled(sky_in(turned_back(vec3(own, across), a), size, begin)) {
        out.x = own + way + 0.5;
    }
    let k = floor(out.x);
    let to = select(vec2(-1.0), vec2(1.0), fract(out.yz) > vec2(0.5));
    if walled(sky_in(turned_back(vec3(k, across), a), size, begin)) {
        // Along the edge of a floor, a ceiling or another wall, which has a
        // part of the cell. Sideways that's the half we aren't in, so the
        // open is on our side. Up and down there's no telling, as plates are
        // thinner: the darker.
        let level = vec2(a != 0u, a != 2u);
        var least = 1e9;
        let mid = across;
        for (var i = 0; i < 9; i++) {
            let by = vec2(f32(i % 3), f32(i / 3)) - 1.0;
            let c = clamp(turned_back(vec3(k, mid + by), a), vec3(0.0), size - 1.0);
            let there = textureLoad(light_tex, begin + vec3<u32>(c), 0);
            if walled(u32(there.x * 255.0 + 0.5)) {
                continue;
            }
            let wrong = vec2<f32>(level & (by == -to));
            let far = 8.0 * (wrong.x + wrong.y) + 0.25 * abs(by.x * by.y);
            let much = far + there.x + 0.9 * max(there.y, max(there.z, there.w));
            if much < least {
                least = much;
                across = mid + by;
            }
        }
        out = vec3(out.x, select(out.yz, across + 0.5, across != mid));
    }
    // Not towards the cells beside that are.
    if walled(sky_in(turned_back(vec3(k, across + vec2(to.x, 0.0)), a), size, begin)) {
        out.y = across.x + 0.5;
    }
    if walled(sky_in(turned_back(vec3(k, across + vec2(0.0, to.y)), a), size, begin)) {
        out.z = across.y + 0.5;
    }
    return turned_back(out, a);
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
    return 0.4 * g.sun.w * realm_tint() + 0.65 * length(g.sun.xyz) * g.shine.rgb;
}

// What foam, which is white, gets of the sky and the sun or the moon. (Of the
// realms' own light there's as much at any hour.)
fn foam_light() -> vec3<f32> {
    let realm = min(g.realm.x + g.realm.y, 1.0);
    return vec3(g.sun.w) + 0.3 * max(min(length(g.sun.xyz), 1.0) * g.shine.rgb, vec3(realm));
}

// What lamps, crystals and lava give by `light` (`light_at`).
fn glow_of(light: vec4<f32>) -> vec3<f32> {
    return mix(LAMP_LIGHT, TUBE_LIGHT, g.beyond.y) * light.y * light.y + CRYSTAL_LIGHT * light.z * light.z + LAVA_LIGHT * light.w * light.w;
}

// Which way what shines is: the sun, or the moon.
fn shines_from() -> vec3<f32> {
    return normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
}

// The sun's shadow map (renderer/shadow.rs), for the passes that light
// things; the shadow pass itself doesn't bind it.
@group(2) @binding(0) var shadow_map: texture_depth_2d;
@group(2) @binding(1) var shadow_sampler: sampler_comparison;
// What shades from further off (renderer/far_shadow.rs).
@group(2) @binding(2) var far_shadow_map: texture_depth_2d;

// How far along its normal a point is pushed before looking it up in the
// shadow map (units), so surfaces don't shadow themselves: about a texel
// facing the sun, and three where the sun only skims it (the lookups
// spread two texels about the point, and a surface the light grazes
// climbs a long way in depth over that: unpushed it shades itself in
// bands, as along a tube).
const SHADOW_NORMAL_OFFSET = 1.5;
const SHADOW_GRAZING_OFFSET = 3.0;

// The depth the near map spans (units), as in renderer/shadow.rs, and how
// wide a texel of the far one is, at its finest.
const SHADOW_DEPTH = 6000.0;
const FAR_TEXEL = 23.4;

// How much sunlight reaches camera-relative `rel` (normal `n`): 0 in
// shadow, 1 in the open or outside the maps, faded towards their edges.
fn sunlight(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let facing = clamp(dot(n, g.sun.xyz), 0.0, 1.0);
    let push = SHADOW_NORMAL_OFFSET + SHADOW_GRAZING_OFFSET * (1.0 - facing);
    let p = g.shadow_proj * vec4(rel + n * push, 1.0);
    // Fade out over the outer tenth of the map, and past its depth.
    let edge = max(abs(p.x), abs(p.y));
    let fade = clamp(smoothstep(0.9, 1.0, edge) + select(0.0, 1.0, p.z > 1.0), 0.0, 1.0);
    // What the near map has the far one needn't: that's looked up from where
    // the near one ends towards the sun, or all would have a second, blurred
    // shadow.
    let far = far_sunlight(rel, n, facing, clamp(p.z, 0.0, 1.0) * SHADOW_DEPTH * (1.0 - fade));
    if fade >= 1.0 || far <= 0.0 {
        return far;
    }
    return far * mix(looked_up(shadow_map, p.xyz), 1.0, fade);
}

// By the far map, starting `along` units towards the sun.
fn far_sunlight(rel: vec3<f32>, n: vec3<f32>, facing: f32, along: f32) -> f32 {
    // (Far terrain's steps grow with the distance, and would shade each other.)
    let push = (1.5 + 2.0 * (1.0 - facing)) * max(FAR_TEXEL, 0.006 * length(rel));
    let start = rel + n * push + g.sun.xyz / max(length(g.sun.xyz), 1e-4) * (along + push);
    let p = g.far_shadow_proj * vec4(start, 1.0);
    let edge = max(abs(p.x), abs(p.y));
    if edge >= 1.0 || p.z <= 0.0 || p.z > 1.0 {
        return 1.0;
    }
    return mix(looked_up(far_shadow_map, p.xyz), 1.0, smoothstep(0.8, 1.0, edge));
}

// How much light gets to `p` (clip space) by `map`.
fn looked_up(map: texture_depth_2d, p: vec3<f32>) -> f32 {
    let uv = p.xy * vec2(0.5, -0.5) + 0.5;
    let texel = 1.0 / f32(textureDimensions(map).x);
    var lit = 0.0;
    if cheaply() {
        // Four, spread as wide.
        for (var i = 0; i < 4; i++) {
            let o = (vec2(f32(i % 2), f32(i / 2)) * 1.5 - 0.75) * texel;
            lit += textureSampleCompareLevel(map, shadow_sampler, uv + o, p.z);
        }
        return 0.25 * lit;
    }
    // Nine bilinear comparisons a texel apart: a soft 4×4-texel
    // footprint, so a shadow edge fades over a few texels.
    for (var i = 0; i < 9; i++) {
        let o = vec2(f32(i % 3) - 1.0, f32(i / 3) - 1.0) * texel;
        lit += textureSampleCompareLevel(map, shadow_sampler, uv + o, p.z);
    }
    return lit * (1.0 / 9.0);
}
