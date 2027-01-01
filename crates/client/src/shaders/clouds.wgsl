// Clouds, at half the scene's size, after the opaque scene: each pixel
// marches its ray through the heaped clouds up to whatever the depth buffer
// says is in the way, adding up cloud lit by the sun through the cloud
// before it and by the sky. How cloudy it is comes from the map of the
// weather (airmap.rs), so fronts and storms have edges you can see coming,
// and under its rainy parts rain hangs in the air as grey curtains. Over the
// heaps lie the veil that comes before a warm front, and two thin sheets, each drifting its own way: rows of small puffs,
// and cirrus. Smooth caps stand over mountain tops (peaks.rs). From the sky
// islands the galaxy's dust and the aurora are drawn here too, being soft.
// clouds_blend.wgsl lays it over the scene. (Its parts:
// shaders.rs.)

@group(1) @binding(0) var depth_tex: texture_depth_2d;
// Seen from above, tiled (sky_gpu.rs): r the heaps' clusters, g what's
// larger and smoother, b what's finer, a domes.
@group(2) @binding(0) var map_tex: texture_2d<f32>;
@group(2) @binding(1) var noise_sampler: sampler;
// Tiled in 3D: r billows, g finer billows, b smooth noise.
@group(2) @binding(2) var puff_tex: texture_3d<f32>;
// The weather round about: r cloud cover, g rain, b how high it towers, a
// the high veil.
@group(2) @binding(4) var air_tex: texture_2d<f32>;

// Points along the map's side, and units between them (airmap.rs).
const AIR_SIDE = 64.0;
const AIR_STEP = 4000.0;

// Units before the clusters' map and the billows repeat.
const MAP_TILE = 128000.0;
const PUFF_TILE = 8000.0;
// How far clouds are drawn, and the most steps a march takes.
const CLOUD_FAR = 110000.0;
const CLOUD_STEPS = 72;
const FEW_STEPS = 44;
// Halvings to find a cloud's edge in.
const EDGE_LOOKS = 5;
// Extinction per unit at density 1.
const CLOUD_SIGMA = 0.0045;
// Units over which a heap thickens inwards from its edge.
const CLOUD_SKIN = 1500.0;
// The sheets' heights.
const PUFFS_AT = 21500.0;
const CIRRUS_AT = 28000.0;
// How far rain curtains reach, and their haze per unit in full rain.
const RAIN_FAR = 100000.0;
const RAIN_HAZE = 0.000035;

struct CloudOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) clip: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> CloudOut {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    let clip = uv * 2.0 - 1.0;
    return CloudOut(vec4(clip, 0.0, 1.0), clip);
}

// The weather at camera-relative `rel` (x, z), off the map.
fn look_at(rel: vec2<f32>) -> vec4<f32> {
    let uv = ((rel + layers.map.xy) / AIR_STEP + 0.5) / AIR_SIDE;
    // (Its edge goes on for ever.)
    let half = 0.5 / AIR_SIDE;
    return textureSampleLevel(air_tex, noise_sampler, clamp(uv, vec2(half), vec2(1.0 - half)), 0.0);
}

fn map_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(map_tex, noise_sampler, uv, 0.0);
}

fn puff_at(uvw: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(puff_tex, noise_sampler, uvw, 0.0);
}

// How far inside a heap `p` is (in the clusters' field; y world units),
// before the billows are carved out of it: 0 or less for outside, about 1
// a `CLOUD_SKIN` in. x: that; y: how far under the heap's top, in skins.
fn heap(p: vec3<f32>, look: vec4<f32>) -> vec2<f32> {
    // (Swaying a little with height, or their sides are walls.)
    let sway = vec2(sin(p.y * 0.0011), cos(p.y * 0.0008 + 1.0)) * 520.0;
    let map = map_at((p.xz + sway) / MAP_TILE);
    // Broken cloud leaves gaps till it's nearly overcast, and none where it
    // pours or a storm's towering over all of it (which may be dry under it,
    // as by a tornado).
    let c2 = look.x * look.x;
    let shut = max(look.y, c2 * c2 * look.z);
    let m = clamp((map.r * 0.72 + map.a * 0.28 - (0.63 - 0.03 * look.x - 0.42 * c2 * c2 - 0.2 * shut)) * 3.6, 0.0, 1.0);
    // Taller the further into a cluster and with the weather, in domes of
    // which some tower over the rest.
    let tower = map.a * (0.55 + 0.6 * smoothstep(0.3, 0.7, map.g));
    let top = heap_height(look.z) * (1.0 - (1.0 - m) * (1.0 - m)) * mix(tower, 1.0, 0.12 + 0.2 * look.y);
    let under = (top - (p.y - CLOUD_BASE)) / CLOUD_SKIN;
    return vec2(min(under, m * 9.0), under);
}

// The density there, given what `heap` says. `fine`: with the finest
// billows.
fn density(p: vec3<f32>, inside: f32, fine: bool) -> f32 {
    let h = p.y - CLOUD_BASE;
    if inside <= 0.0 || h <= 0.0 {
        return 0.0;
    }
    let q = p / PUFF_TILE + vec3(0.0, -layers.glide.x, 0.0);
    // (Turned, so the big ones' repeats and the small ones' don't meet.)
    let big = puff_at(vec3(q.x * 0.8 + q.z * 0.6, q.y, q.z * 0.8 - q.x * 0.6) * 0.375).r;
    var billow = big * 0.4 + puff_at(q).r * 0.6;
    if fine {
        billow = billow * 0.75 + puff_at(q * 3.0).g * 0.25;
    }
    // Little's carved from the flat underside.
    let carve = 2.1 * smoothstep(-2600.0, 1600.0, h);
    let d = clamp((inside - (1.0 - billow) * carve) * 2.2, 0.0, 1.0);
    // Hanging a little lower here than there.
    return d * smoothstep(0.0, 400.0, h - (1.0 - billow) * 1500.0);
}

// How much light a cloud sends on at cosine `c` to where it was going, 1
// for the same every way (Henyey and Greenstein's).
fn sends(c: f32, k: f32) -> f32 {
    return (1.0 - k * k) / pow(1.0 + k * k - 2.0 * k * c, 1.5);
}

// What lights the clouds along a ray: which way the light is, how bright,
// how much of it comes this way straight, and the sky's.
struct Light {
    to: vec3<f32>,
    colour: vec3<f32>,
    ahead: f32,
    sky: vec3<f32>,
    // What it fades into far off this way.
    haze: vec3<f32>,
};

// `haze_colour` of the air, which is that whether or not the eye is under
// water.
fn air_haze(dir: vec3<f32>) -> vec3<f32> {
    if g.sunset.w <= 0.0 {
        return g.over.rgb;
    }
    return dusky(g.over.rgb, vec3(dir.x, 0.0, dir.z) / max(length(dir.xz), 1e-4));
}

