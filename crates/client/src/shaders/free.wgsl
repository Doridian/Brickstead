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
    @location(9) @interpolate(flat) rot: vec4<f32>,
    // Where in the section, for its finish.
    @location(10) at: vec3<f32>,
};

const ORDER = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);

fn corners(q: FreeQuad, section: u32) -> array<vec3<f32>, 4> {
    let d = offsets[section];
    let p = array<u32, 4>(q.c0, q.c1, q.c2, q.c3);
    var out: array<vec3<f32>, 4>;
    for (var i = 0u; i < 4u; i++) {
        out[i] = d.origin.xyz + rotate(d.rot, unpack_pos(p[i]) * d.origin.w);
        let share = (q.colour_edges >> (22u + 2u * i)) & 3u;
        if share > 0u && d.origin.w == 1.0 {
            out[i] += bent(out[i], share);
        }
    }
    return out;
}

// Bits of `colour_edges`: ground plants, only drawn near by, and any plant
// that gives way (see `FreeQuad` in mesh.rs).
const GROUND_PLANT = 0x40000000u;
const SOFT = 0x80000000u;
// Between these distances (units) ground plants thin out to none
// (`GRASS_FADE` in renderer.rs).
const GRASS_FADE = vec2(1400.0, 2000.0);

// How far a walker pushes plants aside from (units).
const BRUSH = 15.0;

// How far the wind, and whoever walks by, bends the part of a plant at
// `rel`; `share` is how loose it is, 1 to 3.
fn bent(rel: vec3<f32>, share: u32) -> vec3<f32> {
    let loose = array<f32, 4>(0.0, 0.35, 1.1, 2.0)[share];
    // Gusts running over the land, with a flutter on top. (Whole waves to
    // WAVE_PERIOD and to CLOCK, so neither shows where it wraps.)
    let at = (rel.xz + g.water.yz) * (TAU / WAVE_PERIOD);
    let t = g.water.x * (TAU / CLOCK);
    let wind = 0.55 + 0.35 * g.weather.x + 1.1 * g.weather.y;
    let gust = sin(dot(at, vec2(11.0, 6.0)) - t * 160.0) + 0.6 * sin(dot(at, vec2(-7.0, 19.0)) - t * 230.0);
    let flutter = sin(dot(at, vec2(170.0, 90.0)) + t * 470.0);
    let cross_flutter = sin(dot(at, vec2(-110.0, 200.0)) + t * 390.0);
    var shift = vec3(0.45 + 0.4 * gust + 0.3 * flutter, 0.0, 0.2 + 0.25 * gust + 0.3 * cross_flutter) * wind * loose;
    let give = f32(share) / 3.0;
    for (var i = 0; i < 16; i++) {
        let w = g.walkers[i];
        if w.w <= 0.0 {
            continue;
        }
        let off = rel - w.xyz;
        let d = length(off.xz);
        if d >= BRUSH || off.y < -12.0 || off.y > 62.0 {
            continue;
        }
        let near = 1.0 - d / BRUSH;
        let push = w.w * (0.35 + 0.65 * give) * near * (2.0 - near);
        shift += vec3(off.x, 0.0, off.z) / max(d, 0.5) * push * 9.0;
        // Trodden down as much as aside.
        shift.y -= push * 7.0 * give;
    }
    return shift;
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
    // Blades are lit much as the ground they stand on, not each by the way
    // it happens to face.
    if (q.colour_edges & SOFT) != 0u {
        out.normal = normalize(out.normal * 0.45 + vec3(0.0, 1.0, 0.0));
    }
    out.rot = offsets[section].rot;
    let p = array<u32, 4>(q.c0, q.c1, q.c2, q.c3);
    out.at = unpack_pos(p[ORDER[vi % 6u]]);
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
    let px = max(length(fwidth(in.at)) * 0.7, 1e-3);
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
        shaded = GLOW_SHADED;
        return fogged_glow(col * (1.05 + 0.15 * in.normal.y) * g.refract.z, in.rel);
    }
    let grain = (in.colour_edges >> 20u) & 3u;
    let n = normalize(in.normal);
    let skin = skin_at(finish_of(base_a.a), in.at, unrotate(in.rot, n), grain, px);
    let tip = tipped(n, rotate(in.rot, skin.slope));
    return fogged(lit_surface(col, tip, n, in.rel, light_at(in.rel, n, in.origin), skin), in.rel);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    if (in.colour_edges & GROUND_PLANT) != 0u && in.side != 0.0 {
        let gone = smoothstep(GRASS_FADE.x, GRASS_FADE.y, length(in.rel));
        if gone > fract(52.9829189 * fract(dot(in.clip.xy, vec2(0.06711056, 0.00583715)))) {
            discard;
        }
    }
    return vec4(c, shaded);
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

// Glass: lit and faintly tinted, mostly see-through. Crystal: glowing
// from inside, clearer face on than at a slant, its facets' edges catching
// the light and the planes at its back showing broken through its front.
@fragment
fn fs_glass(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    let e = min(
        min(edge_distance(in.rel, in.c0, in.c1, true), edge_distance(in.rel, in.c1, in.c2, true)),
        min(edge_distance(in.rel, in.c2, in.c3, true), edge_distance(in.rel, in.c3, in.c0, true)),
    );
    let aa = fwidth(e);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    let clear = through_water(in.rel, in.clip.xy);
    let kind = in.colour_edges & 0xffffu;
    if kind != CRYSTAL_PINK && kind != CRYSTAL_BLUE {
        return vec4(c, GLASS_ALPHA * clear);
    }
    let base = colours[kind].rgb;
    let view = normalize(in.rel);
    let slant = pow(1.0 - abs(dot(view, in.normal)), 3.0);
    // Where the view, bent going in, comes out at the back: which of the
    // facets there it meets.
    let bent = refract(view, in.normal, 0.62);
    let turn = atan2(bent.z, bent.x) * 2.5 + (in.rel.y - in.origin.y) * 0.11;
    let back = abs(fract(turn) - 0.5) * 2.0;
    let facet = 0.55 + 0.75 * smoothstep(0.35, 0.65, back) + 0.35 * smoothstep(0.93, 1.0, back);
    let ridge = 1.0 - smoothstep(0.0, 0.35 + aa, e);
    let sky = sky_along(reflect(view, in.normal));
    var rgb = base * facet + base * 0.35 + (sky * 0.8 + 0.15) * slant + (base + 0.35) * ridge * 0.6;
    let sun = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    rgb += vec3(1.2) * pow(max(dot(reflect(view, in.normal), sun), 0.0), 60.0) * length(g.sun.xyz);
    let alpha = clamp(0.5 + 0.2 * (facet - 0.55) + 0.4 * slant + 0.35 * ridge, 0.0, 0.96);
    return vec4(fogged_glow(rgb, in.rel), alpha * clear);
}
