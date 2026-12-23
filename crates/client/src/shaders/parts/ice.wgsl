// Ice.

// The plate of ice (x, z) is in: two numbers of its own, and how near it is
// to the line where it meets the next, 0 to 1.
fn plates_of_ice(xz: vec2<f32>) -> vec3<f32> {
    let n = 420.0;
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    var near = 9.0;
    var next = 9.0;
    var own = vec2(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = c + vec2(f32(i), f32(j));
            let cell = o - n * floor(o / n);
            let h = vec2(cell_hash(cell + 7.0), cell_hash(cell + 91.0));
            let d = length(o + h - p);
            if d < near {
                next = near;
                near = d;
                own = h;
            } else if d < next {
                next = d;
            }
        }
    }
    return vec3(own, 1.0 - smoothstep(0.0, 0.09, next - near));
}

// How far what's under ice is thrown aside at `rel`, as light to add where
// it's seen through: each of the plates it froze in leans its own way, and
// all of it is wavy.
fn through_ice(rel: vec3<f32>, n: vec3<f32>, footprint: f32, pix: vec2<f32>) -> vec3<f32> {
    let at = rel + vec3(g.water.y, g.refract.y, g.water.z);
    let xz = select(at.xz, vec2(at.x + at.z, at.y), abs(n.y) < 0.5);
    let lean = plates_of_ice(xz).xy - 0.5;
    let e = 3.0;
    let wave = vec2(
        tiled_noise(xz + vec2(e, 0.0), 420.0) - tiled_noise(xz - vec2(e, 0.0), 420.0),
        tiled_noise(xz + vec2(0.0, e), 420.0) - tiled_noise(xz - vec2(0.0, e), 420.0),
    );
    let k = (lean * 0.34 + wave * 0.75) * (1.0 - smoothstep(3.0, 14.0, footprint));
    let tipped = normalize(n + select(vec3(k.x, 0.0, k.y), vec3(k.x, k.y, -k.x), abs(n.y) < 0.5));
    let far = scene_beyond(rel, pix);
    return bent_scene(rel, tipped, min(far.x, 45.0), pix) * far.y;
}

// A stud of ice, lit as `c`: it stands on more ice, which has already hidden
// or bent most of what's under it.
fn ice_stud(c: vec3<f32>, rel: vec3<f32>, n: vec3<f32>, pix: vec2<f32>) -> vec4<f32> {
    let view = normalize(rel);
    let slant = pow(clamp(1.0 - abs(dot(view, n)), 0.0, 1.0), 4.0);
    let a = 0.24 + 0.4 * slant;
    let shown = through_water(rel, pix);
    return vec4(mix(c, sky_along(reflect(view, n)), 0.6 * slant) * a, a) * shown;
}

// Ice, near and far the same: frosted in patches, with pale cracks through
// it, and shining. The alpha is how much of it shows over what's under it:
// all of it by where far terrain takes over, which shows nothing below.
fn ice(rel: vec3<f32>, light: vec4<f32>, footprint: f32) -> vec4<f32> {
    let xz = rel.xz + g.water.yz;
    let wide = tiled_noise(xz, 37.0);
    let mid = tiled_noise(xz, 110.0);
    // Up close it's grainy: rime, in finer and finer specks.
    let close = 1.0 - smoothstep(0.3, 2.5, footprint);
    let rime = (0.6 * tiled_noise(xz, 1310.0) + 0.4 * tiled_noise(xz, 4270.0) - 0.5) * close;
    let frost = smoothstep(0.42, 0.72, 0.6 * wide + 0.4 * mid + 0.45 * rime);
    // Cracks: where a noise crosses its middle, wandering.
    let warp = vec2(mid, wide) * 90.0;
    let a = abs(tiled_noise(xz + warp, 41.0) - 0.5);
    let b = abs(tiled_noise(xz * 2.0 - warp, 67.0) - 0.5);
    let thin = 0.0012 + 0.0009 * footprint;
    let cracks = max(1.0 - smoothstep(thin, 3.5 * thin, a), 0.6 * (1.0 - smoothstep(thin, 3.0 * thin, b)))
        * 0.55 * (1.0 - smoothstep(10.0, 45.0, footprint));
    // Wavy enough to break up what it mirrors.
    let e = 6.0;
    let bump = vec2(
        tiled_noise(xz + vec2(e, 0.0), 290.0) - tiled_noise(xz - vec2(e, 0.0), 290.0),
        tiled_noise(xz + vec2(0.0, e), 290.0) - tiled_noise(xz - vec2(0.0, e), 290.0),
    ) * 0.10 * (1.0 - smoothstep(8.0, 40.0, footprint)) + (vec2(wide, mid) - 0.5) * 0.05;
    let n = normalize(vec3(bump.x, 1.0, bump.y));
    let body = mix(vec3(0.20, 0.42, 0.55), vec3(0.62, 0.76, 0.84), 0.25 + 0.75 * frost) * (0.85 + 0.3 * mid + 0.35 * rime);
    var c = lit_colour(mix(body, vec3(0.86, 0.93, 0.97), cracks), n, rel, light);
    let view = normalize(rel);
    let refl = reflect(view, n);
    let shine = mix(1.0, 0.35, frost) * light.x * light.x;
    let slant = (0.04 + 0.7 * pow(1.0 - clamp(-dot(view, n), 0.0, 1.0), 4.0)) * shine;
    c = mix(c, sky_along(refl), slant);
    let towards = max(dot(refl, normalize(g.sun_dir.xyz)), 0.0);
    c += (vec3(3.0) * pow(towards, 500.0) + vec3(0.35) * pow(towards, 40.0)) * length(g.sun.xyz) * shine;
    // The plates it froze in, each turned its own way, throw the light about.
    let plate = plates_of_ice(xz);
    let clean = (1.0 - 0.7 * frost) * (1.0 - smoothstep(3.0, 14.0, footprint));
    c *= 1.0 + (0.34 * (plate.x - 0.5) + 0.3 * plate.z) * clean;
    let near = max(0.42 + 0.43 * frost, max(cracks, slant));
    return vec4(c, mix(near, 1.0, nearly_far(rel)));
}
