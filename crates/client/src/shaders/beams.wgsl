// The beams lamps throw in the air, and the lamps glaring at whom
// they point at (renderer/beams.rs). Each is a long narrow cone from its lamp,
// and what's seen of it is worked out along the ray through each pixel, up to
// where that meets the scene or the sea.
// (Its parts: shaders.rs.)

struct Beam {
    // Camera-relative, and how far it goes (units).
    at: vec4<f32>,
    // And how much wider it gets for each unit on.
    along: vec4<f32>,
    // Which of the lights that move about it is, whose map says what's in its
    // way; -1 if none.
    light: vec4<f32>,
};
@group(1) @binding(0) var<storage, read> beams: array<Beam>;
@group(2) @binding(0) var scene_depth: texture_depth_2d;

// How wide it is to begin with (units, to where a seventh of its brightness is
// left). Twice that is as far as it's looked for.
const NARROW = 7.0;
const EDGE = 1.7;
// How many times the ray is looked at in it.
const LOOKS = 10;
const LIGHT = vec3(1.0, 0.90, 0.68);

struct AirOut {
    @builtin(position) pos: vec4<f32>,
    // Where it is, camera-relative, and whose it is.
    @location(0) rel: vec3<f32>,
    @location(1) @interpolate(flat) i: u32,
};

// How much there is to see them by: all by night, and by day only in thick
// weather.
fn shown() -> f32 {
    let night = 1.0 - smoothstep(0.35, 0.8, g.sun.w);
    return max(night, 0.6 * smoothstep(0.15, 0.7, thick()));
}

// How thick the air is, 0 (clear) to 1: fog, mist by the sea, rain and snow.
fn thick() -> f32 {
    let fog = smoothstep(0.00004, 0.0006, g.sky.w);
    let wet = max(0.7 * g.weather.y, smoothstep(0.0, 0.001, g.wet.y));
    return clamp(fog + wet + 0.5 * smoothstep(0.0, 0.0006, g.shore.y), 0.0, 1.0);
}

// Two ways square to `a` and each other.
fn beside(a: vec3<f32>) -> mat2x3<f32> {
    let u = normalize(cross(a, select(vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0), abs(a.y) > 0.9)));
    return mat2x3(u, cross(a, u));
}

// A six-sided box round the cone: its sides, then its ends, all facing out.
// (What's drawn is the far side of it, which is there from inside, too.)
@vertex
fn vs_air(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> AirOut {
    let b = beams[i];
    var side = 0u;
    var far = false;
    if vi < 36u {
        let k = vi % 6u;
        side = vi / 6u + u32(k == 1u || k == 2u || k == 4u);
        far = k == 2u || k == 4u || k == 5u;
    } else {
        // Each end a fan of four.
        let k = (vi - 36u) % 12u;
        let tri = k / 3u;
        far = vi >= 48u;
        let on = select(3u - k % 3u, k % 3u, far);
        side = select(tri + on, 0u, k % 3u == 0u);
    }
    let round = f32(side % 6u) * TAU / 6.0;
    let s = select(0.0, b.at.w, far);
    // (The hexagon's flats are nearer than its corners.)
    let r = (NARROW + b.along.w * s) * EDGE * 1.16;
    let to = beside(b.along.xyz);
    var out: AirOut;
    out.rel = b.at.xyz + b.along.xyz * s + to * (vec2(cos(round), sin(round)) * r);
    out.pos = g.view_proj * vec4(out.rel, 1.0);
    if shown() <= 0.0 {
        out.pos = vec4(0.0, 0.0, -2.0, 1.0);
    }
    out.i = i;
    return out;
}

// How far (units) along `dir` the scene is at pixel `pix`, or the sea.
fn scene_off(pix: vec2<i32>, dir: vec3<f32>) -> f32 {
    let z = textureLoad(scene_depth, pix, 0);
    let ahead = vec3(g.view_proj[0].w, g.view_proj[1].w, g.view_proj[2].w);
    var off = view_depth(z) / max(dot(dir, ahead), 1e-3);
    if dir.y < 0.0 && g.shore.x < 0.0 {
        off = min(off, g.shore.x / dir.y);
    }
    return off;
}

// How far along a beam (units) all of it is in its map, however that's turned.
const MAPPED = 200.0;

// How much of beam `b` gets to `p`, `s` along it. Its map is a cone that begins
// at a point, past what's round the lamp, and the beam is wide from the start:
// what of it is beside the map by the lamp has nothing in its way.
fn reached(b: Beam, p: vec3<f32>, s: f32) -> f32 {
    if b.light.x < 0.0 {
        return 1.0;
    }
    let i = u32(b.light.x);
    if s < MAPPED {
        let to = p - g.seen_from[i].xyz;
        let along = g.seen_along[i];
        // (The map's a square: its corners are further out than this.)
        let ahead = dot(to, along.xyz);
        if length(to - along.xyz * ahead) >= along.w * ahead {
            return 1.0;
        }
    }
    return sight(i, p, -normalize(p - b.at.xyz));
}

@fragment
fn fs_air(in: AirOut) -> @location(0) vec4<f32> {
    let b = beams[in.i];
    let a = b.along.xyz;
    let c = b.at.xyz;
    let long = b.at.w;
    let widens = b.along.w;
    let dir = normalize(in.rel);
    // The ray's in the cone where (off its axis)² <= (its radius there)².
    let along = dot(dir, a);
    let foot = -dot(c, a);
    let k = widens * EDGE;
    let m = NARROW * EDGE + k * foot;
    let qa = 1.0 - along * along * (1.0 + k * k);
    let qb = along * dot(c, a) - dot(dir, c) - k * along * m;
    let qc = dot(c, c) - foot * foot - m * m;
    var near = 0.0;
    var far = scene_off(vec2<i32>(in.pos.xy), dir);
    if qa > 1e-7 {
        let d = qb * qb - qa * qc;
        if d <= 0.0 {
            discard;
        }
        near = max(near, (-qb - sqrt(d)) / qa);
        far = min(far, (-qb + sqrt(d)) / qa);
    }
    // And between its ends.
    if abs(along) > 1e-5 {
        let ends = vec2(-foot, long - foot) / along;
        near = max(near, min(ends.x, ends.y));
        far = min(far, max(ends.x, ends.y));
    }
    if far <= near {
        discard;
    }
    // Not all pixels at the same places, or it shows in rings.
    let jitter = fract(52.9829189 * fract(dot(floor(in.pos.xy), vec2(0.06711056, 0.00583715))));
    let step = (far - near) / f32(LOOKS);
    var sum = 0.0;
    for (var n = 0; n < LOOKS; n++) {
        let t = near + (f32(n) + jitter) * step;
        let p = dir * t - c;
        let s = max(dot(p, a), 0.0);
        let wide = NARROW + widens * s;
        let off2 = max(dot(p, p) - s * s, 0.0) / (wide * wide);
        // It thins as it widens, and is lost in the end.
        let left = 1.0 - s / long;
        let much = exp(-2.0 * off2) * NARROW / wide * exp(-3.0 * s / long) * left * left;
        sum += much * reached(b, dir * t, s);
    }
    // For how wide it is, as much whichever way it's looked through (but no
    // end of it along its middle).
    let much = 1.8 * (1.0 - exp(-sum * step / (3.2 * NARROW)));
    // What's in the air throws most of it on ahead.
    let ahead = 0.5 - 0.5 * dot(a, dir);
    let turned = 0.55 + 1.6 * pow(ahead, 6.0);
    let mid = dir * 0.5 * (near + far);
    let seen = sqrt(1.0 - haze(mid));
    let dim = 0.32 + 0.5 * thick();
    return vec4(LIGHT * much * turned * seen * dim * shown(), 0.0);
}

struct GlareOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) much: f32,
    // Where the lamp is on screen (pixels), how far (its view depth), and
    // how many pixels four units are there.
    @location(2) @interpolate(flat) lamp: vec4<f32>,
};

