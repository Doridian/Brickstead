// Clouds, after the opaque scene: each pixel marches its ray through the
// cloud layer up to whatever the depth buffer says is in the way, adding
// up cloud lit by the sun through the cloud above it and by the sky. How
// cloudy it is comes from the weather grid (weather.rs), so fronts and
// storms have edges you can see coming. Under rainy parts of the grid
// rain hangs in the air as grey curtains, and lightning's bolt is drawn
// here too. Blended premultiplied over the scene. Prefixed with
// common.wgsl.

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(2) @binding(0) var noise_tex: texture_2d<f32>;
@group(2) @binding(1) var noise_sampler: sampler;

// The layer's base and top, world units.
const CLOUD_BASE = 5200.0;
const CLOUD_TOP = 8800.0;
// How far clouds are drawn, and how many steps the march takes.
const CLOUD_FAR = 100000.0;
const CLOUD_STEPS = 40;
// Extinction per unit at density 1.
const CLOUD_SIGMA = 0.004;
// Steps towards the light, and their length.
const LIGHT_STEPS = 3;
const LIGHT_STEP = 400.0;
// How far rain curtains reach, and their haze per unit in full rain.
const RAIN_FAR = 60000.0;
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

// The weather grid's look at camera-relative `rel` (x, z), bilinear.
fn look_at(rel: vec2<f32>) -> vec4<f32> {
    let n = i32(g.grid.w);
    let c = clamp((rel - g.grid.xy) / g.grid.z, vec2(0.0), vec2(f32(n - 1)));
    let i0 = vec2<i32>(floor(c));
    let i1 = min(i0 + 1, vec2(n - 1));
    let f = c - vec2<f32>(i0);
    let a = mix(g.cells[i0.y * n + i0.x], g.cells[i0.y * n + i1.x], f.x);
    let b = mix(g.cells[i1.y * n + i0.x], g.cells[i1.y * n + i1.x], f.x);
    return mix(a, b, f.y);
}

fn tex(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(noise_tex, noise_sampler, uv, 0.0);
}

// Cloud density at `p` (the clouds' field: drifted x and z, world y),
// where the weather looks like `look`.
fn density(p: vec3<f32>, look: vec4<f32>) -> f32 {
    let h = (p.y - CLOUD_BASE) / (CLOUD_TOP - CLOUD_BASE);
    if h <= 0.0 || h >= 1.0 {
        return 0.0;
    }
    let cover = look.x;
    let shape = tex(p.xz / 60000.0).r * 0.62 + tex(p.xz / 17000.0 + vec2(0.37, 0.71)).g * 0.38;
    let thr = mix(0.8, 0.18, cover);
    let base = clamp((shape - thr) / (1.0 - thr) * 2.2, 0.0, 1.0);
    // Heaped up where thick: tall in storms, flat in fair weather.
    let tall = mix(0.3, 1.0, smoothstep(0.55, 1.0, cover));
    var d = clamp(base - h / tall, 0.0, 1.0) * smoothstep(0.0, 0.06, h);
    if d <= 0.0 {
        return 0.0;
    }
    // Worn at the edges by finer noise, which moves with height so they
    // billow.
    let detail = tex(p.xz / 3200.0 + vec2(h * 0.41, h * 0.27)).b;
    d = d - (1.0 - detail) * 0.45 * (1.0 - d);
    return max(d, 0.0) * mix(1.0, 3.0, look.y);
}

// Smooth 1D noise in -1..1.
fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let h = fract(sin(vec2(i, i + 1.0) * 127.1) * 43758.5453) * 2.0 - 1.0;
    return mix(h.x, h.y, f * f * (3.0 - 2.0 * f));
}

// How bright lightning's bolt is along `dir`, up to `scene` away.
fn bolt(dir: vec3<f32>, scene: f32) -> f32 {
    if g.bolt.w == 0.0 {
        return 0.0;
    }
    let b = g.bolt.xyz;
    let dxz = dir.xz;
    let l2 = dot(dxz, dxz);
    if l2 < 1e-6 {
        return 0.0;
    }
    // Where the ray passes the bolt's line, and at what height.
    let t = dot(b.xz, dxz) / l2;
    if t <= 0.0 || t > scene {
        return 0.0;
    }
    let y = dir.y * t;
    let top = CLOUD_BASE - g.cloud_cam.y;
    let h = (y - b.y) / (top - b.y);
    if h < 0.0 || h > 1.0 {
        return 0.0;
    }
    let s = g.bolt.w;
    let reach = (top - b.y) * 0.3;
    let jag = noise1(h * 7.0 + s) * 0.6 + noise1(h * 29.0 + s * 1.7) * 0.25 + noise1(h * 97.0 + s * 2.3) * 0.08;
    let side = normalize(vec2(-dxz.y, dxz.x));
    let e = abs(dot(dxz * t - b.xz, side) - jag * reach);
    let width = 20.0 + t * 0.0012;
    return exp(-e * e / (width * width)) * 4.0 + exp(-e / (width * 25.0)) * 0.2;
}

