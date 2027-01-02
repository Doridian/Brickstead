// Faces of shapes that aren't boxes (slopes): four corners each, at any
// angle, pulled from a storage buffer (see `FreeQuad` in mesh.rs). Lit
// like brick faces, with seams drawn along the edges that are real brick
// edges. (Its parts: shaders.rs.)

struct FreeQuad {
    c0: u32,
    c1: u32,
    c2: u32,
    c3: u32,
    colour_edges: u32,
};

@group(1) @binding(2) var<storage, read> free: array<FreeQuad>;

// What goes from a face's corners to its pixels, and all that's known of one
// (as in terrain.wgsl).
struct Sent {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) @interpolate(flat) normal: vec3<f32>,
    @location(2) @interpolate(flat) colour_edges: u32,
    @location(3) @interpolate(flat) c0: vec3<f32>,
    @location(4) @interpolate(flat) c1: vec3<f32>,
    @location(5) @interpolate(flat) c2: vec3<f32>,
    @location(6) @interpolate(flat) c3: vec3<f32>,
    @location(7) at: vec3<f32>,
    @location(8) @interpolate(flat) draw: u32,
};

struct VsOut {
    clip: vec4<f32>,
    rel: vec3<f32>,
    normal: vec3<f32>,
    colour_edges: u32,
    // The corners, camera-relative, for the distance to each edge.
    c0: vec3<f32>,
    c1: vec3<f32>,
    c2: vec3<f32>,
    c3: vec3<f32>,
    side: f32,
    origin: vec4<f32>,
    rot: vec4<f32>,
    // Where in the section, for its finish.
    at: vec3<f32>,
    part: vec2<u32>,
};

fn whole(sent: Sent) -> VsOut {
    let d = offsets[sent.draw];
    var out: VsOut;
    out.clip = sent.clip;
    out.rel = sent.rel;
    out.normal = sent.normal;
    out.colour_edges = sent.colour_edges;
    out.c0 = sent.c0;
    out.c1 = sent.c1;
    out.c2 = sent.c2;
    out.c3 = sent.c3;
    out.side = blend_side(d);
    out.origin = origin_of(d);
    out.rot = d.rot;
    out.at = sent.at;
    out.part = part_of(d);
    return out;
}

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
// (`GRASS_FADE` in renderer/globals.rs).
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
    let wind = 0.45 + 1.9 * g.rain.w;
    let gust = sin(dot(at, vec2(11.0, 6.0)) - t * 160.0) + 0.6 * sin(dot(at, vec2(-7.0, 19.0)) - t * 230.0);
    let flutter = sin(dot(at, vec2(170.0, 90.0)) + t * 470.0);
    let cross_flutter = sin(dot(at, vec2(-110.0, 200.0)) + t * 390.0);
    let along = 0.5 + 0.46 * gust + 0.3 * flutter;
    let across = 0.3 * cross_flutter;
    let way = g.rain.xy / max(length(g.rain.xy), 1.0);
    var shift = vec3(along * way.x - across * way.y, 0.0, along * way.y + across * way.x) * wind * loose;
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

// (Four vertices a face, see `Corners` in renderer/meshes.rs.)
@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> Sent {
    let q = free[vi / 4u];
    let c = corners(q, section);
    var out: Sent;
    out.rel = c[vi % 4u];
    out.clip = lod_depth(g.view_proj * vec4(out.rel, 1.0), blend_side(offsets[section]));
    // Corners 0, 1, 2 are never the same (only 2 and 3 may be).
    out.normal = normalize(cross(c[1] - c[0], c[2] - c[0]));
    // Blades are lit much as the ground they stand on, not each by the way
    // it happens to face.
    if (q.colour_edges & SOFT) != 0u {
        out.normal = normalize(out.normal * 0.45 + vec3(0.0, 1.0, 0.0));
    }
    out.draw = section;
    let p = array<u32, 4>(q.c0, q.c1, q.c2, q.c3);
    out.at = unpack_pos(p[vi % 4u]);
    out.colour_edges = q.colour_edges;
    out.c0 = c[0];
    out.c1 = c[1];
    out.c2 = c[2];
    out.c3 = c[3];
    return out;
}