// Which way one looks on, looking along `dir` up through flat water: a little
// over the skyline where that mirrors, so that there's something to be seen
// there when a wave bends it, and down for none at all.
fn out_of_water(dir: vec3<f32>) -> vec3<f32> {
    if dir.y < 0.5 {
        return vec3(0.0, -1.0, 0.0);
    }
    let out = refract(dir, vec3(0.0, -1.0, 0.0), 1.33);
    let level = vec3(normalize(dir.xz + vec2(1e-5, 0.0)), 0.01).xzy;
    return normalize(select(level, out, out.y > 0.01));
}

fn light_along(dir: vec3<f32>) -> Light {
    // The sun, which reaches up here a while after it's set below, from
    // under; or by night the moon, as much as there is of it.
    let sun_dir = normalize(g.sun_dir.xyz);
    let late = smoothstep(-0.16, 0.0, sun_dir.y);
    var out: Light;
    if late > 0.0 {
        out.to = sun_dir;
        out.colour = sun_colour() * max(length(g.sun.xyz) * 0.95, 0.85 * late * min(1.2 * g.sunset.w, 1.0));
    } else {
        let up = smoothstep(-0.05, 0.15, g.moon.y) * smoothstep(-0.16, -0.24, sun_dir.y);
        out.to = select(vec3(0.0, 1.0, 0.0), g.moon.xyz, g.moon.y > 0.0);
        out.colour = vec3(0.05, 0.06, 0.09) * (0.15 + 0.95 * g.moon.w * up);
    }
    // In space there's starlight to see their shapes by.
    out.colour += vec3(0.34, 0.33, 0.55) * g.realm.x * (1.0 - 0.6 * length(g.sun.xyz));
    let c = dot(dir, out.to);
    out.ahead = 0.72 * sends(c, -0.12) + 0.28 * min(sends(c, 0.68), 5.0);
    out.haze = air_haze(dir);
    out.sky = mix(g.over.rgb, out.haze, 0.35) * 0.62 + vec3(0.07) * g.sun.w + vec3(0.7, 0.75, 1.0) * 0.3 * g.weather.w;
    // Green under a storm that may have a tornado.
    let green = mix(vec3(1.0), vec3(0.66, 0.84, 0.66), layers.air.z);
    out.sky *= green * mix(1.0, 0.75, layers.air.z);
    out.colour *= mix(1.0, 0.5, layers.air.z);
    out.haze *= mix(vec3(1.0), green, 0.5);
    return out;
}

// How lightning near by lights cloud at camera-relative `rel`.
fn lit_up(rel: vec3<f32>) -> vec3<f32> {
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let f = layers.flashes[i];
        if f.w > 0.01 {
            let d = length(rel - f.xyz);
            sum += f.w * (3.4 * exp(-d / 1300.0) + 0.95 * exp(-d / 5000.0));
        }
    }
    return vec3(0.72, 0.78, 1.0) * sum;
}

// Cloud laid over what's further: its light (premultiplied) and what it
// lets through.
struct Laid {
    col: vec3<f32>,
    trans: f32,
};

fn over(near: Laid, far: Laid) -> Laid {
    return Laid(near.col + near.trans * far.col, near.trans * far.trans);
}

// What blowing snow leaves to be seen of `cloud`, `t` away.
fn snowed(cloud: Laid, t: f32) -> Laid {
    let clear = exp(-snowed_under(t));
    return Laid(cloud.col * clear, 1.0 - (1.0 - cloud.trans) * clear);
}

// How much of a cloud `t` away is lost in the haze.
fn lost(t: f32) -> f32 {
    // (Rain thickens it, but it's under the clouds.)
    return 1.0 - exp(-t * g.over.w * mix(0.7, 0.28, g.weather.y));
}

// Cloud between `p` and the light, in optical depths: five looks (or three),
// each further than the last.
fn shade_at(p: vec3<f32>, to: vec3<f32>, look: vec4<f32>) -> f32 {
    var sum = 0.0;
    var at = 0.0;
    let few = layers.field.w > 0.5;
    var len = select(260.0, 420.0, few);
    for (var k = 0; k < select(5, 3, few); k++) {
        let q = p + to * (at + 0.5 * len);
        sum += density(q, heap(q, look).x, false) * len;
        at += len;
        len *= select(1.9, 2.7, few);
    }
    return sum * CLOUD_SIGMA;
}

// The heaps along the ray, up to `scene`.
fn heaps(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    let cam_y = g.cloud_cam.y;
    let top = CLOUD_BASE + layers.field.y;
    var t0 = 0.0;
    var t1 = CLOUD_FAR;
    if abs(dir.y) > 1e-4 {
        let ta = (CLOUD_BASE - cam_y) / dir.y;
        let tb = (top - cam_y) / dir.y;
        t0 = max(min(ta, tb), 0.0);
        t1 = min(max(ta, tb), CLOUD_FAR);
    } else if cam_y < CLOUD_BASE || cam_y > top {
        return out;
    }
    t1 = min(t1, scene);
    if t1 <= t0 {
        return out;
    }
    // Small steps in cloud, and long ones through the open to where the
    // next may be; longer far off, where there's less to see.
    let fine = 170.0 + t0 * 0.009;
    var t = t0 + jitter * fine;
    var trans = 1.0;
    var gone = 0.0;
    var seen = 0.0;
    // How far the last step went through the open.
    var leapt = 0.0;
    // Steps since it came into this cloud.
    var within = 0.0;
    let steps = select(CLOUD_STEPS, FEW_STEPS, layers.field.w > 0.5);
    for (var i = 0; i < steps; i++) {
        if t >= t1 {
            break;
        }
        let rel = dir * t;
        let p = vec3(layers.field.x + rel.x, cam_y + rel.y, layers.field.z + rel.z);
        let look = look_at(rel.xz);
        let inside = heap(p, look);
        if inside.x <= 0.0 {
            leapt = fine * 1.6 + max(-inside.y * CLOUD_SKIN * 0.45, 0.0);
            t += leapt;
            continue;
        }
        // Come upon from the open: go back to its very edge, so that the steps
        // go along with the cloud. From wherever it was met, how bright it is would
        // hang on where the first step fell, and jump as it drifts.
        if leapt > 0.0 {
            var open = t - leapt;
            for (var k = 0; k < EDGE_LOOKS; k++) {
                let mid = 0.5 * (open + t);
                let at = dir * mid;
                let q = vec3(layers.field.x + at.x, cam_y + at.y, layers.field.z + at.z);
                if heap(q, look_at(at.xz)).x > 0.0 {
                    t = mid;
                } else {
                    open = mid;
                }
            }
            t += jitter * fine;
            leapt = 0.0;
            within = 0.0;
            continue;
        }
        let step = fine * (1.0 + 0.02 * within);
        // Thin round the eye: flying through one there are wisps going by,
        // and things near enough to steer by, not a grey wall.
        let d = density(p, inside.x, trans > 0.3) * mix(0.1, 1.0, smoothstep(150.0, 4000.0, t));
        if d > 0.003 {
            let h = (p.y - CLOUD_BASE) / 5000.0;
            let shade = shade_at(p, light.to, look);
            // What comes straight, and what's been about in the cloud a
            // while and has forgotten where it came from.
            let sun = exp(-shade) * light.ahead + 0.34 * exp(-shade * 0.2);
            // The sky's light comes from over it, a little from the ground.
            let open = exp(-max(inside.y, 0.0) * 0.55);
            let sky = light.sky * (0.34 + 0.6 * open + 0.26 * smoothstep(0.05, 0.6, h));
            // Rain clouds are dark underneath.
            let under = max(look.y, layers.air.z * look.z) * (1.0 - smoothstep(0.0, 0.9, h));
            // Cloud's never as even as its edge would have it: rolls on a
            // storm's underside, and something to see from within.
            let q = p / PUFF_TILE;
            let rolls = puff_at(vec3(q.x * 0.6 + q.z * 0.2, q.y * 0.5, q.z * 0.6 - q.x * 0.2)).r;
            let uneven = clamp(0.5 + (rolls - 0.5) * 1.9, 0.0, 1.0);
            let dark = mix(1.0, 0.26, under) * mix(1.0, 0.45 + 1.1 * uneven, 0.35 + 0.65 * under);
            // (Storm clouds hold more water.)
            let a = 1.0 - exp(-d * CLOUD_SIGMA * (1.0 + look.y) * step);
            // (Lightning shows how uneven it is too.)
            let flash = lit_up(rel) * (0.35 + 0.9 * uneven);
            out.col += trans * a * ((light.colour * sun + sky) * dark + flash);
            gone += trans * a * t;
            seen += trans * a;
            trans *= 1.0 - a;
            if trans < 0.012 {
                break;
            }
        }
        t += step;
        within += 1.0;
    }
    if seen > 0.0 {
        let far = gone / seen;
        let faint = 1.0 - smoothstep(CLOUD_FAR * 0.7, CLOUD_FAR, far);
        out.col = mix(out.col, light.haze * seen, lost(far)) * faint;
        // Thick cloud lets nothing through: not the sun's disc either.
        trans = max(trans - 0.012, 0.0) / 0.988;
        out.trans = mix(1.0, trans, faint);
    }
    return out;
}

