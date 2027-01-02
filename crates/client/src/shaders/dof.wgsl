// Depth of field, after the scene and its water: what's far off goes a
// little soft, as a lens focused on what's near would have it, which also
// takes the edge off where full detail gives way to far terrain. (Its parts:
// shaders.rs.)

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(1) @binding(1) var scene_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Everything nearer than the first is sharp; from the second on (units)
// it's as soft as it gets: this many pixels across at 1080 lines.
const DOF_FROM = 900.0;
const DOF_TO = 4500.0;
const DOF_WIDEST = 2.9;
const DOF_TAPS = 22;
// How soft at least the blend into far terrain is.
const BLEND_SOFT = 0.45;

// How far what's a unit deep into the view is from the eye about the pixel
// that's drawn, and how far over the ground.
var<private> slant: vec2<f32>;

// How soft (0 to 1) what's at depth `d` of pixel `px` is, or the water in
// front of it: that's what's looked at, not what's deep behind it.
fn softness(px: vec2<i32>, d: f32) -> f32 {
    let water = smoothstep(DOF_FROM, DOF_TO, textureLoad(water_near, px, 0).r);
    if d <= 0.0 || water <= 0.0 {
        return water;
    }
    let far = slant * view_depth(d);
    // Where full detail gives way to far terrain, pixel by pixel, soft
    // enough that the pixels don't show.
    let band = smoothstep(0.93 * g.lod_fade.x, g.lod_fade.x, far.y)
        * (1.0 - smoothstep(g.lod_fade.y, 1.12 * g.lod_fade.y, far.y));
    let own = max(smoothstep(DOF_FROM, DOF_TO, far.x), BLEND_SOFT * band * g.lod_fade.z);
    return min(max(water, select(0.0, own, water >= 0.999)), own);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let here = textureLoad(scene_tex, px, 0).rgb;
    let depth = textureLoad(depth_tex, px, 0);
    let ray = ray_through(frag.xy / g.screen.xy);
    slant = vec2(length(ray), length(ray.xz));
    let soft = softness(px, depth);
    if soft <= 0.02 {
        return vec4(here, 1.0);
    }
    let radius = DOF_WIDEST * soft * g.screen.y / 1080.0;
    // (As close together whatever it's spread over, or nearly.)
    let taps = i32(ceil(f32(DOF_TAPS) * max(soft, 0.35)));
    // The sky stays as it is (stars are finer than this), but for the
    // outline of what stands against it.
    var ground = depth > 0.0;
    for (var k = 0; k < taps && !ground; k++) {
        ground = textureLoad(depth_tex, tap(frag.xy, k, taps, radius), 0) > 0.0;
    }
    if !ground {
        return vec4(here, 1.0);
    }
    var sum = here;
    var weight = 1.0;
    for (var k = 0; k < taps; k++) {
        let q = tap(frag.xy, k, taps, radius);
        // What's sharp doesn't smear over what's behind it.
        let w = softness(q, textureLoad(depth_tex, q, 0));
        sum += textureLoad(scene_tex, q, 0).rgb * w;
        weight += w;
    }
    return vec4(sum / weight, 1.0);
}

// The `k`th of `taps` pixels spread evenly over `radius` of them round `at`.
fn tap(at: vec2<f32>, k: i32, taps: i32, radius: f32) -> vec2<i32> {
    let a = f32(k) * 2.399963;
    let r = sqrt((f32(k) + 0.5) / f32(taps)) * radius;
    return clamp(vec2<i32>(floor(at + vec2(cos(a), sin(a)) * r)), vec2(0), vec2<i32>(g.screen.xy) - 1);
}
