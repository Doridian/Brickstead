// Ambient occlusion from the depth buffer, after the opaque scene, with
// visibility bitmasks (Therrien et al. 2023): the half circle over each
// pixel's point is cut into sectors, in a few planes through the eye, and
// what the depth buffer shows round it closes those it's in. Each thing is
// taken to be so thick and no thicker, so light comes in behind a railing or
// a plate. That goes to a texture (`fs_main`), and is then smoothed and
// multiplied into what's drawn (`fs_blend`). Inner corners, brick bases and
// the ground around studs go a little darker. (Its parts: shaders.rs.)

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(2) @binding(0) var ao_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How many planes, steps to either side in each, and sectors.
const AO_PLANES = 2;
const AO_STEPS = 4;
const AO_SECTORS = 32.0;
// How far it looks, how thick things are taken to be, and over which
// distance it fades out (units): too small to see from further.
const AO_RADIUS = 20.0;
const AO_THICK = 6.0;
const AO_FADE = vec2(600.0, 1500.0);
const AO_STRENGTH = 1.4;
const PI = 3.14159265;

fn depth_at(px: vec2<i32>) -> f32 {
    let size = vec2<i32>(g.screen.xy);
    return textureLoad(depth_tex, clamp(px, vec2(0), size - 1), 0);
}

// The camera-relative point at pixel `px` with depth `d`.
fn point_at(px: vec2<i32>, d: f32) -> vec3<f32> {
    return ray_through((vec2<f32>(px) + 0.5) / g.screen.xy) * view_depth(d);
}

// The angles (radians, -PI to PI) from the eye's way to points `side` of it and
// `eye` along it, two at once: within 0.005 of `atan2`, where a sector is 0.1.
fn angles(side: vec2<f32>, eye: vec2<f32>) -> vec2<f32> {
    let across = abs(side);
    let along = abs(eye);
    let r = min(across, along) / max(max(across, along), vec2(1e-6));
    let near = r * (0.9724 - 0.1919 * r * r);
    let turned = select(near, 0.5 * PI - near, across > along);
    return select(turned, PI - turned, eye < vec2(0.0)) * sign(side);
}

// Of the two neighbours on an axis, the step to the nearer one, so the
// normal doesn't bend over silhouettes.
fn step_to(p: vec3<f32>, px: vec2<i32>, axis: vec2<i32>) -> vec3<f32> {
    let a = point_at(px + axis, depth_at(px + axis)) - p;
    let b = p - point_at(px - axis, depth_at(px - axis));
    return select(b, a, dot(a, a) < dot(b, b));
}

// Which pixel what's found at `at` is for. That's done for every other one,
// as on a chessboard: enough to smooth, for half the work.
fn found_at(at: vec2<i32>) -> vec2<i32> {
    return vec2(2 * at.x + (at.y & 1), at.y);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = found_at(vec2<i32>(frag.xy));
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
    // Turned per pixel, eight ways over every four by four of them, and as
    // many ways further out: `fs_blend` takes them together.
    let c = vec2<u32>(px) & vec2(3u);
    let turn = ((c.y & 1u) << 2u) | ((c.x ^ c.y) & 2u) | (c.y >> 1u);
    let noise = (f32(turn) + 0.5) / 8.0;
    let out = (f32((turn * 3u + 1u) & 7u) + 0.5) / 8.0;
    let eye = -p / dist;
    // (Off its own surface a little, or that would close some.)
    let from_here = p + n * (0.05 + dist * 2e-4);
    // How many pixels off its reach ends.
    let reach = AO_RADIUS / length(point_at(px + vec2(1, 0), d) - p);
    var closed = 0u;
    for (var k = 0; k < AO_PLANES; k++) {
        let phi = (f32(k) + noise) * PI / f32(AO_PLANES);
        let way = vec2(cos(phi), sin(phi));
        // The plane through the eye and that way, and the normal in it.
        let along = point_at(px + vec2<i32>(round(way * 64.0)), d) - p;
        let side = normalize(along - eye * dot(along, eye));
        let up = vec2(dot(n, side), dot(n, eye));
        let tilt = atan2(up.x, up.y);
        var mask = 0u;
        for (var j = 0; j < 2 * AO_STEPS; j++) {
            let t = (f32(j >> 1u) + out) / f32(AO_STEPS);
            let off = way * (1.0 + reach * t * t) * f32(1 - 2 * (j & 1));
            let q = px + vec2<i32>(round(off));
            let there = depth_at(q);
            if there <= 0.0 {
                continue;
            }
            let v = point_at(q, there) - from_here;
            let front = vec2(dot(v, side), dot(v, eye));
            // From the one side of the half circle (0) to the other (1).
            let both = angles(vec2(front.x), vec2(front.y, front.y - AO_THICK));
            let ends = clamp((both - tilt) / PI + 0.5, vec2(0.0), vec2(1.0));
            mask |= sectors(min(ends.x, ends.y), max(ends.x, ends.y), noise);
        }
        closed += countOneBits(mask);
    }
    let occluded = f32(closed) / (AO_SECTORS * f32(AO_PLANES));
    let ao = max(1.0 - AO_STRENGTH * occluded, 0.25);
    return vec4(vec3(mix(ao, 1.0, smoothstep(AO_FADE.x, AO_FADE.y, dist))), 1.0);
}

// The sectors from `a` to `b` (of 0 to 1), a bit each. Which way those only
// partly within are rounded is by `noise`.
fn sectors(a: f32, b: f32, noise: f32) -> u32 {
    let lo = u32(a * (AO_SECTORS - 1.0) + noise);
    let hi = u32(b * (AO_SECTORS - 1.0) + noise);
    if hi <= lo {
        return 0u;
    }
    return (0xffffffffu >> (32u - (hi - lo))) << lo;
}

// How far (units) in front of or behind a pixel's own surface another may
// be to be smoothed together with it.
const AO_SAME = 0.8;

// The mean over those of the four by four pixels round this one that it was
// found for and that are on the same surface: any four by four hold every way
// the samples were turned, so none of their pattern is left. Drawn twice:
// first how much it darkens goes into the scene's alpha, times how much
// that's to be shaded (`shaded`); then the colour's darkened by that
// (`create_ao_pipelines`).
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
    // (Its own, or the one's beside it, if there's no other.)
    var weight = 0.001;
    var sum = weight * textureLoad(ao_tex, vec2(px.x >> 1u, px.y), 0).r;
    for (var j = -2; j < 2; j++) {
        for (var k = 0; k < 2; k++) {
            let i = 2 * k - 2 + ((px.x + px.y + j) & 1);
            let q = clamp(px + vec2(i, j), vec2(0), last);
            let off = abs(depth_at(q) - d - dot(across, vec2(f32(i), f32(j))));
            let w = select(0.0, 1.0, off < slack);
            sum += w * textureLoad(ao_tex, vec2(q.x >> 1u, q.y), 0).r;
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
