struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2(0.0, 0.5), vec2(-0.5, -0.5), vec2(0.5, -0.5),
    );
    var col = array<vec3<f32>, 3>(
        vec3(0.86, 0.13, 0.13), vec3(0.98, 0.80, 0.08), vec3(0.10, 0.40, 0.85),
    );
    var out: VsOut;
    out.pos = vec4(pos[i], 0.0, 1.0);
    out.color = col[i];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(in.color, 1.0);
}
