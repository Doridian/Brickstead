// Rain and snow: one quad per drop or flake, in a box around the camera
// that they fall through and wrap around, fixed in the world as the
// camera moves. Each is hidden where the roof heights (weather.rs) say
// something above it keeps the weather off. Rain is a thin streak along
// its fall, which splashes where it lands; snow a soft dot that sways, or in
// a storm is driven along. (Its parts: shaders.rs.)

@group(1) @binding(0) var<storage, read> roofs: array<f32>;

// Keep in step with sky_gpu.rs.
const PRECIP_BOX = vec3(3200.0, 2000.0, 3200.0);
const RAIN_SPEED = 850.0;
const SNOW_SPEED = 110.0;
// A raindrop's streak length and a flake's size, in units.
const STREAK = 55.0;
const FLAKE = 4.0;

struct PrecipOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // 1 for snow; how strongly it shows.
    @location(1) kind_fade: vec2<f32>,
    // Its own number.
    @location(2) @interpolate(flat) own: f32,
};

fn pcg4(i: u32) -> vec4<f32> {
    var v = vec4(i, i ^ 0x9e3779b9u, i * 3u + 7u, i ^ 0x85ebca6bu) * 1664525u + 1013904223u;
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    v ^= v >> vec4(16u);
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    return vec4<f32>(v) / 4294967295.0;
}

const TAU2 = 6.28318530718;
// How far the storm throws a flake (or spark) that would be at `q` of the box
// at `t`: the air churns, in rolls within rolls, the small ones quicker and
// carried about by the big ones. Each throws less far than it's big, so that
// neighbours fly much the same way, and the rolls can be seen. (Whole waves
// in the box, and in the clock's round.) w: how thick it's there.
fn churned(q: vec3<f32>, t: f32) -> vec4<f32> {
    var p = q * (TAU2 / PRECIP_BOX);
    var thrown = vec3(0.0);
    var waves = array(vec3(2.0, 1.0, 2.0), vec3(4.0, 3.0, 5.0), vec3(9.0, 6.0, 8.0), vec3(17.0, 11.0, 16.0));
    var quick = array(1.3, 2.6, 4.2, 6.8);
    var wide = array(170.0, 62.0, 17.0, 4.0);
    for (var i = 0; i < 4; i++) {
        let a = waves[i] * (p + thrown.zxy * 0.0011) + quick[i] * t * vec3(1.0, -1.0, 1.0) + f32(i) * vec3(1.7, 4.1, 2.9);
        // (As much flows in as out, everywhere: it rolls.)
        thrown += wide[i] * vec3(sin(a.z) + cos(a.y), 0.8 * (sin(a.x) + cos(a.z)), sin(a.y) + cos(a.x));
    }
    p += thrown * 0.0015;
    let flare = sin(3.0 * p.x + 2.0 * p.y - 1.6 * t) + sin(4.0 * p.z - 3.0 * p.y + 2.3 * t)
        + 0.7 * sin(7.0 * p.x - 6.0 * p.z + 5.0 * p.y - 4.1 * t);
    return vec4(thrown, smoothstep(-1.6, 1.5, flare));
}