// Where the ray meets a sheet at height `y`: how far off (0 if it
// doesn't), and how well it's seen (not from nearly within it, nor far
// off).
fn meets(dir: vec3<f32>, y: f32, scene: f32) -> vec2<f32> {
    let t = (y - g.cloud_cam.y) / select(dir.y, 1e-5, abs(dir.y) < 1e-5);
    if t <= 0.0 || t >= scene {
        return vec2(0.0);
    }
    // (From the sky islands the heaps under them are what's to see.)
    let faint = 1.0 - 0.65 * g.realm.x;
    return vec2(t, faint * (1.0 - smoothstep(90000.0, 190000.0, t)) * smoothstep(0.015, 0.09, abs(dir.y)));
}

// The veil that comes before a warm front: a wide grey sheet, first only
// streaks of it, and then all the sky, with the sun a pale spot in it.
const VEIL_AT = 18500.0;

fn veil(dir: vec3<f32>, scene: f32, light: Light) -> Laid {
    let m = meets(dir, VEIL_AT, scene);
    if m.y <= 0.0 {
        return Laid(vec3(0.0), 1.0);
    }
    let rel = dir.xz * m.x;
    let much = look_at(rel).w;
    if much <= 0.004 {
        return Laid(vec3(0.0), 1.0);
    }
    let p = (layers.field.xz + rel) / MAP_TILE;
    let map = map_at(p * 1.5);
    let fibres = map_at(vec2(p.x * 2.0 + p.y, p.y * 7.0 - p.x * 2.0)).b;
    let uneven = 0.6 * map.g + 0.4 * fibres;
    let d = smoothstep(0.75 - 0.95 * much, 1.25 - 0.75 * much, uneven) * m.y;
    // (What's thin shines, and what's thick is grey.)
    let through = light.colour * (0.62 + 0.5 * light.ahead) * mix(0.8, 0.2, d);
    let col = through + light.sky * (0.65 + 0.35 * uneven);
    let a = 0.94 * d;
    return Laid(a * mix(col, light.haze, lost(m.x) * 0.8), 1.0 - a);
}

// Rows of small puffs, in patches.
fn puffs(dir: vec3<f32>, scene: f32, light: Light) -> Laid {
    let m = meets(dir, PUFFS_AT, scene);
    if m.y <= 0.0 {
        return Laid(vec3(0.0), 1.0);
    }
    let rel = dir.xz * m.x;
    let p = (layers.high.zw + rel) / MAP_TILE;
    let cover = look_at(rel).x;
    let patches = smoothstep(0.58, 0.85, map_at(p * 0.5 + 0.31).g + 0.12 * cover);
    if patches <= 0.0 {
        return Laid(vec3(0.0), 1.0);
    }
    // Rows bent by what's larger, of round puffs.
    let warp = map_at(p * 2.0).gb - 0.5;
    let q = p * 14.0 + warp * 1.2;
    let rows = 0.25 * sin((q.x * 0.8 + q.y * 0.6) * TAU * 3.0);
    let there = puff_at(vec3(q, 0.3)).r + rows;
    // Thinner towards the light: that side's lit.
    let lit = puff_at(vec3(q + light.to.xz * 0.03, 0.3)).r + rows;
    let edge = 0.95 - 0.5 * patches;
    let d = smoothstep(edge, edge + 0.35, there) * patches * m.y;
    let bright = clamp(0.75 + (there - lit) * 2.5, 0.45, 1.25);
    let col = light.colour * bright * (0.35 + 0.65 * light.ahead) * 0.8 + light.sky * 0.75;
    let a = d * 0.62;
    return Laid(a * mix(col, light.haze, lost(m.x) * 0.8), 1.0 - a);
}

// Cirrus: ice drawn out in long threads by the wind up there.
fn cirrus(dir: vec3<f32>, scene: f32, light: Light) -> Laid {
    let m = meets(dir, CIRRUS_AT, scene);
    if m.y <= 0.0 {
        return Laid(vec3(0.0), 1.0);
    }
    let p = (layers.high.xy + dir.xz * m.x) / MAP_TILE;
    let warp = map_at(p).gb - 0.5;
    // Along the threads, and across them.
    let q = vec2(p.x * 0.83 + p.y * 0.56, p.y * 0.83 - p.x * 0.56) + (warp.x + warp.y * 0.15) * vec2(0.03, 0.07);
    let strands = map_at(q * vec2(0.7, 5.0)).b * 0.6 + map_at(q * vec2(2.0, 14.0) + 0.17).b * 0.4;
    let patches = smoothstep(0.45, 0.85, map_at(p * vec2(0.5, 1.0) + 0.6).g);
    let d = smoothstep(0.3, 0.85, strands) * patches * m.y;
    let col = light.colour * (0.5 + 0.5 * light.ahead) + light.sky * 0.5;
    let a = d * 0.45;
    return Laid(a * mix(col, light.haze, lost(m.x) * 0.7), 1.0 - a);
}

