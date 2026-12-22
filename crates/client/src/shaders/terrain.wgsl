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
    // Water's top: x: how much of the swell it has here (0 to 1). y: how
    // big the wind's waves are on it: all of them on the open sea, little
    // on ponds, lakes and rivers and by the shore. zw: how it slopes where
    // it's running down (d height / dx and dz).
    @location(11) waters: vec4<f32>,
    // A river's top: its current (units a second, world x and z).
    @location(12) @interpolate(flat) flow: vec2<f32>,
    // Where in the section, for its finish.
    @location(13) at: vec3<f32>,
};

// How big the wind's waves are on small waters, of the open sea's.
const SMALL_WATER = 0.3;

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
    var size = vec2(f32(q.size & 1023u), f32((q.size >> 10u) & 1023u));
    // A stud of water running down (`Quad::slope` in mesh.rs).
    let runs = (q.size & 0x8000000u) != 0u;
    if runs {
        size = vec2(10.0);
    }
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
    let kind = q.colour & 0xffffu;
    let water = kind == WATER_COLOUR;
    let fluid = water || kind == LAVA_COLOUR || kind == AETHER_COLOUR;
    let grow = select(length(rel) * 0.0006, 0.0, fluid && kind != LAVA_COLOUR);
    rel += rotate(d.rot, u * (c.x * 2.0 - 1.0) + v * (c.y * 2.0 - 1.0)) * grow;
    // Water's top rides the swell, by as much of it as the mesher found
    // the water here has (its corners' shares, three bits each); or on a
    // river (bit 31), runs with its current (`top_bits` in mesh.rs).
    var swell = 0.0;
    var share = 0.0;
    var swell_rise = 0.0;
    var flow = vec2(0.0);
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
        slope = vec2(mix(r.w - r.x, r.z - r.y, c.x), mix(r.y - r.x, r.z - r.w, c.y)) / 10.0;
        // Where it comes down to the sea it moves with it.
        if abs(rel.y - g.shore.x) < 0.5 {
            rel.y += surge(rel.xz, 0.0);
        }
        flow = vec2(f32(top >> 15u), 0.0);
    } else if water && face == 2u && d.origin.w == 1.0 && (top & 0x8000u) != 0u {
        // The current itself is read per pixel (`current_at`).
        flow = vec2(1.0, 0.0);
    } else if water && face == 2u && d.origin.w == 1.0 {
        // Corners in CORNERS' order: (0, 0), (1, 0), (1, 1), (0, 1).
        let k = u32(c.x + 2.0 * c.y);
        let corner = select(k, 5u - k, k >= 2u);
        share = f32((top >> (3u * corner)) & 7u) / 7.0;
        // Flat again before far terrain (flat) takes over.
        let fade = 1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel));
        swell = surge_part(share);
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
    }
    // The sea far off (`SEA_TOP` in lod.rs), on the same waves. (Its level,
    // to the nearest cell in the mesh, set right.)
    let far_sea = !runs && water && face == 2u && d.origin.w != 1.0 && (top & 0x1000u) != 0u;
    if far_sea {
        let k = u32(c.x + 2.0 * c.y);
        share = f32((top >> (3u * select(k, 5u - k, k >= 2u))) & 7u) / 7.0;
        swell = surge_part(share);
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
    out.at = p + u * local.x + v * local.y;
    if runs {
        // (Water has no finish; this is whether it falls here.)
        let k = u32(c.x + 2.0 * c.y);
        out.at.x = f32((q.size >> (28u + select(k, 5u - k, k >= 2u))) & 1u);
    } else if water {
        out.at.x = 0.0;
    }
    out.side = blend_side(d);
    out.origin = d.origin.xyz;
    out.waters = vec4(swell, calm, slope);
    out.flow = flow;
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
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let px = max(aa, 1e-3);
    let face = in.face_edges_colour.x;
    let edges = in.face_edges_colour.y;
    let base_a = colours[in.face_edges_colour.z];
    let base = base_a.rgb;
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
        if free && f.a < 0.04 {
            discard;
        }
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
    }
    // A bevelled edge catches the light; a hollow underside doesn't.
    if (in.under & 1u) != 0u {
        skin.gloss = 0.0;
    }
    let lit = lapped(lit_surface(col, tip, n, in.rel, light_at(in.rel, n, in.origin), skin), in.rel, in.side, footprint);
    return fogged(swash(lit, in.rel, n, in.side, footprint), in.rel);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = colour(in);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    return vec4(c, shaded);
}

// Placement preview: brightened and translucent.
@fragment
fn fs_ghost(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(mix(colour(in), vec3(1.0), 0.25), 0.55);
}

