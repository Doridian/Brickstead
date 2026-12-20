// Rain and snow: one quad per drop or flake, in a box around the camera
// that they fall through and wrap around, fixed in the world as the
// camera moves. Each is hidden where the roof heights (weather.rs) say
// something above it keeps the weather off. Rain is a thin streak along
// its fall; snow a soft dot that sways. Prefixed with common.wgsl.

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

@vertex
fn vs_main(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> PrecipOut {
    let h = pcg4(i);
    let snow = h.w < g.weather.z;
    let fall = select(g.fall.x, g.fall.y, snow);
    let drift = select(g.fall.z, g.fall.w, snow);
    var p = h.xyz * PRECIP_BOX + vec3(drift, -fall, 0.0) - g.precip.xyz;
    var rel = fract(p / PRECIP_BOX) * PRECIP_BOX - PRECIP_BOX * vec3(0.5, 0.35, 0.5);
    let t = g.cloud_cam.w;
    if snow {
        rel.x += sin(t * 1.1 + h.x * 40.0) * 12.0;
        rel.z += cos(t * 0.9 + h.z * 40.0) * 12.0;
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
    let fade = (1.0 - smoothstep(0.6, 1.0, dist / (PRECIP_BOX.x * 0.5))) * smoothstep(20.0, 60.0, dist);

    let corner = array(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0))[v];
    var pos: vec3<f32>;
    if snow {
        let side = normalize(cross(vec3(0.0, 1.0, 0.0), rel));
        let up = normalize(cross(rel, side));
        let size = FLAKE + dist * 0.002;
        pos = rel + (side * (corner.x - 0.5) + up * (corner.y - 0.5)) * size;
    } else {
        let vel = normalize(vec3(260.0, -RAIN_SPEED, 0.0));
        let side = normalize(cross(vel, rel));
        let width = 0.8 + dist * 0.0012;
        pos = rel + side * (corner.x - 0.5) * width + vel * (corner.y - 0.5) * STREAK;
    }
    out.pos = g.view_proj * vec4(pos, 1.0);
    out.uv = corner;
    out.kind_fade = vec2(select(0.0, 1.0, snow), fade);
    return out;
}

@fragment
fn fs_main(in: PrecipOut) -> @location(0) vec4<f32> {
    let light = g.sky.rgb * 0.7 + vec3(0.35) * g.sun.w + vec3(0.8) * g.weather.w;
    if in.kind_fade.x > 0.5 {
        let d = length(in.uv * 2.0 - 1.0);
        let a = (1.0 - smoothstep(0.4, 1.0, d)) * 0.9 * in.kind_fade.y;
        return vec4(light * 1.3 + vec3(0.05), a);
    }
    let across = 1.0 - abs(in.uv.x * 2.0 - 1.0);
    let along = sin(in.uv.y * 3.14159);
    return vec4(light * 1.1 + vec3(0.05), 0.32 * across * along * in.kind_fade.y);
}
