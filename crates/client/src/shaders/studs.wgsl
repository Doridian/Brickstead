// Studs as instanced cylinders built from `vertex_index`. One draw per
// section; `instance_index` packs the section's draw slot (high bits) and
// the stud index (low 20 bits). (Its parts: shaders.rs.)

struct Stud {
    pos: u32,
    face_colour: u32,
};

@group(1) @binding(1) var<storage, read> studs: array<Stud>;

// (More of them close by, fewer far off: renderer/pipelines.rs changes this
// line.)
const SEGMENTS = 12u;
// A real stud is 4.8 mm wide and 1.7 mm tall at 0.8 mm per unit.
const RADIUS = 3.0;
const HEIGHT = 2.1;

// What goes from a stud's corners to its pixels, and all that's known of one
// (as in terrain.wgsl).
struct Sent {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) at: vec3<f32>,
    @location(3) out: vec4<f32>,
    // Face (3 bits), then the draw.
    @location(4) @interpolate(flat) face_draw: u32,
    // Colour (16 bits), then `hardened`.
    @location(5) @interpolate(flat) colour: u32,
};

struct VsOut {
    clip: vec4<f32>,
    rel: vec3<f32>,
    normal: vec3<f32>,
    colour: u32,
    side: f32,
    origin: vec4<f32>,
    rot: vec4<f32>,
    // Where in the section, for its finish. Then the way it stands.
    at: vec3<f32>,
    face: u32,
    part: vec2<u32>,
    // From its middle outwards, 1 long at its side; and how far up that is,
    // 1 at its rim. On its top: 2.
    out: vec4<f32>,
    // When it was still lava, or 0 (`still_hot`).
    hardened: u32,
};

fn whole(sent: Sent) -> VsOut {
    let d = offsets[sent.face_draw >> 3u];
    var out: VsOut;
    out.clip = sent.clip;
    out.rel = sent.rel;
    out.normal = sent.normal;
    out.colour = sent.colour & 0xffffu;
    out.side = blend_side(d);
    out.origin = origin_of(d);
    out.rot = d.rot;
    out.at = sent.at;
    out.face = sent.face_draw & 7u;
    out.part = part_of(d);
    out.out = sent.out;
    out.hardened = sent.colour >> 16u;
    return out;
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) inst: u32) -> Sent {
    // (`draw_studs` in renderer/meshes.rs.)
    let s = studs[(inst & 0xfffffu) + (vi >> 7u)];
    let d = offsets[inst >> 20u];
    // Scaled like everything else in the draw (the hotbar's bricks).
    let w = d.origin.w;
    let base = d.origin.xyz + rotate(d.rot, unpack_pos(s.pos) * w);
    let face = s.face_colour & 7u;

    // Right-handed frame (u, v, n) with n along the stud.
    let axis = face / 2u;
    var u = AXES[(axis + 1u) % 3u];
    var v = AXES[(axis + 2u) % 3u];
    if (face & 1u) == 1u {
        let t = u;
        u = v;
        v = t;
    }
    u = rotate(d.rot, u);
    v = rotate(d.rot, v);
    let n = rotate(d.rot, face_normal(face));

    // Shrink studs into the surface with distance.
    let dist = length(base);
    let h = w * HEIGHT * clamp((g.stud_fade.y - dist) / (g.stud_fade.y - g.stud_fade.x), 0.0, 1.0);

    // Three vertices at each step round it (`stud_corners` in
    // renderer/meshes.rs): the wall's foot and rim, and the cap's edge. The
    // steps start a quarter turn before the side facing the camera, so only
    // the wall's near half need be drawn.
    let corner = vi & 127u;
    let k = corner % 3u;
    // (Menus' bricks are seen from straight before them.)
    let to_eye = select(-base, vec3(0.0, 0.0, 1.0), g.stud_fade.z > 0.0);
    let eye = atan2(dot(to_eye, v), dot(to_eye, u)) / TAU;
    let start = floor((eye - 0.25) * f32(SEGMENTS));
    let a = (start + f32(corner / 3u)) / f32(SEGMENTS) * TAU;
    let radial = cos(a) * u + sin(a) * v;
    var p = radial * RADIUS * w;
    var normal = radial;
    if k == 2u {
        normal = n;
    }
    if k >= 1u {
        p += n * h;
    }

    let rel = base + p;
    var out: Sent;
    out.clip = lod_depth(g.view_proj * vec4(rel, 1.0), blend_side(d));
    out.rel = rel;
    out.normal = normal;
    out.out = vec4(radial, f32(k));
    out.at = unpack_pos(s.pos) + unrotate(d.rot, p) / w;
    out.face_draw = face | ((inst >> 20u) << 3u);
    out.colour = s.face_colour >> 3u;
    return out;
}