// Glass: lit and faintly tinted, mostly see-through. Ice less so.
@fragment
fn fs_glass(in: VsOut) -> @location(0) vec4<f32> {
    return glass_face(in, true);
}

// That behind other glass.
@fragment
fn fs_glass_behind(in: VsOut) -> @location(0) vec4<f32> {
    return glass_face(in, false);
}

fn glass_face(in: VsOut, nearest: bool) -> vec4<f32> {
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let c = colour(in);
    let kind = in.face_edges_colour.z;
    if is_crystal(colours[kind]) || blended_out(in.side, in.rel, in.clip.xy) || nearest_glass(in.clip) != nearest {
        discard;
    }
    let through = through_water(in.rel, in.clip.xy);
    if kind == ICE_COLOUR {
        var aside = vec3(0.0);
        if nearest {
            aside = through_ice(in.rel, in.normal, footprint, in.clip.xy) * (1.0 - haze(in.rel));
        }
        if in.face_edges_colour.x == 2u && in.scale == 1.0 {
            let i = ice(in.rel, light_at(in.rel, in.normal, in.origin), footprint);
            return vec4(fogged(i.rgb, in.rel) * i.a + aside * (1.0 - i.a), i.a) * through;
        }
        return vec4(c * 0.5 + aside * 0.5, 0.5) * through;
    }
    let size = in.size;
    let edges = in.face_edges_colour.y;
    let d = edge_distance(in.local, size, edges);
    let light = light_at(in.rel, in.normal, in.origin);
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

// Crystal, drawn by itself: over the scene, which it shows bent.
@fragment
fn fs_crystal(in: VsOut) -> @location(0) vec4<f32> {
    let aa = max(fwidth(in.local.x), fwidth(in.local.y));
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let base = colours[in.face_edges_colour.z];
    if !is_crystal(base) || blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    // (No lines where one brick ends and the next begins: it's one crystal.)
    return vec4(fogged_glow(crystal(base.rgb, in.rel, in.normal, 0.0, max(footprint, aa), in.clip.xy), in.rel), 1.0);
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


// How much of what's behind it the water last shaded lets show (besides
// what the water itself takes out): less where it reflects the sky, is
// foamy or fogged. Glass behind it is drawn by that (`water_near`).
var<private> water_keep: f32 = 1.0;

// How far (pixels at a thick enough layer) the waves bend what's behind.
const REFRACT_PIXELS = 28.0;

// How far (units) water face `in` is from its nearest open edge (the
// mesher's edge bits) among those in `which`; far if none.
fn open_edge_distance(in: VsOut, which: u32) -> f32 {
    let edges = in.face_edges_colour.y & which;
    let big = 1e6;
    let d = vec4(
        select(big, in.local.x, (edges & 1u) != 0u),
        select(big, in.size.x - in.local.x, (edges & 2u) != 0u),
        select(big, in.local.y, (edges & 4u) != 0u),
        select(big, in.size.y - in.local.y, (edges & 8u) != 0u),
    );
    return min(min(d.x, d.y), min(d.z, d.w));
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


struct WaterOut {
    @location(0) colour: vec4<f32>,
    // How far the surface is along the view ray (`water_near`).
    @location(1) near: vec4<f32>,
}

@fragment
fn fs_water(in: VsOut, @builtin(front_facing) front: bool) -> WaterOut {
    // (Derivatives need uniform control flow: before any branch.)
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    let kind = in.face_edges_colour.z;
    if kind == LAVA_COLOUR || kind == AETHER_COLOUR {
        if blended_out(in.side, in.rel, in.clip.xy) {
            discard;
        }
        // The far side of aether never shows from outside: it would only
        // where it's drawn before the near one, which changes from section
        // to section.
        if kind == AETHER_COLOUR && !front && g.water.w == 0.0 {
            discard;
        }
        var f: vec4<f32>;
        if kind == LAVA_COLOUR {
            // How deep it is here along the view: thin against rock.
            var contact = 0.0;
            // Gone where far terrain begins to show through the blend: its
            // lava is right behind this, but isn't rock.
            let near = 1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(in.rel.xz));
            if g.refract.x > 0.5 && near > 0.0 {
                let z = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
                // Straight down, so only where rock comes up through it: not
                // all of a shallow pool's bed, as if it were seen through.
                let ray = length(in.rel) / view_depth(in.clip.z);
                let down = (view_depth(z) - view_depth(in.clip.z)) * ray * abs(normalize(in.rel).y);
                contact = near * exp(-max(down, 0.0) / 0.7);
            }
            f = lava(in, contact, footprint);
        } else {
            f = aether(in, footprint);
            let steep = smoothstep(0.25, 0.75, -normalize(in.rel).y);
            if front && in.face_edges_colour.x != 3u && (in.under & 0x8000u) != 0u && steep > 0.0 {
                // Down into where it rises free: as far as there's some.
                // (By its walls too: its top is uneven, and the steps in it
                // would show.)
                let z = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
                let ray = length(in.rel) / view_depth(in.clip.z);
                f += aether_down(in, max(view_depth(z) - view_depth(in.clip.z), 0.0) * ray) * steep * (1.0 - f.a);
            }
            // Hanging overhead, what it hangs from shows bent through it.
            if in.face_edges_colour.x == 3u && g.refract.x > 0.5 {
                let xz = in.rel.xz + g.water.yz;
                let e = 4.0;
                let w = aether_swell(xz).xy * 1.6 * in.waters.y + vec2(
                    tiled_noise(xz + vec2(e, 0.0), 260.0) - tiled_noise(xz - vec2(e, 0.0), 260.0),
                    tiled_noise(xz + vec2(0.0, e), 260.0) - tiled_noise(xz - vec2(0.0, e), 260.0),
                ) * 0.5 * (1.0 - smoothstep(4.0, 25.0, footprint));
                let n = normalize(vec3(w.x, -1.0, w.y));
                let z = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0);
                let ray = length(in.rel) / view_depth(in.clip.z);
                let deep = clamp((view_depth(z) - view_depth(in.clip.z)) * ray, 0.0, 160.0);
                f = vec4(f.rgb + bent_scene(in.rel, n, deep, in.clip.xy) * (1.0 - f.a) * (1.0 - haze(in.rel)), f.a);
            }
        }
        // (Under 0: it's lava, and the air over it hot. `heat.wgsl`)
        return WaterOut(f, vec4(length(in.rel), select(1.0 - f.a, -1.0, kind == LAVA_COLOUR), 0.0, 0.0));
    }
    let c = water(in, front, footprint);
    // Water's bottom seen from above (under water held up in the air, a
    // stream pouring off a ledge) is behind its own top: drawn again it
    // only shows as a dark box.
    // So is a wall of it seen from behind by an eye over its top (looking
    // down a river, the drop of each step); from lower down, as from the
    // cave behind a fall, it's seen on its own.
    let up_u = abs(in.tu.y) > 0.5;
    let to_top = select(in.size.y - in.local.y, in.size.x - in.local.x, up_u) * in.scale;
    let past = in.face_edges_colour.x == 3u
        || (in.face_edges_colour.x != 2u && in.rel.y + to_top < 0.0);
    if blended_out(in.side, in.rel, in.clip.xy) || (past && !front) {
        discard;
    }
    return WaterOut(c, vec4(length(in.rel), water_keep, 0.0, 0.0));
}

// The waves' slope (xy) and froth (z) on water carried along at `v` units a
// second: faded between two copies half a cycle of `cycle` seconds apart,
// so neither is ever carried so far that it's twisted by a bend.
fn carried(xz: vec2<f32>, v: vec2<f32>, cycle: f32, footprint: f32) -> vec3<f32> {
    let a = fract(g.water.x / cycle);
    let b = fract(g.water.x / cycle + 0.5);
    let wa = 1.0 - abs(2.0 * a - 1.0);
    // About where it is, so a bend twists it as much either way.
    let pa = xz - v * (a - 0.5) * cycle;
    let pb = xz - v * (b - 0.5) * cycle + vec2(1731.0, 977.0);
    let t = 0.12 * g.water.x;
    let slope = mix(wave_slope(pb, t, footprint), wave_slope(pa, t, footprint), wa);
    let blobs = mix(foam_noise(pb * 0.06), foam_noise(pa * 0.06), wa);
    let fine = mix(foam_noise(pb * 0.2), foam_noise(pa * 0.2), wa);
    return vec3(slope, blobs * 0.7 + fine * 0.3);
}

// Lava: a sea or pool of it (`lava_surface`), or a fall, drawn out and
// hotter as it runs down. `contact`: 1 right against rock, to 0.
fn lava(in: VsOut, contact: f32, footprint: f32) -> vec4<f32> {
    if in.face_edges_colour.x == 2u {
        return vec4(fogged_glow(lava_surface(in.rel, contact, footprint), in.rel), 1.0);
    }
    let t = 6.4 * g.water.x;
    let xz = in.rel.xz + g.water.yz;
    let y = in.rel.y + g.refract.y;
    // Ropes of it, sliding past each other: only a little longer than
    // they're wide, however far it falls.
    let across = xz.x + xz.y;
    let sway = 60.0 * (tiled_noise(vec2(across, y + 3.0 * t), 90.0) - 0.5);
    let bob = 50.0 * (tiled_noise(vec2(across + 700.0, y + 4.0 * t), 110.0) - 0.5);
    let slow = tiled_noise(vec2((across + sway) * 2.0, y + bob + 4.0 * t), 120.0);
    let fast = tiled_noise(vec2((across - sway) * 2.0, y - bob + 6.0 * t), 260.0);
    let rope = slow * 0.6 + fast * 0.4;
    // Flakes of crust carried down on it, torn apart as they go.
    let fine = 1.0 - smoothstep(6.0, 30.0, footprint);
    let flake = plates(vec2(across + 0.6 * sway, y + 0.4 * bob + 5.0 * t), 150.0);
    let skin = smoothstep(0.10, 0.26, flake.x) * smoothstep(0.45, 0.7, flake.y + 0.5 * (slow - 0.5));
    let edge = 1.0 - smoothstep(0.0, 6.0, open_edge_distance(in, 15u));
    let heat = 0.5 + 0.55 * rope + 0.1 * edge - 0.5 * mix(0.22, skin, fine);
    return vec4(fogged_glow(lava_glow(heat), in.rel), 1.0);
}

// How far (units) aether that rises free takes to fade out at its top.
const AETHER_FADE = 190.0;

// Aether: light more than liquid, veils of it drifting upwards, see-
// through; pooled under a ceiling its surface shimmers.
fn aether(in: VsOut, footprint: f32) -> vec4<f32> {
    let t = g.water.x;
    let xz = in.rel.xz + g.water.yz;
    let y = in.rel.y + g.refract.y;
    let wall = in.face_edges_colour.x != 2u && in.face_edges_colour.x != 3u;
    // Free, it thins out towards its top (`water_faces` in mesh.rs).
    var left = 1.0;
    if (in.under & 0x8000u) != 0u && in.face_edges_colour.x != 3u {
        let top = f32(in.under & 2047u) * in.scale;
        left = clamp((top - (in.rel.y - in.origin.y)) / AETHER_FADE, 0.0, 1.0);
    }
    let across = xz.x + xz.y;
    // Its surface, in waves: how they lean, and hang.
    var n = in.normal;
    var hang = 0.0;
    var lean = 0.0;
    if in.face_edges_colour.x == 3u {
        let w = aether_swell(xz) * in.waters.y;
        // (Steeper than they are, to be seen.)
        n = normalize(vec3(w.x, -0.32, w.y));
        hang = -w.z / 20.0;
        // Lit from low on one side, so each wave has a bright flank.
        lean = dot(n, normalize(vec3(0.75, -0.45, 0.5)));
    }
    var veil = 0.0;
    if wall {
        let up = y - 70.0 * t;
        let sway = foam_noise(vec2(across * 0.05, up * 0.012)) * 2.0;
        veil = foam_noise(vec2(across * 0.22 + sway, up * 0.02)) * 0.65
            + foam_noise(vec2(across * 0.6 - sway, up * 0.05)) * 0.35;
        // Coming apart into wisps as it goes.
        veil = mix(smoothstep(0.35, 0.75, veil), veil, left);
    } else {
        let q = (xz + n.xz * 45.0) * 0.03 + vec2(foam_noise(xz * 0.03 + 0.2 * t), foam_noise(xz * 0.03 - 0.17 * t)) * 2.0;
        veil = foam_noise(q) * 0.6 + foam_noise(q * 2.7) * 0.4;
    }
    var hue = select(
        foam_noise(xz * 0.012 + vec2(0.06 * t, -0.04 * t)),
        foam_noise(vec2(across * 0.02, y * 0.01 - 0.25 * t)),
        wall,
    );
    // Bluer where it's thin, over to violet in the crests.
    hue = clamp(hue + 0.35 * hang, 0.0, 1.0);
    let tone = mix(vec3(0.10, 0.60, 1.0), vec3(0.62, 0.20, 1.0), hue);
    let to_eye = normalize(-in.rel);
    let rim = pow(1.0 - abs(dot(to_eye, n)), 2.0);
    let edge = 1.0 - smoothstep(0.0, 4.0, open_edge_distance(in, 15u));
    var bright = (select(0.2, 0.45, wall) + select(0.42, 1.5, wall) * veil * veil + 0.4 * rim + 0.25 * edge) * left
        // Light gathers in the crests, and runs along their flanks.
        + 1.3 * pow(clamp(hang, 0.0, 1.2), 2.0) + 1.5 * pow(clamp(lean, 0.0, 1.0), 4.0);
    // Looked down on, a lake of it is as deep as what it hangs from is high:
    // a surface of light, not a window to the sky under it.
    let over = select(0.0, 1.0, in.face_edges_colour.x == 3u && in.rel.y < 0.0);
    bright += over * (0.55 + 0.9 * veil);
    // Bright grains carried up in it.
    let cell = vec2(across * 0.25, (y - 95.0 * t) * 0.09);
    let grain = step(0.965, cell_hash(floor(cell))) * (1.0 - smoothstep(0.1, 0.45, length(fract(cell) - 0.5)));
    let sparkle = grain * left * (1.0 - smoothstep(0.5, 3.0, footprint)) * select(0.0, 1.0, wall);
    let alpha = clamp(bright * 0.42 + 0.45 * over, 0.0, mix(0.8, 0.94, over));
    let rgb = tone * bright * 0.62 + vec3(1.0, 0.95, 1.0) * sparkle;
    let fog = haze(in.rel);
    return vec4(mix(rgb, g.sky.rgb * alpha, fog * fog), alpha);
}




// Aether rising free, looked down into from over its top, `far` units of
// view from what's behind it: thin at first, brighter the deeper the view
// goes before it's out at a side.
fn aether_down(in: VsOut, far: f32) -> vec4<f32> {
    // How far across it goes on, about: no telling here where it ends.
    const ACROSS = 60.0;
    const STEPS = 8;
    let t = g.water.x;
    let dir = normalize(in.rel);
    let long = min(min(far, ACROSS / max(length(dir.xz), 1e-3)), 1600.0);
    let start = in.rel + vec3(g.water.y, g.refract.y, g.water.z);
    // How far under its top the view comes in.
    let sunk = max(f32(in.under & 2047u) * in.scale - (in.rel.y - in.origin.y), 0.0);
    var through = 1.0;
    var rgb = vec3(0.0);
    var from_ = 0.0;
    for (var i = 1; i <= STEPS; i++) {
        // (Finer near the top, where it's nearest.)
        let to = long * pow(f32(i) / f32(STEPS), 2.0);
        let mid = 0.5 * (from_ + to);
        let p = start + dir * mid;
        let up = (p.y - 70.0 * t) * 0.012;
        let veil = foam_noise(p.xz * 0.06 + vec2(up, -0.7 * up)) * 0.65
            + foam_noise(p.xz * 0.17 + vec2(-up, 1.3 * up)) * 0.35;
        let thick = clamp((sunk - dir.y * mid) / AETHER_FADE, 0.0, 1.0) * (0.35 + 1.3 * veil * veil);
        let lost = exp(-thick * (to - from_) / 260.0);
        let hue = foam_noise(p.xz * 0.02 + vec2(0.5 * up, 0.06 * t));
        let tone = mix(vec3(0.10, 0.60, 1.0), vec3(0.62, 0.20, 1.0), hue);
        rgb += through * (1.0 - lost) * tone * (0.7 + 0.9 * veil);
        through *= lost;
        from_ = to;
    }
    let alpha = min(1.0 - through, 0.9);
    let fog = haze(in.rel);
    return vec4(mix(rgb, g.sky.rgb * alpha, fog * fog), alpha);
}

// Gusts: broad patches where the wind roughens the water, -1 to 1,
// drifting. Far off, where single waves are too small to see, they're what
// keeps it from looking flat. (Whole periods of WAVE_PERIOD, as waves.)
fn gusts(xz: vec2<f32>) -> f32 {
    let p = xz * (TAU / WAVE_PERIOD);
    let t = g.water.x;
    let bend = 1.2 * sin(dot(p, vec2(2.0, -3.0)) + 0.05 * t);
    return 0.5 * sin(dot(p, vec2(5.0, 2.0)) + bend - 0.11 * t)
        + 0.3 * sin(dot(p, vec2(-4.0, 9.0)) - bend - 0.16 * t)
        + 0.2 * sin(dot(p, vec2(13.0, 11.0)) + 2.0 * bend - 0.23 * t);
}

// How rough the water looks as a whole where its waves are too fine to
// draw (`footprint`): what it reflects comes from higher up, and less.
fn unseen_waves(xz: vec2<f32>, footprint: f32, calm: f32) -> f32 {
    return smoothstep(3.0, 40.0, footprint) * calm * (0.09 + 0.07 * gusts(xz));
}

// Far terrain's water: as `water` has it far off, deep and with its small
// waves, so there's no ring where the one takes over from the other.
struct FarWater {
    // Its own light, what share of the light it reflects, and which way.
    deep: vec3<f32>,
    fresnel: f32,
    refl: vec3<f32>,
    glint: vec3<f32>,
    normal: vec3<f32>,
    // How foamy it is, 0 to 1.
    foam: f32,
}

fn far_water(in: VsOut, footprint: f32) -> FarWater {
    let to_eye = normalize(-in.rel);
    let xz = in.rel.xz + g.water.yz;
    let s = wave_slope(xz, g.water.x, footprint) * in.waters.y + in.waters.x * swell_slope(in.rel.xz);
    let n = normalize(vec3(-s.x, 1.0, -s.y));
    let rough = unseen_waves(xz, footprint, in.waters.y);
    let fresnel = 0.02 + 0.98 * pow(1.0 - clamp(dot(n, to_eye) + rough, 0.0, 1.0), 5.0);
    let refl = reflect(-to_eye, n);
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let sun_strength = length(g.sun.xyz);
    let glint = sun_on_water(refl, xz, footprint);
    let deep = water_deep() * (g.sun.w * 1.5 + max(sun_dir.y, 0.0) * sun_strength + DARK);
    var white = whitecaps(in.rel.xz) * min(in.waters.x, 1.0);
    if in.waters.x > 0.0 {
        white = max(white, surf(in.rel.xz, in.waters.x));
    }
    let foam = 0.9 * lace(xz, white, footprint);
    return FarWater(deep, fresnel, normalize(refl + vec3(0.0, rough, 0.0)), glint, n, foam);
}

fn far_water_colour(w: FarWater, reflected: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let sea = w.deep * (1.0 - w.fresnel) + reflected * w.fresnel + w.glint;
    return fogged(mix(sea, vec3(0.9) * (g.sun.w + 0.3), w.foam), rel);
}

// Far terrain's water again, over itself, with what it reflects of the
// scene (which is only there to read once the rest is drawn).
@fragment
fn fs_far_water(in: VsOut) -> WaterOut {
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    if blended_out(in.side, in.rel, in.clip.xy) {
        discard;
    }
    let w = far_water(in, footprint);
    // (Not where fog, or so little being reflected, would hide it.)
    var seen = vec4(0.0);
    if w.fresnel * (1.0 - haze(in.rel)) > 0.02 {
        seen = reflected_scene(in.rel, mirrored(normalize(-in.rel), w.normal));
    }
    let c = far_water_colour(w, mix(sky_along(w.refl), seen.rgb, seen.a), in.rel);
    return WaterOut(vec4(c, 1.0), vec4(length(in.rel), 0.0, 0.0, 0.0));
}

// White water falling: streaks of it, `across` it and `down` (moving).
fn falling(across: f32, down: f32) -> f32 {
    let streak = foam_noise(vec2(across * 0.35, down * 0.025)) * 0.6
        + foam_noise(vec2(across * 0.9, down * 0.06)) * 0.4;
    return 0.5 + 0.5 * smoothstep(0.25, 0.75, streak);
}

// `footprint`: units a pixel covers here (`fwidth`, taken before any
// branch).
// The surface seen from under water, its waves' normal `n` (up): the sky
// and what stands by the shore squeezed into a bright round window
// overhead, and round that the depths mirrored.
fn from_under(in: VsOut, n: vec3<f32>, to_eye: vec3<f32>) -> vec3<f32> {
    // (There's nothing to be seen of the waves far off but their mean.)
    let dist = length(in.rel);
    let down = -normalize(mix(n, vec3(0.0, 1.0, 0.0), smoothstep(600.0, 3000.0, dist)));
    let view = -to_eye;
    let cos_v = clamp(dot(to_eye, down), 0.0, 1.0);
    // Water's own colour lies that way, darker the steeper it's mirrored.
    let mirror = reflect(view, down);
    var under = g.sky.rgb * mix(1.0, 0.45, clamp(-mirror.y, 0.0, 1.0));
    if g.refract.x > 0.5 {
        let seen = reflected_scene(in.rel, mirror);
        under = mix(under, seen.rgb, 0.85 * seen.a);
    }
    // Out through it, if it isn't too slanting.
    let out = refract(view, down, 1.33);
    var share = 0.0;
    var over = vec3(0.0);
    if dot(out, out) > 0.0 {
        let c = clamp(dot(out, -down), 0.0, 1.0);
        share = 1.0 - (0.02 + 0.98 * pow(1.0 - c, 5.0));
        let up = clamp(out.y, 0.0, 1.0);
        over = dusky(g.over.rgb * mix(vec3(1.25), vec3(0.8, 0.9, 1.1), sqrt(up)), out);
        // The sun, dancing.
        let lit = max(dot(out, normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0))), 0.0);
        over += vec3(1.0, 0.95, 0.85) * length(g.sun.xyz) * (6.0 * pow(lit, 900.0) + 0.5 * pow(lit, 30.0));
        // What stands over the water there.
        if g.refract.x > 0.5 {
            let to = clamp(pixel_of(in.rel + out * 400.0), vec2(0), vec2<i32>(g.screen.xy) - 1);
            let z = textureLoad(scene_depth, to, 0);
            if z > 0.0 && view_depth(z) > view_depth(in.clip.z) {
                over = mix(over, textureLoad(scene_colour, to, 0).rgb, 0.8);
            }
        }
        over *= vec3(0.72, 0.92, 0.96);
    }
    water_keep = 0.0;
    let col = mix(under, over, share);
    return fogged(col, in.rel);
}

