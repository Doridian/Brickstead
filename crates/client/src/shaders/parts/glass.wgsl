// Glass and crystal.

// How much of a glass face's own colour shows over what's behind it.
const GLASS_ALPHA = 0.22;

// How bright the shard of a crystal round `q` is (0..1), and what sets it
// apart from others (0..1): it's cut up by three sets of slanting planes.
// (Whole numbers of them in WAVE_PERIOD, so they don't jump.)
fn shard(q: vec3<f32>) -> vec2<f32> {
    let cut = floor(vec3(
        dot(q, vec3(1.0, 1.0, 2.0)) / 64.0,
        dot(q, vec3(2.0, -1.0, 1.0)) / 64.0,
        dot(q, vec3(1.0, 1.0, -2.0)) / 80.0,
    ));
    let k = cut - vec3(100.0, 100.0, 80.0) * floor(cut / vec3(100.0, 100.0, 80.0));
    let a = fract(k.x * 0.618 + k.y * 0.381 + k.z * 0.727);
    return vec2(a, fract(a * 7.13 + k.x * 0.29));
}

// A crystal brick's own light, from its flat colour `base`: the planes
// within it, near its face and deep down, some catching the light and
// twinkling, and the sky on its face. `footprint`: a pixel's size there.
fn gem(base: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, footprint: f32) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let view = normalize(rel);
    let bent = refract(view, n, 0.62);
    let seen = 1.0 - smoothstep(4.0, 14.0, footprint);
    let front = shard(at + bent * 7.0);
    let back = shard(at + bent * 36.0);
    let near = mix(0.5, front.x, seen);
    let deep = mix(0.5, back.x, seen);
    // Deep down only its own colour's left.
    var c = base * base * (0.3 + 1.0 * deep * deep) + base * 0.75 * near * near;
    let phase = TAU * (front.y + g.water.x * (40.0 + floor(front.y * 5.0) * 8.0) / CLOCK);
    let glint = smoothstep(0.86, 0.9, front.x) * seen * (0.55 + 0.45 * sin(phase));
    c += (base + 0.35) * glint;
    let slant = pow(1.0 - abs(dot(view, n)), 4.0);
    c += (sky_along(reflect(view, n)) * 0.6 + 0.1) * slant;
    return c * (0.35 + 0.5 * g.refract.z);
}

// Glass whose own colour (lit, fogged) is `c` at camera-relative `rel`, over
// what's drawn behind it (premultiplied): it bends that, the more the closer
// to a brick's edge (`edge`: units from it, `out` the way that lies), and
// reflects what's round and the sky. `light`: `light_at` there. `bends`:
// `nearest_glass`.
fn glass(c: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, edge: f32, out: vec3<f32>, light: vec4<f32>, pix: vec2<f32>, bends: bool) -> vec4<f32> {
    let dist = length(rel);
    let view = rel / max(dist, 1e-3);
    let clear = 1.0 - haze(rel);
    // Rounded off at the edges, and never quite flat.
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let up = vec2(at.x + at.z, at.y);
    let wavy = vec2(tiled_noise(up, 170.0), tiled_noise(up + 900.0, 170.0)) - 0.5;
    let near = 1.0 - smoothstep(500.0, 1500.0, dist);
    let nn = normalize(n + out * 0.55 * (1.0 - smoothstep(0.0, 2.2, edge)) * near
        + (vec3(wavy.x, wavy.y, -wavy.x) * 0.035) * near);
    let bent = refract(view, nn, 0.67);
    let own = vec2<i32>(pix);
    let shift = pixel_of(rel + bent * 14.0) - pixel_of(rel + view * 14.0);
    let to = clamp(own + shift, vec2(0), vec2<i32>(g.screen.xy) - 1);
    let straight = textureLoad(scene_colour, own, 0).rgb;
    var behind = straight;
    // (Not what's in front of it.)
    let far = textureLoad(scene_depth, to, 0);
    let here = (g.view_proj * vec4(rel, 1.0)).w;
    if bends && (far <= 0.0 || view_depth(far) > here) {
        behind = textureLoad(scene_colour, to, 0).rgb;
    }
    let slant = pow(clamp(1.0 - abs(dot(view, nn)), 0.0, 1.0), 5.0);
    let mirror = (0.06 + 0.94 * slant) * clear;
    let refl = reflect(view, nn);
    var seen = sky_along(refl) * light.x * light.x * (0.35 + 0.65 * smoothstep(-0.2, 0.3, refl.y));
    if mirror > 0.02 && dist < 4000.0 {
        let met = reflected_scene(rel + n, refl);
        seen = mix(seen, met.rgb, met.a);
    }
    var lit = vec3(0.0);
    if dot(n, g.sun.xyz) > 0.0 && light.x > 0.6 {
        lit = 5.0 * pow(max(dot(refl, normalize(g.sun_dir.xyz)), 0.0), 900.0) * g.sunset.rgb
            * length(g.sun.xyz) * sunlight(rel, n) * clear;
    }
    let keep = (1.0 - GLASS_ALPHA) * (1.0 - mirror);
    let over = c * GLASS_ALPHA * (1.0 - mirror) + seen * mirror + lit + (behind - straight) * keep * 0.9 * scene_beyond(rel, pix).y;
    let shown = through_water(rel, pix);
    return vec4(over * shown, (1.0 - keep) * shown);
}

