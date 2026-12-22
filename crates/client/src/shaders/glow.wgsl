// The glow round the placement preview (a halo, as round a frozen prop):
// a thin, soft band just outside where the piece is on screen
// (`glow_mask`, drawn without depth, so it shows through what's in
// front), green where the piece fits and red where it doesn't
// (`outline_colour`). A fullscreen triangle. Prefixed with common.wgsl.

@group(1) @binding(0) var glow_mask: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How far out it glows, in pixels at 1080 lines, and in how many
// directions it looks.
const REACH = 10.0;
const DIRS = 16;

fn masked(p: vec2<i32>) -> bool {
    let size = vec2<i32>(textureDimensions(glow_mask));
    let q = clamp(p, vec2(0), size - 1);
    return textureLoad(glow_mask, q, 0).r > 0.5;
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    // A faint wash over the piece itself, the halo outside it.
    if masked(p) {
        return vec4(outline_colour(), 0.06);
    }
    let reach = max(REACH * g.screen.y / 1080.0, 6.0);
    let steps = i32(ceil(reach));
    var near = reach + 1.0;
    for (var d = 0; d < DIRS; d++) {
        let a = f32(d) * 6.2831853 / f32(DIRS);
        let dir = vec2(cos(a), sin(a));
        for (var r = 1; r <= steps; r++) {
            if f32(r) >= near {
                break;
            }
            if masked(p + vec2<i32>(round(dir * f32(r)))) {
                near = f32(r);
                break;
            }
        }
    }
    if near > reach {
        discard;
    }
    // A bright, whitish line at the edge, then a soft glow outside.
    let t = (near - 1.0) / reach;
    let core = select(0.0, 1.0, near < 1.5);
    let glow = max(core, 0.8 * (1.0 - t) * (1.0 - t));
    return vec4(mix(outline_colour(), vec3(1.0), 0.45 * core), glow);
}
