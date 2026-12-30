// The sky behind everything: a fullscreen triangle drawn first, shading
// each pixel by the direction it looks in. Darker towards the zenith and
// the fog colour at the horizon (so far terrain fades into it), with the
// sun, the moon opposite it, and stars that turn with them and come out
// at night. (Its parts: shaders.rs.)

struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) clip: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> SkyOut {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    let clip = uv * 2.0 - 1.0;
    return SkyOut(vec4(clip, 0.0, 1.0), clip);
}

fn hash3(c: vec3<i32>) -> vec3<f32> {
    // pcg3d.
    var v = bitcast<vec3<u32>>(c) * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return vec3<f32>(v) / 4294967295.0;
}

// Star grid cells per unit of direction.
const STAR_CELLS = 160.0;

fn stars(dir: vec3<f32>) -> f32 {
    // Into the stars' frame, which turns with the sun about z.
    let a = g.sun_dir.w;
    let p = vec3(cos(a) * dir.x + sin(a) * dir.y, -sin(a) * dir.x + cos(a) * dir.y, dir.z);
    let cell = vec3<i32>(floor(p * STAR_CELLS));
    let h = hash3(cell);
    if h.x < 0.985 {
        return 0.0;
    }
    let star = normalize(vec3<f32>(cell) + 0.2 + 0.6 * hash3(cell + 7));
    let d = length(p - star) * STAR_CELLS;
    return (1.0 - smoothstep(0.1, 0.45, d)) * (0.35 + 0.65 * h.y * h.y);
}

// Smooth 3D value noise, 0 to 1, about a feature a unit.
fn noise3(p: vec3<f32>) -> f32 {
    let c = floor(p);
    let t = p - c;
    let u = t * t * (3.0 - 2.0 * t);
    let i = vec3<i32>(c);
    let x0 = mix(
        mix(hash3(i).x, hash3(i + vec3(1, 0, 0)).x, u.x),
        mix(hash3(i + vec3(0, 1, 0)).x, hash3(i + vec3(1, 1, 0)).x, u.x), u.y);
    let x1 = mix(
        mix(hash3(i + vec3(0, 0, 1)).x, hash3(i + vec3(1, 0, 1)).x, u.x),
        mix(hash3(i + vec3(0, 1, 1)).x, hash3(i + vec3(1, 1, 1)).x, u.x), u.y);
    return mix(x0, x1, u.z);
}

fn fbm3(p: vec3<f32>) -> f32 {
    return noise3(p) * 0.5 + noise3(p * 2.1 + 3.7) * 0.28 + noise3(p * 4.3 + 9.1) * 0.14 + noise3(p * 8.9 + 1.3) * 0.08;
}

// The world, seen from space at `col` along `dir`: a ball under one, with
// its clouds, and the air round it blue in the sun.
fn with_world(col: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let under = -g.beyond.z - dir.y;
    let sun = normalize(g.sun_dir.xyz);
    // Its day and night: here, and the side one looks at a little further on.
    let level = dir.xz / max(length(dir.xz), 1e-3);
    let edge = exp(-max(under, 0.0) * 5.0);
    let day = smoothstep(-0.28, 0.4, sun.y + 0.45 * edge * dot(level, sun.xz));
    let blue = vec3(0.16, 0.38, 1.0);
    let air = 0.75 * exp(min(under, 0.0) * 55.0) + 0.22 * exp(min(under, 0.0) * 13.0);
    let round = col + blue * air * (0.05 + 0.95 * day);
    if under < 0.0 {
        return round;
    }
    // On the ball: closer together towards its edge.
    let q = dir.xz / (under + 0.08) * 0.4 + g.water.x * 0.0006;
    let bend = fbm3(vec3(q * 1.3, 7.0));
    let cloud = smoothstep(0.46, 0.72, fbm3(vec3(q * 2.2 + 1.6 * bend, 2.0)));
    let land = smoothstep(0.5, 0.56, fbm3(vec3(q * 0.8 + 11.0, 5.0)));
    var skin = mix(vec3(0.012, 0.05, 0.17), vec3(0.05, 0.11, 0.045), land);
    skin = mix(skin, vec3(0.62, 0.66, 0.78), cloud * 0.9);
    skin = mix(skin, blue * 0.75, 0.2 + 0.75 * exp(-under * 16.0));
    let shown = skin * (0.02 + 0.98 * day);
    return mix(round, shown, smoothstep(0.0, 0.006, under));
}

