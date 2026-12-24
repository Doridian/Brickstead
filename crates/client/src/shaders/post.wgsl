// What's done with the finished scene, which is drawn in linear light with
// no upper limit: what's very bright bleeds into what's round it (bloom),
// everything is brought into what the display can show (`fs_tone`), and
// with the overlay and menus drawn over that, it goes out to the window
// (`fs_sdr` and the rest).

struct Post {
    // How bright the display goes, in times plain white: 1 for an ordinary
    // one, more in HDR.
    peak: f32,
    // What the window takes plain white to be written as.
    white: f32,
    // How much of the bloom is added.
    bloom: f32,
    unused: f32,
};

@group(0) @binding(0) var from_tex: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> post: Post;
@group(0) @binding(3) var bloom_tex: texture_2d<f32>;

struct Screen {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4(uv * 2.0 - 1.0, 0.0, 1.0), vec2(uv.x, 1.0 - uv.y));
}

fn look(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(from_tex, smooth_sampler, uv, 0.0).rgb;
}

fn most(c: vec3<f32>) -> f32 {
    return max(c.r, max(c.g, c.b));
}

// How bright (in plain whites) something has to be to bleed: what's lit by
// the sun at its brightest hardly does, what glows does.
const BLEEDS_FROM = 1.2;
// The most of it taken from one pixel, so a speck of sun on a wave doesn't
// flash.
const BLEEDS_MOST = 12.0;

fn bleeds(uv: vec2<f32>) -> vec4<f32> {
    let c = min(max(look(uv), vec3(0.0)), vec3(64.0));
    let m = most(c);
    let over = min(max(m - BLEEDS_FROM, 0.0), BLEEDS_MOST);
    // Weighed down the brighter it is: specks twinkle otherwise.
    return vec4(c * (over / max(m, 1e-4)), 1.0) / (1.0 + over);
}

// The scene to half its size, only what bleeds.
@fragment
fn fs_bright(in: Screen) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(from_tex));
    let s = bleeds(in.uv + px * vec2(-1.0, -1.0)) + bleeds(in.uv + px * vec2(1.0, -1.0))
        + bleeds(in.uv + px * vec2(-1.0, 1.0)) + bleeds(in.uv + px * vec2(1.0, 1.0));
    return vec4(s.rgb / s.a, 1.0);
}

// Half the size again, smoothly.
@fragment
fn fs_down(in: Screen) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(from_tex));
    var near = vec3(0.0);
    var far = vec3(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = vec2(f32(i), f32(j));
            // (1 2 1; 2 4 2; 1 2 1) of the ones two pixels off.
            let w = (2.0 - abs(o.x)) * (2.0 - abs(o.y)) / 16.0;
            far += look(in.uv + px * o * 2.0) * w;
        }
    }
    near = look(in.uv + px * vec2(-1.0, -1.0)) + look(in.uv + px * vec2(1.0, -1.0))
        + look(in.uv + px * vec2(-1.0, 1.0)) + look(in.uv + px * vec2(1.0, 1.0));
    return vec4(far * 0.5 + near * 0.125, 1.0);
}

// Back up to twice the size, added to what's there.
@fragment
fn fs_up(in: Screen) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(from_tex));
    var c = vec3(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = vec2(f32(i), f32(j));
            c += look(in.uv + px * o) * (2.0 - abs(o.x)) * (2.0 - abs(o.y)) / 16.0;
        }
    }
    return vec4(c, 1.0);
}

// `v` rolled off to the most the display shows, from four fifths of it.
fn rolled(v: vec4<f32>) -> vec4<f32> {
    let knee = 0.8 * post.peak;
    let room = post.peak - knee;
    let over = max(v - knee, vec4(0.0));
    return min(v, vec4(knee)) + room * over / (over + room);
}

// Colour `c` within what the display shows. Rolling off each channel by
// itself turns what's far too bright towards yellow and white, as fire goes;
// keeping its hue keeps it a colour. Half of each.
fn toned(c: vec3<f32>) -> vec3<f32> {
    let m = most(c);
    let r = rolled(vec4(c, m));
    return mix(c * (r.w / max(m, 1e-4)), r.rgb, 0.5);
}

@fragment
fn fs_tone(in: Screen) -> @location(0) vec4<f32> {
    // (Smoothly, as it may be drawn smaller than it's shown.)
    let c = look(in.uv);
    let bloom = textureSampleLevel(bloom_tex, smooth_sampler, in.uv, 0.0).rgb;
    return vec4(toned(max(c, vec3(0.0)) + bloom * post.bloom), 1.0);
}

// To an sRGB surface, which does the encoding itself.
@fragment
fn fs_sdr(in: Screen) -> @location(0) vec4<f32> {
    return vec4(textureLoad(from_tex, vec2<i32>(in.at.xy), 0).rgb, 1.0);
}

// To an HDR one that takes linear light (scRGB).
@fragment
fn fs_linear(in: Screen) -> @location(0) vec4<f32> {
    return vec4(textureLoad(from_tex, vec2<i32>(in.at.xy), 0).rgb * post.white, 1.0);
}

// To one that takes sRGB's encoding carried on past white (browsers).
@fragment
fn fs_encoded(in: Screen) -> @location(0) vec4<f32> {
    let c = max(textureLoad(from_tex, vec2<i32>(in.at.xy), 0).rgb * post.white, vec3(0.0));
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
    return vec4(select(high, low, c <= vec3(0.0031308)), 1.0);
}
