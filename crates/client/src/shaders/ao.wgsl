// Ambient occlusion from the depth buffer, after the opaque scene: each
// pixel's point (rebuilt from depth) tests points in the hemisphere above
// its surface against the depth buffer, and the share that lands inside
// something darkens it. That goes to a texture (`fs_main`), and is then
// smoothed and multiplied into what's drawn (`fs_blend`). Inner corners,
// brick bases and the ground around studs go a little darker. Prefixed
// with common.wgsl.

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(2) @binding(0) var ao_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Sample count, reach (units), and the distance (units) over which it
// fades out: too small to see from further.
const AO_SAMPLES = 16;
const AO_RADIUS = 20.0;
const AO_FADE = vec2(600.0, 1500.0);
const AO_STRENGTH = 1.4;

fn depth_at(px: vec2<i32>) -> f32 {
    let size = vec2<i32>(g.screen.xy);
    return textureLoad(depth_tex, clamp(px, vec2(0), size - 1), 0);
}

// The camera-relative point at pixel `px` with depth `d`.
fn point_at(px: vec2<i32>, d: f32) -> vec3<f32> {
    let uv = (vec2<f32>(px) + 0.5) / g.screen.xy;
    let p = g.inv_view_proj * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return p.xyz / p.w;
}

// Of the two neighbours on an axis, the step to the nearer one, so the
// normal doesn't bend over silhouettes.
fn step_to(p: vec3<f32>, px: vec2<i32>, axis: vec2<i32>) -> vec3<f32> {
    let a = point_at(px + axis, depth_at(px + axis)) - p;
    let b = p - point_at(px - axis, depth_at(px - axis));
    return select(b, a, dot(a, a) < dot(b, b));
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let d = depth_at(px);
    // Nothing (the sky) is at depth 0.
    if d <= 0.0 {
        return vec4(1.0);
    }
    let p = point_at(px, d);
    let dist = length(p);
    if dist > AO_FADE.y {
        return vec4(1.0);
    }
    var n = normalize(cross(step_to(p, px, vec2(1, 0)), step_to(p, px, vec2(0, 1))));
    if dot(n, p) > 0.0 {
        n = -n;
    }
    // A frame about the normal, turned per pixel, sixteen ways over every
    // four by four of them: `fs_blend` takes them together.
    let c = vec2<u32>(px) & vec2(3u);
    let e = c.x ^ c.y;
    let turn = ((e & 1u) << 3u) | ((c.y & 1u) << 2u) | (e & 2u) | (c.y >> 1u);
    let noise = (f32(turn) + 0.5) / 16.0;
    let up = select(vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), abs(n.y) > 0.9);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    var occluded = 0.0;
    for (var k = 0; k < AO_SAMPLES; k++) {
        let f = (f32(k) + 0.5) / f32(AO_SAMPLES);
        let h = fract(f32(k) * 0.618034 + noise);
        let phi = (f32(k) * 2.399963 + noise) * 6.283185;
        let r = sqrt(1.0 - h);
        let dir = (t * cos(phi) + b * sin(phi)) * r + n * (sqrt(h) + 0.05);
        let s = p + dir * AO_RADIUS * mix(0.2, 1.0, f * f);
        let c = g.view_proj * vec4(s, 1.0);
        let ndc = c.xy / c.w;
        let spx = vec2<i32>((vec2(ndc.x, -ndc.y) * 0.5 + 0.5) * g.screen.xy);
        let scene = point_at(spx, depth_at(spx));
        // How far the surface seen there is in front of the sample.
        let ahead = length(s) - length(scene);
        occluded += smoothstep(0.3, 1.5, ahead) * (1.0 - smoothstep(AO_RADIUS, AO_RADIUS * 3.0, ahead));
    }
    let ao = max(1.0 - AO_STRENGTH * occluded / f32(AO_SAMPLES), 0.25);
    return vec4(vec3(mix(ao, 1.0, smoothstep(AO_FADE.x, AO_FADE.y, dist))), 1.0);
}

// How far (units) in front of or behind a pixel's own surface another may
// be to be smoothed together with it.
const AO_SAME = 0.8;

// The mean over the four by four pixels round this one that are on the same
// surface: any four by four hold every way the samples were turned, so none
// of their pattern is left. Drawn twice: first how much it darkens goes
// into the scene's alpha, times how much that's to be shaded (`shaded`);
// then the colour's darkened by that (`create_ao_pipelines`).
@fragment
fn fs_blend(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let d = depth_at(px);
    if d <= 0.0 {
        return vec4(0.0);
    }
    // Depth (reversed) runs evenly across the screen over a flat surface.
    let across = vec2(
        nearer(d, depth_at(px + vec2(1, 0)), depth_at(px - vec2(1, 0))),
        nearer(d, depth_at(px + vec2(0, 1)), depth_at(px - vec2(0, 1))),
    );
    let slack = AO_SAME * d * d;
    let last = vec2<i32>(g.screen.xy) - 1;
    var sum = 0.0;
    var weight = 0.0;
    for (var j = -2; j < 2; j++) {
        for (var i = -2; i < 2; i++) {
            let q = clamp(px + vec2(i, j), vec2(0), last);
            let off = abs(depth_at(q) - d - dot(across, vec2(f32(i), f32(j))));
            let w = select(0.0, 1.0, off < slack || (i == 0 && j == 0));
            sum += w * textureLoad(ao_tex, q, 0).r;
            weight += w;
        }
    }
    return vec4(0.0, 0.0, 0.0, 1.0 - sum / weight);
}

// The step in depth from `d` to whichever of the next (`after`) and the one
// `before` is nearer it.
fn nearer(d: f32, after: f32, before: f32) -> f32 {
    return select(d - before, after - d, abs(after - d) < abs(d - before));
}

// The second drawing: all it does is blend.
@fragment
fn fs_darken() -> @location(0) vec4<f32> {
    return vec4(0.0, 0.0, 0.0, 1.0);
}
