// The air over lava, wavering with its heat, after the scene and its water:
// what's seen through it is drawn a little aside, by waves that rise, and
// dimmed by wisps of smoke. A fullscreen triangle; only what's behind hot air is drawn. (Its parts: shaders.rs.)

@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(1) @binding(1) var scene_tex: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How high (units) over lava the air is still about a third as hot.
const HOT_AIR = 110.0;
// And how high its smoke goes.
const SMOKE_UP = 260.0;
// How far down the screen (in its height) lava is looked for, and how often.
const HEAT_LOOK = 0.4;
const HEAT_TAPS = 12;
// How far aside things are seen at most (pixels at 1080 lines).
const HEAT_BEND = 3.4;

// Smoke hangs in sheets across the view, so far apart (units): they stay where
// they are in the world as one walks by. So many are looked through at most.
// (Whole numbers of them to WAVE_PERIOD, which is where the camera wraps.)
const SHEETS = 800.0;
const SHEET_COUNT = 9;

// How much smoke there is before what's `far` off along `dir`, over lava at
// camera-relative height `level`, in the sheets square to x, or to z.
fn sheets(dir: vec3<f32>, far: f32, level: f32, across_x: bool) -> f32 {
    let d = select(dir.zyx, dir, across_x);
    let cam = select(g.water.zy, g.water.yz, across_x);
    let way = select(-1.0, 1.0, d.x > 0.0);
    let first = select(floor(cam.x / SHEETS), ceil(cam.x / SHEETS), d.x > 0.0);
    let last = SHEETS * f32(SHEET_COUNT);
    var clear = 1.0;
    for (var i = 0; i < SHEET_COUNT; i++) {
        let sheet = first + way * f32(i);
        let off = abs(sheet * SHEETS - cam.x);
        let t = off / max(abs(d.x), 1e-3);
        if t > far {
            break;
        }
        let up = d.y * t - level;
        if up < 0.0 || up > 3.5 * SMOKE_UP {
            continue;
        }
        // (None springs up as the first's walked through, nor as the last
        // comes near.)
        let shown = smoothstep(60.0, 500.0, off) * smoothstep(last, last - 2.0 * SHEETS, off)
            * (1.0 - smoothstep(0.6 * SHEETS, 0.0, far - t) * 0.5);
        // Wisps: drawn out upwards, torn and curling as they go.
        let own = sheet - 8.0 * floor(sheet / 8.0);
        let along = cam.y + d.z * t + own * 1730.0 + select(0.0, 870.0, across_x);
        let high = g.cloud_cam.y + d.y * t;
        // (Whole periods up by the time the clock's round.)
        let up_by = WAVE_PERIOD / CLOCK * g.water.x;
        let curl = 190.0 * tiled_noise(vec2(along, high * 0.7 - 7.0 * up_by), 32.0);
        let wisp = 0.6 * tiled_noise(vec2(along + curl, high * 0.4 - 6.0 * up_by), 50.0)
            + 0.4 * tiled_noise(vec2(along - curl, high * 0.5 - 13.0 * up_by), 125.0);
        let thick = exp(-up / SMOKE_UP) * smoothstep(0.0, 90.0, up) * smoothstep(0.43, 0.72, wisp);
        clear *= 1.0 - 0.75 * shown * thick;
    }
    return 1.0 - clear;
}

// Camera-relative place of pixel `px` at depth `d`.
fn place(px: vec2<f32>, d: f32) -> vec3<f32> {
    let uv = px / g.screen.xy;
    let p = g.inv_view_proj * vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, d, 1.0);
    return p.xyz / p.w;
}

