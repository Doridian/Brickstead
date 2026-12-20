// Brick face quads, pulled from a storage buffer (see `mesh.rs` for the
// packing). One draw per section; `instance_index` selects the section's
// camera-relative offset. Prefixed with common.wgsl.

struct Quad {
    pos: u32,
    size: u32,
    colour: u32,
};

@group(1) @binding(0) var<storage, read> quads: array<Quad>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    // Position within the quad, in units.
    @location(1) local: vec2<f32>,
    @location(2) @interpolate(flat) size: vec2<f32>,
    @location(3) @interpolate(flat) face_edges_colour: vec3<u32>,
    @location(4) @interpolate(flat) normal: vec3<f32>,
    // Position in the section (or construct), in units: the stud grid
    // lines up with it. Only meaningful at scale 1 (bricks, not far LOD).
    @location(5) grid: vec3<f32>,
    @location(6) @interpolate(flat) scale: f32,
};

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

    let p = unpack_pos(q.pos);
    let size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    let u = AXES[(axis + 1u) % 3u];
    let v = AXES[(axis + 2u) % 3u];
    let local = c * size;
    // Far terrain is meshed in cells; `w` scales it to units (1 for bricks).
    let d = offsets[section];
    var rel = d.origin.xyz + rotate(d.rot, (p + u * local.x + v * local.y) * d.origin.w);
    // Quads meet in T-junctions (a corner in the middle of a neighbour's
    // edge), which rasterise with pixel cracks. Grow each quad by about half
    // a pixel to cover them; overlap between coplanar quads is invisible.
    let grow = length(rel) * 0.0006;
    rel += rotate(d.rot, u * (c.x * 2.0 - 1.0) + v * (c.y * 2.0 - 1.0)) * grow;

    var out: VsOut;
    out.clip = g.view_proj * vec4(rel, 1.0);
    out.rel = rel;
    out.local = local;
    out.size = size;
    out.face_edges_colour = vec3(face, (q.size >> 23u) & 15u, q.colour);
    out.normal = rotate(d.rot, face_normal(face));
    out.grid = p + u * local.x + v * local.y;
    out.scale = d.origin.w;
    return out;
}

// The sun's shadow map: just the depth of each quad, seen from the sun.
@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    let q = quads[vi / 6u];
    let face = (q.size >> 20u) & 7u;
    let axis = face / 2u;
    // Winding doesn't matter here: the shadow pass culls nothing.
    let c = CORNERS[ORDER_POS[vi % 6u]];
    let p = unpack_pos(q.pos);
    let size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    let u = AXES[(axis + 1u) % 3u];
    let v = AXES[(axis + 2u) % 3u];
    let d = offsets[section];
    let rel = d.origin.xyz + rotate(d.rot, (p + u * c.x * size.x + v * c.y * size.y) * d.origin.w);
    return g.shadow_proj * vec4(rel, 1.0);
}

// Distance (units) at which a brick edge starts to darken, and the width
// of the dark gap line itself.
const BEVEL = 0.6;
const GAP = 0.15;

// Wall thickness and tube radii (outer, inner) and pin radius of a
// brick's underside, in units.
const WALL = 1.2;
const TUBE_OUT = 4.05;
const TUBE_IN = 3.2;
const PIN = 1.5;

// How much light reaches point `xz` of a downward face whose nearest real
// brick edge is `d` away: the open cavity is dark, walls, tubes and pins
// catch the light, with a soft rim where each drops into the cavity.
fn underside(xz: vec2<f32>, d: f32, aa: f32, size: vec2<f32>, edges: u32) -> f32 {
    // A downward face's quad runs u along z and v along x.
    let narrow_x = size.y <= 10.5 && (edges & 12u) == 12u;
    let narrow_z = size.x <= 10.5 && (edges & 3u) == 3u;
    var solid = 1.0 - smoothstep(WALL - aa, WALL + aa, d);
    let corner = round(xz / 10.0) * 10.0;
    if narrow_x || narrow_z {
        // A pin on the centre line, between each pair of studs.
        var pin = corner;
        if narrow_x { pin.x = floor(xz.x / 10.0) * 10.0 + 5.0; }
        if narrow_z { pin.y = floor(xz.y / 10.0) * 10.0 + 5.0; }
        let r = length(xz - pin);
        solid = max(solid, (1.0 - smoothstep(PIN - aa, PIN + aa, r)) * step(3.0, d));
    } else {
        // A tube at each stud corner that isn't on the brick's edge.
        let r = length(xz - corner);
        let ring = smoothstep(TUBE_IN - aa, TUBE_IN + aa, r) * (1.0 - smoothstep(TUBE_OUT - aa, TUBE_OUT + aa, r));
        solid = max(solid, ring * step(TUBE_OUT + 0.5, d));
    }
    return mix(0.35, 1.0, solid);
}

fn colour(in: VsOut) -> vec3<f32> {
    // Derivatives first: they need uniform control flow (no branch above).
    let aa = max(fwidth(in.local.x), fwidth(in.local.y));
    let face = in.face_edges_colour.x;
    let edges = in.face_edges_colour.y;
    let base_a = colours[in.face_edges_colour.z];
    let base = base_a.rgb;

    let n = in.normal;
    // Clouds (alpha 0): bright all over, a little grey underneath.
    if base_a.a == 0.0 {
        let light = 0.75 + 0.2 * n.y + 0.15 * max(dot(n, normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0))), 0.0);
        // Tinted a little by the sky, which colours them at dusk.
        let tint = mix(vec3(1.0), g.sky.rgb / max(max(g.sky.r, g.sky.g), max(g.sky.b, 1e-3)), 0.35);
        // Dim grey shapes against the stars at night.
        let level = mix(0.07, 1.25, smoothstep(0.22, 1.0, g.sun.w));
        let col = base * tint * light * level;
        let fog = 1.0 - exp(-length(in.rel) * g.sky.w);
        return mix(col, g.sky.rgb, fog);
    }

    // Distance to the nearest real brick edge; edges of a quad that only
    // come from culling are ignored.
    let big = 1e6;
    let du0 = select(big, in.local.x, (edges & 1u) != 0u);
    let du1 = select(big, in.size.x - in.local.x, (edges & 2u) != 0u);
    let dv0 = select(big, in.local.y, (edges & 4u) != 0u);
    let dv1 = select(big, in.size.y - in.local.y, (edges & 8u) != 0u);
    let d = min(min(du0, du1), min(dv0, dv1));
    let gap = 1.0 - smoothstep(GAP - aa, GAP + aa, d);
    let bevel = 1.0 - smoothstep(0.0, BEVEL + aa, d);

    var col = base * (1.0 - 0.25 * bevel) * (1.0 - 0.6 * gap);
    // A brick's underside is hollow: a thin wall round the edge, tubes
    // where four studs meet (studs below clip in round them), and pins
    // along a brick one stud wide.
    if face == 3u && in.scale == 1.0 {
        col *= underside(in.grid.xz, d, aa, in.size, edges);
    }
    // Lamps (alpha 2) glow: unlit, through the fog, with their edges.
    if base_a.a > 1.5 {
        return col * (1.05 + 0.15 * n.y);
    }
    return shade(col, n, in.rel);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(colour(in), 1.0);
}

// Placement preview: brightened and translucent.
@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(mix(colour(in), vec3(1.0), 0.25), 0.55);
}

// See-through bricks, blended over what's behind them.
@fragment
fn fs_clear(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(colour(in), CLEAR_ALPHA);
}

// Glass: lit and faintly tinted, mostly see-through.
@fragment
fn fs_glass(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(colour(in), GLASS_ALPHA);
}
