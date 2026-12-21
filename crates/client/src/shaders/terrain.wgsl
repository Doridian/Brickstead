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
    // For a brick's own bottom face: bit 0, then where the stud grid starts
    // (offset from the brick's corner along u and v, 4 bits each), then
    // how deep its hollow is (units, 7 bits).
    @location(5) @interpolate(flat) under: u32,
    // The quad's u and v axes, as drawn.
    @location(7) @interpolate(flat) tu: vec3<f32>,
    @location(8) @interpolate(flat) tv: vec3<f32>,
    @location(6) @interpolate(flat) scale: f32,
    @location(9) @interpolate(flat) side: f32,
    @location(10) @interpolate(flat) origin: vec3<f32>,
    // Water's top: how much of the swell it has here (0 to 1).
    @location(11) swell: f32,
    // A river's top: its current (units a second, world x and z).
    @location(12) @interpolate(flat) flow: vec2<f32>,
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
    // Not for water, which is blended: overlaps would show as lines.
    let water = (q.colour & 0xffffu) == WATER_COLOUR;
    let grow = select(length(rel) * 0.0006, 0.0, water);
    rel += rotate(d.rot, u * (c.x * 2.0 - 1.0) + v * (c.y * 2.0 - 1.0)) * grow;
    // Water's top rides the swell, by as much of it as the mesher found
    // the water here has (its corners' shares, three bits each); or on a
    // river (bit 31), runs with its current (`top_bits` in mesh.rs).
    var swell = 0.0;
    var flow = vec2(0.0);
    let top = q.colour >> 16u;
    if water && face == 2u && d.origin.w == 1.0 && (top & 0x8000u) != 0u {
        // The current itself is read per pixel (`current_at`).
        flow = vec2(1.0, 0.0);
    } else if water && face == 2u && d.origin.w == 1.0 {
        // Corners in CORNERS' order: (0, 0), (1, 0), (1, 1), (0, 1).
        let k = u32(c.x + 2.0 * c.y);
        let corner = select(k, 5u - k, k >= 2u);
        let share = f32((top >> (3u * corner)) & 7u) / 7.0;
        // Flat again before far terrain (flat) takes over.
        let fade = 1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel));
        swell = share * fade;
        // Where it has none (at the shore) it still surges up and down
        // the beach (`surge`, as `swash` draws on the land).
        rel.y += (share * swell_height(rel.xz) + (1.0 - share) * surge(rel.xz)) * fade;
        // Wakes and splashes, smoothed to suit the 40-unit quads; flat at
        // the shore (where the swell is too), so the water meets it.
        rel.y += min(swell * 3.0, 1.0) * waves_at(rel.xz).y;
    }


    var out: VsOut;
    out.clip = lod_depth(g.view_proj * vec4(rel, 1.0), blend_side(d));
    out.rel = rel;
    out.local = local;
    out.size = size;
    out.face_edges_colour = vec3(face, (q.size >> 23u) & 15u, q.colour & 0xffffu);
    out.normal = rotate(d.rot, face_normal(face));
    out.under = q.colour >> 16u;
    out.tu = rotate(d.rot, u);
    out.tv = rotate(d.rot, v);
    out.scale = d.origin.w;
    out.side = blend_side(d);
    out.origin = d.origin.xyz;
    out.swell = swell;
    out.flow = flow;
    return out;
}

