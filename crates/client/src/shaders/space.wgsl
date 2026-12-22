// The ringed planet over the sky islands: which way, and how big (the
// sine of its radius). Shared by the sky, which draws it, and the clouds'
// pass, whose galaxy it stands in front of.
const PLANET = vec3(-0.62, 0.42, -0.66);
const PLANET_SIZE = 0.17;

// Where `dir` is on the planet's face: from its middle, in its radii.
fn on_planet(dir: vec3<f32>) -> vec2<f32> {
    let to = normalize(PLANET);
    let across = normalize(cross(vec3(0.25, 1.0, 0.1), to));
    return vec2(dot(dir, across), dot(dir, cross(to, across))) / PLANET_SIZE;
}

// How much `dir` is in the band the galaxy makes across the sky.
fn galaxy_band(dir: vec3<f32>) -> f32 {
    return exp(-pow(dot(dir, normalize(vec3(0.5, 0.62, -0.6))) * 2.6, 2.0));
}