@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    let c = corners(free[vi / 4u], section);
    return g.shadow_proj * vec4(c[vi % 4u], 1.0);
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

// How a face `n` leans over the edge through `a` and `b`, `d` from it.
fn leaning(a: vec3<f32>, b: vec3<f32>, n: vec3<f32>, d: f32) -> vec3<f32> {
    if d >= ROUNDED {
        return vec3(0.0);
    }
    // (They go round it anticlockwise.)
    return normalize(cross(b - a, n)) * rounded(d);
}

// As in terrain.wgsl.
const BEVEL = 0.6;
const GAP = 0.15;

// What dark steel shows of what's along `refl`: a bright band of sky some way
// up and little of the ground, so its flats and bevels are each a shade of
// their own. Tinted as dark as itself, as other metal is, it would look like
// plastic; as blue as the sky, like paint. Handled, it's duller here and there.
fn steel_sheen(at: vec3<f32>, refl: vec3<f32>, sky: f32, px: f32) -> vec3<f32> {
    let up = refl.y;
    let band = smoothstep(0.1, 0.5, up) * (1.0 - 0.7 * smoothstep(0.6, 0.95, up));
    let shows_much = 0.016 + 0.034 * smoothstep(-0.25, 0.1, up) + 0.13 * band;
    let worn = 1.0 + 0.35 * lumps(at * 0.045 + 11.0).x + 0.12 * lumps_by(at * vec3(0.5, 0.5, 0.06), shows(2.0, px)).x;
    let along = sky_along(refl);
    let grey = vec3(dot(along, vec3(0.25, 0.6, 0.15)));
    return mix(grey, along, 0.22) * (shows_much * worn * sky * sky * g.sun.w);
}

// How far it is to each of its edges that shows.
fn edges_from(in: VsOut) -> vec4<f32> {
    let edges = in.colour_edges >> 16u;
    return vec4(
        edge_distance(in.rel, in.c0, in.c1, (edges & 1u) != 0u),
        edge_distance(in.rel, in.c1, in.c2, (edges & 2u) != 0u),
        edge_distance(in.rel, in.c2, in.c3, (edges & 4u) != 0u),
        edge_distance(in.rel, in.c3, in.c0, (edges & 8u) != 0u),
    );
}

// How big a pixel is there (units), and how much the distance to the nearest
// edge changes by from one to the next, as in terrain.wgsl.
fn pixel_size(in: VsOut) -> vec2<f32> {
    let d = edges_from(in);
    return vec2(
        max(length(fwidth(in.at)) * 0.7, 1e-3),
        fwidth(min(min(d.x, d.y), min(d.z, d.w))),
    );
}

fn colour(in: VsOut) -> vec3<f32> {
    return colour_by(in, pixel_size(in));
}