@vertex
fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> PrecipOut {
    let h = pcg4(i);
    let snow = h.w < g.weather.z;
    let fall = select(g.fall.x, g.fall.y, snow);
    let drift = select(g.fall.z, g.fall.w, snow);
    let along = select(g.rain.z, g.precip.w, snow);
    let q = h.xyz * PRECIP_BOX + vec3(drift, -fall, along);
    let p = q - g.precip.xyz;
    var rel = fract(p / PRECIP_BOX) * PRECIP_BOX - PRECIP_BOX * vec3(0.5, 0.35, 0.5);
    let t = g.cloud_cam.w;
    if snow {
        rel.x += sin(t * 1.1 + h.x * 40.0) * 12.0;
        rel.z += cos(t * 0.9 + h.z * 40.0) * 12.0;
    }
    // In a storm: how it moves, and how much of it is seen.
    let storm = select(0.0, g.wet.z, snow);
    let own = pcg4(i + 90001u);
    let ember = g.wet.w == 2.0;
    let ash = g.wet.w == 3.0;
    var vel = vec3(g.cloud_cam.x, select(-SNOW_SPEED * 2.4, SNOW_SPEED * 2.2, ember), g.cloud_cam.z);
    var shown = 1.0;
    if storm > 0.0 {
        const DT = 0.05;
        let now = churned(q, t);
        rel += storm * now.xyz;
        vel += storm * (now.xyz - churned(q - vel * DT, t - DT).xyz) / DT;
        // Thick here and thin there.
        shown = mix(1.0, smoothstep(-0.12, 0.12, now.w - own.x), storm);
    }

    var out: PrecipOut;
    out.pos = vec4(0.0, 0.0, -2.0, 1.0);
    // Under a roof: nothing.
    let n = i32(g.roofs.w);
    let c = vec2<i32>(floor((rel.xz - g.roofs.xy) / g.roofs.z));
    if all(c >= vec2(0)) && all(c < vec2(n)) {
        if g.cloud_cam.y + rel.y < roofs[c.y * n + c.x] {
            return out;
        }
    }
    let dist = length(rel);
    // (A drop passing right by is only a blur; a flake can be seen.)
    let close = select(smoothstep(60.0, 220.0, dist), smoothstep(20.0, 60.0, dist), snow);
    let fade = (1.0 - smoothstep(0.6, 1.0, dist / (PRECIP_BOX.x * 0.5))) * close * shown;

    let corner = array(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0))[v];
    var pos: vec3<f32>;
    if snow {
        let side = normalize(cross(vec3(0.0, 1.0, 0.0), rel));
        let up = normalize(cross(rel, side));
        var size = (FLAKE + dist * 0.002) * select(1.0, 0.55, g.wet.w == 1.0 || ember);
        // (Sparks, and now and then a burning flake.)
        size *= select(1.0, 0.7 + 1.8 * pow(own.y, 8.0), ember);
        // (Most ash is fine, and flakes of it turn over as they fall.)
        size *= select(1.0, 0.35 + 0.8 * own.y * own.y, ash);
        let flat = select(1.0, 0.25 + 0.75 * abs(sin(t * (1.0 + 2.0 * own.z) + own.x * 40.0)), ash);
        pos = rel + (side * (corner.x - 0.5) + up * (corner.y - 0.5) * flat) * size;
        if g.wet.z > 0.0 {
            // Drawn out along the wind.
            let fast = max(length(vel), 1.0);
            let to = vel / fast;
            let thin = normalize(cross(to, rel));
            let drawn = clamp(fast / 150.0, 1.0, 9.0);
            let long = rel + thin * (corner.x - 0.5) * size * 0.8 + to * (corner.y - 0.5) * size * drawn;
            pos = mix(pos, long, g.wet.z);
        }
    } else {
        let vel = normalize(vec3(g.rain.x, -RAIN_SPEED, g.rain.y));
        let side = normalize(cross(vel, rel));
        let width = 0.8 + dist * 0.0012;
        pos = rel + side * (corner.x - 0.5) * width + vel * (corner.y - 0.5) * STREAK;
    }
    out.pos = g.view_proj * vec4(pos, 1.0);
    out.uv = corner;
    out.own = h.y;
    out.kind_fade = vec2(select(0.0, 1.0, snow), fade);
    return out;
}