// How far (units) what's drawn at `px` is, and whether it's lava: what the
// water pass marked so, in the depths the far sea of it, or a crater's.
fn lava_at(px: vec2<i32>) -> vec2<f32> {
    let near = textureLoad(water_near, px, 0).rg;
    if near.g < -0.5 {
        return vec2(near.r, 1.0);
    }
    let d = textureLoad(depth_tex, px, 0);
    if d <= 0.0 {
        return vec2(1e6, 0.0);
    }
    let rel = place(vec2<f32>(px) + 0.5, d);
    let far = length(rel);
    let sea = g.realm.y > 0.5 && far > 0.5 * g.lod_fade.x && abs(rel.y - g.shore.z) < 12.0 + 0.004 * far;
    // Or a volcano's crater, filled with half-molten rock.
    let c = g.crater;
    let pool = c.w > 0.0 && abs(rel.y - c.y) < 16.0 && length(rel.xz - c.xz) < c.w;
    return vec2(min(far, near.r), f32(sea || pool));
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(frag.xy);
    let last = vec2<i32>(g.screen.xy) - 1;
    let here = lava_at(px);
    let dir = normalize(place(frag.xy, 0.5));
    // Heat goes straight up: the lava it's from is further down the screen.
    var heat = here.y;
    var smoke = 0.0;
    var level = 0.0;
    for (var k = 1; k <= HEAT_TAPS; k++) {
        let f = f32(k) / f32(HEAT_TAPS);
        let down = f * f * HEAT_LOOK * g.screen.y;
        let q = vec2(px.x, px.y + i32(down));
        if q.y > last.y {
            break;
        }
        let there = lava_at(q);
        // (Not of what's in front of it.)
        if there.y > 0.0 && there.x < here.x * 1.02 + 20.0 {
            let down_there = normalize(place(vec2<f32>(q) + 0.5, 0.5)).y;
            let up = there.x * max(dir.y - down_there, 0.0);
            heat = max(heat, exp(-up / HOT_AIR));
            let much = exp(-up / (2.0 * SMOKE_UP)) * smoothstep(0.0, 30.0, up);
            if much > smoke {
                smoke = much;
                level = there.x * down_there;
            }
        }
    }
    // The more hot air is looked through, the more: little of it from
    // straight above.
    let through = min(here.x, HOT_AIR / max(abs(dir.y), 0.02));
    heat *= smoothstep(40.0, 700.0, through);
    smoke *= smoothstep(150.0, 1200.0, through);
    if max(heat, smoke) < 0.02 {
        discard;
    }
    // Where it's looked, so the waves stay put as the camera turns.
    let turn = atan2(dir.x, dir.z);
    let at = vec2(turn * 42.0, dir.y * 26.0);
    let t = g.water.x;
    let big = vec2(foam_noise(at + vec2(0.0, -2.1 * t)), foam_noise(at + vec2(57.0, -1.7 * t)));
    let small = vec2(
        foam_noise(at * 2.7 + vec2(13.0, -4.6 * t)),
        foam_noise(at * 2.7 + vec2(91.0, -3.9 * t)),
    );
    let bend = (big - 0.5) * 1.3 + (small - 0.5) * 0.7;
    let off = bend * vec2(2.0, 1.2) * HEAT_BEND * heat * g.screen.y / 1080.0;
    // (Its own few pixels run together, as they do.)
    let uv = (frag.xy + off) - 0.5;
    let c = floor(uv);
    let f = uv - c;
    var sum = vec3(0.0);
    for (var j = 0; j < 2; j++) {
        for (var i = 0; i < 2; i++) {
            let q = clamp(vec2<i32>(c) + vec2(i, j), vec2(0), last);
            let w = mix(1.0 - f.x, f.x, f32(i)) * mix(1.0 - f.y, f.y, f32(j));
            sum += textureLoad(scene_tex, q, 0).rgb * w;
        }
    }
    let seen = min(heat * 3.0, 1.0);
    var thick = 0.0;
    if smoke > 0.02 {
        // Of both ways sheets lie, those one looks at more squarely.
        let flat = dir.xz * dir.xz / max(dot(dir.xz, dir.xz), 1e-6);
        let by_x = smoothstep(0.3, 0.7, flat.x);
        if by_x > 0.0 {
            thick += by_x * sheets(dir, here.x, level, true);
        }
        if by_x < 1.0 {
            thick += (1.0 - by_x) * sheets(dir, here.x, level, false);
        }
        thick *= smoothstep(0.0, 0.35, smoke);
    }
    // Dark, lit red from under.
    let grey = mix(vec3(0.05, 0.042, 0.04), vec3(0.2, 0.06, 0.025), 0.6 * smoke) * (0.5 + g.sun.w);
    // (Blended over what's there.)
    let all = 1.0 - (1.0 - seen) * (1.0 - thick);
    return vec4((sum * seen * (1.0 - thick) + grey * thick) / max(all, 1e-3), all);
}
