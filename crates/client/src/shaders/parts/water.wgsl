// Water's surface up close: its small waves, what they do to light, rain
// on it and on the ground, and the film the sea washes up its beaches with
// (`swash`), which is drawn as the water itself is.

// Light scattered back out of deep water.
const WATER_DEEP = vec3(0.015, 0.09, 0.13);

// As that's here: greener in a warm ocean, dark and grey in a cold one.
fn water_deep() -> vec3<f32> {
    let warm = g.lod_fade.w;
    let other = select(vec3(0.016, 0.050, 0.072), vec3(0.008, 0.150, 0.165), warm > 0.0);
    return mix(WATER_DEEP, other, abs(warm));
}

// The surface's slope (d height / dx, d height / dz) at world `xz`, for a
// pixel that covers `footprint` units.
fn wave_slope(xz: vec2<f32>, t: f32, footprint: f32) -> vec2<f32> {
    // (wave numbers in whole periods, slope amplitude).
    var waves = array<vec3<f32>, 12>(
        vec3(23.0, -11.0, 0.06),
        vec3(-17.0, 29.0, 0.05),
        vec3(47.0, 31.0, 0.045),
        vec3(-61.0, 73.0, 0.04),
        vec3(97.0, -83.0, 0.035),
        vec3(-131.0, -149.0, 0.035),
        vec3(181.0, 67.0, 0.03),
        vec3(-211.0, 193.0, 0.03),
        vec3(293.0, -241.0, 0.025),
        vec3(-353.0, -317.0, 0.025),
        vec3(463.0, 151.0, 0.02),
        vec3(-547.0, 499.0, 0.02),
    );
    var slope = vec2(0.0);
    // Pushed about, so that from high up, where only the longest are left,
    // their crests don't cross in a grid. (Whole turns in WAVE_PERIOD.)
    let p = xz * (TAU / WAVE_PERIOD);
    let bent = xz + 46.0 * vec2(
        sin(dot(p, vec2(3.0, 11.0)) + 1.7 * sin(dot(p, vec2(7.0, -4.0)))),
        sin(dot(p, vec2(-10.0, 5.0)) + 1.9 * sin(dot(p, vec2(3.0, 8.0)) + 2.0)),
    );
    // And the longest are lost sooner.
    let calm = 1.0 - 0.7 * smoothstep(4.0, 30.0, footprint);
    for (var i = 0; i < 12; i++) {
        let k = waves[i].xy * (TAU / WAVE_PERIOD);
        let kl = length(k);
        // Gone before a wave is under about three pixels long.
        let fade = clamp((TAU / kl / footprint - 3.0) / 4.0, 0.0, 1.0);
        // Deep-water waves: speed from their length (gravity toned down
        // for toy-sized water).
        let omega = sqrt(500.0 * kl);
        // Sharper crests than a sine: a touch of the second harmonic.
        let ph = dot(k, bent) - omega * t;
        let shape = cos(ph) + 0.3 * cos(2.0 * ph + 1.0);
        slope += calm * fade * waves[i].z * (k / kl) * shape;
    }
    return slope;
}

// The sun in water whose waves reflect it towards the eye along `refl`, at
// `xz` (wrapped world units) for a pixel `footprint` units across. Where
// waves are too fine to draw one by one, it's spread as they all together
// spread it, broken up into sparkles.
fn sun_on_water(refl: vec3<f32>, xz: vec2<f32>, footprint: f32) -> vec3<f32> {
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let towards = max(dot(refl, sun_dir), 0.0);
    let far = smoothstep(2.5, 14.0, footprint);
    var glint = pow(towards, 900.0) * 10.0 * (1.0 - far) + pow(towards, 60.0) * 0.2;
    if far > 0.0 && towards > 0.8 {
        // (Drifting, two sizes of them.)
        let t = g.water.x * 6.4;
        let a = tiled_noise(xz + vec2(t, 0.4 * t), 480.0);
        let b = tiled_noise(xz - vec2(0.5 * t, t), 190.0);
        let bits = smoothstep(0.35, 0.95, 0.5 * a + 0.5 * b) * 2.2;
        // (Evened out again once they're finer than a pixel.)
        glint += far * pow(towards, 140.0) * 1.5 * mix(bits, 0.75, smoothstep(12.0, 45.0, footprint));
    }
    return glint * length(g.sun.xyz) * g.sunset.rgb;
}

// Rings spreading from where something disturbed the water.
fn ripple_slope(rel_xz: vec2<f32>) -> vec2<f32> {
    var slope = vec2(0.0);
    for (var i = 0; i < 16; i++) {
        let r = g.ripples[i];
        if r.w <= 0.0 {
            continue;
        }
        let d = rel_xz - r.xy;
        let dist = max(length(d), 1e-3);
        let front = 90.0 * r.z;
        let width = 12.0 + 20.0 * r.z;
        let band = exp(-pow((dist - front) / width, 2.0));
        let amp = r.w * exp(-1.3 * r.z) * band / (1.0 + dist * 0.01);
        slope += (d / dist) * amp * 0.35 * cos(TAU * (dist - front) / 22.0);
    }
    return slope;
}

