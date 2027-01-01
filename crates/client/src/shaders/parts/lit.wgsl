// Bricks' surfaces, lit.

// Simple sun + sky lighting with distance fog. `rel` is camera-relative.
// `light`: sky, lamp and crystal light there (see `light_at`). Sunlight
// needs an open sky as well as the shadow map's say-so, which doesn't reach
// far, so caves stay dark at any distance.
fn shade(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>) -> vec3<f32> {
    return fogged(lit_colour(base, n, rel, light), rel);
}

// What snow has over other ground: light from the sky and off the snow round
// it, bluer in its shade, and crystals that catch the sun or the moon.
fn snow_light(rel: vec3<f32>, n: vec3<f32>, flat_n: vec3<f32>, sky: f32, sun: f32, round: f32) -> vec3<f32> {
    let up = clamp(g.sun.y, 0.0, 1.0) * length(g.sun.xyz);
    // The less a face sees of the sky, the more it does of the ground.
    let side = 0.5 - 0.5 * flat_n.y;
    let bounced = (0.10 + 0.34 * side) * round * round * (g.sun.w * vec3(0.82, 0.93, 1.12) + 0.45 * up * g.shine.rgb * sky);
    let dist = length(rel);
    let near = 1.0 - smoothstep(250.0, 700.0, dist);
    if near <= 0.0 || sky < 0.5 {
        return bounced;
    }
    // Specks the size of a pixel or so, each facing some way of its own:
    // lit when that's half way between the eye and the light.
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let size = exp2(ceil(log2(max(dist * 0.0035, 0.35))));
    // (From just under the surface: faces lie on the grid's lines.)
    let c = floor((at - 0.12 * flat_n) / size);
    let h = lump(c);
    let k = vec3(h, lump(c + 57.0), lump(c + 131.0)) - 0.5;
    let own = normalize(n + 1.5 * k);
    let lit = select(g.moon.xyz * 0.3, normalize(g.sun_dir.xyz), g.sun_dir.y > 0.0);
    let half_way = normalize(normalize(lit) - rel / max(dist, 1e-3));
    let strength = select(0.35 * g.moon.w, 2.6 * sun * length(g.sun.xyz), g.sun_dir.y > 0.0);
    return bounced + vec3(strength * near) * smoothstep(0.965, 0.995, dot(own, half_way));
}

// What ore throws back: all its metal shines, brightest where its relief
// (`n`) is tipped half way between the eye and a light.
fn ore_shine(rel: vec3<f32>, n: vec3<f32>, glow: vec3<f32>, held: vec3<f32>, sky: f32, sun: f32) -> vec3<f32> {
    let dist = length(rel);
    let near = 1.0 - smoothstep(900.0, 2200.0, dist);
    if near <= 0.0 {
        return vec3(0.0);
    }
    let eye = -rel / max(dist, 1e-3);
    // (What light there is about whoever's looking shows it too.)
    let facing = max(dot(n, eye), 0.0);
    var c = (0.03 * facing + 0.14 * pow(facing, 24.0)) * min(vec3(opened(sky)) + 2.0 * glow + 3.0 * held, vec3(1.0));
    let sure = length(round_lamps);
    if sure > 0.01 {
        let half_way = normalize(round_lamps / sure + eye);
        c += 1.6 * glow * pow(max(dot(n, half_way), 0.0), 30.0);
    }
    if sun > 0.0 {
        let half_way = normalize(shines_from() + eye);
        c += 1.8 * sun * g.shine.rgb * pow(max(dot(n, half_way), 0.0), 40.0);
    }
    return c * near;
}

// How much of the sky a surface facing `n` sees, of what there is of it round
// here (`round_sky`): 1 is what one on its side has in the open. What's kept
// is which way the sky is and how narrow, which alone would light what faces
// away from a window nearly as much as what faces it. For a round patch of
// sky the next term follows from those; in the open it's 0. (From ZH3, Roughton
// and others 2024, with the patch's own term in place of their fitted one.)
fn sky_seen(n: vec3<f32>) -> f32 {
    let narrow = length(round_sky.xyz);
    let c = dot(round_sky.xyz, n) / max(narrow, 1e-3);
    return max(1.0 + 2.0 * narrow * c + 1.25 * narrow * (2.0 * narrow - 1.0) * (1.5 * c * c - 0.5), 0.0);
}

// How much light off bricks counts for.
const BOUNCE = 1.8;

// The colour `base`, of finish `s`, lit: `n` is the way it faces with its
// relief, `flat_n` without, which is what shadows go by.
// Whether a damp floor's puddles may stand on it: not on pieces of odd shapes
// (free.wgsl). A slide's floor would look as if water stood in it.
var<private> holds_puddles: f32 = 1.0;