// The light by it (`light_at`): its side's too is looked for over it, as for
// what it stands on. Beside it there may be a wall, and its own cell counts as
// solid if it's on a plate or two, so its side would have the light of what's
// behind the wall.
fn light_by(in: VsOut) -> vec4<f32> {
    return light_at(in.rel, rotate(in.rot, face_normal(in.face)), in.origin, in.part);
}

// Its rim's rounded off, as bricks' edges are: how the face leans there.
fn leaning(in: VsOut) -> vec3<f32> {
    if in.out.w > 1.5 {
        let far = length(in.out.xyz);
        return in.out.xyz / max(far, 1e-3) * rounded((1.0 - far) * RADIUS);
    }
    return rotate(in.rot, face_normal(in.face)) * rounded((1.0 - in.out.w) * HEIGHT);
}

// How big a pixel is there, on the stud and over the ground (units), as in
// terrain.wgsl.
fn pixel_size(in: VsOut) -> vec2<f32> {
    return vec2(
        max(length(fwidth(in.at)) * 0.7, 1e-3),
        max(length(fwidth(in.rel.xz)), 1e-3),
    );
}

fn colour(in: VsOut) -> vec3<f32> {
    return colour_by(in, pixel_size(in));
}

fn colour_by(in: VsOut, pixel: vec2<f32>) -> vec3<f32> {
    let px = pixel.x;
    let footprint = pixel.y;
    let c = colours[in.colour];
    // Lamps glow (see terrain.wgsl).
    if c.a > 1.5 {
        shaded = GLOW_SHADED;
        _ = light_by(in);
        var glow = c.rgb;
        if in.colour == MAGMA_COLOUR && in.side != 0.0 {
            glow = smoulder(glow, in.rel);
        } else if is_crystal(c) {
            glow = gem(glow, in.rel, normalize(in.normal), footprint);
        } else {
            glow *= g.refract.z;
        }
        return fogged_glow(lapped(glow * (0.95 + 0.25 * normalize(in.normal).y), in.rel, in.side, footprint), in.rel);
    }
    let n = normalize(in.normal);
    // (Grained along itself: 0 is y, 1 x, 2 z.)
    let grain = select(select(2u, 1u, in.face / 2u == 0u), 0u, in.face / 2u == 1u);
    var skin = skin_at(finish_of(c.a), in.at, unrotate(in.rot, n), grain, px);
    let light = light_by(in);
    var base = grown(c.rgb, finish_of(c.a), in.rel);
    // (Lit as what they stand on is: their walls have it too.)
    let lies = snow_lying(in.rel, vec3(0.0, 1.0, 0.0), light.x, in.side) * smoothstep(-0.2, 0.4, n.y);
    if lies > 0.0 {
        base = mix(base, colours[SNOW_COLOUR].rgb, lies);
        skin = snowed_skin(skin, lies);
    }
    let tip = normalize(tipped(n, rotate(in.rot, skin.slope)) + leaning(in) * edges_show(px));
    var lit = lapped(lit_surface(base, tip, n, in.rel, light, skin), in.rel, in.side, footprint);
    if in.hardened != 0u {
        lit += still_hot(in.hardened, in.rel);
    }
    return fogged(swash(lit, in.rel, n, in.side, footprint), in.rel);
}

@fragment
fn fs_main(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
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

// Placement preview, as in terrain.wgsl.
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
    if is_crystal(colours[in.colour]) || blended_out(in.side, in.rel, in.clip.xy) || nearest_glass(in.clip) != nearest {
        discard;
        return vec4(0.0);
    }
    let c = colour_by(in, pixel);
    if in.colour == ICE_COLOUR {
        return ice_stud(c, in.rel, normalize(in.normal), in.clip.xy);
    }
    let n = normalize(in.normal);
    return glass(c, in.rel, n, 1e6, vec3(0.0), light_by(in), in.clip.xy, nearest);
}

// One more layer, to be counted.
@fragment
fn fs_layers(sent: Sent) -> Counted {
    return counted(sent.clip);
}

// Crystal, as in terrain.wgsl.
@fragment
fn fs_crystal(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let base = colours[in.colour];
    if !is_crystal(base) || blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    _ = light_by(in);
    return vec4(fogged_glow(crystal(base.rgb, in.rel, normalize(in.normal), 0.0, footprint, in.clip.xy), in.rel), 1.0);
}
