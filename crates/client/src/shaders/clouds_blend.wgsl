// The clouds over the scene, after clouds.wgsl has found them at a part of
// its size: smoothed (`fs_soft`), the sun's rays drawn out from the gaps
// (`fs_gaps`, `fs_rays`), and all of it laid over the scene (`fs_blend`),
// and once more over water (`fs_over_water`). (Its parts: shaders.rs.)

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
    let far = textureSampleLevel(far_tex, smooth_sampler, uv, 0.0).r;
    // (Snow hides the sky's clouds, but lets no more sun through for it.)
    let sky = step(0.9 * SKY_FAR / FAR_UNIT, far) * exp(-snowed_under(SKY_AIR));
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

@fragment
fn fs_blend(in: Screen) -> @location(0) vec4<f32> {
    return laid_over(in);
}

// Water's drawn after the clouds, to have them behind it and mirrored in
// it: so what's before it is laid over it again.
@fragment
fn fs_over_water(in: Screen) -> @location(0) vec4<f32> {
    // (There's nothing much between its surface and its bed.)
    // (Where there's none, all shows; the furthest is as far as `r` goes.)
    let near = textureLoad(water_near, vec2<i32>(in.at.xy), 0);
    if near.r > 65000.0 && near.g > 0.999 {
        discard;
    }
    // A wave that stands before the sky or a hill far behind it has the
    // clouds along the way there behind it, too, unless one's up among them.
    let depth = textureLoad(depth_tex, vec2<i32>(in.at.xy), 0);
    let clip = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let behind = scene_far(clip, depth) - near.r;
    if near.r < 65000.0 && g.cloud_cam.y < CLOUD_BASE && behind > 4000.0 {
        discard;
    }
    return laid_over(in);
}

fn laid_over(in: Screen) -> vec4<f32> {
    let clip = vec2(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let scene = scene_far(clip, textureLoad(depth_tex, vec2<i32>(in.at.xy), 0));
    // Between the four of their pixels round this one, those that see as
    // far (half a pixel over: see `fs_soft`).
    let p = in.at.xy / layers.map.z - 1.0;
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
    let cloud = mix(vec4(0.0, 0.0, 0.0, 1.0), sum / max(weight, 1e-20), known);
    var col = cloud.rgb;
    var trans = cloud.a;

    let far = g.inv_view_proj * vec4(clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    // The sun's disc is many times as bright as white, but its edge blurs
    // into the cloud before it long before its light's gone. Of what's
    // there, only the sun's share fades sooner: the sky before it is as
    // bright as beside it, or it'd be a hole in the cloud. (The disc as in
    // sky.wgsl's `fs_main`.)
    let sun = normalize(g.sun_dir.xyz);
    let s = dot(dir, sun);
    let low = smoothstep(-0.05, 0.3, sun.y);
    let disc = smoothstep(0.99885, 0.9991, s) * mix(2.9, 10.8, low) * smoothstep(-0.004, 0.004, dir.y);
    let grey = vec3(0.3, 0.5, 0.2);
    let bright = disc * dot(g.sunset.rgb, grey);
    let share = bright / (bright + dot(g.sky.rgb + 0.55 * g.sunset.rgb, grey));
    let t2 = trans * trans;
    // What's lost of it lights up the cloud round it.
    if scene >= 0.9 * SKY_FAR && s > 0.9 {
        col += sun_colour() * smoothstep(-0.05, 0.1, sun.y) * 1.8 * trans * (1.0 - trans) * pow(s, 260.0);
    }
    trans = mix(trans, t2 * t2 * t2, share);
    if layers.sun_at.z > 0.0 {
        // There's more lit air before what's further.
        let air = 1.0 - exp(-scene / 14000.0);
        let rays = textureSampleLevel(rays_tex, smooth_sampler, in.uv, 0.0).r;
        // (Snow hides these too; the clouds have it in them already.)
        col += sun_colour() * rays * layers.sun_at.z * air * exp(-snowed_under(min(scene, SKY_AIR)));
    }
    return vec4(col, 1.0 - trans);
}