// The caps over mountain tops: each a smooth lens or two, one over another,
// drooping at their edges, standing still while the wind blows through.
fn caps(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    for (var i = 0; i < i32(layers.counts.x); i++) {
        let at = layers.caps[i];
        let size = layers.sizes[i];
        // Stretched to a unit ball round the lot, longer across the wind.
        let across = wind_across();
        let turn = vec2(across.x * dir.x + across.y * dir.z, across.x * dir.z - across.y * dir.x);
        let to = vec2(across.x * at.x + across.y * at.z, across.x * at.z - across.y * at.x);
        let reach = vec3(size.x, size.y, size.x * 0.62);
        let d = vec3(turn.x, dir.y, turn.y) / reach;
        let o = -vec3(to.x, at.y, to.y) / reach;
        let a = dot(d, d);
        let b = dot(o, d);
        let disc = b * b - a * (dot(o, o) - 1.0);
        if disc <= 0.0 {
            continue;
        }
        let root = sqrt(disc);
        let t0 = max((-b - root) / a, 0.0);
        let t1 = min((-b + root) / a, scene);
        if t1 <= t0 {
            continue;
        }
        let step = (t1 - t0) / 12.0;
        var laid = Laid(vec3(0.0), 1.0);
        for (var k = 0; k < 12; k++) {
            let q = o + d * (t0 + (f32(k) + jitter) * step);
            let c = lens(q, size.z);
            if c.x <= 0.0 {
                continue;
            }
            let thin = 1.0 - exp(-c.x * at.w * step * 0.0032);
            let sun = light.colour * (0.35 + 0.65 * min(light.ahead, 1.5)) * mix(0.42, 1.05, c.y);
            let lit = sun + light.sky * mix(0.6, 1.0, c.y);
            laid.col += laid.trans * thin * lit;
            laid.trans *= 1.0 - thin;
        }
        let far = lost(0.5 * (t0 + t1));
        laid.col = mix(laid.col, light.haze * (1.0 - laid.trans), far);
        out = over(out, laid);
    }
    return out;
}

// Where the middle of a plume `tall` high is, `h` over its foot: carried
// off by the wind, the more the higher (`Plume::middle` in peaks.rs).
fn plume_middle(h: f32, tall: f32) -> vec2<f32> {
    let u = h / tall;
    return layers.air.xy * tall * (0.12 * u + 0.62 * u * u);
}

// Smoke standing over volcanoes: billows rolling up out of the crater,
// widening and leaning with the wind, and thinning out at the top. White
// steam off a calm one, and black ash out of an angry one.
fn plumes(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    for (var i = 0; i < 6; i++) {
        let foot = layers.plumes[i];
        let wide = foot.w;
        let thick = layers.moods[i].x;
        let tall = layers.moods[i].y;
        let fury = layers.moods[i].z;
        if thick <= 0.0 {
            continue;
        }
        // A ball round all of it, and then the heights it's between.
        let top = plume_middle(tall, tall);
        let mid = foot.xyz + 0.5 * vec3(top.x, tall, top.y);
        let reach = 0.5 * length(vec3(top.x, tall, top.y)) + 1500.0 + 0.13 * tall;
        let b = dot(mid, dir);
        let disc = b * b - dot(mid, mid) + reach * reach;
        if disc <= 0.0 {
            continue;
        }
        var t0 = max(b - sqrt(disc), 0.0);
        var t1 = min(b + sqrt(disc), scene);
        if abs(dir.y) > 1e-4 {
            let ta = foot.y / dir.y;
            let tb = (foot.y + tall) / dir.y;
            t0 = max(t0, min(ta, tb));
            t1 = min(t1, max(ta, tb));
        }
        if t1 <= t0 {
            continue;
        }
        let step = (t1 - t0) / 40.0;
        let night = 1.0 - smoothstep(0.0, 0.5, length(g.sun.xyz));
        var laid = Laid(vec3(0.0), 1.0);
        var gone = 0.0;
        for (var k = 0; k < 40; k++) {
            let t = t0 + (f32(k) + jitter) * step;
            let q = dir * t - foot.xyz;
            let u = q.y / tall;
            if u <= 0.0 || u >= 1.0 {
                continue;
            }
            let off = q.xz - plume_middle(q.y, tall);
            let wd = wide * 0.75 + tall * ((0.05 + 0.05 * fury * fury) * sqrt(u) + 0.15 * u);
            let rr = length(off) / wd;
            if rr >= 1.35 {
                continue;
            }
            // Rolling up with it: big billows, and smaller on them.
            let up = vec3(0.0, layers.sun_at.w, 0.0);
            let s = q / PUFF_TILE;
            let big = puff_at(s * vec3(1.5, 1.1, 1.5) - up * 1.0).r;
            let small = puff_at(s * vec3(4.3, 3.6, 4.3) - up * 3.0).r;
            let ragged = (big - 0.5) * 1.5 + (small - 0.5) * 0.7;
            let d = smoothstep(0.0, 0.45, 1.0 - rr + ragged - 0.45 * u) * thick
                * (1.0 - smoothstep(0.35, 1.0, u)) * smoothstep(0.0, 0.02, u);
            if d <= 0.003 {
                continue;
            }
            // (Ash is much thicker than steam.)
            let a = 1.0 - exp(-d * step * (0.0045 + 0.012 * fury * fury * fury));
            // Lit on the side of the light, and by the lava at its foot.
            let side = dot(vec3(off.x, 0.35 * wd, off.y) / wd, light.to);
            let sun = light.colour * (0.3 + 0.7 * min(light.ahead, 1.5)) * clamp(0.42 + 0.5 * side + 0.5 * (small - 0.5), 0.08, 1.0);
            let ash = mix(vec3(0.36, 0.33, 0.32), vec3(0.055, 0.05, 0.05), smoothstep(0.4, 0.9, fury));
            let grey = mix(vec3(0.72, 0.71, 0.72), vec3(0.15, 0.14, 0.14), smoothstep(0.4, 0.9, fury));
            let steam = vec3(0.86, 0.87, 0.9);
            let smoke = mix(ash, grey, smoothstep(0.0, 0.6, u));
            let own = mix(steam, smoke, smoothstep(0.15, 0.45, fury));
            let embers = vec3(1.0, 0.28, 0.05) * exp(-q.y / (200.0 + 420.0 * fury * fury * night)) * (0.16 + 0.84 * night) * (0.1 + 1.5 * big * big * big) * (0.4 + 1.1 * fury);
            laid.col += laid.trans * a * (own * (sun + light.sky * 0.75) + embers + lit_up(dir * t) * (0.15 + 0.5 * big));
            gone += laid.trans * a * t;
            laid.trans *= 1.0 - a;
            if laid.trans < 0.02 {
                break;
            }
        }
        let seen = 1.0 - laid.trans;
        if seen > 0.0 {
            laid.col = mix(laid.col, light.haze * seen, lost(gone / seen));
            laid = snowed(laid, gone / seen);
        }
        // Nearest first.
        out = over(out, laid);
    }
    return out;
}

// Across the wind (x, z): that turned a quarter.
fn wind_across() -> vec2<f32> {
    return vec2(-layers.air.y, layers.air.x);
}

// Tornadoes: a funnel let down out of the clouds, turning, and round its
// foot the dust (or spray) it throws up.
const FUNNEL_STEPS = 44;
const FUNNEL_WIDE = 2700.0;