// The sky over the sky islands: space, with stars and a ringed planet, and
// a violet glow at the horizon. The galaxy's dust and the aurora are drawn
// with the clouds, at half the size (`space_glow` in clouds.wgsl).
fn space_sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, -1.0, 1.0);
    let out = g.beyond.x;
    var col = mix(vec3(0.035, 0.02, 0.10), vec3(0.008, 0.008, 0.035), smoothstep(-0.1, 0.8, up));
    col = mix(col, vec3(0.0015, 0.0015, 0.005), out);
    // Stars: many, of a few colours, and more in the galaxy's band.
    let band = galaxy_band(dir);
    let near = stars(dir) * 1.5;
    let more = stars(dir.zxy) * (0.3 + band + 0.5 * out);
    col += vec3(0.8, 0.87, 1.0) * near + vec3(1.0, 0.85, 0.7) * more;
    // The planet, lit by the sun from its side, and its ring.
    let to = normalize(PLANET);
    let across = normalize(cross(vec3(0.25, 1.0, 0.1), to));
    let over = cross(to, across);
    let ahead = dot(dir, to);
    let p = on_planet(dir);
    let d = length(p);
    let aa = fwidth(d) + 1e-4;
    if ahead > 0.5 {
        // The ring is a flat disc seen aslant.
        let tilt = vec2(p.x * 0.94 + p.y * 0.34, (p.y * 0.94 - p.x * 0.34) * 3.6);
        let r = length(tilt);
        let gaps = 0.55 + 0.45 * sin(r * 38.0) * sin(r * 13.0 + 1.0);
        let ring = smoothstep(1.35, 1.42, r) * (1.0 - smoothstep(2.05, 2.15, r)) * gaps * 0.75;
        let behind = tilt.y > 0.0;
        let globe = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, d);
        if globe > 0.0 {
            let z = sqrt(max(1.0 - d * d, 0.0));
            let n = across * p.x + over * p.y - to * z;
            let day = smoothstep(-0.15, 0.7, dot(n, normalize(vec3(0.7, 0.5, 0.35))));
            let bands = fbm3(vec3(p.x * 1.2, p.y * 6.0 + fbm3(vec3(p * 2.0, 1.0)) * 1.5, 4.0));
            let skin = mix(vec3(0.75, 0.38, 0.42), vec3(0.98, 0.78, 0.6), bands);
            let limb = pow(1.0 - z, 3.0);
            col = mix(col, skin * (0.03 + 0.8 * day) + vec3(0.5, 0.35, 0.8) * limb * (0.1 + day) * 0.5, globe);
        }
        let halo = exp(-max(d - 1.0, 0.0) * 5.0) * (1.0 - globe);
        col += vec3(0.35, 0.22, 0.5) * halo * 0.35;
        col = mix(col, vec3(0.85, 0.72, 0.62), ring * select(1.0, 1.0 - globe, behind));
    }
    // Down to the haze the far islands fade into.
    col = mix(col, g.sky.rgb, exp(-abs(up) * 7.0) * 0.85 * (1.0 - out));
    if out > 0.0 {
        col = mix(col, with_world(col, dir), out);
    }
    return col;
}

// The sky over the depths: smoke, lit from under by what burns there.
fn hell_sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let t = g.water.x;
    // A ceiling of smoke, rolling.
    let q = dir.xz / (up + 0.18);
    let roll = vec3(q * 0.9 + vec2(0.012, 0.007) * t, 0.02 * t);
    let smoke = fbm3(roll * 1.4 + fbm3(roll * 2.0) * 1.3);
    let lit = smoothstep(0.62, 0.3, smoke);
    var col = mix(vec3(0.012, 0.004, 0.005), vec3(0.3, 0.04, 0.008), lit * lit);
    // Now and then something far off flares up behind it.
    let flare = pow(noise3(vec3(q * 0.35, 0.35 * t)), 6.0);
    col += vec3(1.0, 0.36, 0.08) * flare * lit * 1.6;
    return mix(col, g.sky.rgb * 1.2, exp(-up * 6.0));
}

// How far across the moon is (radians, half of it).
const MOON_SIZE = 0.036;

// The moon over the sky `col` along `dir`: a ball lit by the sun from
// wherever that is, so it waxes and wanes as it goes round.
fn with_moon(col: vec3<f32>, dir: vec3<f32>, night: f32, above: f32) -> vec3<f32> {
    let to = g.moon.xyz;
    let m = dot(dir, to);
    if m < 0.9 {
        return col;
    }
    let across = normalize(cross(vec3(0.0, 0.0, 1.0), to));
    let over = cross(to, across);
    let p = vec2(dot(dir, across), dot(dir, over)) / MOON_SIZE;
    let d = length(p);
    let halo = vec3(0.6, 0.7, 0.9) * exp(-max(d - 1.0, 0.0) * 0.55) * 0.09 * g.moon.w * night * above;
    let on = 1.0 - smoothstep(0.96, 1.03, d);
    if on <= 0.0 {
        return col + halo;
    }
    let n = across * p.x + over * p.y - to * sqrt(max(1.0 - d * d, 0.0));
    let lit = smoothstep(-0.04, 0.22, dot(n, normalize(g.sun_dir.xyz)));
    // Its seas, and the brighter splashes of craters.
    let at = vec3(p, 3.0);
    let seas = smoothstep(0.44, 0.62, fbm3(at * 1.7 + 5.0));
    let spots = smoothstep(0.68, 0.82, noise3(at * 4.5));
    let face = vec3(0.98, 0.97, 0.90) * (1.0 - 0.42 * seas + 0.15 * spots);
    // The dark side hides the stars behind it, a little lit by the earth.
    // By day only the lit part shows, faintly.
    let dark = mix(col, vec3(0.012, 0.016, 0.03) * (0.6 + face), night);
    let shown = mix(dark, mix(col, face * 1.25, max(night, 0.28)), lit);
    return mix(col + halo, shown, on * above);
}