@fragment
fn fs_main(in: CloudOut) -> @location(0) vec4<f32> {
    let px = vec2<i32>(in.pos.xy);
    let d = textureLoad(depth_tex, px, 0);
    let far = g.inv_view_proj * vec4(in.clip, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w);
    // How far the scene is along the ray (nothing is at depth 0).
    var scene = 1e9;
    if d > 0.0 {
        let p = g.inv_view_proj * vec4(in.clip, d, 1.0);
        scene = length(p.xyz / p.w);
    }
    let cam_y = g.cloud_cam.y;
    let jitter = fract(sin(dot(in.pos.xy, vec2(12.9898, 78.233))) * 43758.5453);

    var col = vec3(0.0);
    var trans = 1.0;

    // The light: the sun, or the moon opposite it by night.
    let sun_dir = normalize(g.sun_dir.xyz);
    let by_day = sun_dir.y > 0.0;
    let to_light = select(-sun_dir, sun_dir, by_day);
    let low = smoothstep(-0.05, 0.3, sun_dir.y);
    let sun_colour = mix(vec3(1.0, 0.55, 0.25), vec3(1.0, 0.96, 0.88), low);
    let light = select(vec3(0.05, 0.06, 0.09), sun_colour * length(g.sun.xyz) * 1.1, by_day);
    let ambient = g.sky.rgb * 0.75 + vec3(0.06) * g.sun.w + vec3(0.7, 0.75, 1.0) * g.weather.w;
    let forward = pow(max(dot(dir, to_light), 0.0), 6.0);

    // Rain curtains, in front of the clouds: a few samples of the grid's
    // rain along the ray below the cloud base.
    var below = min(scene, RAIN_FAR);
    if dir.y > 0.0 {
        below = min(below, (CLOUD_BASE - cam_y) / dir.y);
    }
    if below > 0.0 {
        var haze = 0.0;
        for (var i = 0; i < 6; i++) {
            let t = (f32(i) + jitter) / 6.0 * below;
            haze += look_at((dir * t).xz).y * smoothstep(1500.0, 5000.0, t);
        }
        let a = 1.0 - exp(-haze / 6.0 * below * RAIN_HAZE);
        col += a * ambient * 0.8;
        trans *= 1.0 - a;
    }

    // The cloud layer along the ray, up to the scene.
    var t0 = 0.0;
    var t1 = 0.0;
    if abs(dir.y) > 1e-4 {
        let ta = (CLOUD_BASE - cam_y) / dir.y;
        let tb = (CLOUD_TOP - cam_y) / dir.y;
        t0 = max(min(ta, tb), 0.0);
        t1 = max(ta, tb);
    } else if cam_y > CLOUD_BASE && cam_y < CLOUD_TOP {
        t1 = CLOUD_FAR;
    }
    t1 = min(min(t1, CLOUD_FAR), scene);
    if t1 > t0 {
        let step = (t1 - t0) / f32(CLOUD_STEPS);
        for (var i = 0; i < CLOUD_STEPS; i++) {
            let t = t0 + (f32(i) + jitter) * step;
            let rel = dir * t;
            let p = vec3(g.cloud_cam.x + rel.x, cam_y + rel.y, g.cloud_cam.z + rel.z);
            let look = look_at(rel.xz);
            let dens = density(p, look);
            if dens <= 0.002 {
                continue;
            }
            // Cloud between here and the light.
            var shade = 0.0;
            for (var k = 1; k <= LIGHT_STEPS; k++) {
                shade += density(p + to_light * (f32(k) * LIGHT_STEP), look);
            }
            let through = exp(-shade * CLOUD_SIGMA * LIGHT_STEP * 1.3);
            let h = (p.y - CLOUD_BASE) / (CLOUD_TOP - CLOUD_BASE);
            // Rain clouds are dark underneath.
            let dark = mix(1.0, 0.45, look.y * (1.0 - h));
            let lit = (light * through * (0.55 + 1.2 * forward) + ambient * (0.55 + 0.45 * h)) * dark;
            let a = 1.0 - exp(-dens * CLOUD_SIGMA * step);
            let fog = 1.0 - exp(-t * g.sky.w * 0.7);
            col += trans * a * mix(lit, g.sky.rgb, fog);
            trans *= 1.0 - a;
            if trans < 0.02 {
                break;
            }
        }
    }

    col += vec3(0.8, 0.85, 1.0) * 5.0 * bolt(dir, scene) * min(g.weather.w * 3.0, 1.0);
    return vec4(col, 1.0 - trans);
}