fn funnels(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    for (var i = 0; i < i32(layers.air.w); i++) {
        let foot = layers.twisters[i];
        let twist = layers.twists[i];
        let wide = foot.w;
        let down = twist.z;
        let tall = CLOUD_BASE + 900.0 - g.cloud_cam.y - foot.y;
        // An upright pillar round all of it.
        let mid = foot.xz + 0.4 * twist.xy;
        let a = max(dot(dir.xz, dir.xz), 1e-6);
        let b = dot(mid, dir.xz);
        let disc = b * b - a * (dot(mid, mid) - FUNNEL_WIDE * FUNNEL_WIDE);
        if disc <= 0.0 {
            continue;
        }
        var t0 = max((b - sqrt(disc)) / a, 0.0);
        var t1 = min((b + sqrt(disc)) / a, scene);
        if abs(dir.y) > 1e-4 {
            let ta = foot.y / dir.y;
            let tb = (foot.y + tall) / dir.y;
            t0 = max(t0, min(ta, tb));
            t1 = min(t1, max(ta, tb));
        }
        if t1 <= t0 {
            continue;
        }
        let turned = twist.w;
        let dirt = layers.dusts[i].rgb;
        let step = (t1 - t0) / f32(FUNNEL_STEPS);
        var laid = Laid(vec3(0.0), 1.0);
        var gone = 0.0;
        for (var k = 0; k < FUNNEL_STEPS; k++) {
            let t = t0 + (f32(k) + jitter) * step;
            let q = dir * t - foot.xyz;
            let u = clamp(q.y / tall, 0.0, 1.0);
            let kink = vec2(sin(u * 7.0 + turned * 0.5), cos(u * 5.0)) * 90.0 * u * (1.0 - u) * 4.0;
            let off = q.xz - twist.xy * u * u - kink;
            let r = length(off);
            // Narrow by the ground, and wide where it goes into the cloud. (Its
            // tip goes on under the ground: all the way down, it's as thick
            // where it touches as over it.)
            let tip = 1.0 - down * 1.25;
            let ends = smoothstep(tip, tip + 0.22, u);
            let funnel = wide * (0.6 + 1.3 * u + 3.4 * u * u * u * u * u) * ends;
            // Wound round it, and turning. (`turned` starts over after two
            // whole turns: by it or half of it nothing jumps.)
            let swirl = turned + 5.0 * u - 1.6 * log(max(r, 40.0) / wide);
            let c = cos(swirl);
            let s = sin(swirl);
            let turn = vec2(c * off.x + s * off.y, c * off.y - s * off.x);
            let n = puff_at(vec3(turn.x / 2100.0, q.y / 3600.0 - layers.sun_at.w * 2.0, turn.y / 2100.0)).r - 0.5;
            // It thins out up in the cloud, or it'd end in a lid where snow or
            // a gap has none to be seen there. (It's so thick that it takes
            // a hundredth of that to see through it.)
            let melt = clamp((u - 0.62 + 0.3 * n) / 0.36, 0.0, 1.0);
            let core = smoothstep(1.12, 0.62, r / max(funnel, 1.0) + 0.75 * n) * smoothstep(0.0, 0.1, ends)
                * exp(-6.0 * melt) * (1.0 - melt);
            // The dust stands in a skirt round its foot, lower further out.
            let skirt = 3.6 * wide + 350.0;
            let high = (260.0 + 750.0 * (1.0 - smoothstep(0.0, skirt, r))) * (0.7 + 1.5 * n);
            let dust = smoothstep(high, 0.35 * high, q.y) * smoothstep(skirt, 0.45 * skirt, r * (1.0 + 0.7 * n))
                * smoothstep(0.55, 1.0, down) * mix(0.8, 2.4, smoothstep(2.2 * wide, 0.8 * wide, r));
            let d = max(core, dust);
            if d <= 0.0005 {
                continue;
            }
            let cut = 1.0 - exp(-d * step * mix(0.013, 0.0065, dust / d));
            let side = dot(vec3(off.x, 0.2 * r, off.y) / max(r, 1.0), light.to);
            let lit = light.colour * (0.32 + 0.3 * side) + light.sky * (0.62 + 0.9 * n);
            // (It carries some of that up inside it.)
            let carried = 0.6 * exp(-3.0 * u);
            let own = mix(mix(vec3(0.34, 0.35, 0.37), dirt, carried), dirt, dust / (dust + core));
            laid.col += laid.trans * cut * (own * lit + 0.6 * lit_up(dir * t));
            gone += laid.trans * cut * t;
            laid.trans *= 1.0 - cut;
            if laid.trans < 0.02 {
                break;
            }
        }
        let seen = 1.0 - laid.trans;
        if seen > 0.0 {
            laid.col = mix(laid.col, light.haze * seen, lost(gone / seen));
            laid = snowed(laid, gone / seen);
        }
        out = over(out, laid);
    }
    return out;
}

// The lenses at `q` in a cap's unit ball: how thick, and how lit from over
// it.
fn lens(q: vec3<f32>, seed: f32) -> vec2<f32> {
    let r2 = dot(q.xz, q.xz);
    // Lower at their edges, and higher where the wind comes in.
    let y = q.y + 0.5 * r2 + 0.12 * q.z;
    var thick = 0.0;
    var lit = 0.0;
    // Most have the one.
    let count = select(1, 2, fract(seed * 5.3) > 0.6);
    for (var k = 0; k < count; k++) {
        let f = f32(k);
        // Each smaller than the one under it, and a little off it.
        let across = 1.0 - 0.34 * f - 0.1 * fract(seed * (3.1 + f));
        let off = vec2(fract(seed * 7.7 + f * 0.37) - 0.5, 0.1 * f) * 0.2;
        let rr = dot(q.xz - off, q.xz - off) / (across * across);
        let half = 0.2 * (1.0 - rr);
        if half <= 0.0 {
            continue;
        }
        let v = (y - (-0.22 + 0.36 * f)) / half;
        let here = 1.0 - smoothstep(0.45, 1.0, abs(v));
        if here > thick {
            thick = here;
            lit = 0.5 + 0.5 * clamp(v, -1.0, 1.0);
        }
    }
    return vec2(thick * smoothstep(1.0, 0.7, r2), lit);
}

// Rain curtains under the clouds: a few looks at the grid's rain along the
// ray below their base.
fn curtains(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var below = min(scene, RAIN_FAR);
    var start = 0.0;
    let up = CLOUD_BASE - g.cloud_cam.y;
    if up > 0.0 && dir.y > 0.0 {
        below = min(below, up / dir.y);
    } else if up <= 0.0 {
        start = select(RAIN_FAR, up / min(dir.y, -1e-5), dir.y < 0.0);
    }
    if below <= start {
        return Laid(vec3(0.0), 1.0);
    }
    // (Often enough not to miss a squall that's narrow.)
    let looks = select(12, 6, layers.field.w > 0.5);
    var haze = 0.0;
    for (var i = 0; i < looks; i++) {
        let t = mix(start, below, (f32(i) + jitter) / f32(looks));
        let rel = dir * t;
        let rain = look_at(rel.xz).y;
        if rain > 0.0 {
            // Heavier here than there, in shafts, and slanting.
            let down = CLOUD_BASE - (g.cloud_cam.y + rel.y);
            let at = layers.field.xz + rel.xz + g.rain.xy * down / 850.0;
            let shafts = 0.35 + 1.3 * map_at(at * 5.0 / MAP_TILE).r;
            haze += rain * shafts * smoothstep(1500.0, 5000.0, t);
        }
    }
    let a = 1.0 - exp(-haze / f32(looks) * (below - start) * RAIN_HAZE);
    // (In a fog all but the nearest is lost.)
    let fog = (1.0 - exp(-0.25 * below * g.over.w)) * smoothstep(0.0, 0.4, layers.glide.w);
    return Laid(a * mix(light.sky * 0.8, light.haze, fog), 1.0 - a);
}