// Shooting stars over the sky islands: one now and then, and every few
// minutes a shower of them.
fn falling_stars(dir: vec3<f32>) -> vec3<f32> {
    let shower = smoothstep(0.55, 0.95, sin(g.water.x * TAU / 250.0));
    var out = vec3(0.0);
    for (var i = 0; i < 6; i++) {
        // Each its own beat of 2.5 s, whole numbers of them in CLOCK.
        let beat = g.water.x / 2.5 + f32(i) * 0.37;
        let n = floor(beat);
        let h = fract(sin(vec4(1.0, 2.0, 3.0, 4.0) * (n * 12.99 + f32(i) * 78.23 + 3.7)) * 43758.5453);
        if h.w > mix(0.05, 0.85, shower) {
            continue;
        }
        let age = (beat - n) * 2.5 / (0.5 + 0.5 * h.z);
        if age > 1.0 {
            continue;
        }
        // From up there somewhere, all falling about the same way.
        let a = h.x * TAU;
        let from_ = normalize(vec3(cos(a), 0.35 + 1.1 * h.y, sin(a)));
        let way = normalize(cross(from_, normalize(vec3(0.3, 1.0, 0.8 * (h.z - 0.5)))));
        let head = normalize(from_ + way * (0.5 * age));
        let tail = normalize(from_ + way * (0.5 * age - 0.16 * min(age * 4.0, 1.0)));
        let line = head - tail;
        let k = clamp(dot(dir - tail, line) / max(dot(line, line), 1e-6), 0.0, 1.0);
        let off = length(dir - tail - line * k);
        let bright = k * k * smoothstep(0.0, 0.1, age) * (1.0 - smoothstep(0.6, 1.0, age));
        out += mix(vec3(0.5, 0.7, 1.0), vec3(1.0, 0.95, 0.85), k) * bright * exp(-off * off / (0.0016 * 0.0016)) * 2.2;
    }
    return out;
}

@fragment
fn fs_main(in: SkyOut) -> @location(0) vec4<f32> {
    // The near plane is at depth 1 with reversed depth.
    let far = g.inv_view_proj * vec4(in.clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    let up = max(dir.y, 0.0);
    var col = mix(g.sky.rgb, g.sky.rgb * mix(vec3(0.55, 0.7, 0.95), vec3(0.30, 0.44, 0.95), g.sunset.w), sqrt(up));
    col = dusky(col, dir);

    // Nothing shows through the ground: fade the lights below the horizon.
    // (From space that's further down.)
    let ground = -g.beyond.z * g.beyond.x;
    let above = smoothstep(ground - 0.03, ground + 0.02, dir.y);
    // Stars come out once the last of the day's light has gone, the low ones
    // last.
    let night = smoothstep(-0.08 - 0.10 * (1.0 - up), -0.30, g.sun_dir.y);
    // (Both worked out where they show: `fwidth` in there is of a
    // uniform branch.)
    if g.realm.x > 0.0 {
        col = mix(col, space_sky(dir), g.realm.x) + falling_stars(dir) * g.realm.x * above;
    }
    if g.realm.y > 0.0 {
        // (Hidden in a storm of embers.)
        let deep = mix(hell_sky(dir), g.sky.rgb, 1.0 - exp(-snowed_under(SKY_AIR)));
        return vec4(mix(col, deep, g.realm.y), 1.0);
    }
    col += vec3(0.9, 0.92, 1.0) * stars(dir) * night * above;

    let sun = normalize(g.sun_dir.xyz);
    let low = smoothstep(-0.05, 0.3, sun.y);
    let s = dot(dir, sun);
    let disc = smoothstep(0.99885, 0.9991, s);
    let glow = pow(max(s, 0.0), 300.0) * 0.5 + pow(max(s, 0.0), 12.0) * mix(0.3 * g.sunset.w, 0.12, low);
    // (Low, it's dim enough to look at; and it sets behind the horizon.)
    let shown = disc * mix(2.9, 10.8, low) * smoothstep(-0.004, 0.004, dir.y - ground);
    col += g.sunset.rgb * (shown + 0.9 * glow * above);
    col = with_moon(col, dir, night, above);
    // The mist, looking out through all of it (it's nearest its thickest
    // low down, and thin overhead).
    if g.realm.x + g.realm.y <= 0.0 {
        col = mix(col, haze_colour(dir), 1.0 - exp(-mist(dir * SKY_AIR) - snowed_under(SKY_AIR)));
    }
    // Down in a cave there's no sky under one, only rock that isn't drawn.
    col *= 1.0 - g.realm.z * smoothstep(-0.02, -0.12, dir.y);
    return vec4(col, 1.0);
}
