// The waves of aether's surface.

// The waves of aether's surface at `xz` (wrapped world units), which hangs
// under it: slope (xy) and height (z), about -26 to 14. Livelier than water:
// swells cross each other, their crests drawn out to points hanging down,
// and rings bloom here and there and run out.
fn aether_swell(xz: vec2<f32>) -> vec3<f32> {
    // (Waves in WAVE_PERIOD, times in CLOCK), and heights.
    var waves = array<vec4<f32>, 5>(
        vec4(14.0, 8.0, 210.0, 8.5),
        vec4(-18.0, 13.0, 290.0, 7.0),
        vec4(9.0, -29.0, 390.0, 4.5),
        vec4(-35.0, -21.0, 520.0, 2.4),
        vec4(46.0, -18.0, 670.0, 1.3),
    );
    let turn = TAU / CLOCK * g.water.x;
    // Pushed about, so the crests curl rather than run straight.
    let bend = vec2(sin(xz.y * TAU * 7.0 / WAVE_PERIOD + 90.0 * turn), sin(xz.x * TAU * 8.0 / WAVE_PERIOD - 110.0 * turn)) * 34.0;
    var out = vec3(0.0);
    for (var i = 0; i < 5; i++) {
        let w = waves[i];
        let k = w.xy * (TAU / WAVE_PERIOD);
        let a = dot(k, xz + bend) - w.z * turn;
        let crest = exp(1.4 * (sin(a) - 1.0));
        out -= w.w * vec3(k * 1.4 * cos(a) * crest, crest - 0.38);
    }
    // A ring in each square of the plane, over and over, somewhere else in
    // time than its neighbours'.
    let side = WAVE_PERIOD / 10.0;
    let cell = floor(xz / side);
    let own = cell - 10.0 * floor(cell / 10.0);
    let late = cell_hash(own + 3.0);
    let age = fract(g.water.x * (120.0 + floor(late * 5.0) * 20.0) / CLOCK + late);
    let off = xz - (cell + 0.5) * side;
    let far = max(length(off), 1.0);
    let front = far - age * 0.5 * side;
    let tall = 11.0 * exp(-front * front / 3000.0) * sin(age * TAU * 0.5) * (1.0 - smoothstep(0.35 * side, 0.5 * side, far));
    let wave = front * TAU / 130.0;
    out -= tall * vec3(off / far * (-sin(wave) * TAU / 130.0 - cos(wave) * front / 1500.0), cos(wave));
    return out;
}

// How high that is as it's drawn: straight between the points of the grid its
// quads are cut along, so small ones meet big ones without a crack.
fn aether_rise(xz: vec2<f32>) -> f32 {
    let p = xz / 40.0;
    let c = floor(p);
    let t = p - c;
    let at = array<f32, 4>(
        aether_swell(c * 40.0).z,
        aether_swell((c + vec2(1.0, 0.0)) * 40.0).z,
        aether_swell((c + vec2(0.0, 1.0)) * 40.0).z,
        aether_swell((c + vec2(1.0, 1.0)) * 40.0).z,
    );
    return mix(mix(at[0], at[1], t.x), mix(at[2], at[3], t.x), t.y);
}
