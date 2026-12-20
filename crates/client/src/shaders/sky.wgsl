// The sky behind everything: a fullscreen triangle drawn first, shading
// each pixel by the direction it looks in. Darker towards the zenith and
// the fog colour at the horizon (so far terrain fades into it), with the
// sun, the moon opposite it, and stars that turn with them and come out
// at night. Prefixed with common.wgsl.

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) clip: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> SkyOut {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    let clip = uv * 2.0 - 1.0;
    return SkyOut(vec4(clip, 0.0, 1.0), clip);
}

fn hash3(c: vec3<i32>) -> vec3<f32> {
    // pcg3d.
    var v = bitcast<vec3<u32>>(c) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v) / 4294967295.0;
}

// Star grid cells per unit of direction.
const STAR_CELLS = 160.0;

fn stars(dir: vec3<f32>) -> f32 {
    // Into the stars' frame, which turns with the sun about z.
    let a = g.sun_dir.w;
    let p = vec3(cos(a) * dir.x + sin(a) * dir.y, -sin(a) * dir.x + cos(a) * dir.y, dir.z);
    let cell = vec3<i32>(floor(p * STAR_CELLS));
    let h = hash3(cell);
    if h.x < 0.985 {
        return 0.0;
    }
    let star = normalize(vec3<f32>(cell) + 0.2 + 0.6 * hash3(cell + 7));
    let d = length(p - star) * STAR_CELLS;
    return (1.0 - smoothstep(0.1, 0.45, d)) * (0.35 + 0.65 * h.y * h.y);
}

@fragment
fn fs_main(in: SkyOut) -> @location(0) vec4<f32> {
    // The near plane is at depth 1 with reversed depth.
    let far = g.inv_view_proj * vec4(in.clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    let up = max(dir.y, 0.0);
    var col = mix(g.sky.rgb, g.sky.rgb * vec3(0.55, 0.7, 0.95), sqrt(up));

    // Nothing shows through the ground: fade the lights below the horizon.
    let above = smoothstep(-0.03, 0.02, dir.y);
    let night = clamp((0.6 - g.sun.w) / 0.35, 0.0, 1.0);
    col += vec3(0.9, 0.92, 1.0) * stars(dir) * night * above;

    let sun = normalize(g.sun_dir.xyz);
    let low = smoothstep(-0.05, 0.3, sun.y);
    let sun_colour = mix(vec3(1.0, 0.55, 0.25), vec3(1.0, 0.96, 0.88), low);
    let s = dot(dir, sun);
    let disc = smoothstep(0.99885, 0.9991, s);
    let glow = pow(max(s, 0.0), 300.0) * 0.5 + pow(max(s, 0.0), 12.0) * 0.12 * low;
    col += sun_colour * (disc * 6.0 + glow) * above;

    let m = dot(dir, -sun);
    let moon = smoothstep(0.99925, 0.9995, m);
    col = mix(col, vec3(0.75, 0.78, 0.85), moon * above * max(night, 0.15));
    col += vec3(0.6, 0.7, 0.9) * pow(max(m, 0.0), 400.0) * 0.08 * night * above;
    return vec4(col, 1.0);
}
