// Cables (§5.4): triangles pulled from a storage buffer (see `CableVertex`
// in cables.rs), lit like brick faces. Lit fibres glow. (Its parts: shaders.rs.)

struct CableVertex {
    x: f32,
    y: f32,
    z: f32,
    normal: u32,
    colour: u32,
};

@group(1) @binding(5) var<storage, read> cable: array<CableVertex>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) colour: u32,
    @location(3) @interpolate(flat) side: f32,
    @location(4) @interpolate(flat) origin: vec4<f32>,
    // Of rope, the strands that have gone by here; else -1.
    @location(5) twist: f32,
    @location(6) @interpolate(flat) part: vec2<u32>,
};

// A signed 10-bit field of a packed normal, -1 to 1.
fn snorm10(v: u32) -> f32 {
    let s = select(i32(v), i32(v) - 1024, v >= 512u);
    return f32(s) / 511.0;
}

fn unpack_normal(n: u32) -> vec3<f32> {
    return vec3(snorm10(n & 1023u), snorm10((n >> 10u) & 1023u), snorm10((n >> 20u) & 1023u));
}

fn place(v: CableVertex, section: u32) -> vec3<f32> {
    let d = offsets[section];
    return d.origin.xyz + rotate(d.rot, vec3(v.x, v.y, v.z) * d.origin.w);
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> VsOut {
    let v = cable[vi];
    let d = offsets[section];
    var out: VsOut;
    out.rel = place(v, section);
    out.side = blend_side(d);
    out.clip = lod_depth(g.view_proj * vec4(out.rel, 1.0), out.side);
    out.normal = rotate(d.rot, unpack_normal(v.normal));
    out.colour = v.colour & 0xffffu;
    out.twist = select(-1.0, f32((v.colour >> 16u) & 0x7fffu) / 32.0, (v.colour >> 31u) != 0u);
    out.origin = origin_of(d);
    out.part = part_of(d);
    return out;
}

@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    return g.shadow_proj * vec4(place(cable[vi], section), 1.0);
}

// `wide`: how much of a strand of rope a pixel covers (`fwidth`, which has
// to be taken before any branch).
fn colour(in: VsOut, wide: f32) -> vec3<f32> {
    let n = normalize(in.normal);
    var base = colours[in.colour];
    // Rope: strands with dark lays between them, up close.
    if in.twist >= 0.0 {
        let lay = abs(fract(in.twist) - 0.5) * 2.0;
        let deep = mix(1.05 - 0.6 * pow(lay, 3.0), 0.9, clamp(wide * 1.6, 0.0, 1.0));
        return shade(base.rgb * deep, n, in.rel, light_at(in.rel, n, in.origin, in.part));
    }
    // A lit fibre glows (see terrain.wgsl), brightest along its middle.
    if base.a > 1.5 {
        shaded = GLOW_SHADED;
        return base.rgb * (1.1 + 0.2 * n.y) * g.refract.z;
    }
    // A little sheen along a round cable.
    let view = normalize(-in.rel);
    let sheen = pow(max(dot(reflect(-view, n), g.sun.xyz), 0.0), 24.0) * 0.25 * g.sun.w;
    return shade(base.rgb, n, in.rel, light_at(in.rel, n, in.origin, in.part)) + vec3(sheen);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let wide = fwidth(in.twist);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    let c = colour(in, wide);
    return vec4(c, shaded);
}

@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    let wide = fwidth(in.twist);
    return vec4(mix(colour(in, wide), vec3(1.0), 0.25), 0.55);
}

// A fibre's clear glass: see-through, brighter and more solid towards
// its edges where it's seen at a slant; lit, it glows and hides most of
// what's behind it.
@fragment
fn fs_glass(in: VsOut) -> @location(0) vec4<f32> {
    let wide = fwidth(in.twist);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    let n = normalize(in.normal);
    let rim = 1.0 - abs(dot(n, normalize(-in.rel)));
    let base = colours[in.colour];
    let seen = through_water(in.rel, in.clip.xy);
    if base.a > 1.5 {
        return vec4(base.rgb * (1.15 + 0.25 * rim), 1.0) * (0.8 + 0.2 * rim) * seen;
    }
    return vec4(colour(in, wide) + vec3(0.3 * rim * rim), 1.0) * (0.3 + 0.55 * rim * rim) * seen;
}
