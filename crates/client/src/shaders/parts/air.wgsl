// The sky's colour along a direction, and what the air does to what's seen
// through it: fog, mist and blowing snow.

// What the light of the sky is tinted by in the realms.
fn realm_tint() -> vec3<f32> {
    return mix(mix(vec3(1.0), vec3(0.92, 0.88, 1.12), g.realm.x), vec3(1.25, 0.62, 0.42), g.realm.y);
}

// How much of the open sky there is by what's being drawn, 0 to 1, as
// `light_at` last found it. In a closed cave there's no daylight in the air to
// see things through, and no sky to mirror. As in the open until then.
var<private> open_here: f32 = 1.0;

// That, where sky light is `sky`: all of it from half way up, so only what's
// shut in is any darker for it. (In the realms there's light all round.)
fn opened(sky: f32) -> f32 {
    return max(smoothstep(0.0, 0.5, sky), min(g.realm.x + g.realm.y, 1.0));
}

// How much daylight there is in the air between the eye and camera-relative
// `rel`: all, if what's there is in the open. If it isn't, but the eye is, the
// last of the way there is dark, down a tunnel a long way of it: so it's
// little till well further off than one sees into a cave (`CAVE_AIR`), where
// most of the way is outside. But where much of what's there is `lost` anyway,
// as in a blizzard, that's in the first of the way, in the light.
const CAVE_AIR = vec2(1000.0, 9000.0);
fn lit_air(rel: vec3<f32>, lost: f32) -> f32 {
    let far = smoothstep(CAVE_AIR.x, CAVE_AIR.y, length(rel));
    return mix(g.shore.w * max(far, smoothstep(0.5, 1.0, lost)), 1.0, open_here);
}

// The sky seen along `dir`: paler and brighter at the horizon.
fn sky_along(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let horizon = mix(g.sky.rgb, vec3(1.0), 0.3 * (1.0 - g.sunset.w));
    let zenith = g.sky.rgb * vec3(0.55, 0.7, 1.0);
    return dusky(mix(horizon, zenith, sqrt(up)), dir) * open_here;
}

// The sky's colour `base` along `dir` with what a low sun does to it: red
// and gold over where it is, through rose to violet higher up; and away
// from it the rose band over the earth's own blue shadow.
fn dusky(base: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if g.sunset.w <= 0.0 {
        return base;
    }
    let up = clamp(dir.y, 0.0, 1.0);
    // Which way round from the sun, 1 to 0: neither, looking straight up.
    let level = max(length(dir.xz), 1e-4);
    let round = dot(dir.xz / level, normalize(g.sun_dir.xz)) * 0.5 * smoothstep(0.0, 0.5, level) + 0.5;
    let near = round * round * round;
    // All of it dimmer the further down the sun is.
    let bright = 0.16 + 0.84 * smoothstep(-0.24, 0.06, g.sun_dir.y);
    var warm = mix(vec3(1.25, 0.42, 0.05), vec3(1.02, 0.22, 0.10), smoothstep(0.0, 0.14, up));
    warm = mix(warm, vec3(0.50, 0.15, 0.32), smoothstep(0.10, 0.38, up));
    let cool = mix(vec3(0.20, 0.21, 0.36), vec3(0.52, 0.29, 0.38), smoothstep(0.02, 0.13, up));
    let off = (up - 0.1) / 0.16;
    let band = exp(-off * off) * (1.0 - near);
    var col = mix(base, cool * bright, 0.75 * band * g.sunset.w);
    col = mix(col, warm * bright, exp(-up * 2.8) * (0.10 + 0.90 * near) * g.sunset.w);
    return col;
}

// What far off things fade into, looking along `rel`.
fn haze_colour(rel: vec3<f32>) -> vec3<f32> {
    // (Under water it's the water, whatever the sky's like.)
    if g.water.w > 0.5 {
        return g.sky.rgb * max(g.shore.w, open_here);
    }
    if g.sunset.w <= 0.0 {
        return g.sky.rgb;
    }
    return dusky(g.sky.rgb, vec3(rel.x, 0.0, rel.z) / max(length(rel.xz), 1e-4));
}

// How high (units) over the sea the mist lies: it thins by e every so far.
const MIST_HEIGHT = 170.0;

// How much mist there is between the eye and camera-relative `rel`: it
// lies in valleys and over water, thinning with height, in drifting banks.
fn mist(rel: vec3<f32>) -> f32 {
    if g.shore.y <= 0.0 {
        return 0.0;
    }
    // Its density integrated along the way there.
    let eye = max(-g.shore.x, 0.0) / MIST_HEIGHT;
    let there = max(rel.y - g.shore.x, 0.0) / MIST_HEIGHT;
    let rise = there - eye;
    var mean = exp(-0.5 * (eye + there));
    if abs(rise) > 0.02 {
        mean = (exp(-eye) - exp(-there)) / rise;
    }
    let p = (rel.xz + g.water.yz) * (TAU / WAVE_PERIOD);
    let t = 0.02 * g.water.x;
    // (Bent about, or from above their crests would cross in a grid. Whole
    // turns in WAVE_PERIOD.)
    let q = p + 0.13 * vec2(
        sin(dot(p, vec2(2.0, 5.0)) + 0.6 * t + 1.6 * sin(dot(p, vec2(-4.0, 1.0)))),
        sin(dot(p, vec2(-5.0, 3.0)) - 0.5 * t + 1.8 * sin(dot(p, vec2(1.0, 4.0)) + 2.0)),
    );
    let banks = 1.0 + 0.3 * sin(dot(q, vec2(3.0, 5.0)) + t)
        + 0.24 * sin(dot(q, vec2(-7.0, 4.0)) - 1.4 * t)
        + 0.16 * sin(dot(q, vec2(9.0, 13.0)) + 1.7 * t + 2.0 * sin(dot(q, vec2(-6.0, 5.0))));
    return g.shore.y * length(rel) * mean * banks;
}

// What share of what's at camera-relative `rel` is lost in fog and mist.
// (It's the light in them that hides it: there's none in the dark. Water
// is murky all the same, and `haze_colour` dark.)
fn haze(rel: vec3<f32>) -> f32 {
    // (From space, only what's down in the air again.)
    let down = g.beyond.x * max(-rel.y - 12000.0, 0.0) / 16000.0;
    let lost = 1.0 - exp(-length(rel) * g.sky.w - mist(rel) - snowed_under(length(rel)) - down);
    return lost * select(lit_air(rel, lost), 1.0, g.water.w > 0.5);
}

// How much blowing snow there is over the first `far` units. (Not in one's
// face, or rooms would be full of it.)
fn snowed_under(far: f32) -> f32 {
    return max(far - 120.0, 0.0) * g.wet.y;
}

// How far (units) one looks through mist and snow at the sky, and at what's in
// it: they lie low, and the clouds are over them.
const SKY_AIR = 9000.0;

// The distance fog over colour `col` at camera-relative `rel`.
fn fogged(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, haze_colour(rel), fog);
}

// The same over something that glows: it shows through fog further than
// what's lit does, but far off it's lost in it too.
fn fogged_glow(col: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let fog = haze(rel);
    return mix(col, haze_colour(rel), fog * fog);
}
