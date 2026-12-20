// Flat screen rectangles for menus (the inventory): one instance each,
// already in clip space, alpha-blended over the frame. Standalone: no
// common.wgsl.

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) colour: vec4<f32>,
}

@vertex
fn vs_main(
    @builtin(vertex_index) v: u32,
    @location(0) rect: vec4<f32>,
    @location(1) colour: vec4<f32>,
) -> Out {
    // Two triangles: corners (0,0) (1,0) (0,1), (0,1) (1,0) (1,1).
    let corner = vec2(f32((0x32u >> v) & 1u), f32((0x2cu >> v) & 1u));
    var out: Out;
    out.pos = vec4(rect.xy + corner * rect.zw, 0.0, 1.0);
    out.colour = colour;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return in.colour;
}
