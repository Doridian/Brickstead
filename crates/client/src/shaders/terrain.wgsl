// Brick face quads, pulled from a storage buffer (see `mesh.rs` for the
// packing). One draw per section; `instance_index` selects the section's
// camera-relative offset. (Its parts: shaders.rs.)

struct Quad {
    pos: u32,
    size: u32,
    colour: u32,
};

@group(1) @binding(0) var<storage, read> quads: array<Quad>;

// What goes from a face's corners to its pixels: no more than it has to, as
// GPUs that draw in tiles write it all to memory for every corner. What's the
// same for a whole draw the pixels look up by its number (`whole`).
struct Sent {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
    @location(1) local: vec2<f32>,
    @location(2) @interpolate(flat) size: vec2<f32>,
    // Face (3 bits), edges (4), and the colour from bit 16.
    @location(3) @interpolate(flat) face_edges_colour: u32,
    @location(4) @interpolate(flat) under: u32,
    @location(5) waters: vec4<f32>,
    @location(6) at: vec3<f32>,
    @location(7) @interpolate(flat) draw: u32,
};

// And all that's known of a pixel's face.
struct VsOut {
    clip: vec4<f32>,
    rel: vec3<f32>,
    // Position within the quad, in units.
    local: vec2<f32>,
    size: vec2<f32>,
    face_edges_colour: vec3<u32>,
    normal: vec3<f32>,
    // For a brick's own bottom face: bit 0, then where the stud grid starts
    // (offset from the brick's corner along u and v, 4 bits each), then
    // how deep its hollow is (units, 7 bits). On others of rock that was lava
    // just now, when that was: from bit 3 (`still_hot`). For water's top,
    // whether it's a river's or the like, with a current: bit 16.
    under: u32,
    // The quad's u and v axes, as drawn.
    tu: vec3<f32>,
    tv: vec3<f32>,
    scale: f32,
    side: f32,
    origin: vec4<f32>,
    // Water's top: x: how much of the swell it has here (0 to 1). y: how
    // big the wind's waves are on it: all of them on the open sea, little
    // on ponds, lakes and rivers and by the shore. zw: how it slopes where
    // it's running down (d height / dx and dz).
    // Far terrain's faces: x: how much lamps light them (0 to 1).
    waters: vec4<f32>,
    // Where in the section, for its finish. Water has none: x is whether it
    // falls here, y how far waves raise its top, z how much it foams as it
    // comes.
    at: vec3<f32>,
    part: vec2<u32>,
};

fn whole(sent: Sent) -> VsOut {
    let d = offsets[sent.draw];
    let face = sent.face_edges_colour & 7u;
    var out: VsOut;
    out.clip = sent.clip;
    out.rel = sent.rel;
    out.local = sent.local;
    out.size = sent.size;
    out.face_edges_colour = vec3(face, (sent.face_edges_colour >> 3u) & 15u, sent.face_edges_colour >> 16u);
    out.normal = rotate(d.rot, face_normal(face));
    out.under = sent.under;
    out.tu = rotate(d.rot, AXES[(face / 2u + 1u) % 3u]);
    out.tv = rotate(d.rot, AXES[(face / 2u + 2u) % 3u]);
    out.scale = d.origin.w;
    out.side = blend_side(d);
    out.origin = origin_of(d);
    out.waters = sent.waters;
    out.at = sent.at;
    out.part = part_of(d);
    return out;
}

// How big the wind's waves are on small waters, of the open sea's.
const SMALL_WATER = 0.3;

// How big a part of a stud of it running down may be (`SIZES` in
// mesh/reach.rs): 10, 8, 6, 5, 4, 3, 2 and 1, four bits each. (Some cards copy
// an array for every vertex that may look in it.)
const PARTS = 0x1234568Au;

const CORNERS = array<vec2<f32>, 4>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(1.0, 1.0), vec2(0.0, 1.0));