// Crystal seen up close, as glass: what's behind it bent and tinted by it,
// split a little into colours; planes within it catching the light; and the
// sky off its face (what `light_at` found of it). `ridge`: how much of an edge of it this is, `pix` the
// pixel it's drawn at. Before fog.
fn crystal(base: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, ridge: f32, footprint: f32, pix: vec2<f32>) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let view = normalize(rel);
    let seen = 1.0 - smoothstep(4.0, 14.0, footprint);
    // Its face isn't quite flat: each shard lies its own way.
    let front = shard(at);
    let tilt = vec3(front.x, front.y, fract(front.x * 5.3 + front.y)) - 0.5;
    // Grown in fine steps along it, with milky veins and specks inside.
    let up = vec2(at.x + at.z, at.y);
    let fine = 1.0 - smoothstep(0.4, 2.0, footprint);
    let steps = tiled_noise(vec2(9.0 * up.x, up.y), 420.0) - 0.5;
    let rough = tiled_noise(up, 900.0) - 0.5;
    let nn = normalize(n + tilt * 0.34 * seen + vec3(steps, 0.4 * rough, -steps) * 0.16 * fine);
    let bent = refract(view, nn, 0.64);
    let inside = up + vec2(bent.x + bent.z, bent.y) * 9.0;
    let warp = vec2(tiled_noise(inside, 130.0), tiled_noise(inside + 700.0, 130.0)) * 40.0;
    let vein = (1.0 - smoothstep(0.0, 0.05, abs(tiled_noise(inside + warp, 210.0) - 0.5))) * smoothstep(0.35, 0.75, tiled_noise(inside, 95.0));
    let milk = smoothstep(0.55, 0.95, tiled_noise(inside - warp, 160.0));
    let specks = smoothstep(0.93, 0.99, tiled_noise(inside, 2600.0)) * fine;
    // Where the view comes out again, by colour.
    let deep = mix(16.0, 34.0, front.y);
    let behind = vec3(
        textureLoad(scene_colour, pixel_of(rel + bent * deep * 0.9), 0).r,
        textureLoad(scene_colour, pixel_of(rel + bent * deep), 0).g,
        textureLoad(scene_colour, pixel_of(rel + bent * deep * 1.1), 0).b,
    );
    let hue = base / max(max(base.r, max(base.g, base.b)), 1e-3);
    // Some shards are thicker than others: deeper coloured, and darker.
    let thick = mix(0.7, 0.4 + 1.3 * front.y, seen);
    var c = behind * pow(max(hue, vec3(0.03)), vec3(thick)) * 1.05;
    // The planes at its back, broken by the ones in front, glow from inside:
    // enough to see by in the dark.
    let back = shard(at + bent * deep);
    let plane = mix(0.5, back.x, seen);
    let phase = TAU * (back.y + g.water.x * (40.0 + floor(back.y * 5.0) * 8.0) / CLOCK);
    let glint = smoothstep(0.93, 0.96, back.x) * seen * (0.5 + 0.5 * sin(phase));
    c += base * (0.05 + 0.42 * plane * plane * plane) * (0.55 + 0.4 * g.refract.z) + (base + 0.12) * glint * 0.45;
    let clouded = clamp(0.42 * vein + 0.34 * milk, 0.0, 1.0) * seen;
    c = mix(c, (base * 0.75 + 0.18) * (0.25 + 0.75 * g.refract.z), clouded * 0.55) + (base + 0.3) * specks * 0.4;
    c *= 1.0 + 0.22 * steps * fine;
    // The sky off its face, and a bright streak or two as from windows.
    let slant = 0.05 + 0.95 * pow(1.0 - abs(dot(view, nn)), 5.0);
    let refl = reflect(view, nn);
    c = c * (1.0 - slant) + sky_along(refl) * slant;
    let lit = (0.12 + 0.6 * g.sun.w) * open_here;
    let pane = smoothstep(0.42, 0.46, refl.y) * (1.0 - smoothstep(0.60, 0.64, refl.y));
    c += vec3(0.32) * pane * seen * lit * (0.3 + 0.7 * front.x);
    let sun = normalize(g.sun_dir.xyz);
    c += vec3(1.6) * pow(max(dot(refl, sun), 0.0), 180.0) * length(g.sun.xyz) * open_here;
    c += (base * 0.5 + 0.12) * ridge * 0.4;
    // Water in front of it has the scene's say.
    let here = textureLoad(scene_colour, vec2<i32>(pix), 0).rgb;
    return mix(here, c, through_water(rel, pix));
}