// Clouds among the sky islands: banks of them here and there, some higher
// than others, with nothing between.
const DRIFTS_AT = 55000.0;
const DRIFTS_SPREAD = 2600.0;
const DRIFTS_TALL = 1500.0;
const DRIFTS_FAR = 60000.0;

fn drifts(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    let cam_y = g.cloud_cam.y;
    let half = DRIFTS_SPREAD + DRIFTS_TALL;
    let slope = select(dir.y, 1e-4, abs(dir.y) < 1e-4);
    let a = (DRIFTS_AT - half - cam_y) / slope;
    let b = (DRIFTS_AT + half - cam_y) / slope;
    var t = max(min(a, b), 0.0);
    let t1 = min(max(a, b), min(scene, DRIFTS_FAR));
    if t1 <= t {
        return out;
    }
    t += jitter * (130.0 + t * 0.03);
    var gone = 0.0;
    for (var i = 0; i < 56; i++) {
        if t >= t1 {
            break;
        }
        let step = 130.0 + t * 0.03;
        let rel = dir * t;
        let p = vec3(layers.field.x + rel.x, cam_y + rel.y, layers.field.z + rel.z);
        let map = map_at(p.xz / MAP_TILE);
        // (Their heights change slowly from one to the next.)
        let mid = DRIFTS_AT + (map.g - 0.5) * 2.0 * DRIFTS_SPREAD;
        let there = smoothstep(0.52, 0.8, map.r * 0.65 + map.a * 0.35);
        // Flatter under than over.
        let h = (p.y - mid) / (DRIFTS_TALL * (0.25 + 0.75 * there));
        let within = there * 1.5 - abs(h) * select(1.0, 1.9, h < 0.0);
        if there <= 0.0 || within <= 0.0 {
            t += step * 1.6;
            continue;
        }
        let q = p / PUFF_TILE + vec3(0.0, -layers.glide.x, 0.0);
        let billow = puff_at(q * 1.25).r * 0.65 + puff_at(q * 4.0).g * 0.35;
        // Thin round the eye, as the heaps are.
        let d = clamp((within - (1.0 - billow) * 1.25) * 2.0, 0.0, 1.0)
            * mix(0.1, 1.0, smoothstep(100.0, 2500.0, t));
        if d > 0.003 {
            // Thinner towards the light: that side's lit.
            let to = puff_at((q + light.to * 0.05) * 1.25).r;
            let lit = clamp(0.62 + 0.4 * h + (billow - to) * 1.1, 0.15, 1.15);
            let cut = 1.0 - exp(-d * step * 0.0024);
            let col = light.colour * lit * (0.45 + 0.55 * min(light.ahead, 1.6)) + light.sky * (0.5 + 0.2 * h);
            out.col += out.trans * cut * col;
            gone += out.trans * cut * t;
            out.trans *= 1.0 - cut;
            if out.trans < 0.02 {
                break;
            }
        }
        t += step;
    }
    let seen = 1.0 - out.trans;
    if seen > 0.0 {
        let far = gone / seen;
        let shown = (1.0 - smoothstep(0.6 * DRIFTS_FAR, DRIFTS_FAR, far)) * g.realm.x;
        out.col = mix(out.col, light.haze * seen, lost(far)) * shown;
        out.trans = 1.0 - seen * shown;
    }
    return out;
}

// Rags of cloud hanging low under the rain clouds when it's murky, about the
// hills' tops and trailing down among them.
const RAGS_AT = 2300.0;
const RAGS_TALL = 850.0;
const RAGS_FAR = 26000.0;

fn rags(dir: vec3<f32>, scene: f32, jitter: f32, light: Light) -> Laid {
    var out = Laid(vec3(0.0), 1.0);
    let murk = layers.glide.w;
    let cam_y = g.cloud_cam.y;
    let slope = select(dir.y, 1e-4, abs(dir.y) < 1e-4);
    let a = (RAGS_AT - 1.6 * RAGS_TALL - cam_y) / slope;
    let b = (RAGS_AT + RAGS_TALL - cam_y) / slope;
    var t = max(min(a, b), 0.0);
    let t1 = min(max(a, b), min(scene, RAGS_FAR));
    if t1 <= t {
        return out;
    }
    t += jitter * (70.0 + t * 0.035);
    var gone = 0.0;
    for (var i = 0; i < 48; i++) {
        if t >= t1 {
            break;
        }
        let step = 70.0 + t * 0.035;
        let rel = dir * t;
        let p = vec3(layers.field.x + rel.x, cam_y + rel.y, layers.field.z + rel.z);
        // (Whole numbers of tiles to the field, or they'd jump as it wraps.)
        let map = map_at(p.xz * 4.0 / MAP_TILE);
        let there = smoothstep(0.62 - 0.34 * murk, 0.95 - 0.34 * murk, 0.5 * map.g + 0.5 * map.r + 0.12);
        let h = (p.y - RAGS_AT - (map.b - 0.5) * 700.0) / RAGS_TALL;
        // Trailing further down than up.
        let within = there * 1.35 - abs(h) * select(1.0, 0.7, h < 0.0);
        if within > 0.0 {
            let q = p / PUFF_TILE + vec3(0.0, -layers.glide.x, 0.0);
            let billow = puff_at(q * 2.0).r * 0.55 + puff_at(q * 5.0).g * 0.45;
            let d = clamp((within - (1.0 - billow) * 1.3) * 1.8, 0.0, 1.0)
                * mix(0.15, 1.0, smoothstep(80.0, 1200.0, t));
            if d > 0.003 {
                let cut = 1.0 - exp(-d * step * 0.0028);
                let col = light.sky * (0.52 + 0.16 * h + 0.3 * (billow - 0.5)) + light.colour * 0.12;
                out.col += out.trans * cut * col;
                gone += out.trans * cut * t;
                out.trans *= 1.0 - cut;
                if out.trans < 0.02 {
                    break;
                }
            }
        }
        t += step;
    }
    let seen = 1.0 - out.trans;
    if seen > 0.0 {
        let shown = (1.0 - smoothstep(0.5 * RAGS_FAR, RAGS_FAR, gone / seen)) * smoothstep(0.0, 0.35, murk);
        // (The fog's between them and the eye, as before all else.)
        let fog = 1.0 - exp(-gone / seen * g.over.w);
        out.col = mix(out.col, haze_colour(dir) * seen, fog) * shown;
        out.trans = 1.0 - seen * shown;
    }
    return out;
}