// The face of a quad that isn't drawn, but says how the water of the one
// before it moves (`Quad::moves` in mesh/water.rs).
const MOVES = 7u;
// Seconds in which that dies down (glide.rs).
const LIFT_FADES = 0.13;
const LAVA_FADES = 0.3;
const FOAM_FADES = 1.1;

// How long ago (seconds) what `moves` says was so: its clock goes round after
// 1000 seconds, as ours does.
fn moved_ago(moves: Quad) -> f32 {
    let age = g.water.x - f32(moves.colour >> 16u) / 64.0;
    return max(select(age, age + 1000.0, age < -500.0), 0.0);
}

// How far over where it is the corner (0 to 3) of water is drawn by that.
fn lift_of(moves: Quad, corner: u32) -> f32 {
    return (f32((moves.pos >> (8u * corner)) & 255u) - 128.0) / 4.0;
}

// How far over where they are all four are by now.
fn lifts(moves: Quad, lava: bool) -> vec4<f32> {
    let fades = select(LIFT_FADES, LAVA_FADES, lava);
    return vec4(lift_of(moves, 0u), lift_of(moves, 1u), lift_of(moves, 2u), lift_of(moves, 3u)) * exp(-moved_ago(moves) / fades);
}

// How much a corner of it foams by now, or how hot lava is there, which stays.
fn foams(moves: Quad, corner: u32, lava: bool) -> f32 {
    return f32((moves.size >> (4u * corner)) & 15u) / 15.0 * select(exp(-moved_ago(moves) / FOAM_FADES), 1.0, lava);
}

// Where corner `c` of a wall that's so high at either end, and `wide`, is on it
// (xy), and how big all of it is (zw). `up`: whether u is up, not v.
fn slanted(tops: vec2<f32>, wide: f32, c: vec2<f32>, up: bool) -> vec4<f32> {
    let tall = max(tops.x, tops.y);
    if up {
        return vec4(c.x * mix(tops.x, tops.y, c.y), c.y * wide, tall, wide);
    }
    return vec4(c.x * wide, c.y * mix(tops.x, tops.y, c.x), wide, tall);
}

// How big a part of a stud of water running down is (`Quad::part` in
// mesh/water.rs).
fn stud_part(q: Quad) -> vec2<f32> {
    let along = (q.size >> 23u) & 7u;
    let across = ((q.size >> 26u) & 1u) | (((q.colour >> 29u) & 3u) << 1u);
    return vec2<f32>((vec2(PARTS) >> (vec2(along, across) * 4u)) & vec2(15u));
}

