// Shared prelude, prepended to each pass's shader source.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: towards the sun, scaled by its strength. w: ambient light level.
    sun: vec4<f32>,
    // rgb: sky colour, also used for fog. a: fog density per unit.
    sky: vec4<f32>,
    // x, y: distance (units) where studs start shrinking and are gone.
    stud_fade: vec4<f32>,
    // xy: framebuffer size in pixels.
    screen: vec4<f32>,
    // Hotbar: selected slot, colour index, slot count, selected yaw.
    hud: vec4<f32>,
    // Per hotbar slot: studs in x and z, 1 for a plate.
    slots: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> g: Globals;
// Linear RGB per colour index.
@group(0) @binding(1) var<storage, read> colours: array<vec4<f32>>;
// Per draw: where its mesh's origin is relative to the camera, a scale
// (`origin.w`: cell size for far terrain, else 1) and a rotation (a unit
// quaternion; identity except for falling constructs).
struct Draw {
    origin: vec4<f32>,
    rot: vec4<f32>,
};
@group(0) @binding(2) var<storage, read> offsets: array<Draw>;

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// Opacity of see-through bricks.
const CLEAR_ALPHA = 0.45;

const AXES = array<vec3<f32>, 3>(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));

fn unpack_pos(p: u32) -> vec3<f32> {
    return vec3(f32(p & 1023u), f32((p >> 10u) & 1023u), f32((p >> 20u) & 1023u));
}

// Unit normal of a face index (+X, -X, +Y, -Y, +Z, -Z).
fn face_normal(face: u32) -> vec3<f32> {
    let n = AXES[face / 2u];
    return select(n, -n, (face & 1u) == 1u);
}

// Simple sun + sky lighting with distance fog. `rel` is camera-relative.
fn shade(base: vec3<f32>, n: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let sun = max(dot(n, g.sun.xyz), 0.0);
    let sky_light = (0.55 + 0.25 * n.y) * g.sun.w;
    let col = base * (sky_light + 0.6 * sun);
    let fog = 1.0 - exp(-length(rel) * g.sky.w);
    return mix(col, g.sky.rgb, fog);
}
