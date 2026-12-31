// What's seen through a rifle's scope: a second view of the world, drawn
// magnified, laid in its eyepiece as thick glass shows it. Towards the rim it's
// squeezed together, its colours part a little, and it falls into shadow.

struct Lens {
    // Its middle and radius (pixels), and how much it shows.
    at: vec2<f32>,
    radius: f32,
    shows: f32,
};

@group(0) @binding(0) var through: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var<uniform> lens: Lens;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn seen(p: vec2<f32>) -> vec3<f32> {
    let uv = (lens.at + p * lens.radius) / vec2<f32>(textureDimensions(through));
    return textureSampleLevel(through, smooth_sampler, uv, 0.0).rgb;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = (frag.xy - lens.at) / lens.radius;
    let r = length(p);
    if r >= 1.0 {
        discard;
    }
    let r2 = r * r;
    // (1 at the rim, so nothing's asked for that wasn't drawn.)
    let bent = p * (0.90 + 0.02 * r2 + 0.08 * r2 * r2 * r2);
    let part = 0.007 * r2 * r2;
    var c = vec3(seen(bent * (1.0 - part)).r, seen(bent).g, seen(bent * (1.0 + part)).b);
    // The coating takes a little of the red, and shines blue at a slant.
    c *= vec3(0.93, 0.97, 0.96);
    let sky = seen(vec2(0.0, -0.9));
    let crescent = smoothstep(0.62, 0.97, r) * smoothstep(0.1, 0.9, dot(p, vec2(-0.6, -0.8)));
    c += sky * vec3(0.05, 0.09, 0.17) * crescent;
    c *= 1.0 - 0.93 * smoothstep(0.84, 0.99, r);
    let edge = 1.0 - smoothstep(1.0 - 2.0 / lens.radius, 1.0, r);
    return vec4(c, lens.shows * edge);
}