// (Four vertices a face, see `Corners` in renderer/meshes.rs.)
@vertex
fn vs_main(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> Sent {
    let q = quads[vi / 4u];
    let face = (q.size >> 20u) & 7u;
    if face == MOVES {
        // (All its corners in one place, out of sight.)
        var none: Sent;
        none.clip = vec4(0.0, 0.0, -1.0, 1.0);
        return none;
    }
    let axis = face / 2u;
    let negative = (face & 1u) == 1u;
    // Counter-clockwise seen from the front: the other way round for
    // negative faces.
    let c = CORNERS[select(vi, 4u - vi % 4u, negative) % 4u];

    let p = unpack_pos(q.pos);
    var size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    // A stud of water running down (`Quad::slope` in mesh.rs).
    let runs = (q.size & 0x8000000u) != 0u && face == 2u;
    if runs {
        size = stud_part(q);
    }
    let u = AXES[(axis + 1u) % 3u];
    let v = AXES[(axis + 2u) % 3u];
    var local = c * size;
    // A wall of it whose top slants (`Quad::slanted`).
    let slants = (q.size & 0x8000000u) != 0u && !runs;
    if slants {
        let wall = slanted(size, f32((q.size >> 23u) & 15u), c, axis == 0u);
        local = wall.xy;
        size = wall.zw;
    }
    // Far terrain is meshed in cells; `w` scales it to units (1 for bricks).
    let d = offsets[section];
    var rel = d.origin.xyz + rotate(d.rot, (p + u * local.x + v * local.y) * d.origin.w);
    // Quads meet in T-junctions (a corner in the middle of a neighbour's
    // edge), which rasterise with pixel cracks. Grow each quad by about half
    // a pixel to cover them; overlap between coplanar quads is invisible.
    // Not for water, which is blended: overlaps would show as lines.
    let kind = q.colour & 0xffffu;
    let water = kind == WATER_COLOUR;
    let fluid = water || kind == LAVA_COLOUR || kind == AETHER_COLOUR;
    let grow = select(length(rel) * 0.0006, 0.0, fluid && kind != LAVA_COLOUR);
    rel += rotate(d.rot, u * (c.x * 2.0 - 1.0) + v * (c.y * 2.0 - 1.0)) * grow;
    // Water's top rides the swell, by as much of it as the mesher found
    // the water here has (its corners' shares, three bits each); or on a
    // river (bit 31), runs with its current (`top_bits` in mesh.rs).
    var foam = 0.0;
    var swell = 0.0;
    var share = 0.0;
    var swell_rise = 0.0;
    var flows = 0u;
    let top = q.colour >> 16u;
    var slope = vec2(0.0);
    if runs {
        // Its corners' heights, in CORNERS' order.
        let r = vec4(
            f32(q.size & 255u),
            f32((q.size >> 8u) & 255u),
            f32(((q.size >> 16u) & 15u) | ((top & 15u) << 4u)),
            f32((top >> 4u) & 255u),
        ) - 128.0;
        rel.y += mix(mix(r.x, r.y, c.x), mix(r.w, r.z, c.x), c.y);
        // (u is z, v is x.)
        slope = vec2(mix(r.w - r.x, r.z - r.y, c.x), mix(r.y - r.x, r.z - r.w, c.y)) / size.yx;
        // Where it comes down to the sea it moves with it.
        if water && abs(rel.y - g.shore.x) < 0.5 {
            rel.y += surge(rel.xz, 0.0);
        }
        flows = top >> 15u;
    } else if water && face == 2u && d.origin.w == 1.0 && (top & 0x8000u) != 0u {
        // The current itself is read per pixel (`current_at`).
        flows = 1u;
    } else if water && face == 2u && d.origin.w == 1.0 {
        // Corners in CORNERS' order: (0, 0), (1, 0), (1, 1), (0, 1).
        let k = u32(c.x + 2.0 * c.y);
        let corner = select(k, 5u - k, k >= 2u);
        share = f32((top >> (3u * corner)) & 7u) / 7.0;
        // Flat again before far terrain (flat) takes over.
        let fade = 1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel));
        swell = surge_part(rel.xz, share);
        let still = rel.y;
        let at_sea = abs(rel.y - g.shore.x) < 0.5;
        rel.y += surge(rel.xz, share) * rides_surge(rel);
        if at_sea {
            rel.y += breakers(rel.xz).x * fade;
        }
        // Wakes and splashes, smoothed to suit the 40-unit quads; flat at
        // the shore (where the swell is too), so the water meets it.
        rel.y += min(share * 3.0, 1.0) * fade * waves_at(rel.xz).y * (1.0 - ice_at(rel.xz));
        swell_rise = rel.y - still;
    } else if water && face != 3u && d.origin.w == 1.0 {
        // A wall's top rides as the top beside it does; its foot stays on
        // what it stands on (and the top no lower than that).
        let up = abs(u.y) > 0.5;
        let along = select(c.y, c.x, up);
        let tall = select(size.y, size.x, up);
        if along > 0.5 {
            rel.y += max(surge(rel.xz, 0.0) * rides_surge(rel), -tall);
        }
        // A hair further in than the bricks it's flush with, or the two
        // would flicker.
        rel -= AXES[axis] * select(0.2, -0.2, negative);
        // And a little more than that wider, or there'd be a slit where two meet in a corner.
        // (Not where it's blended, as overlaps show then.)
        if g.refract.x > 0.5 {
            rel += select(u, v, up) * (select(c.x, c.y, up) * 2.0 - 1.0) * 0.3;
        }
    }
    // On its way to where it is.
    if (water || kind == LAVA_COLOUR) && d.origin.w == 1.0 {
        let moves = quads[vi / 4u + 1u];
        if ((moves.size >> 20u) & 7u) == MOVES {
            let k = u32(c.x + 2.0 * c.y);
            let corner = select(k, 5u - k, k >= 2u);
            let lift = lifts(moves, !water);
            rel.y += lift[corner];
            foam = foams(moves, corner, !water);
            if runs {
                slope += vec2(mix(lift.w - lift.x, lift.z - lift.y, c.x), mix(lift.y - lift.x, lift.z - lift.w, c.y)) / 10.0;
            }
        }
    }
    // The sea far off (`SEA_TOP` in lod.rs), on the same waves. (Its level,
    // to the nearest cell in the mesh, set right.)
    let far_sea = !runs && water && face == 2u && d.origin.w != 1.0 && (top & 0x1000u) != 0u;
    if far_sea {
        let k = u32(c.x + 2.0 * c.y);
        share = f32((top >> (3u * select(k, 5u - k, k >= 2u))) & 7u) / 7.0;
        swell = surge_part(rel.xz, share);
        swell_rise = surge(rel.xz, share);
        rel.y = g.shore.x + swell_rise;
    }

    // The lava sea's slow swell: its top, and the walls that meet it.
    if kind == LAVA_COLOUR && face != 3u && d.origin.w == 1.0 && abs(rel.y - g.shore.z) < 0.5 {
        rel.y += lava_rise(rel.xz) * (1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel)));
    }

    // Aether's surface, and the walls that end at it: as far as each corner
    // may move (`share` in mesh.rs), sevenths.
    var wavy = 1.0;
    if kind == AETHER_COLOUR && d.origin.w == 1.0 && face != 2u {
        var corner = u32(c.x + 2.0 * c.y);
        corner = select(corner, 5u - corner, corner >= 2u);
        if face != 3u {
            let up = abs(u.y) > 0.5;
            let along = select(c.y, c.x, up);
            let across = select(c.x, c.y, up);
            corner = u32(across + 2.0 * along);
        }
        // (A wall of it rising free says something else.)
        let free = face != 3u && (top & 0x8000u) != 0u;
        wavy = select(f32((top >> (3u * corner)) & 7u) / 7.0, 0.0, free);
        let fade = 1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel));
        rel.y += aether_rise(rel.xz + g.water.yz) * wavy * fade;
    }

    var calm = SMALL_WATER;
    if water && face == 2u && abs(rel.y - swell_rise - g.shore.x) < max(d.origin.w, 0.5) {
        calm = mix(SMALL_WATER, 1.0, select(1.0, share, d.origin.w == 1.0 || far_sea));
    }

    if kind == AETHER_COLOUR {
        calm = wavy;
    }

    var out: Sent;
    out.clip = lod_depth(g.view_proj * vec4(rel, 1.0), blend_side(d));
    out.rel = rel;
    out.local = local;
    out.size = size;
    out.face_edges_colour = face | (select((q.size >> 23u) & 15u, 0u, slants) << 3u) | (q.colour << 16u);
    out.under = (q.colour >> 16u) | (flows << 16u);
    out.draw = section;
    out.at = p + u * local.x + v * local.y;
    if runs {
        // (Water has no finish; this is whether it falls here, or lava has its
        // edge.)
        let k = u32(c.x + 2.0 * c.y);
        out.at = vec3(f32((q.size >> (28u + select(k, 5u - k, k >= 2u))) & 1u), 0.0, foam);
    } else if water {
        // (How far the sea's waves raise it.)
        out.at = vec3(0.0, swell_rise, 0.0);
    }
    out.waters = vec4(swell, calm, slope);
    if d.origin.w > 1.0 && !fluid && kind != ICE_COLOUR {
        // (`Glow::shine` in lod/glow.rs.)
        let k = u32(c.x + 2.0 * c.y);
        let corner = select(k, 5u - k, k >= 2u);
        out.waters.x = f32((top >> (4u * corner)) & 15u) / 15.0;
        out.under = 0u;
    }
    return out;
}