fn water(in: VsOut, front: bool, footprint: f32) -> vec4<f32> {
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
    // How far it's falling rather than lying there, 0 to 1.
    var fall = 0.0;
    if in.face_edges_colour.x == 2u {
        // Wakes and splashes: their slope made more of (they're long and
        // low next to the small waves), and foam on their highest crests.
        let wake = waves_at(in.rel.xz);
        var s = ripple_slope(in.rel.xz) + in.waters.x * swell_slope(in.rel.xz) + wake.zw * 4.0;
        churn = 0.9 * smoothstep(0.4, 2.0, wake.x)
            * smoothstep(0.1, 0.6, sin(0.31 * xz.x + 1.3 * sin(0.17 * xz.y)) * sin(0.23 * xz.y + 1.1 * sin(0.19 * xz.x)) * 0.5 + 0.5);
        if in.flow.x > 0.0 {
            // The waves and foam carried downstream, at two set speeds
            // blended by the current's. Not at the current's own: where
            // that changes along the river, a pattern moved by it is
            // squeezed and stretched, and seems to run back upstream.
            // Their own motion, whichever way each wave goes, is slowed
            // so it doesn't outrun the river. A stand has the still waves.
            let runs = smoothstep(0.0, 15.0, speed);
            let dir = flow / max(speed, 1e-3);
            let slow = carried(xz, dir * 35.0, 2.4, footprint);
            let fast = carried(xz, dir * 100.0, 1.2, footprint);
            let river = mix(slow, fast, smoothstep(35.0, 100.0, speed));
            s += mix(wave_slope(xz, g.water.x, footprint) * in.waters.y, river.xy * (1.0 + speed / 60.0), runs);
            let froth = river.z * runs;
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
            s += wave_slope(xz, g.water.x, footprint) * in.waters.y;
            // Out on the sea crests break in a wind, and by the shore the
            // waves rolling in do.
            if in.waters.y > SMALL_WATER + 0.01 || shore_at(in.rel.xz) > 0.5 {
                let roll = breakers(in.rel.xz);
                if roll.x > 0.0 {
                    let e = 10.0;
                    s += vec2(breakers(in.rel.xz + vec2(e, 0.0)).x - roll.x, breakers(in.rel.xz + vec2(0.0, e)).x - roll.x) / e;
                }
                let caps = max(whitecaps(in.rel.xz) * min(in.waters.x, 1.0), surf(in.rel.xz, in.waters.x));
                churn = max(churn, 0.95 * lace(xz, max(roll.y, caps), footprint));
            }
        }
        // Rain on it, if it's under the sky.
        if g.weather.y > 0.0 {
            let open = smoothstep(0.8, 0.98, light_at(in.rel, vec3(0.0, 1.0, 0.0), in.origin).x);
            s += drop_rings(xz, footprint) * g.weather.y * (1.0 - g.weather.z) * open * 0.45;
        }
        // Running down steeply it falls: white, streaked as a wall of it is.
        let steep = length(in.waters.zw);
        if steep > 0.05 || in.at.x > 0.0 {
            let down = in.rel.y + g.refract.y + 140.0 * g.water.x;
            fall = smoothstep(0.0, 0.8, in.at.x);
            churn = max(churn, fall * falling(xz.x + xz.y, down));
            // (Too broken up to shine: the studs it's made of would show.)
            s = s * (1.0 - 0.7 * fall) + in.waters.zw * min(1.0, 0.6 / max(steep, 0.1)) * (1.0 - 0.7 * fall);
        }
        n = normalize(vec3(-s.x, 1.0, -s.y));
        // Going white towards the lip of a fall (a top's open edges are
        // where it drops away), so it meets the white water below
        // without a line.
        // On a river, only as far as it really falls there: running down
        // a slope a plate at a time, every step has such an edge.
        var lip = 1.0 - smoothstep(0.0, 14.0, open_edge_distance(in, 15u));
        lip *= mix(1.0, 0.25 + 0.75 * cur.z, in.flow.x);
        if lip > 0.0 {
            var froth = 0.0;
            if speed > 1.0 {
                froth = carried(xz, flow / speed * 60.0, 1.6, footprint).z * 0.5 + 0.5;
            } else {
                froth = foam_noise(xz * 0.2 + vec2(0.0, 1.5 * g.water.x)) * 0.5 + 0.5;
            }
            churn = max(churn, lip * lip * froth);
        }
    } else if in.face_edges_colour.x != 3u {
        // A wall of water facing the open is falling: white water,
        // streaks of it running down.
        wall = true;
        let across = xz.x + xz.y;
        let down = in.rel.y + g.refract.y + 140.0 * g.water.x;
        churn = falling(across, down);
        fall = 1.0;
        // A low one is only the edge of a film or a step, not a fall.
        let tall = select(in.size.y, in.size.x, abs(in.tu.y) > 0.5);
        churn *= smoothstep(1.5, 6.0, tall);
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
        if g.water.w > 0.5 {
            return vec4(from_under(in, n, to_eye), 1.0);
        }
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
    // Where far terrain takes over, its water lies just behind this: that's
    // not a shore, but the same deep water.
    let far = nearly_far(in.rel) > 0.95;
    if far && thick < 6.0 + 0.012 * dist {
        thick = 1e5;
    }
    // And short of there it's harder and harder to see into, so there's no
    // ring where that ends.
    let through = min(exp(-thick / WATER_CLEAR), SHALLOW) * (1.0 - nearly_far(in.rel));

    // The sky reflected, more of it towards grazing angles, and the sun.
    let rough = select(0.0, unseen_waves(xz, footprint, in.waters.y), in.face_edges_colour.x == 2u);
    let cos_v = clamp(dot(n, to_eye) + rough, 0.0, 1.0);
    let fresnel = (0.02 + 0.98 * pow(1.0 - cos_v, 5.0)) * (1.0 - select(0.85 * fall, 0.0, wall));
    let refl = normalize(reflect(-to_eye, n) + vec3(0.0, rough, 0.0));
    var reflected = sky_along(refl);
    // And the land and what stands on it, where they're on screen (not
    // where so little's reflected that it wouldn't show).
    let lit = light_at(in.rel, vec3(0.0, 1.0, 0.0), in.origin);
    let fog = haze(in.rel);
    if g.refract.x > 0.5 && !wall && fresnel * lit.x * (1.0 - fog) > 0.025 {
        let seen = reflected_scene(in.rel, mirrored(to_eye, n));
        reflected = mix(reflected, seen.rgb, seen.a);
    }
    let sunlit = sunlight(in.rel, vec3(0.0, 1.0, 0.0));
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let sun_strength = length(g.sun.xyz);
    let glint = sun_on_water(refl, xz, footprint) * sunlit;

    // Light scattered back out of the water, and foam where it meets the
    // shore.
    // In a cave, only what light reaches it.
    let glow = glow_of(lit);
    let light = (g.sun.w * 1.5 + max(sun_dir.y, 0.0) * sun_strength * sunlit) * lit.x * lit.x + DARK + dot(glow, vec3(0.33));
    let deep = water_deep() * light;
    // A thin line of it where the water meets what's in it (the sea's
    // swash draws its own up the beach, `swash`).
    let foam = max((1.0 - smoothstep(0.0, 1.5, thick))
        * (0.35 + 0.25 * sin(0.4 * (in.rel.x + g.water.y) + 0.3 * (in.rel.z + g.water.z) + 2.0 * g.water.x)), churn);
    let foam_colour = vec3(0.9) * (g.sun.w + 0.3);

    if g.refract.x > 0.5 {
        // What's behind, bent, absorbed and filled in by the water's own
        // light.
        water_keep = (1.0 - fresnel) * (1.0 - foam * mix(0.6, 0.95, fall)) * (1.0 - fog);
        let scene = textureLoad(scene_colour, spx, 0).rgb;
        var body = scene * through + deep * (1.0 - through);
        body = mix(body, foam_colour, foam * mix(0.6, 0.95, fall));
        let rgb = body * (1.0 - fresnel) + (reflected * fresnel + glint) * lit.x;
        return vec4(mix(rgb, haze_colour(in.rel), fog), 1.0);
    }

    // Without the scene: blend over it, premultiplied, always a little
    // blue even where it's shallow.
    let foamy = foam * mix(0.6, 0.95, fall);
    let cover = max(max(1.0 - dot(through, vec3(1.0 / 3.0)), 0.18), foamy);
    let own = mix(mix(deep, base * 0.5 * light, 0.5), foam_colour, foamy);
    let rgb = own * cover * (1.0 - fresnel) + (reflected * fresnel + glint) * lit.x;
    let alpha = 1.0 - (1.0 - cover) * (1.0 - fresnel);
    water_keep = (1.0 - alpha) * (1.0 - fog);
    return vec4(mix(rgb, haze_colour(in.rel) * alpha, fog), alpha);
}