fn colour_by(in: VsOut, pixel: vec2<f32>) -> vec3<f32> {
    let px = pixel.x;
    let aa = pixel.y;
    let to = edges_from(in);
    let d0 = to.x;
    let d1 = to.y;
    let d2 = to.z;
    let d3 = to.w;
    let d = min(min(d0, d1), min(d2, d3));
    let base_a = colours[in.colour_edges & 0xffffu];
    let gap = 1.0 - smoothstep(GAP - aa, GAP + aa, d);
    let bevel = 1.0 - smoothstep(0.0, BEVEL + aa, d);
    let seam = seams(finish_of(base_a.a));
    // (Grass on the ground goes with the turf.)
    let kind = select(finish_of(base_a.a), TURF, (in.colour_edges & GROUND_PLANT) != 0u);
    var col = grown(base_a.rgb, kind, in.rel) * (1.0 - 0.25 * bevel * seam) * (1.0 - 0.6 * gap * seam);
    // Lamps glow (see terrain.wgsl).
    if base_a.a > 1.5 {
        shaded = GLOW_SHADED;
        _ = light_at(in.rel, normalize(in.normal), in.origin, in.part);
        return fogged_glow(col * (1.05 + 0.15 * in.normal.y) * g.refract.z, in.rel);
    }
    let grain = (in.colour_edges >> 20u) & 3u;
    let n = normalize(in.normal);
    var skin = skin_at(finish_of(base_a.a), in.at, unrotate(in.rot, n), grain, px);
    var tip = tipped(n, rotate(in.rot, skin.slope));
    if d < ROUNDED && (in.colour_edges & SOFT) == 0u {
        let over = leaning(in.c0, in.c1, n, d0) + leaning(in.c1, in.c2, n, d1)
            + leaning(in.c2, in.c3, n, d2) + leaning(in.c3, in.c0, n, d3);
        tip = normalize(tip + over * (seam * edges_show(px)));
    }
    let light = light_at(in.rel, n, in.origin, in.part);
    let lies = snow_lying(in.rel, n, light.x, in.side);
    if lies > 0.0 {
        col = mix(col, colours[SNOW_COLOUR].rgb, lies);
        skin = snowed_skin(skin, lies);
    }
    holds_puddles = 0.0;
    var lit = lit_surface(col, tip, n, in.rel, light, skin);
    if kind == ANODISED {
        lit += steel_sheen(in.at, reflect(normalize(in.rel), tip), light.x, px);
    }
    return fogged(lit, in.rel);
}

@fragment
fn fs_main(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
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

// What there's none of to leave out (`Drawn::whole`): without `discard`
// the GPU knows early what's hidden, and doesn't shade it.
@fragment
fn fs_whole(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    return vec4(colour(in), shaded);
}

@fragment
fn fs_ghost(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    return vec4(mix(colour(in), vec3(1.0), 0.25), 0.55);
}

// A plan's: more of its own colour, as only its outside is drawn.
@fragment
fn fs_plan(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    return vec4(mix(colour(in), vec3(1.0), 0.08), 0.72);
}

// Glass: lit and faintly tinted, mostly see-through.
@fragment
fn fs_glass(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    return glass_face(in, true);
}

// That behind other glass.
@fragment
fn fs_glass_behind(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    return glass_face(in, false);
}

fn glass_face(in: VsOut, nearest: bool) -> vec4<f32> {
    let pixel = pixel_size(in);
    if is_crystal(colours[in.colour_edges & 0xffffu]) || blended_out(in.side, in.rel, in.clip.xy) || nearest_glass(in.clip) != nearest {
        discard;
        return vec4(0.0);
    }
    let c = colour_by(in, pixel);
    let n = normalize(in.normal);
    return glass(c, in.rel, n, 1e6, vec3(0.0), light_at(in.rel, n, in.origin, in.part), in.clip.xy, nearest);
}

// One more layer, to be counted.
@fragment
fn fs_layers(sent: Sent) -> Counted {
    return counted(sent.clip);
}

// Crystal, as in terrain.wgsl, its facets' edges catching the light.
@fragment
fn fs_crystal(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    let e = min(
        min(edge_distance(in.rel, in.c0, in.c1, true), edge_distance(in.rel, in.c1, in.c2, true)),
        min(edge_distance(in.rel, in.c2, in.c3, true), edge_distance(in.rel, in.c3, in.c0, true)),
    );
    let aa = fwidth(e);
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let base = colours[in.colour_edges & 0xffffu];
    if !is_crystal(base) || blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    let ridge = 1.0 - smoothstep(0.0, 0.35 + aa, e);
    _ = light_at(in.rel, normalize(in.normal), in.origin, in.part);
    return vec4(fogged_glow(crystal(base.rgb, in.rel, normalize(in.normal), ridge, footprint, in.clip.xy), in.rel), 1.0);
}
