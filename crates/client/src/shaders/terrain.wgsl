// Brick face quads, pulled from a storage buffer (see `mesh.rs` for the
// packing). One draw per section; `instance_index` selects the section's
// camera-relative offset.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: direction towards the sun. w: unused.
    sun: vec4<f32>,
    // rgb: sky colour, also used for fog. a: fog density per unit.
    sky: vec4<f32>,
};

struct Quad {
    pos: u32,
    size: u32,
    colour: u32,
};

@group(0) @binding(0) var<uniform> g: Globals;
// Linear RGB per colour index.
@group(0) @binding(1) var<storage, read> colours: array<vec4<f32>>;
// Section origin minus camera position, per draw instance.
@group(0) @binding(2) var<storage, read> offsets: array<vec4<f32>>;
@group(1) @binding(0) var<storage, read> quads: array<Quad>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    // Position within the quad, in units.
    @location(1) local: vec2<f32>,
    @location(2) @interpolate(flat) size: vec2<f32>,
    @location(3) @interpolate(flat) face_edges_colour: vec3<u32>,
};

const AXES = array<vec3<f32>, 3>(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));
const CORNERS = array<vec2<f32>, 4>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));
// Counter-clockwise seen from the front for positive faces; reversed for
// negative ones.
const ORDER_POS = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
const ORDER_NEG = array<u32, 6>(0u, 2u, 1u, 0u, 3u, 2u);

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> VsOut {
    let q = quads[vi / 6u];
    let corner_i = vi % 6u;
    let face = (q.size >> 20u) & 7u;
    let axis = face / 2u;
    let negative = (face & 1u) == 1u;
    var c: vec2<f32>;
    if negative {
        c = CORNERS[ORDER_NEG[corner_i]];
    } else {
        c = CORNERS[ORDER_POS[corner_i]];
    }

    let p = vec3(f32(q.pos & 1023u), f32((q.pos >> 10u) & 1023u), f32((q.pos >> 20u) & 1023u));
    let size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    let u = AXES[(axis + 1u) % 3u];
    let v = AXES[(axis + 2u) % 3u];
    let local = c * size;
    var rel = offsets[section].xyz + p + u * local.x + v * local.y;
    // Quads meet in T-junctions (a corner in the middle of a neighbour's
    // edge), which rasterise with pixel cracks. Grow each quad by about half
    // a pixel to cover them; overlap between coplanar quads is invisible.
    let grow = length(rel) * 0.0006;
    rel += (u * (c.x * 2.0 - 1.0) + v * (c.y * 2.0 - 1.0)) * grow;

    var out: VsOut;
    out.clip = g.view_proj * vec4(rel, 1.0);
    out.rel = rel;
    out.local = local;
    out.size = size;
    out.face_edges_colour = vec3(face, (q.size >> 23u) & 15u, q.colour);
    return out;
}

// Distance (units) at which a brick edge starts to darken, and the width
// of the dark gap line itself.
const BEVEL = 0.6;
const GAP = 0.15;

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let face = in.face_edges_colour.x;
    let edges = in.face_edges_colour.y;
    let base = colours[in.face_edges_colour.z].rgb;

    var n = AXES[face / 2u];
    if (face & 1u) == 1u {
        n = -n;
    }

    // Distance to the nearest real brick edge; edges of a quad that only
    // come from culling are ignored.
    let big = 1e6;
    let du0 = select(big, in.local.x, (edges & 1u) != 0u);
    let du1 = select(big, in.size.x - in.local.x, (edges & 2u) != 0u);
    let dv0 = select(big, in.local.y, (edges & 4u) != 0u);
    let dv1 = select(big, in.size.y - in.local.y, (edges & 8u) != 0u);
    let d = min(min(du0, du1), min(dv0, dv1));
    let aa = max(fwidth(in.local.x), fwidth(in.local.y));
    let gap = 1.0 - smoothstep(GAP - aa, GAP + aa, d);
    let bevel = 1.0 - smoothstep(0.0, BEVEL + aa, d);

    let sun = max(dot(n, g.sun.xyz), 0.0);
    let sky_light = 0.55 + 0.25 * n.y;
    var col = base * (sky_light + 0.6 * sun);
    col *= 1.0 - 0.25 * bevel;
    col *= 1.0 - 0.6 * gap;

    let fog = 1.0 - exp(-length(in.rel) * g.sky.w);
    col = mix(col, g.sky.rgb, fog);
    return vec4(col, 1.0);
}
