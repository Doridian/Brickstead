// The sky behind everything: a fullscreen triangle drawn first, shading
// each pixel by the direction it looks in. Darker towards the zenith and
// the fog colour at the horizon (so far terrain fades into it), with the
// sun, the moon opposite it, and stars that turn with them and come out
// at night. Prefixed with common.wgsl.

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

// The ringed planet over the sky islands: which way, and how big (the
// sine of its radius).
const PLANET = vec3(-0.62, 0.42, -0.66);
const PLANET_SIZE = 0.17;

// The sky over the sky islands: space, with the dust and stars of a
// galaxy, a ringed planet, and a violet glow at the horizon.
fn space_sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, -1.0, 1.0);
    var col = mix(vec3(0.035, 0.02, 0.10), vec3(0.008, 0.008, 0.035), smoothstep(-0.1, 0.8, up));
    // Clouds of dust, thickest in a band across the sky.
    let band = exp(-pow(dot(dir, normalize(vec3(0.5, 0.62, -0.6))) * 2.6, 2.0));
    let warp = vec3(fbm3(dir * 2.3), fbm3(dir * 2.3 + 11.0), fbm3(dir * 2.3 + 23.0));
    let dust = fbm3(dir * 3.0 + warp * 2.2);
    let fine = fbm3(dir * 6.0 - warp * 1.5 + 5.0);
    let thick = smoothstep(0.38, 0.85, dust) * (0.25 + 0.75 * band);
    let hue = smoothstep(0.35, 0.7, fine);
    col += mix(vec3(0.42, 0.12, 0.55), vec3(0.06, 0.34, 0.55), hue) * thick * 0.75;
    col += vec3(0.9, 0.55, 0.65) * pow(thick, 3.0) * 0.6;
    // Stars: many, of a few colours, and more in the band.
    let s = stars(dir) * 1.5 + stars(dir.zxy) * (0.3 + band);
    col += mix(vec3(0.8, 0.87, 1.0), vec3(1.0, 0.85, 0.7), hue) * s;
    // The planet, lit by the sun from its side, and its ring.
    let to = normalize(PLANET);
    let across = normalize(cross(vec3(0.25, 1.0, 0.1), to));
    let over = cross(to, across);
    let ahead = dot(dir, to);
    let p = vec2(dot(dir, across), dot(dir, over)) / PLANET_SIZE;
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
    // Slow curtains of light.
    let q = dir.xz / (abs(dir.y) + 0.3);
    let bend = noise3(vec3(q * 1.3, 0.03 * g.water.x)) * 2.4;
    let fold = noise3(vec3(q.x * 0.7 + bend, q.y * 0.5 - bend * 0.4, 0.05 * g.water.x + 7.0));
    let curtain = smoothstep(0.5, 0.85, fold) * (0.55 + 0.45 * noise3(vec3(q * 9.0 + bend * 3.0, 0.2 * g.water.x)));
    col += mix(vec3(0.1, 0.7, 0.55), vec3(0.5, 0.25, 0.9), up) * curtain * smoothstep(0.08, 0.35, up) * (1.0 - smoothstep(0.5, 0.95, up)) * 0.22;
    // Down to the haze the far islands fade into.
    return mix(col, g.sky.rgb, exp(-abs(up) * 7.0) * 0.85);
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

@fragment
fn fs_main(in: SkyOut) -> @location(0) vec4<f32> {
    // The near plane is at depth 1 with reversed depth.
    let far = g.inv_view_proj * vec4(in.clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    let up = max(dir.y, 0.0);
    var col = mix(g.sky.rgb, g.sky.rgb * vec3(0.55, 0.7, 0.95), sqrt(up));

    // Nothing shows through the ground: fade the lights below the horizon.
    let above = smoothstep(-0.03, 0.02, dir.y);
    let night = clamp((0.6 - g.sun.w) / 0.35, 0.0, 1.0);
    // (Both worked out where they show: `fwidth` in there is of a
    // uniform branch.)
    if g.realm.x > 0.0 {
        col = mix(col, space_sky(dir), g.realm.x);
    }
    if g.realm.y > 0.0 {
        return vec4(mix(col, hell_sky(dir), g.realm.y), 1.0);
    }
    col += vec3(0.9, 0.92, 1.0) * stars(dir) * night * above;

    let sun = normalize(g.sun_dir.xyz);
    let low = smoothstep(-0.05, 0.3, sun.y);
    let sun_colour = mix(vec3(1.0, 0.55, 0.25), vec3(1.0, 0.96, 0.88), low);
    let s = dot(dir, sun);
    let disc = smoothstep(0.99885, 0.9991, s);
    let glow = pow(max(s, 0.0), 300.0) * 0.5 + pow(max(s, 0.0), 12.0) * 0.12 * low;
    col += sun_colour * (disc * 12.0 + glow) * above;

    let m = dot(dir, -sun);
    let moon = smoothstep(0.99925, 0.9995, m);
    col = mix(col, vec3(0.75, 0.78, 0.85), moon * above * max(night, 0.15));
    col += vec3(0.6, 0.7, 0.9) * pow(max(m, 0.0), 400.0) * 0.08 * night * above;
    // The mist, looking out through all of it (it's nearest its thickest
    // low down, and thin overhead).
    if g.realm.x + g.realm.y <= 0.0 {
        col = mix(col, g.sky.rgb, 1.0 - exp(-mist(dir * 9000.0)));
    }
    return vec4(col, 1.0);
}
