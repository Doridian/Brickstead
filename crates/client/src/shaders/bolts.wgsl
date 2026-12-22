// Lightning's bolts (storm.rs): each straight piece a strip of light facing
// the eye, brightest along its middle. Where they overlap the brighter one
// shows, so there are no knots at their joints. Prefixed with common.wgsl.

struct Piece {
    // One end (camera-relative) and how thick; the other and how bright.
    a: vec4<f32>,
    b: vec4<f32>,
};
@group(1) @binding(0) var<storage, read> pieces: array<Piece>;

// Half the width of the trunk's core (units), the least it's drawn
// (pixels), and how many of those the glow reaches.
const CORE = 14.0;
const LEAST = 0.9;
const REACH = 14.0;

struct BoltOut {
    @builtin(position) clip: vec4<f32>,
    // Across it, in cores, and past its ends.
    @location(0) @interpolate(linear) at: vec2<f32>,
    @location(1) @interpolate(flat) long: f32,
    @location(2) @interpolate(flat) bright: f32,
};

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> BoltOut {
    var out: BoltOut;
    let p = pieces[i];
    let a = g.view_proj * vec4(p.a.xyz, 1.0);
    let b = g.view_proj * vec4(p.b.xyz, 1.0);
    // (Not one that's partly behind the eye.)
    if a.w <= 1.0 || b.w <= 1.0 {
        out.clip = vec4(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    let half = 0.5 * g.screen.xy;
    let start = a.xy / a.w * half;
    let to = b.xy / b.w * half;
    let long = max(length(to - start), 1e-3);
    let on = select(vec2(1.0, 0.0), (to - start) / long, long > 0.01);
    let side = vec2(-on.y, on.x);
    // Pixels a unit covers there (up the screen).
    let scale = half.y * length(vec3(g.view_proj[0].y, g.view_proj[1].y, g.view_proj[2].y)) / (0.5 * (a.w + b.w));
    let core = max(CORE * p.a.w * scale, LEAST);
    var corners = array<vec2<f32>, 6>(
        vec2(0.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(0.0, -1.0), vec2(1.0, 1.0), vec2(0.0, 1.0),
    );
    let c = corners[vi];
    let past = (2.0 * c.x - 1.0) * core * REACH;
    let px = mix(start, to, c.x) + on * past + side * c.y * core * REACH;
    let near = mix(a, b, c.x);
    out.clip = vec4(px / half * near.w, near.z, near.w);
    out.at = vec2(c.x * long + past, c.y * core * REACH) / core;
    out.long = long / core;
    out.bright = p.b.w;
    return out;
}

@fragment
fn fs_main(in: BoltOut) -> @location(0) vec4<f32> {
    let past = max(max(-in.at.x, in.at.x - in.long), 0.0);
    let e = length(vec2(past, in.at.y));
    let edge = clamp(1.0 - e / REACH, 0.0, 1.0);
    let core = exp(-e * e * 0.7) * 16.0;
    let glow = 0.75 * edge * edge * edge;
    let col = vec3(0.75, 0.85, 1.25) * core + vec3(0.55, 0.65, 1.0) * glow;
    return vec4(col * in.bright, 0.0);
}
