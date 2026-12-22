// The clouds over the scene, after clouds.wgsl has found them at half its
// size: smoothed (`fs_soft`), the sun's rays drawn out from the gaps
// (`fs_gaps`, `fs_rays`), and all of it laid over the scene (`fs_blend`),
// along with lightning's bolt. Prefixed with common.wgsl and layers.wgsl.

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(3) @binding(0) var cloud_tex: texture_2d<f32>;
@group(3) @binding(1) var far_tex: texture_2d<f32>;
@group(3) @binding(3) var rays_tex: texture_2d<f32>;
@group(3) @binding(4) var smooth_sampler: sampler;

struct Screen {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4(uv * 2.0 - 1.0, 0.0, 1.0), vec2(uv.x, 1.0 - uv.y));
}

// How alike distances `a` and `b` are, 1 to nearly 0: clouds are only
// shared between pixels that see as far.
fn alike(a: f32, b: f32) -> f32 {
    let r = max(a, b) / max(min(a, b), 0.1) - 1.0;
    return 1.0 / (1.0 + 60.0 * r * r);
}

// The mean of 4 x 4 pixels that see as far, which evens out the sixteen
// ways the march starts. It's about this pixel's corner, not its middle.
@fragment
fn fs_soft(in: Screen) -> @location(0) vec4<f32> {
    let px = vec2<i32>(in.at.xy);
    let last = vec2<i32>(textureDimensions(cloud_tex)) - 1;
    let far = textureLoad(far_tex, px, 0).r;
    var sum = vec4(0.0);
    var weight = 0.0;
    for (var j = -1; j <= 2; j++) {
        for (var i = -1; i <= 2; i++) {
            let q = clamp(px + vec2(i, j), vec2(0), last);
            let w = alike(far, textureLoad(far_tex, q, 0).r);
            sum += textureLoad(cloud_tex, q, 0) * w;
            weight += w;
        }
    }
    return sum / weight;
}

// How strongly the sun shines through at `uv`: where there's sky, by the
// cloud in it, and less away from the sun.
fn gap(uv: vec2<f32>) -> f32 {
    if any(uv < vec2(0.0)) || any(uv > vec2(1.0)) {
        return 0.0;
    }
    let sky = step(0.9 * SKY_FAR / FAR_UNIT, textureSampleLevel(far_tex, smooth_sampler, uv, 0.0).r);
    let wide = vec2(g.screen.x / g.screen.y, 1.0);
    let off = length((uv - layers.sun_at.xy) * wide);
    let t = textureSampleLevel(cloud_tex, smooth_sampler, uv, 0.0).a;
    return sky * t * t * exp(-off * off * 14.0);
}

// Of the way to the sun, how much the rays are gathered over.
const RAY_REACH = 0.9;
const RAY_TAPS = 8;

// Gathered towards the sun in two goes: over an eighth of the way here,
// eight of those there. That's 64 looks for 16, and none need jitter.
@fragment
fn fs_gaps(in: Screen) -> @location(0) vec4<f32> {
    let to = (layers.sun_at.xy - in.uv) * RAY_REACH / f32(RAY_TAPS * RAY_TAPS);
    var sum = 0.0;
    for (var i = 0; i < RAY_TAPS; i++) {
        sum += gap(in.uv + to * f32(i));
    }
    return vec4(sum / f32(RAY_TAPS));
}

@fragment
fn fs_rays(in: Screen) -> @location(0) vec4<f32> {
    let to = (layers.sun_at.xy - in.uv) * RAY_REACH / f32(RAY_TAPS);
    var sum = 0.0;
    for (var i = 0; i < RAY_TAPS; i++) {
        sum += textureSampleLevel(cloud_tex, smooth_sampler, in.uv + to * f32(i), 0.0).r;
    }
    return vec4(sum / f32(RAY_TAPS));
}