// The slope raindrops landing give water at `xz` (wrapped world units):
// rings running out from where each hit. `footprint`: units a pixel
// covers.
fn drop_rings(xz: vec2<f32>, footprint: f32) -> vec2<f32> {
    let seen = 1.0 - smoothstep(0.7, 3.5, footprint);
    if seen <= 0.0 {
        return vec2(0.0);
    }
    var slope = vec2(0.0);
    // Squares with a drop in each, over and over; three lots of them. (Whole
    // numbers of squares in WAVE_PERIOD and of drops in CLOCK.)
    var many = array<vec2<f32>, 3>(vec2(256.0, 1700.0), vec2(200.0, 1300.0), vec2(320.0, 2100.0));
    for (var i = 0; i < 3; i++) {
        let n = many[i].x;
        let side = WAVE_PERIOD / n;
        let p = xz / side + f32(i) * 0.37;
        let cell = floor(p);
        let id = cell - n * floor(cell / n) + f32(i) * 331.0;
        let beat = g.water.x * many[i].y / CLOCK + cell_hash(id);
        let turn = floor(beat);
        let age = beat - turn;
        let at = vec2(cell_hash(id + vec2(turn, 17.0)), cell_hash(id + vec2(29.0, turn)));
        let off = (p - cell - (0.36 + 0.28 * at)) * side;
        let d = max(length(off), 1e-3);
        let front = age * 0.36 * side;
        let ring = (d - front) / 1.5;
        slope += off / d * sin(ring * 2.2) * exp(-ring * ring) * (1.0 - age) * (1.0 - age);
    }
    return slope * seen;
}

// How much `flat_n` at `rel` in light `sky` (0 to 1) is wet by rain (x),
// and stands under a puddle (y).
fn wetness(rel: vec3<f32>, flat_n: vec3<f32>, sky: f32) -> vec2<f32> {
    // Only out in the open, and little under overhangs.
    // Walls get some of what runs down and blows against them, also where
    // they see only part of the sky.
    let up = smoothstep(0.1, 0.7, flat_n.y);
    let open = mix(smoothstep(0.3, 0.75, sky), smoothstep(0.8, 0.98, sky), up);
    let out = g.wet.x * open * mix(0.14 * smoothstep(-0.5, -0.1, flat_n.y), 1.0, up);
    if out <= 0.0 {
        return vec2(0.0);
    }
    var pool = 0.0;
    if flat_n.y > 0.95 {
        let xz = rel.xz + g.water.yz;
        let low = 0.62 * tiled_noise(xz, 71.0) + 0.38 * tiled_noise(xz, 233.0);
        pool = smoothstep(0.0, 0.07, low - mix(0.8, 0.6, out)) * out;
    }
    return vec2(out, pool);
}

// As `wetness`, of a floor indoors that never quite dries. (`puddle` in
// damp.rs says the same, for how it sounds.)
fn dampness(rel: vec3<f32>) -> vec2<f32> {
    let xz = rel.xz + g.water.yz;
    let low = 0.62 * tiled_noise(xz, 163.0) + 0.38 * tiled_noise(xz, 487.0);
    return vec2(0.35 + 0.65 * smoothstep(0.34, 0.5, low), smoothstep(0.5, 0.54, low));
}

// Land by the sea, lit colour `lit` (before fog) at camera-relative
// `rel` facing `n`, as the sea washes over it: up to where it reaches now
// under a film of water drawn as the water itself is (the same waves,
// sky and sun reflected, absorbed over its depth), foam along its edge,
// and wet (darker) up to where it reaches at most. Streamed terrain only
// (`side` 1), not what floats or moves. `footprint`: units a pixel covers.
fn swash(lit: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, side: f32, footprint: f32) -> vec3<f32> {
    if side < 0.5 {
        return lit;
    }
    let m = shore_at(rel.xz);
    if m <= 0.0 {
        return lit;
    }
    let reach = SURGE;
    let above = rel.y - g.shore.x;
    // Only round the sea's level: deeper down the sea itself covers it.
    if above > reach + 2.0 || above < -reach - 6.0 {
        return lit;
    }
    let depth = surge(rel.xz, 0.0) - above;
    let xz = rel.xz + g.water.yz;
    var c = lit * (1.0 - 0.3 * m * (1.0 - smoothstep(reach - 1.0, reach + 2.0, above)));
    let film = smoothstep(-0.3, 0.3, depth) * m * (1.0 - smoothstep(reach, reach + 6.0, -above));
    if film > 0.0 {
        let to_eye = normalize(-rel);
        let s = ripple_slope(rel.xz) + wave_slope(xz, g.water.x, footprint);
        let wn = normalize(vec3(-s.x, 1.0, -s.y));
        let cos_v = clamp(dot(wn, to_eye), 0.0, 1.0);
        let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
        let refl = reflect(-to_eye, wn);
        let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
        let towards = max(dot(refl, sun_dir), 0.0);
        let glint = (pow(towards, 900.0) * 10.0 + pow(towards, 60.0) * 0.2) * length(g.sun.xyz)
            * sunlight(rel, vec3(0.0, 1.0, 0.0));
        // Through the film to the land, along the view.
        let thick = max(depth, 0.0) / max(abs(to_eye.y), 0.15);
        let through = min(exp(-thick / WATER_CLEAR), SHALLOW);
        let body = c * through + water_deep() * (g.sun.w * 1.5) * (1.0 - through);
        c = mix(c, body * (1.0 - fresnel) + sky_along(refl) * fresnel + glint * g.sunset.rgb, film);
    }
    // Foam along its edge, on what faces up.
    let froth = (1.0 - smoothstep(0.0, 1.2, abs(depth - 0.5))) * m * smoothstep(0.5, 0.9, n.y)
        * smoothstep(0.4, 0.75, foam_noise(xz * 0.15 + vec2(0.0, 0.4 * g.water.x)) * 0.6 + foam_noise(xz * 0.6) * 0.4);
    return mix(c, vec3(0.9) * (g.sun.w + 0.3), froth * 0.6);
}