@fragment
fn fs_main(in: PrecipOut) -> @location(0) vec4<f32> {
    let light = g.sky.rgb * 0.7 + vec3(0.35) * g.sun.w + vec3(0.8) * g.weather.w;
    if in.kind_fade.x > 0.5 {
        let d = length(in.uv * 2.0 - 1.0);
        let a = (1.0 - smoothstep(0.4, 1.0, d)) * 0.9 * in.kind_fade.y;
        // Embers glow, and die down and flare up.
        if g.wet.w == 2.0 {
            let hot = 0.55 + 0.45 * sin(g.cloud_cam.w * (4.0 + 6.0 * in.own) + in.own * 60.0);
            return vec4(mix(vec3(1.6, 0.25, 0.03), vec3(3.4, 1.5, 0.35), hot), a);
        }
        if g.wet.w == 3.0 {
            // Ragged grey flakes, a few still smouldering. (Under the roof
            // the picture's made much brighter: any paler, and it's snow.)
            let q = in.uv * 2.0 - 1.0;
            let round = atan2(q.y, q.x);
            let edge = 0.7 + 0.17 * sin(3.0 * round + in.own * 40.0) + 0.13 * sin(5.0 * round + in.own * 90.0);
            let shape = (1.0 - smoothstep(0.75 * edge, edge, d)) * in.kind_fade.y;
            let hot = step(0.86, in.own) * smoothstep(0.35, 0.8, d / edge);
            return vec4(mix(vec3(0.028, 0.025, 0.024) * (0.7 + in.own), vec3(1.1, 0.24, 0.04), hot), 0.85 * shape);
        }
        // Sand's finer and darker.
        let sand = g.wet.w;
        let c = mix(vec3(1.0), vec3(0.80, 0.55, 0.32), sand);
        return vec4((light * 1.3 + vec3(0.05)) * c, a * mix(1.0, 0.7, sand));
    }
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    let along = sin(in.uv.y * 3.14159);
    return vec4(light * 1.1 + vec3(0.05), 0.32 * across * along * in.kind_fade.y);
}

// Splashes: each a few droplets thrown up from where a drop landed, one
// after another somewhere else round the camera.
const SPLASH_BOX = 1600.0;
const SPLASH_LASTS = 0.32;

struct SplashOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    // How old it is (0 to 1), its own number, and how strongly it shows.
    @location(1) @interpolate(flat) age_own_fade: vec3<f32>,
};

@vertex
fn vs_splash(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> SplashOut {
    var out: SplashOut;
    out.pos = vec4(0.0, 0.0, -2.0, 1.0);
    let beat = g.water.x / SPLASH_LASTS + pcg4(i).x;
    let turn = floor(beat);
    let age = beat - turn;
    let h = pcg4(i + u32(turn) * 7919u);
    // (The rain's box is two of these across.)
    let xz = fract(h.xy - g.precip.xz / SPLASH_BOX) * SPLASH_BOX - 0.5 * SPLASH_BOX;
    let n = i32(g.roofs.w);
    let c = vec2<i32>(floor((xz - g.roofs.xy) / g.roofs.z));
    if any(c < vec2(0)) || any(c >= vec2(n)) {
        return out;
    }
    let top = roofs[c.y * n + c.x];
    let rel = vec3(xz.x, top - g.cloud_cam.y, xz.y);
    let dist = length(rel);
    if top < -1e6 || h.z < g.weather.z || dist > 0.5 * SPLASH_BOX {
        return out;
    }
    let corner = array(vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(-1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0))[v];
    let side = normalize(cross(vec3(0.0, 1.0, 0.0), rel));
    let size = (4.0 + 3.0 * h.w) * (1.0 + dist * 0.0012);
    let pos = rel + side * corner.x * size + vec3(0.0, corner.y * size + 0.2, 0.0);
    out.pos = g.view_proj * vec4(pos, 1.0);
    out.uv = corner;
    out.age_own_fade = vec3(age, h.w, 1.0 - smoothstep(0.25, 0.5, dist / SPLASH_BOX));
    return out;
}

@fragment
fn fs_splash(in: SplashOut) -> @location(0) vec4<f32> {
    let age = in.age_own_fade.x;
    var much = 0.0;
    for (var k = 0; k < 5; k++) {
        let r = fract(in.age_own_fade.y * vec2(17.3, 41.9) + f32(k) * vec2(0.618, 0.387));
        // Out and up, and down again.
        let at = vec2((f32(k) - 2.0 + r.x - 0.5) * 0.42 * age, (1.6 + 1.6 * r.y) * age * (1.0 - age));
        let size = 0.085 * (1.0 - 0.5 * age);
        much = max(much, 1.0 - smoothstep(0.35 * size, size, length(in.uv - at)));
    }
    let light = g.sky.rgb * 0.7 + vec3(0.35) * g.sun.w + vec3(0.8) * g.weather.w;
    return vec4(light * 1.25 + vec3(0.06), 0.5 * much * (1.0 - age * age) * in.age_own_fade.z);
}