// Smooth 1D noise in -1..1.
fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let h = fract(sin(vec2(i, i + 1.0) * 127.1) * 43758.5453) * 2.0 - 1.0;
    return mix(h.x, h.y, f * f * (3.0 - 2.0 * f));
}

// How bright lightning's bolt is along `dir`, up to `scene` away.
fn bolt(dir: vec3<f32>, scene: f32) -> f32 {
    if g.bolt.w == 0.0 {
        return 0.0;
    }
    let b = g.bolt.xyz;
    let dxz = dir.xz;
    let l2 = dot(dxz, dxz);
    if l2 < 1e-6 {
        return 0.0;
    }
    // Where the ray passes the bolt's line, and at what height.
    let t = dot(b.xz, dxz) / l2;
    if t <= 0.0 || t > scene {
        return 0.0;
    }
    let y = dir.y * t;
    // (A little way up into the cloud: `CLOUD_BASE`.)
    let top = 5300.0 - g.cloud_cam.y;
    let h = (y - b.y) / (top - b.y);
    if h < 0.0 || h > 1.0 {
        return 0.0;
    }
    let s = g.bolt.w;
    let reach = (top - b.y) * 0.3;
    let jag = noise1(h * 7.0 + s) * 0.6 + noise1(h * 29.0 + s * 1.7) * 0.25 + noise1(h * 97.0 + s * 2.3) * 0.08;
    let side = normalize(vec2(-dxz.y, dxz.x));
    let e = abs(dot(dxz * t - b.xz, side) - jag * reach);
    let width = 20.0 + t * 0.0012;
    return exp(-e * e / (width * width)) * 4.0 + exp(-e / (width * 25.0)) * 0.2;
}

@fragment
fn fs_blend(in: Screen) -> @location(0) vec4<f32> {
    let clip = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let scene = scene_far(clip, textureLoad(depth_tex, vec2<i32>(in.at.xy), 0));
    // Between the four half-size pixels round this one, those that see as
    // far (half a pixel over: see `fs_soft`).
    let p = in.at.xy * 0.5 - 1.0;
    let c = vec2<i32>(floor(p));
    let f = p - floor(p);
    let last = vec2<i32>(textureDimensions(cloud_tex)) - 1;
    var sum = vec4(0.0);
    var weight = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2(i & 1, i >> 1u);
        let q = clamp(c + o, vec2(0), last);
        let near = mix(1.0 - f, f, vec2<f32>(o));
        let w = (near.x * near.y + 0.001) * alike(scene / FAR_UNIT, textureLoad(far_tex, q, 0).r);
        sum += textureLoad(cloud_tex, q, 0) * w;
        weight += w;
    }
    // None see as far (a twig against the sky): if it's near, unclouded.
    let known = max(smoothstep(0.0, 0.01, weight), smoothstep(2000.0, 8000.0, scene));
    let cloud = mix(vec4(0.0, 0.0, 0.0, 1.0), sum / max(weight, 1e-6), known);
    var col = cloud.rgb;
    var trans = cloud.a;

    let far = g.inv_view_proj * vec4(clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    // The sun's disc is many times as bright as white, but it blurs into
    // the cloud before it long before its light's gone.
    let disc = smoothstep(0.9987, 0.9991, dot(dir, normalize(g.sun_dir.xyz)));
    trans *= mix(1.0, trans * trans, disc);
    if layers.sun_at.z > 0.0 {
        // There's more lit air before what's further.
        let air = 1.0 - exp(-scene / 14000.0);
        let rays = textureSampleLevel(rays_tex, smooth_sampler, in.uv, 0.0).r;
        col += sun_colour() * rays * layers.sun_at.z * air;
    }
    // A snowstorm hides them.
    let clear = exp(-snowed_under(scene));
    col *= clear;
    trans = 1.0 - (1.0 - trans) * clear;
    col += vec3(0.8, 0.85, 1.0) * 5.0 * bolt(dir, scene) * min(g.weather.w * 3.0, 1.0);
    return vec4(col, 1.0 - trans);
}
