// The air over lava, wavering with its heat, after the scene and its water:
// what's seen through it is drawn a little aside, by waves that rise, and
// dimmed by wisps of smoke. A fullscreen triangle; only what's behind hot air is drawn. Prefixed with
// common.wgsl.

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
            let up = there.x * max(dir.y - normalize(place(vec2<f32>(q) + 0.5, 0.5)).y, 0.0);
            heat = max(heat, exp(-up / HOT_AIR));
            // (None right on the surface, which glows through it.)
            smoke = max(smoke, exp(-up / SMOKE_UP) * smoothstep(0.0, 90.0, up));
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
    // Wisps: drawn out upwards, torn and curling as they go.
    let curl = big.x * 1.6;
    let wisp = foam_noise(vec2(at.x * 0.42 + curl, at.y * 0.2 - 0.33 * t)) * 0.6
        + foam_noise(vec2(at.x * 1.1 - curl, at.y * 0.5 - 0.7 * t)) * 0.4;
    let thick = 0.62 * smoke * smoothstep(0.42, 0.78, wisp);
    // Dark, lit red from under.
    let grey = mix(vec3(0.05, 0.042, 0.04), vec3(0.2, 0.06, 0.025), 0.6 * smoke) * (0.5 + g.sun.w);
    // (Blended over what's there.)
    let all = 1.0 - (1.0 - seen) * (1.0 - thick);
    return vec4((sum * seen * (1.0 - thick) + grey * thick) / max(all, 1e-3), all);
}