fn lit_surface(dry: vec3<f32>, dry_n: vec3<f32>, flat_n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>, skin: Skin) -> vec3<f32> {
    let sky = light.x;
    var base = dry;
    var n = dry_n;
    var s = skin;
    // Wet it's darker, and shines; in a puddle it's level, but for the
    // drops landing.
    var wet = wetness(rel, flat_n, sky);
    let damp = g.beyond.w * holds_puddles;
    if damp > 0.0 && flat_n.y > 0.95 {
        wet = max(wet, damp * dampness(rel));
    }
    if wet.x > 0.0 {
        // (White tiles under lamps would hardly show it otherwise.)
        base *= mix(vec3(1.0), 0.45 + 0.25 * dry, wet.x) * (1.0 - 0.35 * damp * wet.y * dry.g);
        let rings = drop_rings(rel.xz + g.water.yz, length(rel) * 0.0016) * max(g.weather.y, 0.3 * damp);
        n = normalize(mix(dry_n, flat_n + vec3(-rings.x, 0.0, -rings.y) * 0.5, 0.35 * wet.x + 0.65 * wet.y));
        s.gloss = max(s.gloss, mix(0.45, 1.0, wet.y) * wet.x);
        s.tight = mix(s.tight, mix(70.0, 400.0, wet.y), wet.x);
        s.mirror = max(s.mirror, (0.03 + 0.2 * wet.y) * wet.x);
    }
    var sun = smoothstep(0.6, 0.95, sky);
    if sun > 0.0 && dot(flat_n, g.sun.xyz) > 0.0 {
        sun *= sunlight(rel, flat_n);
    } else {
        sun = 0.0;
    }
    // In the realms light comes from all round, from under too: off the
    // clouds, or off the lava.
    let round = max(sky, max(0.62 * g.realm.x, 0.5 * g.realm.y));
    // What's seen of the sky from here, the way this faces; at least what
    // the realms have all round.
    let least = (0.4 + 0.2 * n.y) * (round * round - sky * sky);
    let sky_much = max(0.6 * round_sky.w * sky_seen(n), least);
    // Turned to the lamps or from them. (Lit from all round, there's little
    // of that.)
    var facing = 1.0;
    let sure = length(round_lamps);
    if sure > 0.01 {
        // (Relief shows by half of it: all would make dents of every bump.)
        let to = dot(round_lamps / sure, normalize(n + flat_n));
        facing = mix(1.0, 0.3 + 1.05 * smoothstep(-0.7, 1.0, to), smoothstep(0.0, 0.6, sure));
    }
    let sky_light = sky_much * g.sun.w * realm_tint()
        * mix(vec3(1.0), vec3(1.10, 0.90, 0.98), g.sunset.w);
    // Lamps matter less out in the day, as they do to an eye used to it.
    let washed = 1.0 - 0.75 * g.sun.w * sky;
    let glow = glow_of(light) * washed * facing;
    let held = hand_lights(rel, n, flat_n) * washed;
    // (Snow has most of this in `snow_light`, near and far.)
    let bounced = BOUNCE * (1.0 - 0.8 * s.snow) * (round_glow * washed
        + round_day.rgb * day_round() * max(1.0 + 2.0 * round_day.w * n.y, 0.0));
    // (Relief faces the lamps, wherever they are, more or less.)
    let relief = 1.0 + 0.5 * (dot(n, flat_n) - 1.0);
    let straight = 0.85 * sun * max(dot(n, g.sun.xyz), 0.0) * g.shine.rgb;
    let all_round = sky_light + DARK * opened(sky) + glow * relief + held + bounced;
    var diffuse = base * s.tone * (straight + all_round);
    // Corners get less of what comes from all round, but not of what the sun
    // sends straight at them. Half as dark there all the same: with none of it
    // studs look flat past the shadow map. (Lamps, in hands too, count as all
    // round: next to nothing else shades what they light.)
    const GREY = vec3(0.3, 0.5, 0.2);
    let share = dot(all_round, GREY);
    shaded *= 1.0 - 0.5 * dot(straight, GREY) / max(share + dot(straight, GREY), 1e-4);
    if s.snow > 0.0 {
        diffuse += base * s.tone * snow_light(rel, n, flat_n, sky, sun, round) * s.snow;
    }
    // Far terrain has no shine to it: gone before it takes over.
    let shine = 1.0 - smoothstep(0.3 * g.lod_fade.x, 0.8 * g.lod_fade.x, length(rel));
    if s.gloss <= 0.0 || shine <= 0.0 {
        return diffuse;
    }
    let view = normalize(rel);
    let refl = reflect(view, n);
    let glint = s.gloss * sun * pow(max(dot(refl, shines_from()), 0.0), s.tight) * length(g.sun.xyz);
    let slant = pow(clamp(1.0 - abs(dot(view, n)), 0.0, 1.0), 5.0);
    let seen = (s.mirror + (0.35 * s.gloss + 0.18 * wet.x) * slant) * sky * sky * max(g.sun.w, 0.6 * wet.x);
    let tint = mix(vec3(1.0), base * 1.6, s.metal);
    let around = sky_along(refl) * (0.35 + 0.65 * smoothstep(-0.2, 0.3, refl.y));
    // Lamplight on it, from nowhere in particular.
    var lamps = (glow + held) * (0.06 * s.gloss + 0.5 * s.mirror * s.metal + 0.12 * wet.x);
    if damp > 0.0 {
        // (Indoors a puddle shows the lit walls over there, more the flatter
        // one looks at it, broken up by what drips in it.)
        lamps += (glow + held) * wet.y * (0.04 + 0.75 * slant);
    }
    if sure > 0.01 {
        // And their glint, on metal.
        let to = max(dot(refl, round_lamps / sure), 0.0);
        lamps += glow * max(s.metal * s.gloss, 1.5 * wet.y * damp) * sure * pow(to, 0.5 * s.tight);
    }
    if s.glitter > 0.0 {
        lamps += ore_shine(rel, n, glow, held, sky, sun * length(g.sun.xyz)) * s.glitter;
    }
    return diffuse * (1.0 - 0.45 * s.metal * sky) + tint * ((glint * g.shine.rgb + around * seen) + lamps) * shine;
}

// `shade` without the fog.
fn lit_colour(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>, light: vec4<f32>) -> vec3<f32> {
    return lit_surface(base, n, n, rel, light, Skin(vec3(0.0), 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0));
}
