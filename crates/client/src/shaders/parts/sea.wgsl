// The sea and rivers as they move: swell, surge, breakers, wakes, currents
// and foam, from what the CPU sends of them.

// The wave patch's cells, rows along z (`Patch::texels`): height, height
// smoothed, slope along x and z. After them, the rivers' current grid's
// points (water::Currents): current x and z, foam by falls, spring; and
// after those, its shore (x: 1 by the sea).
@group(0) @binding(3) var<storage, read> wave_cells: array<vec4<f32>>;
const WAVE_SIDE = 160;
const CURRENT_SIDE = 128;
// Where in `wave_cells` what moving lights see begins (parts/hand_lights.wgsl).
const SIGHTS_AT = WAVE_SIDE * WAVE_SIDE + 2 * CURRENT_SIDE * CURRENT_SIDE;

// The wave patch at camera-relative `xz`, interpolated between cells'
// middles (zero off it).
fn waves_at(xz: vec2<f32>) -> vec4<f32> {
    if g.waves.w == 0.0 {
        return vec4(0.0);
    }
    let f = (xz - g.waves.xy) / g.waves.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(wave_cell(i), wave_cell(i + vec2(1, 0)), t.x);
    let b = mix(wave_cell(i + vec2(0, 1)), wave_cell(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn wave_cell(i: vec2<i32>) -> vec4<f32> {
    if any(i < vec2(0)) || any(i >= vec2(WAVE_SIDE)) {
        return vec4(0.0);
    }
    return wave_cells[i.y * WAVE_SIDE + i.x];
}

// The rivers' current at camera-relative `xz` (see `wave_cells`),
// interpolated between points, fading out towards the grid's edge.
fn current_at(xz: vec2<f32>) -> vec4<f32> {
    if g.currents.w == 0.0 {
        return vec4(0.0);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(current_point(i), current_point(i + vec2(1, 0)), t.x);
    let b = mix(current_point(i + vec2(0, 1)), current_point(i + vec2(1, 1)), t.x);
    let edge = min(min(f.x, f.y), min(f32(CURRENT_SIDE - 1) - f.x, f32(CURRENT_SIDE - 1) - f.y));
    return mix(a, b, t.y) * smoothstep(0.0, 8.0, edge);
}

fn current_point(i: vec2<i32>) -> vec4<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec4(0.0);
    }
    return wave_cells[WAVE_SIDE * WAVE_SIDE + i.y * CURRENT_SIDE + i.x];
}

// How much of the sea is near camera-relative `xz` (`current_at`'s grid).
fn shore_at(xz: vec2<f32>) -> f32 {
    return shore_grid(xz).x;
}

// How much camera-relative `xz` is where the sea freezes over (calm).
fn ice_at(xz: vec2<f32>) -> f32 {
    return shore_grid(xz).y;
}

fn shore_grid(xz: vec2<f32>) -> vec2<f32> {
    if g.currents.w == 0.0 {
        return vec2(0.0);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(shore_point(i), shore_point(i + vec2(1, 0)), t.x);
    let b = mix(shore_point(i + vec2(0, 1)), shore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn shore_point(i: vec2<i32>) -> vec2<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec2(0.0);
    }
    let p = wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].xy;
    // (How far off the land it is goes with the ice.)
    return vec2(p.x, p.y - 2.0 * floor(0.5 * p.y));
}

// How far off the land counts as open sea (units).
const OPEN_SEA = 400.0;

// How far (units, up to `OPEN_SEA`) the sea at camera-relative `xz` is off
// the land. Off the grid, where that's not known, it's open sea: were it 0
// there, the grid's edge would be a shore, and a line of surf along it.
fn offshore(xz: vec2<f32>) -> f32 {
    if g.currents.w == 0.0 {
        return OPEN_SEA;
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(offshore_point(i), offshore_point(i + vec2(1, 0)), t.x);
    let b = mix(offshore_point(i + vec2(0, 1)), offshore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn offshore_point(i: vec2<i32>) -> f32 {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return OPEN_SEA;
    }
    return floor(0.5 * wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].y);
}

// The waves that roll in to the shore at camera-relative `xz`: how high
// (units) they raise the sea, and how foamy they are (0 to 1). Each comes
// up steep in front, breaks as it nears the land and runs on in as foam
// that thins out behind it. Only seen: what floats rides the swell alone.
fn breakers(xz: vec2<f32>) -> vec2<f32> {
    let near = 1.0 - smoothstep(1300.0, 1800.0, length(xz));
    if near <= 0.0 {
        return vec2(0.0);
    }
    let off = offshore(xz);
    if off <= 20.0 || off >= 395.0 {
        return vec2(0.0);
    }
    // Not in one line all along the shore: some of it's earlier, and
    // some hardly has any, by turns.
    let p = (xz + g.water.yz) * (TAU / WAVE_PERIOD);
    let along = sin(dot(p, vec2(5.0, 3.0))) + sin(dot(p, vec2(-4.0, 9.0)) + 1.7);
    let turn = 0.6 + 0.4 * sin(dot(p, vec2(7.0, -6.0)) + g.water.x * TAU / 40.0);
    // One every 5 s, 230 units apart. (Whole numbers of them in CLOCK.)
    let u = fract(off / 230.0 + g.water.x / 5.0 + 0.4 * along);
    let most = swell_most(xz);
    let strong = near * turn * (1.0 - ice_at(xz));
    let ridge = smoothstep(0.0, 0.24, u) * (1.0 - smoothstep(0.24, 0.8, u));
    let high = (3.0 + 0.4 * min(most, 26.0)) * smoothstep(40.0, 130.0, off) * (1.0 - smoothstep(230.0, 390.0, off));
    let broken = 1.0 - smoothstep(120.0, 240.0, off);
    let foam = smoothstep(0.08, 0.2, u) * (1.0 - smoothstep(0.22, 0.95, u)) * broken
        * smoothstep(20.0, 50.0, off) * mix(0.65, 1.0, smoothstep(6.0, 20.0, most));
    return vec2(high * ridge, foam) * strong;
}

// How foamy the open sea is at camera-relative `xz`: in a wind the highest
// crests break, and leave foam behind them.
fn whitecaps(xz: vec2<f32>) -> f32 {
    let most = swell_most(xz);
    let wind = smoothstep(0.3, 1.0, g.weather.y);
    if wind <= 0.0 {
        return 0.0;
    }
    let back = normalize(g.swell[0].xy);
    let height = swell_height(xz);
    let crest = height / most;
    let passed = swell_height(xz + back * (160.0 + 1.6 * most)) / most;
    var white = wind * max(smoothstep(0.12, 0.6, crest), 0.6 * smoothstep(0.15, 0.7, passed));
    // Where a great ocean's crests break they're white all over, and streaked
    // with foam all round.
    let great = smoothstep(BREAKS.x, BREAKS.y, most);
    if great > 0.0 {
        white = max(white * (1.0 - 0.35 * great), great * max(smoothstep(0.3, 0.5, crest), 0.3));
    }
    // Not all along a crest at once.
    let at = xz + g.water.yz;
    let here = 0.6 * tiled_noise(at, 26.0) + 0.4 * tiled_noise(at, 90.0);
    return white * smoothstep(0.3, 0.62, here + 0.12 * great) * (1.0 - ice_at(xz));
}

// How foamy the sea is at camera-relative `xz` for the land being near,
// where it has `part` of the swell: waves too high for the water they've
// come into break, all along their crests, and what runs up against
// rocks is white.
fn surf(xz: vec2<f32>, part: f32) -> f32 {
    let most = swell_most(xz);
    let high = smoothstep(12.0, 30.0, most) * (1.0 - ice_at(xz));
    if high <= 0.0 {
        return 0.0;
    }
    let crest = swell_height(xz) / most;
    let shoal = (1.0 - smoothstep(0.45, 0.95, part)) * smoothstep(0.1, 0.45, crest);
    var slap = 0.0;
    if shore_at(xz) > 0.0 {
        slap = (1.0 - smoothstep(30.0, 130.0, offshore(xz))) * smoothstep(-0.25, 0.3, crest);
    }
    return high * max(0.85 * shoal, 0.9 * slap);
}

// Foam `much` of it (0 to 1) as lace: all of it where there's most, broken
// up into strings and bubbles where there's less. (`footprint`: units a
// pixel covers.)
fn lace(at: vec2<f32>, much: f32, footprint: f32) -> f32 {
    if much <= 0.01 {
        return 0.0;
    }
    let drawn = (at + 9.0 * vec2(sin(at.y * 0.021), sin(at.x * 0.017)));
    let web = abs(foam_noise(drawn * 0.055) - 0.5) * 2.0;
    let fine = foam_noise(drawn * 0.21);
    // (Too far off to see it's lace, it's as white as it's all together.)
    let far = smoothstep(3.0, 11.0, footprint);
    let n = 1.0 - 0.7 * web - 0.45 * fine;
    let near = smoothstep(1.0 - much, 1.35 - 0.8 * much, n + 0.1 * much);
    return mix(near, 0.6 * much * much, far);
}

// How high the waves the wind raises and the long ones are at
// camera-relative `xz` (`Sizes::at` in swell.rs).
fn swell_size(xz: vec2<f32>) -> vec2<f32> {
    let f = clamp((xz - g.sized.xy) / g.sized.z, vec2(0.0), vec2(f32(SWELL_SIZES - 1)));
    let c = min(floor(f), vec2(f32(SWELL_SIZES - 2)));
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(size_point(i), size_point(i + vec2(1, 0)), t.x);
    let b = mix(size_point(i + vec2(0, 1)), size_point(i + vec2(1, 1)), t.x);
    return max(mix(a, b, t.y), vec2(0.0));
}

fn size_point(i: vec2<i32>) -> vec2<f32> {
    let k = i.y * SWELL_SIZES + i.x;
    let two = g.sizes[k / 2];
    return select(two.xy, two.zw, k % 2 == 1);
}

// The highest the swell can raise the sea at camera-relative `xz`.
fn swell_most(xz: vec2<f32>) -> f32 {
    let size = swell_size(xz);
    var most = 0.0;
    for (var i = 0; i < SWELL_WAVES; i++) {
        most += g.swell[i].z * select(size.x, size.y, i >= LONG_WAVES);
    }
    return most;
}

// Wave `i` of the swell, of that `size`, at camera-relative `xz`: how high it
// is there (far off, where the sea's drawn in pieces too big for it, less and
// less) and its phase.
fn swell_wave(i: i32, size: vec2<f32>, xz: vec2<f32>) -> vec2<f32> {
    let w = g.swell[i];
    let off = length(xz) * length(w.xy) / TAU;
    let high = w.z * select(size.x, size.y, i >= LONG_WAVES);
    return vec2(high * (1.0 - smoothstep(4.0, 9.0, off)), dot(w.xy, xz) + w.w);
}

// How far the swell raises open water at camera-relative `xz`.
fn swell_height(xz: vec2<f32>) -> f32 {
    let size = swell_size(xz);
    var h = 0.0;
    for (var i = 0; i < SWELL_WAVES; i++) {
        let w = swell_wave(i, size, xz);
        h += w.x * cos(w.y);
    }
    return h;
}

// And its slope there.
fn swell_slope(xz: vec2<f32>) -> vec2<f32> {
    let size = swell_size(xz);
    var s = vec2(0.0);
    for (var i = 0; i < SWELL_WAVES; i++) {
        let w = swell_wave(i, size, xz);
        s -= w.x * sin(w.y) * g.swell[i].xy;
    }
    return s;
}

// At the least, how high (units) the sea surges up a beach at its
// highest, however calm. (As `SURGE` in swell.rs.)
const SURGE = 7.0;
// (As in swell.rs.)
const DEEP_HIGH = 350.0;
const BREAKS = vec2(110.0, 260.0);

// How much the swell is made more of: at least a `SURGE` at its highest.
fn surge_scale(most: f32) -> f32 {
    return max(1.0, SURGE / max(most, 0.1));
}

// How much of the swell the sea has at camera-relative `xz`, where its share
// of it is `share` (0 at
// a beach, 1 out in deep water or under a high cliff): no higher than it's
// deep, nor (but for a `SURGE`) than the land beside it, so a storm doesn't
// lift it off the beach. (As `Sea::part` in swell.rs.)
fn surge_part(xz: vec2<f32>, share: f32) -> f32 {
    let swells = swell_most(xz);
    let scale = surge_scale(swells);
    let most = max(swells * scale, 0.1);
    return scale * min(max(SURGE, DEEP_HIGH * share * share) / most, 1.0);
}

// How far above (or below) its level the sea stands at camera-relative
// `xz`, where it has `share` of the swell: at the shore (0) running up the
// beach and back.
fn surge(xz: vec2<f32>, share: f32) -> f32 {
    // Not by ice: open water there lies level with it.
    return swell_height(xz) * surge_part(xz, share) * (1.0 - ice_at(xz));
}

// How far the surface of water at camera-relative `rel` rides the sea's
// surge (0 to 1): all of it at the sea's level; by the sea (`shore_at`),
// water standing within the surge's reach of that level too (a spill
// over the beach), so it moves with the sea beside it as one; nothing
// elsewhere (a pond up a hill). A function of where it is alone, so tops
// and the walls beside them agree.
fn rides_surge(rel: vec3<f32>) -> f32 {
    let above = abs(rel.y - g.shore.x);
    if above < 0.5 {
        return 1.0;
    }
    let reach = SURGE;
    return shore_at(rel.xz) * (1.0 - smoothstep(reach, reach + 4.0, above));
}