// Its slope there (d height / dx, d height / dz).
fn swell_slope(xz: vec2<f32>) -> vec2<f32> {
    var s = vec2(0.0);
    for (var i = 0; i < 4; i++) {
        let w = g.swell[i];
        s -= w.z * sin(dot(w.xy, xz) + w.w) * w.xy;
    }
    return s;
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

// Distance (units) from point `local` of a quad to its nearest real brick
// edge; edges that only come from culling don't count.
fn edge_distance(local: vec2<f32>, size: vec2<f32>, edges: u32) -> f32 {
    let big = 1e6;
    let du0 = select(big, local.x, (edges & 1u) != 0u);
    let du1 = select(big, size.x - local.x, (edges & 2u) != 0u);
    let dv0 = select(big, local.y, (edges & 4u) != 0u);
    let dv1 = select(big, size.y - local.y, (edges & 8u) != 0u);
    return min(min(du0, du1), min(dv0, dv1));
}

// Signed distance (units, in the face's plane) from point `local` of a
// brick's bottom face to the solid parts of its hollow underside: the
// walls round its edges, tubes, pins. Negative inside them. `start` is
// where the stud grid starts in the quad.
fn hollow_sdf(local: vec2<f32>, start: vec2<f32>, size: vec2<f32>, edges: u32) -> f32 {
    var f = edge_distance(local, size, edges) - WALL;
    let uv = start + local;
    let narrow_v = size.y <= 10.5 && (edges & 12u) == 12u;
    let narrow_u = size.x <= 10.5 && (edges & 3u) == 3u;
    let corner = round(uv / 10.0) * 10.0;
    if narrow_u || narrow_v {
        var pin = corner;
        if narrow_u { pin.x = floor(uv.x / 10.0) * 10.0 + 5.0; }
        if narrow_v { pin.y = floor(uv.y / 10.0) * 10.0 + 5.0; }
        if edge_distance(pin - start, size, edges) >= 3.0 {
            f = min(f, length(uv - pin) - PIN);
        }
    } else if edge_distance(corner - start, size, edges) >= TUBE_OUT + 0.5 {
        let ring = abs(length(uv - corner) - (TUBE_IN + TUBE_OUT) * 0.5) - (TUBE_OUT - TUBE_IN) * 0.5;
        f = min(f, ring);
    }
    return f;
}

// How lit what the view meets in a brick's hollow underside is (a factor
// on the face's colour). The view ray (`ray`: along the quad's u and v,
// and into the hollow) is traced from the face into the hollow, `depth`
// units deep: it meets the side of a wall, tube or pin, darker the deeper
// it is, or the dark inside of the brick's top. Relief without polygons.
fn hollow_relief(local: vec2<f32>, start: vec2<f32>, size: vec2<f32>, edges: u32, depth: f32, ray: vec3<f32>, tu: vec3<f32>, tv: vec3<f32>) -> f32 {
    if hollow_sdf(local, start, size, edges) <= 0.0 {
        // The bottom edge of a wall, tube or pin: the face itself.
        return 1.0;
    }
    let across = max(length(ray.xy), 1e-4);
    var p = local;
    var z = 0.0;
    var side = false;
    for (var i = 0; i < 32; i++) {
        let f = hollow_sdf(p, start, size, edges);
        if f < 0.03 {
            side = true;
            break;
        }
        // Far enough along the ray to move `f` across: nothing is nearer.
        let step = f / across;
        let to_top = (depth - z) / ray.z;
        if step >= to_top {
            p += ray.xy * to_top;
            z = depth;
            break;
        }
        p += ray.xy * step;
        z += ray.z * step;
    }
    if !side {
        // The inside of the top, darker in the corners.
        let open = smoothstep(0.0, 4.0, hollow_sdf(p, start, size, edges));
        return 0.28 * (0.6 + 0.4 * open);
    }
    // A wall, tube or pin's side: facing out of the solid, lit a little
    // by the sun, and darker deeper in.
    let e = 0.05;
    let grad = normalize(vec2(
        hollow_sdf(p + vec2(e, 0.0), start, size, edges) - hollow_sdf(p - vec2(e, 0.0), start, size, edges),
        hollow_sdf(p + vec2(0.0, e), start, size, edges) - hollow_sdf(p - vec2(0.0, e), start, size, edges),
    ) + vec2(1e-6));
    let n = tu * grad.x + tv * grad.y;
    let sun = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let lit = 0.75 + 0.35 * dot(n, sun);
    return lit * mix(1.0, 0.35, z / max(depth, 1.0));
}

// How much light reaches point `uv` of a brick's bottom face (in its
// quad's axes, from the brick's stud grid) whose nearest real brick edge
// is `d` away: the open cavity is dark, walls, tubes and pins catch the
// light, with a soft rim where each drops into the cavity.
fn underside(uv: vec2<f32>, d: f32, aa: f32, size: vec2<f32>, edges: u32) -> f32 {
    let narrow_v = size.y <= 10.5 && (edges & 12u) == 12u;
    let narrow_u = size.x <= 10.5 && (edges & 3u) == 3u;
    var solid = 1.0 - smoothstep(WALL - aa, WALL + aa, d);
    let corner = round(uv / 10.0) * 10.0;
    if narrow_u || narrow_v {
        // A pin on the centre line, between each pair of studs.
        var pin = corner;
        if narrow_u { pin.x = floor(uv.x / 10.0) * 10.0 + 5.0; }
        if narrow_v { pin.y = floor(uv.y / 10.0) * 10.0 + 5.0; }
        let r = length(uv - pin);
        solid = max(solid, (1.0 - smoothstep(PIN - aa, PIN + aa, r)) * step(3.0, d));
    } else {
        // A tube at each stud corner that isn't on the brick's edge.
        let r = length(uv - corner);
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
    // along a brick one stud wide. On the brick's own bottom, whichever
    // way it's turned.
    if (in.under & 1u) != 0u && in.scale == 1.0 {
        let start = vec2(f32((in.under >> 1u) & 15u), f32((in.under >> 5u) & 15u));
        let depth = f32((in.under >> 9u) & 127u);
        let view = normalize(in.rel);
        let ray = vec3(dot(view, in.tu), dot(view, in.tv), max(dot(view, -n), 0.05));
        // Traced up close; drawn flat once a pixel is too big for it.
        let flat = underside(start + in.local, d, aa, in.size, edges);
        if aa < 0.5 {
            let relief = hollow_relief(in.local, start, in.size, edges, depth, ray, in.tu, in.tv);
            col *= mix(relief, flat, smoothstep(0.25, 0.5, aa));
        } else {
            col *= flat;
        }
    }
    col = swash(col, in.rel, in.side);
    // Lamps (alpha 2) glow: unlit, through the fog, with their edges.
    if base_a.a > 1.5 {
        return col * (1.05 + 0.15 * n.y);
    }
    return shade(col, n, in.rel, light_at(in.rel, n, in.origin));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    return vec4(c, 1.0);
}

// Placement preview: brightened and translucent.
@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(mix(colour(in), vec3(1.0), 0.25), 0.55);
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

// ---------------------------------------------------------------------------
// Water's surface: not bricks but a liquid. Waves ruffle its normal (a dozen
// travelling sine waves anchored to the world, finer ones fading out with
// distance before they'd shimmer, plus rings where things disturb it). The
// scene behind it (copied just before) is seen bent through the waves and
// absorbed by how much water the view passes through, red first: clear in
// the shallows, teal and then deep blue further out. The sky reflects off
// it more towards grazing angles, the sun glints, and foam laps at the
// shore. Without a copy of the scene it blends over what's behind instead.

@group(3) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(1) var scene_colour: texture_2d<f32>;

// World distance (units) after which the wave pattern repeats; the
// camera's position comes wrapped to it, so wave vectors are whole
// multiples of 2π/WAVE_PERIOD.
const WAVE_PERIOD = 6400.0;
const TAU = 6.283185307;
// The palette's water colour (`colour::WATER`).
const WATER_COLOUR = 11u;
// How far (units) red, green and blue light get through the water before
// most of it is gone.
const WATER_CLEAR = vec3(45.0, 110.0, 170.0);
// Light scattered back out of deep water.
const WATER_DEEP = vec3(0.015, 0.09, 0.13);
// How far (pixels at a thick enough layer) the waves bend what's behind.
const REFRACT_PIXELS = 28.0;

// The surface's slope (d height / dx, d height / dz) at world `xz`, for a
// pixel that covers `footprint` units.
fn wave_slope(xz: vec2<f32>, t: f32, footprint: f32) -> vec2<f32> {
    // (wave numbers in whole periods, slope amplitude).
    var waves = array<vec3<f32>, 12>(
        vec3(23.0, -11.0, 0.06),
        vec3(-17.0, 29.0, 0.05),
        vec3(47.0, 31.0, 0.045),
        vec3(-61.0, 73.0, 0.04),
        vec3(97.0, -83.0, 0.035),
        vec3(-131.0, -149.0, 0.035),
        vec3(181.0, 67.0, 0.03),
        vec3(-211.0, 193.0, 0.03),
        vec3(293.0, -241.0, 0.025),
        vec3(-353.0, -317.0, 0.025),
        vec3(463.0, 151.0, 0.02),
        vec3(-547.0, 499.0, 0.02),
    );
    var slope = vec2(0.0);
    for (var i = 0; i < 12; i++) {
        let k = waves[i].xy * (TAU / WAVE_PERIOD);
        let kl = length(k);
        // Gone before a wave is under about three pixels long.
        let fade = clamp((TAU / kl / footprint - 3.0) / 4.0, 0.0, 1.0);
        // Deep-water waves: speed from their length (gravity toned down
        // for toy-sized water).
        let omega = sqrt(500.0 * kl);
        // Sharper crests than a sine: a touch of the second harmonic.
        let ph = dot(k, xz) - omega * t;
        let shape = cos(ph) + 0.3 * cos(2.0 * ph + 1.0);
        slope += fade * waves[i].z * (k / kl) * shape;
    }
    return slope;
}

// Rings spreading from where something disturbed the water.
fn ripple_slope(rel_xz: vec2<f32>) -> vec2<f32> {
    var slope = vec2(0.0);
    for (var i = 0; i < 16; i++) {
        let r = g.ripples[i];
        if r.w <= 0.0 {
            continue;
        }
        let d = rel_xz - r.xy;
        let dist = max(length(d), 1e-3);
        let front = 90.0 * r.z;
        let width = 12.0 + 20.0 * r.z;
        let band = exp(-pow((dist - front) / width, 2.0));
        let amp = r.w * exp(-1.3 * r.z) * band / (1.0 + dist * 0.01);
        slope += (d / dist) * amp * 0.35 * cos(TAU * (dist - front) / 22.0);
    }
    return slope;
}

// The sky seen along `dir`: paler and brighter at the horizon.
fn sky_along(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let horizon = mix(g.sky.rgb, vec3(1.0), 0.3);
    let zenith = g.sky.rgb * vec3(0.55, 0.7, 1.0);
    return mix(horizon, zenith, sqrt(up));
}

// How far (units) water's edges curve round.
const ROUND = 5.0;

// Normal `n` of water face `in`, bent outwards near its open edges.
fn round_edges(n: vec3<f32>, in: VsOut) -> vec3<f32> {
    let edges = in.face_edges_colour.y;
    if edges == 0u || in.scale != 1.0 {
        return n;
    }
    let r = min(ROUND, 0.5 * min(in.size.x, in.size.y));
    // Each edge's pull: tan of how far round it is (45° at the edge).
    var out = vec3(0.0);
    let lean = vec4(
        select(0.0, 1.0 - in.local.x / r, (edges & 1u) != 0u),
        select(0.0, 1.0 - (in.size.x - in.local.x) / r, (edges & 2u) != 0u),
        select(0.0, 1.0 - in.local.y / r, (edges & 4u) != 0u),
        select(0.0, 1.0 - (in.size.y - in.local.y) / r, (edges & 8u) != 0u),
    );
    let t = tan(clamp(lean, vec4(0.0), vec4(1.0)) * 0.785398);
    out = -in.tu * t.x + in.tu * t.y - in.tv * t.z + in.tv * t.w;
    return normalize(n + out);
}

// View depth (units) of a reversed infinite depth value (NEAR is 1).
fn view_depth(z: f32) -> f32 {
    return 1.0 / max(z, 1e-7);
}

@fragment
fn fs_water(in: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let c = water(in, front);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    return c;
}

fn water(in: VsOut, front: bool) -> vec4<f32> {
    // Units a pixel covers here (before any branching, for fwidth).
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let base = colours[in.face_edges_colour.z].rgb;
    let to_eye = normalize(-in.rel);
    var n = in.normal;
    // Waves on top faces only; walls of water stay flat.
    let xz = in.rel.xz + g.water.yz;
    // On a river, its current here, foam by falls and its spring.
    let cur = current_at(in.rel.xz) * in.flow.x;
    let flow = cur.xy;
    let speed = length(flow);
    // How churned up it is: foam on fast water, by falls and down them.
    var churn = 0.0;
    var wall = false;
    if in.face_edges_colour.x == 2u {
        // Wakes and splashes: their slope made more of (they're long and
        // low next to the small waves), and foam on their highest crests.
        let wake = waves_at(in.rel.xz);
        var s = ripple_slope(in.rel.xz) + in.swell * swell_slope(in.rel.xz) + wake.zw * 4.0;
        churn = 0.9 * smoothstep(0.4, 2.0, wake.x)
            * smoothstep(0.1, 0.6, sin(0.31 * xz.x + 1.3 * sin(0.17 * xz.y)) * sin(0.23 * xz.y + 1.1 * sin(0.19 * xz.x)) * 0.5 + 0.5);
        if in.flow.x > 0.0 {
            // The waves and foam carried along the current, faded between
            // two copies half a cycle apart so neither stretches too far.
            // The current is smooth from pixel to pixel, so they are.
            let cycle = 3.0;
            let a = fract(g.water.x / cycle);
            let b = fract(g.water.x / cycle + 0.5);
            let wa = 1.0 - abs(2.0 * a - 1.0);
            let pa = xz - flow * a * cycle;
            let pb = xz - flow * b * cycle + vec2(1731.0, 977.0);
            s += (wave_slope(pa, g.water.x, footprint) * wa
                + wave_slope(pb, g.water.x, footprint) * (1.0 - wa)) * (1.0 + speed / 60.0);
            let blobs = foam_noise(pa * 0.06) * wa + foam_noise(pb * 0.06) * (1.0 - wa);
            let fine = foam_noise(pa * 0.2) * wa + foam_noise(pb * 0.2) * (1.0 - wa);
            let froth = blobs * 0.7 + fine * 0.3;
            // More of it the faster it runs, and below and above falls.
            let amount = max(smoothstep(40.0, 120.0, speed) * 0.6, cur.z * 0.9);
            churn = max(churn, smoothstep(1.0 - amount, 1.15 - 0.5 * amount, froth) * 0.9);
            // A spring boils up: pulsing froth and the surface heaving.
            if cur.w > 0.0 {
                let boil = foam_noise(xz * 0.08 + vec2(0.0, 1.3 * g.water.x))
                    * foam_noise(xz * 0.13 - vec2(0.9 * g.water.x, 0.0));
                churn = max(churn, cur.w * smoothstep(0.15, 0.45, boil) * 0.8);
                let e = 2.0;
                let h = vec2(
                    foam_noise((xz + vec2(e, 0.0)) * 0.1 + 0.7 * g.water.x) - foam_noise((xz - vec2(e, 0.0)) * 0.1 + 0.7 * g.water.x),
                    foam_noise((xz + vec2(0.0, e)) * 0.1 + 0.7 * g.water.x) - foam_noise((xz - vec2(0.0, e)) * 0.1 + 0.7 * g.water.x),
                ) / (2.0 * e);
                s += h * cur.w * 6.0;
            }
        } else {
            s += wave_slope(xz, g.water.x, footprint);
        }
        n = normalize(vec3(-s.x, 1.0, -s.y));
    } else if in.face_edges_colour.x != 3u {
        // A wall of water facing the open is falling: white water,
        // streaks of it running down.
        wall = true;
        let across = xz.x + xz.y;
        let down = in.rel.y + g.refract.y + 140.0 * g.water.x;
        let streak = foam_noise(vec2(across * 0.35, down * 0.025)) * 0.6
            + foam_noise(vec2(across * 0.9, down * 0.06)) * 0.4;
        churn = 0.5 + 0.5 * smoothstep(0.25, 0.75, streak);
    }
    // Water has no corners: where a face meets no more water (an edge
    // the mesher marked open), it curves round over `ROUND` units, half
    // way on each face, so a top and the wall below it share their normal
    // where they meet.
    n = round_edges(n, in);
    if !front && wall {
        n = -n;
    }
    // Seen from underneath (falling water looks the same from behind).
    if !front && !wall {
        let lit = base * (0.3 + 0.5 * g.sun.w);
        return vec4(lit * 0.5, 0.5);
    }

    let size = vec2<i32>(g.screen.xy);
    let px = vec2<i32>(in.clip.xy);
    let dist = length(in.rel);
    let z_surface = view_depth(in.clip.z);
    // Units along the view ray per unit of view depth.
    let ray = dist / z_surface;

    // How much water the view passes through to what's behind it,
    // looking a little aside where the waves bend the view (unless what's
    // there is in front of the water).
    let straight = textureLoad(scene_depth, px, 0);
    var thick = 1e5;
    if straight > 0.0 {
        thick = max(view_depth(straight) - z_surface, 0.0) * ray;
    }
    let bend = vec2(n.x, n.z) * REFRACT_PIXELS * clamp(thick / 40.0, 0.0, 1.0)
        * clamp(300.0 / dist, 0.0, 1.0);
    var spx = clamp(px + vec2<i32>(bend), vec2(0), size - 1);
    var behind = textureLoad(scene_depth, spx, 0);
    if behind > in.clip.z {
        spx = px;
        behind = straight;
    }
    thick = 1e5;
    if behind > 0.0 {
        thick = max(view_depth(behind) - z_surface, 0.0) * ray;
    }
    let through = exp(-thick / WATER_CLEAR);

    // The sky reflected, more of it towards grazing angles, and the sun.
    let cos_v = clamp(dot(n, to_eye), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - cos_v, 5.0);
    let refl = reflect(-to_eye, n);
    let reflected = sky_along(refl);
    let sunlit = sunlight(in.rel, vec3(0.0, 1.0, 0.0));
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let sun_strength = length(g.sun.xyz);
    let towards = max(dot(refl, sun_dir), 0.0);
    let glint = (pow(towards, 900.0) * 10.0 + pow(towards, 60.0) * 0.2) * sun_strength * sunlit;

    // Light scattered back out of the water, and foam where it meets the
    // shore.
    // In a cave, only what light reaches it.
    let lit = light_at(in.rel, vec3(0.0, 1.0, 0.0), in.origin);
    let glow = LAMP_LIGHT * lit.y * lit.y + CRYSTAL_LIGHT * lit.z * lit.z;
    let light = (g.sun.w * 1.5 + max(sun_dir.y, 0.0) * sun_strength * sunlit) * lit.x * lit.x + DARK + dot(glow, vec3(0.33));
    let deep = WATER_DEEP * light;
    let foam = max((1.0 - smoothstep(0.0, 5.0, thick))
        * (0.6 + 0.4 * sin(0.4 * (in.rel.x + g.water.y) + 0.3 * (in.rel.z + g.water.z) + 2.0 * g.water.x)), churn);
    let foam_colour = vec3(0.9) * (g.sun.w + 0.3);
    let fog = 1.0 - exp(-dist * g.sky.w);

    if g.refract.x > 0.5 {
        // What's behind, bent, absorbed and filled in by the water's own
        // light.
        let scene = textureLoad(scene_colour, spx, 0).rgb;
        var body = scene * through + deep * (1.0 - through);
        body = mix(body, foam_colour, foam * select(0.6, 0.95, wall));
        let rgb = body * (1.0 - fresnel) + (reflected * fresnel + vec3(glint)) * lit.x;
        return vec4(mix(rgb, g.sky.rgb, fog), 1.0);
    }

    // Without the scene: blend over it, premultiplied, always a little
    // blue even where it's shallow.
    let foamy = foam * select(0.6, 0.95, wall);
    let cover = max(max(1.0 - dot(through, vec3(1.0 / 3.0)), 0.18), foamy);
    let own = mix(mix(deep, base * 0.5 * light, 0.5), foam_colour, foamy);
    let rgb = own * cover * (1.0 - fresnel) + (reflected * fresnel + vec3(glint)) * lit.x;
    let alpha = 1.0 - (1.0 - cover) * (1.0 - fresnel);
    return vec4(mix(rgb, g.sky.rgb * alpha, fog), alpha);
}
