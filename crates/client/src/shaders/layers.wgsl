// What the clouds' passes share besides the globals (`Layers` in
// sky_gpu.rs).

struct Layers {
    // xz: the camera in the heaps' field, drifted with the wind (wraps).
    // y: how high over their base the tallest reach. w: 1 when they're to
    // cost little.
    field: vec4<f32>,
    // The camera (x, z) in the cirrus' field, then in the puffs'.
    high: vec4<f32>,
    // How far (wrapping at 1) the billows have risen, and the aurora moved.
    // w: how murky it is (0 to 1).
    glide: vec4<f32>,
    // The sun on screen, from the top left corner; z: how strong its rays
    // are, 0 for none. w: how far smoke has risen (wraps at 1).
    sun_at: vec4<f32>,
    // x: how many caps. y, z: where the camera is in the aurora's pattern
    // (wraps at 1). w: how high over it the aurora's foot is (units).
    counts: vec4<f32>,
    // The caps over mountain tops: middle (camera-relative) and thickness.
    caps: array<vec4<f32>, 16>,
    // Their half widths across the wind, half heights, and a number to
    // shape them.
    sizes: array<vec4<f32>, 16>,
    // Volcanoes' smoke: the middle of its foot (camera-relative) and how
    // wide it is there.
    plumes: array<vec4<f32>, 6>,
    // How thick it is (0 for none), how tall it stands, and how angry the
    // volcano is (0 to 1).
    moods: array<vec4<f32>, 6>,
    // Lightning in the clouds: where (camera-relative) and how bright.
    flashes: array<vec4<f32>, 4>,
    // The way the wind goes up there (x, z, a unit long). z: how much of an
    // omen of a tornado there is. w: how many tornadoes there are.
    air: vec4<f32>,
    // xy: how far (units) into the air's map the camera is. z: how many of
    // the scene's pixels across one of the clouds' is. w: 1 for no clouds.
    map: vec4<f32>,
    // Tornadoes: the middle of the foot (camera-relative), and how wide it
    // is there.
    twisters: array<vec4<f32>, 2>,
    // How far (x, z) their tops lean, how far down they've come (0 to 1),
    // and how far they've turned (radians).
    twists: array<vec4<f32>, 2>,
    // The colour of what they throw up.
    dusts: array<vec4<f32>, 2>,
};
@group(2) @binding(3) var<uniform> layers: Layers;

// Distances are kept in these, so they fit in half floats; the sky's is
// `SKY_FAR`.
const FAR_UNIT = 32.0;
const SKY_FAR = 1.9e6;

// Where the heaps' flat undersides are, world units.
const CLOUD_BASE = 5200.0;

// How far what's at depth `d` is along the ray through `clip` (nothing is
// at depth 0).
fn scene_far(clip: vec2<f32>, d: f32) -> f32 {
    if d <= 0.0 {
        // Where the sea's bed gives way to far terrain there's nothing under
        // its water. The sea's still there: no clouds past it.
        let far = g.inv_view_proj * vec4(clip, 1.0, 1.0);
        let dir = normalize(far.xyz / far.w);
        if g.shore.x < 0.0 && dir.y < 0.0 && g.realm.x == 0.0 && g.lod_fade.z > 0.0 {
            let to_sea = g.shore.x / dir.y;
            if to_sea * length(dir.xz) < 1.1 * g.lod_fade.y {
                return to_sea;
            }
        }
        return SKY_FAR;
    }
    let p = g.inv_view_proj * vec4(clip, d, 1.0);
    return min(length(p.xyz / p.w), 0.5 * SKY_FAR);
}

// How high over their base heaps reach where they `tower` so.
fn heap_height(tower: f32) -> f32 {
    return mix(4500.0, 16500.0, tower);
}

fn sun_colour() -> vec3<f32> {
    return g.sunset.rgb;
}
