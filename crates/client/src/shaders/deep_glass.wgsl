// Where there's so much glass one behind the other that what's further back
// can't be made out: from there on nothing's drawn. (Its parts: shaders.rs.)

// The layers counted, step by step.
@group(1) @binding(0) var counts_a: texture_2d<f32>;
@group(1) @binding(1) var counts_b: texture_2d<f32>;
@group(1) @binding(2) var counts_c: texture_2d<f32>;
@group(1) @binding(3) var counts_d: texture_2d<f32>;
// How deep `fs_find` found that to be.
@group(2) @binding(0) var ends: texture_2d<f32>;

// As many layers as are always drawn: each lets less than three quarters of
// what's behind it show, so less than a hundredth is left.
const LAYERS_SEEN = 16.0;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

// How deep nothing more is seen at `place`; 0 if all is.
fn end_at(place: vec2<i32>) -> f32 {
    var counts = array<vec4<f32>, 4>(
        textureLoad(counts_a, place, 0),
        textureLoad(counts_b, place, 0),
        textureLoad(counts_c, place, 0),
        textureLoad(counts_d, place, 0),
    );
    var layers = 0.0;
    // (The last step has no end.)
    for (var k = 0; k < LAYER_STEPS - 1; k++) {
        layers += counts[k >> 2u][k & 3] / ONE_LAYER;
        if layers > LAYERS_SEEN - 0.5 {
            let near = textureLoad(glass_depth, counted_at(place), 0);
            return 1.0 / (view_depth(near) + layers_to(k));
        }
    }
    return 0.0;
}

// The furthest of that round here, as there may be fewer layers a pixel
// further on, and through those one sees past.
@fragment
fn fs_find(@builtin(position) pix: vec4<f32>) -> @location(0) vec4<f32> {
    let last = vec2<i32>(textureDimensions(counts_a)) - 1;
    let own = vec2<i32>(pix.xy);
    var end = end_at(own);
    // (Mostly there are few, and that's all there is to it.)
    for (var k = 0; k < 9 && end > 0.0; k++) {
        end = min(end, end_at(clamp(own + vec2(k % 3, k / 3) - 1, vec2(0), last)));
    }
    return vec4(end, 0.0, 0.0, 0.0);
}

// Have the scene end there.
@fragment
fn fs_hide(@builtin(position) pix: vec4<f32>) -> @builtin(frag_depth) f32 {
    let end = textureLoad(ends, vec2<i32>(pix.xy) / LAYERS_PART, 0).r;
    if end <= 0.0 {
        discard;
    }
    return end;
}
