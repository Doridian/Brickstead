// From a draw's own frame to the camera's, and which draws give way to
// which far off.

// Which side of the blend into far terrain a draw is on, from the mark in
// its rotation's w (`SECTION_MARK` in renderer/drawn.rs): 1 a streamed section, -1 far terrain,
// -2 far terrain standing in for sections not here yet, 0 neither (always
// drawn).
fn blend_side(d: Draw) -> f32 {
    if d.rot.w > 1.5 {
        return 1.0;
    }
    if d.rot.w < -3.0 {
        return -2.0;
    }
    if d.rot.w < -1.5 {
        return -1.0;
    }
    return 0.0;
}

// Whether a fragment of a draw on blend side `side` at camera-relative `rel`
// and pixel `pix` gives way to the other side. Each side's fragments are at
// their own distance, so with one threshold for both, a pixel could be
// given away by both (the sky showing through). Far terrain fades in a
// quarter of the band early instead, so the two overlap; there it's drawn
// a little further back (`lod_depth`), so sections win without z-fighting.
fn blended_out(side: f32, rel: vec3<f32>, pix: vec2<f32>) -> bool {
    if side == 0.0 || side < -1.5 || g.lod_fade.z == 0.0 {
        return false;
    }
    // (Under 0 before the band: far terrain, coarser than what it stands in
    // for, would show round it there.)
    let t = (length(rel.xz) - g.lod_fade.x) / (g.lod_fade.y - g.lod_fade.x);
    // Interleaved gradient noise: a fine, even dither.
    let n = fract(52.9829189 * fract(dot(pix, vec2(0.06711056, 0.00583715))));
    if side > 0.0 {
        return t > n;
    }
    return t + 0.25 <= n;
}

// A clip position pushed back half a percent of its distance if it's far
// terrain (reverse depth: smaller is further), so sections it overlaps in
// the blend win without z-fighting.
fn lod_depth(clip: vec4<f32>, side: f32) -> vec4<f32> {
    if side < 0.0 {
        return vec4(clip.x, clip.y, clip.z * 0.995, clip.w);
    }
    return clip;
}

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

const AXES = array<vec3<f32>, 3>(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));

fn unpack_pos(p: u32) -> vec3<f32> {
    return vec3(f32(p & 1023u), f32((p >> 10u) & 1023u), f32((p >> 20u) & 1023u));
}

// Unit normal of a face index (+X, -X, +Y, -Y, +Z, -Z).
fn face_normal(face: u32) -> vec3<f32> {
    let n = AXES[face / 2u];
    return select(n, -n, (face & 1u) == 1u);
}

// How close to where far terrain takes over `rel` is: 0 well before it, 1
// there. What far terrain can't have fades out by it.
fn nearly_far(rel: vec3<f32>) -> f32 {
    if g.lod_fade.z == 0.0 {
        return 0.0;
    }
    return smoothstep(0.42, 0.97, length(rel.xz) / g.lod_fade.x);
}

// Which way a drawn vector points in the draw's own frame. (A turn of
// `SECTION_MARK` or `LOD_MARK` is none.)
fn unrotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return rotate(vec4(-q.xyz, q.w), v);
}

// The placement preview, as a mask for its glow (glow.wgsl).
@fragment
fn fs_mask() -> @location(0) vec4<f32> {
    return vec4(1.0);
}