// The galaxy's dust, thickest in a band across the sky.
fn dust(dir: vec3<f32>) -> vec3<f32> {
    // (Four of the smooth noise's largest features to a tile.)
    let w = dir * 0.575;
    let warp = vec3(puff_at(w).b, puff_at(w + 0.27).b, puff_at(w + 0.61).b);
    let much = puff_at(dir * 0.75 + warp * 0.55).b;
    let fine = puff_at(dir * 1.5 - warp * 0.375 + 0.13).b;
    let thick = smoothstep(0.38, 0.85, much) * (0.25 + 0.75 * galaxy_band(dir));
    let hue = smoothstep(0.35, 0.7, fine);
    return mix(vec3(0.42, 0.12, 0.55), vec3(0.06, 0.34, 0.55), hue) * thick * 0.75
        + vec3(0.9, 0.55, 0.65) * pow(thick, 3.0) * 0.6;
}

// The aurora: curtains hanging over the sky islands, out in the world, so
// they're there to fly between. They wind along where a smooth map crosses
// its middle. The pattern repeats every AURORA_TILE units, so all lookups
// are at whole multiples of it.
// (Keep in step with clouds.rs.)
const AURORA_TILE = 240000.0;
const AURORA_TALL = 14000.0;
const AURORA_FAR = 110000.0;
const AURORA_STEPS = 40;

// How wide a curtain is, in its map's values.
const AURORA_WIDE = 0.045;

// Where `p` (in its pattern) lies across the nearest curtain: 0 on it.
// Two maps slide over each other, so the curtains fold and part as much as
// they drift.
fn aurora_across(p: vec2<f32>) -> f32 {
    let drift = layers.glide.yz;
    // (Nothing in it's finer than the steps taken through it.)
    let bend = vec2(map_at(p * 2.0 + drift).g, map_at(p * 2.0 + drift + 0.37).g) - 0.5;
    let q = p + bend * 0.03;
    return 0.62 * map_at(q * vec2(1.0, 2.0) + drift.yx).g + 0.38 * map_at(q * vec2(3.0, 2.0) - drift * 2.0 + 0.3).g - 0.5;
}

// How much curtain there is from the middle of one to `s` across it.
fn aurora_within(s: f32) -> f32 {
    let x = clamp(s / AURORA_WIDE, -1.0, 1.0);
    let q = x * x;
    return AURORA_WIDE * x * (1.0 - q * (2.0 / 3.0 - q / 5.0));
}

// Where the middle of that is, times how much there is.
fn aurora_middle(s: f32) -> f32 {
    let x = clamp(s / AURORA_WIDE, -1.0, 1.0);
    let q = 1.0 - x * x;
    return -AURORA_WIDE * AURORA_WIDE * q * q * q / 6.0;
}

// Its light at `p` (in its pattern) on a curtain, `f` of the way up it, its
// rays blurred together by `blur` (0 to 1).
fn aurora_at(p: vec2<f32>, f: f32, blur: f32) -> vec3<f32> {
    let drift = layers.glide.yz;
    let bend = map_at(p * 2.0 + drift).gb - 0.5;
    // Rays up it that run along it, and stretches where it's bright or gone,
    // with surges of light passing through.
    let rays = mix(map_at(p * 14.0 + bend * 0.7 + drift * 11.0).b, 0.5, blur);
    let glow = smoothstep(0.3, 0.7, map_at(p * 2.0 - drift * 3.0 + 0.4).g);
    let surge = 0.65 + 0.6 * smoothstep(0.35, 0.8, map_at(p * 5.0 + drift.yx * 17.0).g);
    let up = exp(-f * (5.2 - 3.4 * rays)) * smoothstep(0.0, 0.1, f) * (1.0 - smoothstep(0.8, 1.0, f));
    // Green at the foot, or gold or blue in places, through violet to
    // pink or red.
    let place = map_at(p * 2.0 + 0.7 + drift).g;
    let foot = mix(mix(vec3(0.75, 0.75, 0.15), vec3(0.08, 1.0, 0.45), smoothstep(0.34, 0.44, place)),
        vec3(0.08, 0.6, 1.0), smoothstep(0.55, 0.68, place));
    let head = mix(vec3(1.0, 0.2, 0.35), vec3(0.6, 0.2, 1.0), smoothstep(0.35, 0.6, place));
    let col = mix(foot, head, smoothstep(0.08, 0.55, f));
    return col * up * (0.35 + 1.1 * rays * rays) * glow * surge;
}

// What's seen of it along `dir` before `scene`. The curtains are thin next
// to the steps taken along the view, so what each step passes through is
// worked out from where it crosses them, not from what's at its ends:
// that would catch some and miss others, in a weave of dots and bands.
fn aurora(dir: vec3<f32>, scene: f32) -> vec3<f32> {
    let foot = layers.counts.w;
    let slope = select(dir.y, 1e-4, abs(dir.y) < 1e-4);
    let a = foot / slope;
    let b = (foot + AURORA_TALL) / slope;
    let t0 = max(min(a, b), 0.0);
    let t1 = min(max(a, b), min(scene, AURORA_FAR));
    if t1 <= t0 {
        return vec3(0.0);
    }
    // Stepping between set distances over the ground, each a little further
    // than the last by the same share, whatever the ray's slope: all those
    // up a curtain cross it at the same places. Steps from where each ray
    // came in would slide over what's finer than them, and show as ripples.
    let flat = max(length(dir.xz), 1e-4);
    let way = dir.xz / flat;
    let ends = vec2(abs(foot), abs(foot + AURORA_TALL));
    let within_it = foot * (foot + AURORA_TALL) <= 0.0;
    let most = select(clamp(max(ends.x, ends.y) / max(min(ends.x, ends.y), 1.0), 5.0, 80.0), 80.0, within_it);
    let grow = log(most) / f32(AURORA_STEPS);
    let last = t1 * flat;
    var line = floor(log(max(t0 * flat, last / most)) / grow) + 1.0;
    let here = layers.counts.yz;
    var from_t = t0;
    var from_s = aurora_across(here + way * t0 * flat / AURORA_TILE);
    var sum = vec3(0.0);
    for (var i = 0; i < AURORA_STEPS + 2; i++) {
        if from_t >= t1 {
            break;
        }
        let to_t = min(exp(line * grow) / flat, t1);
        line += 1.0;
        let to_s = aurora_across(here + way * to_t * flat / AURORA_TILE);
        let d = to_s - from_s;
        // Much the same all along, it's as it is at one end.
        let edge = 1.0 - min(from_s * from_s / (AURORA_WIDE * AURORA_WIDE), 1.0);
        let share = select((aurora_within(to_s) - aurora_within(from_s)) / d, edge * edge, abs(d) < 1e-4);
        if share > 0.0 {
            // At the middle of what's crossed.
            let within = aurora_within(to_s) - aurora_within(from_s);
            var k = 0.5;
            if abs(d) >= 1e-4 && abs(within) > 1e-7 {
                let mid = (aurora_middle(to_s) - aurora_middle(from_s)) / within;
                k = clamp((mid - from_s) / d, 0.0, 1.0);
            }
            let t = mix(from_t, to_t, k);
            let f = (t * dir.y - foot) / AURORA_TALL;
            // (Not in one's eyes, and lost far off, where one stands
            // behind another down to the horizon.)
            let seen = smoothstep(0.0, 1500.0, t) * (1.0 - smoothstep(0.3 * AURORA_FAR, AURORA_FAR, t));
            // Its rays are those of the nearest place along the middle of
            // the curtain, wherever in it this step fell: they'd change
            // with every move of the eye otherwise. Steps along it
            // rather than through it pass many at once.
            let e = 0.002;
            var p = here + dir.xz * t / AURORA_TILE;
            var across = vec2(0.0);
            for (var n = 0; n < 2; n++) {
                let s = aurora_across(p);
                let rise = vec2(
                    aurora_across(p + vec2(e, 0.0)) - aurora_across(p - vec2(e, 0.0)),
                    aurora_across(p + vec2(0.0, e)) - aurora_across(p - vec2(0.0, e)),
                ) / (2.0 * e);
                let steep = max(length(rise), 1e-3);
                across = rise / steep;
                p += clamp(-s / steep, -0.006, 0.006) * across;
            }
            // (Of whole steps, though the last may be cut short.)
            let along = abs(dot(way, vec2(-across.y, across.x))) * t * flat * grow / AURORA_TILE;
            let blur = smoothstep(0.0008, 0.004, along);
            sum += aurora_at(p, f, blur) * seen * share * (to_t - from_t) / AURORA_TALL;
        }
        from_t = to_t;
        from_s = to_s;
    }
    // Looking along one it's not blinding. (Held back all together: step
    // by step would depend on how they fall, and show.)
    let all = sum * 9.0;
    return all / (1.0 + 0.45 * max(all.r, max(all.g, all.b)));
}

