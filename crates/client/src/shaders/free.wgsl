// Faces of shapes that aren't boxes (slopes): four corners each, at any
// angle, pulled from a storage buffer (see `FreeQuad` in mesh.rs). Lit
// like brick faces, with seams drawn along the edges that are real brick
// edges. Prefixed with common.wgsl.

struct FreeQuad {
    c0: u32,
    c1: u32,
    c2: u32,
    c3: u32,
    colour_edges: u32,
};

@group(1) @binding(2) var<storage, read> free: array<FreeQuad>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) colour_edges: u32,
    // The corners, camera-relative, for the distance to each edge.
    @location(3) @interpolate(flat) c0: vec3<f32>,
    @location(4) @interpolate(flat) c1: vec3<f32>,
    @location(5) @interpolate(flat) c2: vec3<f32>,
    @location(6) @interpolate(flat) c3: vec3<f32>,
    @location(7) @interpolate(flat) side: f32,
    @location(8) @interpolate(flat) origin: vec3<f32>,
};

const ORDER = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);

fn corners(q: FreeQuad, section: u32) -> array<vec3<f32>, 4> {
    let d = offsets[section];
    let p = array<u32, 4>(q.c0, q.c1, q.c2, q.c3);
    var out: array<vec3<f32>, 4>;
    for (var i = 0u; i < 4u; i++) {
        out[i] = d.origin.xyz + rotate(d.rot, unpack_pos(p[i]) * d.origin.w);
    }
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> VsOut {
    let q = free[vi / 6u];
    let c = corners(q, section);
    var out: VsOut;
    out.rel = c[ORDER[vi % 6u]];
    out.clip = lod_depth(g.view_proj * vec4(out.rel, 1.0), blend_side(offsets[section]));
    // Corners 0, 1, 2 are never the same (only 2 and 3 may be).
    out.normal = normalize(cross(c[1] - c[0], c[2] - c[0]));
    out.colour_edges = q.colour_edges;
    out.side = blend_side(offsets[section]);
    out.origin = offsets[section].origin.xyz;
    out.c0 = c[0];
    out.c1 = c[1];
    out.c2 = c[2];
    out.c3 = c[3];
    return out;
}

@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    let c = corners(free[vi / 6u], section);
    return g.shadow_proj * vec4(c[ORDER[vi % 6u]], 1.0);
}

// Distance from `p` to the line through `a` and `b` (far away if they're
// the same point, or the edge isn't a real one).
fn edge_distance(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, real: bool) -> f32 {
    let e = b - a;
    let len2 = dot(e, e);
    if !real || len2 < 1e-6 {
        return 1e6;
    }
    return length(cross(p - a, e)) / sqrt(len2);
}

// As in terrain.wgsl.
const BEVEL = 0.6;
const GAP = 0.15;

fn colour(in: VsOut) -> vec3<f32> {
    let edges = in.colour_edges >> 16u;
    let d = min(
        min(edge_distance(in.rel, in.c0, in.c1, (edges & 1u) != 0u), edge_distance(in.rel, in.c1, in.c2, (edges & 2u) != 0u)),
        min(edge_distance(in.rel, in.c2, in.c3, (edges & 4u) != 0u), edge_distance(in.rel, in.c3, in.c0, (edges & 8u) != 0u)),
    );
    let aa = fwidth(d);
    let base_a = colours[in.colour_edges & 0xffffu];
    let gap = 1.0 - smoothstep(GAP - aa, GAP + aa, d);
    let bevel = 1.0 - smoothstep(0.0, BEVEL + aa, d);
    let col = base_a.rgb * (1.0 - 0.25 * bevel) * (1.0 - 0.6 * gap);
    // Lamps glow (see terrain.wgsl).
    if base_a.a > 1.5 {
        return col * (1.05 + 0.15 * in.normal.y);
    }
    return shade(col, in.normal, in.rel, light_at(in.rel, in.normal, in.origin));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    return vec4(c, 1.0);
}

@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(mix(colour(in), vec3(1.0), 0.25), 0.55);
}

// The placement preview's box, for its glow (glow.wgsl).
@fragment
fn fs_mask(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(1.0);
}

// Glass: lit and faintly tinted, mostly see-through.
@fragment
fn fs_glass(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    return vec4(c, GLASS_ALPHA);
}