// The sun's shadow map: just the depth of each quad, seen from the sun.
@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    return g.shadow_proj * vec4(corner_of(vi, section), 1.0);
}

@vertex
fn vs_far_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) section: u32) -> @builtin(position) vec4<f32> {
    return g.far_shadow_proj * vec4(corner_of(vi, section), 1.0);
}

// Where a corner of a quad is, camera-relative.
fn corner_of(vi: u32, section: u32) -> vec3<f32> {
    let q = quads[vi / 4u];
    let face = (q.size >> 20u) & 7u;
    let axis = face / 2u;
    // Winding doesn't matter here: the shadow pass culls nothing.
    let c = CORNERS[vi % 4u];
    let p = unpack_pos(q.pos);
    let size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    let u = AXES[(axis + 1u) % 3u];
    let v = AXES[(axis + 2u) % 3u];
    let d = offsets[section];
    return d.origin.xyz + rotate(d.rot, (p + u * c.x * size.x + v * c.y * size.y) * d.origin.w);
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
// where the stud grid starts in the quad. It has to say how far the nearest
// tube or pin is from anywhere, also from by a wall, where the nearest
// corner of the studs has none: told of more room than there is, a ray goes
// right through a tube's side.
fn hollow_sdf(local: vec2<f32>, start: vec2<f32>, size: vec2<f32>, edges: u32) -> f32 {
    var f = edge_distance(local, size, edges) - WALL;
    let uv = start + local;
    let narrow_v = size.y <= 10.5 && (edges & 12u) == 12u;
    let narrow_u = size.x <= 10.5 && (edges & 3u) == 3u;
    // The corners there are tubes or pins at: so far from a real edge.
    let far = select(TUBE_OUT + 0.5, 3.0, narrow_u || narrow_v);
    let real = (vec4(edges) & vec4(1u, 4u, 2u, 8u)) != vec4(0u);
    let first = select(vec2(-1e6), ceil((start + far) / 10.0) * 10.0, real.xy);
    let last = select(vec2(1e6), floor((start + size - far) / 10.0) * 10.0, real.zw);
    let corner = clamp(round(uv / 10.0) * 10.0, first, max(first, last));
    if narrow_u || narrow_v {
        var pin = corner;
        if narrow_u { pin.x = floor(uv.x / 10.0) * 10.0 + 5.0; }
        if narrow_v { pin.y = floor(uv.y / 10.0) * 10.0 + 5.0; }
        if (narrow_u || first.x <= last.x) && (narrow_v || first.y <= last.y) {
            f = min(f, length(uv - pin) - PIN);
        }
    } else if all(first <= last) {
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
    // (One that's still on its way after so many steps goes along a side.)
    if !side && z >= depth {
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

// Whether there turned out to be nothing here (far aether has gaps).
var<private> nothing: bool = false;

// How big a pixel is there, on the face and over the ground (units).
// Derivatives: they need uniform control flow, so this goes before any branch.
fn pixel_size(in: VsOut) -> vec2<f32> {
    return vec2(
        max(fwidth(in.local.x), fwidth(in.local.y)),
        max(length(fwidth(in.rel.xz)), 1e-3),
    );
}

fn colour(in: VsOut) -> vec3<f32> {
    return colour_by(in, pixel_size(in));
}

// The same where there may have been a branch already: `pixel` is its size.
fn colour_by(in: VsOut, pixel: vec2<f32>) -> vec3<f32> {
    let aa = pixel.x;
    let footprint = pixel.y;
    let px = max(aa, 1e-3);
    let face = in.face_edges_colour.x;
    let edges = in.face_edges_colour.y;
    let base_a = colours[in.face_edges_colour.z];
    let base = grown(base_a.rgb, finish_of(base_a.a), in.rel);
    if in.face_edges_colour.z == LAVA_COLOUR {
        // Far terrain's: seas of it (up close it's drawn by `fs_water`).
        shaded = 0.0;
        return lava(in, 0.0, footprint).rgb;
    }
    if in.face_edges_colour.z == AETHER_COLOUR {
        // Far off, over what's likely behind it: rock, or the sky.
        shaded = 0.0;
        let f = aether(in, footprint);
        let free = (in.under & 0x8000u) != 0u;
        nothing = free && f.a < 0.04;
        return f.rgb + (1.0 - f.a) * select(vec3(0.05, 0.05, 0.12), g.sky.rgb, free);
    }
    if in.face_edges_colour.z == WATER_COLOUR && face == 2u && in.scale != 1.0 {
        let w = far_water(in, footprint);
        return far_water_colour(w, sky_along(w.refl), in.rel);
    }

    let n = in.normal;
    if in.face_edges_colour.z == ICE_COLOUR && face == 2u && in.scale > 1.0 {
        // (Out in the open: it has no light of its own.)
        return fogged(ice(in.rel, vec4(1.0, 0.0, 0.0, 0.0), footprint).rgb, in.rel);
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

    let seam = seams(finish_of(base_a.a));
    var col = base * (1.0 - 0.25 * bevel * seam) * (1.0 - 0.6 * gap * seam);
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
    // Lamps (alpha 2) glow: unlit, through all but the thickest fog, with
    // their edges.
    if base_a.a > 1.5 {
        shaded = GLOW_SHADED;
        // (For the air before it, and what sky a crystal mirrors.)
        _ = light_at(in.rel, n, in.origin, in.part);
        if in.face_edges_colour.z == MAGMA_COLOUR && in.side != 0.0 {
            col *= smoulder(base, in.rel) / max(base, vec3(1e-3));
        } else if is_crystal(base_a) {
            var glow = gem(base, in.rel, n, footprint);
            if in.scale > 1.0 {
                // Far off it stands in for crystal one sees through, much of
                // it dark: duller than it would be solid.
                glow = 0.62 * mix(vec3(dot(glow, vec3(0.3, 0.5, 0.2))), glow, 0.72);
            }
            col *= glow / max(base, vec3(1e-3));
        } else {
            col *= g.refract.z;
        }
        return fogged_glow(lapped(col * (1.05 + 0.15 * n.y), in.rel, in.side, footprint), in.rel);
    }
    // Its finish (far terrain's too coarse for any).
    var skin = Skin(vec3(0.0), 1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0);
    var tip = n;
    if in.scale <= 1.0 {
        let own = face_normal(face);
        let grain = select((in.under >> 1u) & 3u, 0u, (in.under & 1u) != 0u);
        skin = skin_at(finish_of(base_a.a), in.at, own, grain, px);
        let axis = face / 2u;
        tip = tipped(n, in.tu * skin.slope[(axis + 1u) % 3u] + in.tv * skin.slope[(axis + 2u) % 3u]);
        if (in.under & 1u) == 0u {
            let over = in.tu * (rounded(du1) - rounded(du0)) + in.tv * (rounded(dv1) - rounded(dv0));
            tip = normalize(tip + over * (seam * edges_show(px)));
        }
    }
    // A bevelled edge catches the light; a hollow underside doesn't.
    if (in.under & 1u) != 0u {
        skin.gloss = 0.0;
    }
    var light = light_at(in.rel, n, in.origin, in.part);
    if in.scale > 1.0 {
        light.y = max(light.y, in.waters.x);
    }
    let lies = snow_lying(in.rel, n, light.x, in.side);
    if lies > 0.0 {
        // (Seams show through it a little.)
        col = mix(col, colours[SNOW_COLOUR].rgb * mix(1.0, 1.0 - 0.3 * bevel * seam, 0.5), lies);
        tip = normalize(mix(tip, n, 0.8 * lies));
        skin = snowed_skin(skin, lies);
    }
    var lit = lapped(lit_surface(col, tip, n, in.rel, light, skin), in.rel, in.side, footprint);
    if in.scale == 1.0 && (in.under & 1u) == 0u && (in.under >> 3u) != 0u {
        lit += still_hot((in.under >> 3u) & 0x1fffu, in.rel);
    }
    return fogged(swash(lit, in.rel, n, in.side, footprint), in.rel);
}

@fragment
fn fs_main(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    let c = colour(in);
    if nothing || blended_out(in.side, in.rel, in.clip.xy) {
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

// Placement preview: brightened and translucent.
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

// Glass: lit and faintly tinted, mostly see-through. Ice less so.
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
    let footprint = pixel.y;
    let kind = in.face_edges_colour.z;
    if is_crystal(colours[kind]) || blended_out(in.side, in.rel, in.clip.xy) || nearest_glass(in.clip) != nearest {
        discard;
        return vec4(0.0);
    }
    let c = colour_by(in, pixel);
    let through = through_water(in.rel, in.clip.xy);
    if kind == ICE_COLOUR {
        var aside = vec3(0.0);
        if nearest {
            aside = through_ice(in.rel, in.normal, footprint, in.clip.xy) * (1.0 - haze(in.rel));
        }
        if in.face_edges_colour.x == 2u && in.scale == 1.0 {
            let i = ice(in.rel, light_at(in.rel, in.normal, in.origin, in.part), footprint);
            return vec4(fogged(i.rgb, in.rel) * i.a + aside * (1.0 - i.a), i.a) * through;
        }
        return vec4(c * 0.5 + aside * 0.5, 0.5) * through;
    }
    let size = in.size;
    let edges = in.face_edges_colour.y;
    let d = edge_distance(in.local, size, edges);
    let light = light_at(in.rel, in.normal, in.origin, in.part);
    // Towards the edge it's nearest.
    let e = vec4(
        select(1e6, in.local.x, (edges & 1u) != 0u),
        select(1e6, size.x - in.local.x, (edges & 2u) != 0u),
        select(1e6, in.local.y, (edges & 4u) != 0u),
        select(1e6, size.y - in.local.y, (edges & 8u) != 0u),
    );
    var out = in.tv * select(1.0, -1.0, e.z < e.w);
    if min(e.x, e.y) < min(e.z, e.w) {
        out = in.tu * select(1.0, -1.0, e.x < e.y);
    }
    return glass(c, in.rel, in.normal, d, out, light, in.clip.xy, nearest);
}

// One more layer, to be counted.
@fragment
fn fs_layers(sent: Sent) -> Counted {
    return counted(sent.clip);
}

// Crystal, drawn by itself: over the scene, which it shows bent.
@fragment
fn fs_crystal(sent: Sent) -> @location(0) vec4<f32> {
    let in = whole(sent);
    let aa = max(fwidth(in.local.x), fwidth(in.local.y));
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let base = colours[in.face_edges_colour.z];
    if !is_crystal(base) || blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    _ = light_at(in.rel, in.normal, in.origin, in.part);
    // (No lines where one brick ends and the next begins: it's one crystal.)
    return vec4(fogged_glow(crystal(base.rgb, in.rel, in.normal, 0.0, max(footprint, aa), in.clip.xy), in.rel), 1.0);
}
