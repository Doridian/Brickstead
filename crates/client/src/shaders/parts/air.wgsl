// The sky's colour along a direction, and what the air does to what's seen
// through it: fog, mist and blowing snow.

// What the light of the sky is tinted by in the realms.
fn realm_tint() -> vec3<f32> {
    return mix(mix(vec3(1.0), vec3(0.92, 0.88, 1.12), g.realm.x), vec3(1.25, 0.62, 0.42), g.realm.y);
}

// The sky seen along `dir`: paler and brighter at the horizon.
fn sky_along(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let horizon = mix(g.sky.rgb, vec3(1.0), 0.3 * (1.0 - g.sunset.w));
    let zenith = g.sky.rgb * vec3(0.55, 0.7, 1.0);
    return dusky(mix(horizon, zenith, sqrt(up)), dir);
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
    if g.sunset.w <= 0.0 || g.water.w > 0.5 {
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
fn haze(rel: vec3<f32>) -> f32 {
    return 1.0 - exp(-length(rel) * g.sky.w - mist(rel) - snowed_under(length(rel)));
}

// How much blowing snow there is over the first `far` units. (Not in one's
// face, or rooms would be full of it.)
fn snowed_under(far: f32) -> f32 {
    return max(far - 120.0, 0.0) * g.wet.y;
}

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
