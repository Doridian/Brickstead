// Screen overlay drawn over the scene: the crosshair. A fullscreen
// triangle; pixels outside the crosshair are discarded. Prefixed with
// common.wgsl.

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Half-length and half-thickness of the crosshair arms, in pixels.
const ARM = 9.0;
const HALF_WIDTH = 1.0;
const OUTLINE = 1.0;

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let d = abs(frag.xy - g.screen.xy * 0.5);
    // Distance outside the plus shape (0 inside), per arm.
    let h = max(vec2(d.x - ARM, d.y - HALF_WIDTH), vec2(0.0));
    let v = max(vec2(d.x - HALF_WIDTH, d.y - ARM), vec2(0.0));
    let dist = min(length(h), length(v));
    if dist > OUTLINE + 0.5 {
        discard;
    }
    // White core with a dark outline, so it shows on any background.
    let core = 1.0 - smoothstep(0.0, 0.75, dist);
    let alpha = 1.0 - smoothstep(OUTLINE - 0.25, OUTLINE + 0.5, dist);
    return vec4(vec3(core * 0.95), alpha * 0.85);
}
