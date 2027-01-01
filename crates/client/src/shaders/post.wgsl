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
    // How much the picture's to look like an old video tape, 0 to 1, and the
    // time (seconds) for what moves in that.
    tape: f32,
    secs: f32,
    // How far the eye's used to the dark, 0 to 1.
    night: f32,
    // How many times as bright all looks to eyes not used to the light yet.
    seen: f32,
    // How bright the player has set it: 1 for as it is.
    bright: f32,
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

// `c` as an eye used to the dark sees it: where there's little light it
// hardly tells colours apart, and what it sees looks bluish. What's in
// lamplight keeps its colours. (After Kirk and O'Brien 2011.)
fn in_the_dark(c: vec3<f32>) -> vec3<f32> {
    let seen = dot(c, vec3(0.15, 0.6, 0.25));
    let faded = 0.5 * post.night * (1.0 - smoothstep(0.02, 0.2, seen));
    return mix(c, seen * vec3(0.55, 0.88, 1.9), faded);
}

// How bright the scene's shown for what it's drawn as: what sun, moon and
// lamps give was chosen by how it looks with this.
const SHOWN = 1.14;

// The scene with what glows round it, for the display.
fn finished(uv: vec2<f32>) -> vec3<f32> {
    // (Smoothly, as it may be drawn smaller than it's shown.)
    let bloom = textureSampleLevel(bloom_tex, smooth_sampler, uv, 0.0).rgb;
    return toned(as_set(post.seen * in_the_dark(max(look(uv), vec3(0.0)) * SHOWN + bloom * post.bloom)));
}

// `c` as bright as the player has it: what's dark changes most, and white
// stays white.
fn as_set(c: vec3<f32>) -> vec3<f32> {
    return c * pow(clamp(most(c), 1e-3, 1.0), 1.0 / post.bright - 1.0);
}

// Any number for a place, 0 to 1.
fn any(p: vec2<f32>) -> f32 {
    let q = fract(vec3(p.xyx) * 0.1031);
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

// How many lines a tape's picture has.
const TAPE_LINES = 480.0;

// The picture at `uv` as off an old video tape: the lines a little out of
// place, a band where it lost track wandering up now and then, the colours
// smeared to the right of where they belong, noise, and fewer of all shades.
// Nothing in it ever flashes all of the picture.
fn taped(uv: vec2<f32>) -> vec3<f32> {
    let much = post.tape;
    let line = floor(uv.y * TAPE_LINES);
    // (As many pictures a second as a film has.)
    let shot = floor(post.secs * 24.0) % 1024.0;
    let t = post.secs;
    // The band: `band` is 1 in the middle of it.
    let from_band = uv.y - (1.25 - fract(t * 0.07) * 1.9);
    let band = exp(-from_band * from_band * 1100.0);
    // And the lines at the very bottom, where the heads change over.
    let end = smoothstep(0.975, 1.0, uv.y);
    var aside = (any(vec2(line, shot)) - 0.5) * 0.0012;
    aside += 0.0011 * sin(uv.y * 7.0 + t * 1.7) * sin(t * 0.9);
    aside += band * (0.004 + 0.012 * any(vec2(floor(line / 3.0), shot + 7.0)));
    aside += end * (0.02 + 0.02 * any(vec2(line, shot + 3.0)));
    let at = vec2(uv.x + aside * much, uv.y);
    let sharp = finished(at);
    // The colour comes late, and blurred along the line.
    let step = 0.0034 * much;
    let late = (sharp + finished(at - vec2(step, 0.0)) + finished(at - vec2(2.0 * step, 0.0))
        + finished(at - vec2(3.2 * step, 0.0))) * 0.25;
    const GREY = vec3(0.299, 0.587, 0.114);
    let bright = dot(sharp, GREY);
    var c = max(vec3(bright) + (late - dot(late, GREY)) * 1.08, vec3(0.0));
    // Noise: grain (seen in the dark too), and white dashes in the band.
    let px = floor(vec2(uv.x * 640.0, line));
    let grain = any(px + vec2(shot * 3.1, shot * 7.7)) - 0.5;
    c += grain * (0.016 + 0.1 * sqrt(max(bright, 0.0)));
    let dash = any(vec2(floor(uv.x * 22.0 + any(vec2(line, shot)) * 9.0), line + shot * 13.0));
    c += smoothstep(0.93, 1.0, dash) * (0.4 * band + 0.25 * end);
    // The lines themselves, never quite black, and dimmer to the corners.
    c *= 0.95 + 0.09 * cos(uv.y * TAPE_LINES * 6.2831853);
    let off = uv - 0.5;
    c = c * (1.0 - 0.75 * dot(off, off)) + vec3(0.0035, 0.004, 0.006);
    return mix(sharp, max(c, vec3(0.0)), much);
}

@fragment
fn fs_tone(in: Screen) -> @location(0) vec4<f32> {
    if post.tape > 0.0 {
        return vec4(taped(in.uv), 1.0);
    }
    return vec4(finished(in.uv), 1.0);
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