// All that glows behind the sky islands.
fn space_glow(dir: vec3<f32>) -> vec3<f32> {
    let before = select(1.0, smoothstep(0.98, 1.02, length(on_planet(dir))), dot(dir, PLANET) > 0.0);
    let below = smoothstep(-0.04, 0.1, dir.y + g.beyond.z);
    let haze = mix(1.0 - exp(-abs(dir.y) * 7.0) * 0.85, below, g.beyond.x);
    return dust(dir) * before * haze * g.realm.x;
}

struct Found {
    // Light added, and what's let through.
    @location(0) cloud: vec4<f32>,
    // How far the scene is there (`FAR_UNIT`s).
    @location(1) far: f32,
};

@fragment
fn fs_main(in: CloudOut) -> Found {
    // The furthest of the pixels this one is for: where any see sky, it's
    // the sky's cloud that's missed.
    // (Its corners, that is, which with two across are all there are.)
    let part = i32(layers.map.z);
    let px = vec2<i32>(in.pos.xy) * part;
    let o = part - 1;
    let last = vec2<i32>(textureDimensions(depth_tex)) - 1;
    let d = min(min(textureLoad(depth_tex, min(px, last), 0), textureLoad(depth_tex, min(px + vec2(o, 0), last), 0)),
        min(textureLoad(depth_tex, min(px + vec2(0, o), last), 0), textureLoad(depth_tex, min(px + o, last), 0)));
    let far = g.inv_view_proj * vec4(in.clip, 1.0, 1.0);
    var dir = normalize(far.xyz / far.w);
    var scene = scene_far(in.clip, d);
    if g.water.w > 0.5 {
        // From under water they're found as its surface, were it flat, shows
        // them: bent, and all the sky in one round window. What waves do to
        // that, and what's in the way, the water sees to (`clouds_out` in
        // fluids.wgsl). (1920 x 1080, RX 7900 XTX: 0.32 ms, as much as over
        // it.)
        dir = out_of_water(dir);
        scene = SKY_FAR;
        if dir.y <= 0.0 {
            return Found(vec4(0.0, 0.0, 0.0, 1.0), scene / FAR_UNIT);
        }
    }
    // Sixteen ways to start over every 4 x 4 pixels, which the blend evens
    // out exactly, leaving no pattern.
    let c = vec2<u32>(in.pos.xy) & vec2(3u);
    let x = c.x ^ c.y;
    let jitter = (f32(((x & 1u) << 3u) | ((c.y & 1u) << 2u) | (x & 2u) | ((c.y & 2u) >> 1u)) + 0.5) / 16.0;

    let light = light_along(dir);
    let up = dir.y > 0.0;
    // Without clouds there's still what the weather and volcanoes do, which
    // one has to see coming.
    let cloudy = layers.map.w < 0.5;
    // Nearest first: the caps are under the heaps, the sheets over them.
    // (Snow hides these as it does what's behind them. Funnels and smoke are
    // near enough to go by where they are themselves: before the sky they'd
    // be cut off along the skyline.)
    // (As much of it as is before the sky, not all the way to that: the least
    // snow would leave the stars shining through any cloud.)
    let behind = min(scene, SKY_AIR);
    var out = curtains(dir, scene, jitter, light);
    if cloudy && layers.glide.w > 0.0 {
        let low = rags(dir, scene, jitter, light);
        if g.cloud_cam.y < CLOUD_BASE {
            out = over(low, out);
        }
    }
    if cloudy && g.realm.x > 0.0 {
        out = over(out, drifts(dir, scene, jitter, light));
    }
    out = snowed(out, behind);
    var low = plumes(dir, scene, jitter, light);
    if cloudy {
        low = over(low, snowed(caps(dir, scene, jitter, light), behind));
    }
    if layers.air.w > 0.0 {
        low = over(funnels(dir, scene, jitter, light), low);
    }
    if g.cloud_cam.y < CLOUD_BASE {
        out = over(out, low);
    }
    if cloudy && !up {
        let sheets = over(cirrus(dir, scene, light), over(puffs(dir, scene, light), veil(dir, scene, light)));
        out = over(out, snowed(sheets, behind));
    }
    if cloudy && out.trans > 0.01 {
        out = over(out, snowed(heaps(dir, scene, jitter, light), behind));
    }
    if cloudy && up && out.trans > 0.01 {
        let sheets = over(veil(dir, scene, light), over(puffs(dir, scene, light), cirrus(dir, scene, light)));
        out = over(out, snowed(sheets, behind));
    }
    if g.cloud_cam.y >= CLOUD_BASE {
        out = over(out, low);
    }
    // (From space there are none to see: only the world's own, in the sky.)
    out.col *= 1.0 - g.beyond.x;
    out.trans = mix(out.trans, 1.0, g.beyond.x);
    if g.realm.x > 0.0 && d <= 0.0 && out.trans > 0.01 {
        out.col += out.trans * space_glow(dir);
    }
    // (Over the islands' clouds; the heaps far under let nothing of it
    // through, but it's nearer than them.)
    if g.realm.x > 0.0 && g.beyond.x < 1.0 {
        out.col += out.trans * aurora(dir, scene) * g.realm.x * (1.0 - g.beyond.x);
    }
    return Found(vec4(out.col, out.trans), scene / FAR_UNIT);
}
