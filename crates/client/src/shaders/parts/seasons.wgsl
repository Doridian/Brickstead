// The time of year on what's drawn (`seasons.rs`): leaves and turf turn,
// wither, and come back with blossom, and snow lies on what's under the open
// sky, where the climate has it.

const EVERGREEN_FROM = -0.27;

// How warm the climate is at camera-relative `xz` (`biome::temperature`).
fn warmth_at(xz: vec2<f32>) -> f32 {
    let p = clamp((xz - g.climes.xy) / g.climes.z, vec2(0.0), vec2(6.999));
    let c = vec2<u32>(p);
    let t = fract(p);
    let k = c.y * 8u + c.x;
    let at = array(k, k + 1u, k + 8u, k + 9u);
    var v = array<f32, 4>();
    for (var i = 0u; i < 4u; i += 1u) {
        v[i] = g.warmth[at[i] / 4u][at[i] % 4u];
    }
    return mix(mix(v[0], v[1], t.x), mix(v[2], v[3], t.x), t.y);
}

// The colour `base`, of finish `kind`, of leaves or turf at `rel`, as it is
// at this time of year.
fn grown(base: vec3<f32>, kind: u32, rel: vec3<f32>) -> vec3<f32> {
    if (kind != LEAF && kind != TURF) || g.climes.w < 0.5 || dot(g.year.yzw, vec3(1.0)) <= 0.0 {
        return base;
    }
    // Only what's green (not magical woods, nor what's always in autumn).
    let green = smoothstep(1.05, 1.5, base.g / max(max(base.r, base.b), 1e-3)) * (1.0 - g.realm.x);
    let warm = warmth_at(rel.xz);
    // None of it in the hot lands; and in the cold ones trees are pines.
    let does = green * smoothstep(0.17, 0.07, warm) * smoothstep(EVERGREEN_FROM, -0.15, warm);
    if does <= 0.0 {
        return base;
    }
    let xz = rel.xz + g.water.yz;
    // About as wide as a tree: each has its own time and its own colour.
    let own = tiled_noise(xz, 53.0);
    let hue = tiled_noise(xz + vec2(977.0, 331.0), 67.0);
    let lum = dot(base, vec3(0.3, 0.6, 0.1));
    if kind == TURF {
        let straw = vec3(1.55, 1.25, 0.5) * lum;
        let dull = vec3(1.15, 1.0, 0.6) * lum;
        let dry = mix(straw, dull, g.year.z);
        return mix(base, dry, does * g.year.y * (0.45 + 0.35 * own));
    }
    // Some never turn.
    let turns = does * smoothstep(0.75 * own, 0.75 * own + 0.25, g.year.y) * smoothstep(0.92, 0.84, hue);
    // Yellow, orange or red.
    let bright = 0.6 + 4.0 * lum;
    var turned = mix(vec3(0.62, 0.36, 0.03), vec3(0.62, 0.17, 0.02), smoothstep(0.3, 0.5, hue));
    turned = mix(turned, vec3(0.42, 0.04, 0.02), smoothstep(0.58, 0.72, hue)) * bright;
    let brown = vec3(0.17, 0.105, 0.06) * bright;
    var c = mix(base, mix(turned, brown, g.year.z), turns);
    // A few of them blossom.
    let blooms = does * g.year.w * smoothstep(0.62, 0.7, own);
    c = mix(c, mix(vec3(0.85, 0.5, 0.6), vec3(0.85, 0.8, 0.8), smoothstep(0.4, 0.6, hue)), 0.85 * blooms);
    return c;
}

// How much snow there is on a face `flat_n` at `rel` in light `sky` (0 to
// 1): on what's drawn as part of the land (`side`), and faces up.
fn snow_lying(rel: vec3<f32>, flat_n: vec3<f32>, sky: f32, side: f32) -> f32 {
    if g.year.x <= 0.0 || side == 0.0 || g.climes.w < 0.5 || flat_n.y < 0.2 {
        return 0.0;
    }
    let warm = warmth_at(rel.xz);
    // As `season::colder` and `weather::snow` have it.
    let cold = smoothstep(-0.1, -0.26, warm - 0.34 * g.year.x * smoothstep(0.17, 0.05, warm));
    if cold <= 0.0 {
        return 0.0;
    }
    // It comes and goes in patches.
    let xz = rel.xz + g.water.yz;
    let patchy = 0.6 * tiled_noise(xz, 191.0) + 0.4 * tiled_noise(xz, 61.0);
    let lies = smoothstep(0.75 * patchy, 0.75 * patchy + 0.22, cold);
    return lies * smoothstep(0.2, 0.6, flat_n.y) * smoothstep(0.55, 0.85, sky) * (1.0 - g.realm.x) * (1.0 - g.realm.y);
}

// The finish `skin` with as much snow (`lies`) on it.
fn snowed_skin(skin: Skin, lies: f32) -> Skin {
    var s = skin;
    s.slope *= 1.0 - 0.8 * lies;
    s.tone = mix(s.tone, 1.0, lies);
    s.gloss *= 1.0 - lies;
    s.mirror *= 1.0 - lies;
    s.metal *= 1.0 - lies;
    s.glitter *= 1.0 - lies;
    s.snow = max(s.snow, lies);
    return s;
}

// The palette's snow (`colour::SNOW`).
const SNOW_COLOUR = 25u;