// The lamp itself, blinding for the moment it points here.
@vertex
fn vs_glare(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> GlareOut {
    var out: GlareOut;
    out.pos = vec4(0.0, 0.0, -2.0, 1.0);
    let b = beams[i];
    let far = length(b.at.xyz);
    let at_us = dot(b.along.xyz, -b.at.xyz / max(far, 1.0));
    // How strong a lamp it is, a lighthouse's being 1.
    let strong = sqrt(b.at.w / 9200.0);
    let clip = g.view_proj * vec4(b.at.xyz, 1.0);
    // (And a little of it from about anywhere before it, so that one far off
    // shows between times.)
    let much = (pow(max(at_us, 0.0), 90.0) + 0.05 * smoothstep(-0.4, 0.3, at_us)) * strong * shown() * (1.0 - haze(b.at.xyz));
    if much <= 0.004 || clip.w <= 1.0 {
        return out;
    }
    let middle = (clip.xy / clip.w * vec2(0.5, -0.5) + 0.5) * g.screen.xy;
    let pixel = clip.w * 2.0 / (g.screen.y * length(vec3(g.view_proj[0].y, g.view_proj[1].y, g.view_proj[2].y)));
    let half = max(70.0 / pixel, g.screen.y * 0.028) * strong;
    let corner = array(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0))[vi % 6u];
    out.pos = vec4(clip.xy + corner * half * 2.0 / g.screen.xy * clip.w, 0.5 * clip.w, clip.w);
    out.uv = corner;
    out.much = much;
    out.lamp = vec4(middle, clip.w, 4.0 / pixel);
    return out;
}

@fragment
fn fs_glare(in: GlareOut) -> @location(0) vec4<f32> {
    // Unless something's before it: how much of it shows, by a few places on
    // it. (What it stands in is nearer by a little, and far off the coarse
    // land it's on may be drawn over it.)
    var free = 0.0;
    for (var k = 0; k < 5; k++) {
        let to = array(vec2(0.0, 0.0), vec2(1.0, 0.3), vec2(-1.0, -0.3), vec2(0.3, -1.0), vec2(-0.3, 1.0))[k];
        let p = clamp(vec2<i32>(in.lamp.xy + to * in.lamp.w), vec2(0), vec2<i32>(g.screen.xy) - 1);
        free += 0.2 * f32(view_depth(textureLoad(scene_depth, p, 0)) > in.lamp.z * 0.97 - 25.0);
    }
    let d = length(in.uv);
    let much = 5.0 * exp(-d * d * 40.0) + 0.5 * exp(-d * d * 6.0) * max(1.0 - d, 0.0);
    return vec4(LIGHT * much * in.much * free * step(d, 1.0), 0.0);
}
