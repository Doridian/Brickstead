// Lava, shared by the lava itself, far terrain's seas of it, and the film
// it laps over the rocks with (`lapped`).

// How far (units) lava is taken to be from the rock at most.
const LAVA_OPEN = 400.0;
// The most `lava_rise` can be.
const LAVA_REACH = 7.8;

// At camera-relative `xz`: how much of the lava sea is near (0 to 1), and
// how far (units) the nearest rock standing in it is.
fn lava_shore(xz: vec2<f32>) -> vec2<f32> {
    if g.currents.w == 0.0 || g.realm.y == 0.0 {
        return vec2(0.0, LAVA_OPEN);
    }
    let f = (xz - g.currents.xy) / g.currents.z - 0.5;
    let c = floor(f);
    let t = f - c;
    let i = vec2<i32>(c);
    let a = mix(lava_shore_point(i), lava_shore_point(i + vec2(1, 0)), t.x);
    let b = mix(lava_shore_point(i + vec2(0, 1)), lava_shore_point(i + vec2(1, 1)), t.x);
    return mix(a, b, t.y);
}

fn lava_shore_point(i: vec2<i32>) -> vec2<f32> {
    if any(i < vec2(0)) || any(i >= vec2(CURRENT_SIDE)) {
        return vec2(0.0, LAVA_OPEN);
    }
    return wave_cells[WAVE_SIDE * WAVE_SIDE + CURRENT_SIDE * CURRENT_SIDE + i.y * CURRENT_SIDE + i.x].zw;
}

// The lava's slow swell at `xz` (wrapped world units), `off` units from the
// rock: slope (xy) and height (z). Long and heavy out at sea; by the rock,
// laps of it run in and pile up.
fn lava_swell(xz: vec2<f32>, off: f32) -> vec3<f32> {
    // (Waves in WAVE_PERIOD, times in CLOCK), and heights.
    var waves = array<vec4<f32>, 4>(
        vec4(6.0, -4.0, 62.0, 2.2),
        vec4(-5.0, 10.0, 83.0, 1.5),
        vec4(14.0, 7.0, 101.0, 1.0),
        vec4(-19.0, -16.0, 131.0, 0.6),
    );
    var out = vec3(0.0);
    for (var i = 0; i < 4; i++) {
        let w = waves[i];
        let k = w.xy * (TAU / WAVE_PERIOD);
        let a = dot(k, xz) - w.z * TAU / CLOCK * g.water.x;
        out += w.w * vec3(k * cos(a), sin(a));
    }
    return out + vec3(0.0, 0.0, 2.5 * lava_lap(xz, off));
}

// The laps running in to the rock, -1 to 1: gone further out.
fn lava_lap(xz: vec2<f32>, off: f32) -> f32 {
    // Not all along the shore at once.
    let late = 5.0 * tiled_noise(xz, 24.0);
    return sin(off * TAU / 190.0 + 115.0 * TAU / CLOCK * g.water.x + late) * exp(-off / 150.0);
}

// How far the lava sea stands over its level at camera-relative `xz`.
fn lava_rise(xz: vec2<f32>) -> f32 {
    return lava_swell(xz + g.water.yz, lava_shore(xz).y).z;
}

// What lava glows at heat `h`: nearly black, deep red, orange, and yellow
// going white.
fn lava_glow(h: f32) -> vec3<f32> {
    var c = mix(vec3(0.012, 0.004, 0.003), vec3(0.30, 0.012, 0.002), smoothstep(0.05, 0.38, h));
    c = mix(c, vec3(1.0, 0.13, 0.006), smoothstep(0.3, 0.62, h));
    c = mix(c, vec3(1.25, 0.47, 0.03), smoothstep(0.58, 0.82, h));
    c = mix(c, vec3(1.45, 0.9, 0.16), smoothstep(0.8, 1.05, h));
    // Far brighter than what's lit, the hotter it is (post.wgsl).
    return c * mix(1.0, 1.6 * g.refract.z, smoothstep(0.45, 0.95, h));
}

// The crust's plates at `xz`, `n` of them across a WAVE_PERIOD: how far
// (in plates) from the seam with the next (x), and the plate's own number
// (y, 0 to 1). They jostle slowly.
fn plates(xz: vec2<f32>, n: f32) -> vec2<f32> {
    let p = xz * (n / WAVE_PERIOD);
    let c = floor(p);
    let f = p - c;
    var near = 9.0;
    var next = 9.0;
    var id = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let o = vec2(f32(i), f32(j));
            let cell = c + o - n * floor((c + o) / n);
            let h = vec2(cell_hash(cell), cell_hash(cell + 811.0));
            let sway = 0.32 * sin(TAU * h.yx + (40.0 + floor(h * 30.0)) * TAU / CLOCK * g.water.x);
            let d = length(o + 0.5 + (h - 0.5) * 0.35 + sway - f);
            if d < near {
                next = near;
                near = d;
                id = h.x;
            } else if d < next {
                next = d;
            }
        }
    }
    return vec2(next - near, id);
}

// The bubble in cell `c` of the lava (one in each, `LAVA_CELLS` a side): its
// middle, how big it gets (0 for none), and its age, 0 to 1.
const LAVA_CELLS = 80.0;

fn lava_bubble(c: vec2<f32>) -> vec4<f32> {
    let n = LAVA_CELLS;
    let side = WAVE_PERIOD / n;
    let own = c - n * floor(c / n);
    // (A whole number of them in CLOCK.)
    let late = cell_hash(own + 401.0);
    let turns = g.water.x * (170.0 + floor(late * 160.0)) / CLOCK + late;
    // Somewhere else each time, and not every time.
    let which = own + 37.0 * vec2(floor(turns), floor(turns) + 5.0);
    if cell_hash(which + 77.0) > 0.6 {
        return vec4(0.0);
    }
    let big = mix(4.0, 23.0, pow(cell_hash(which + 19.0), 1.3));
    let room = side - 3.4 * big;
    let mid = 1.7 * big + room * vec2(cell_hash(which), cell_hash(which + 211.0));
    return vec4(c * side + mid, big, fract(turns));
}

// The biggest of its bubbles stand up out of it as domes before they burst.
// Which of them the view meets on its way down to the surface at `xz`
// (carried with it): the way it faces there, and how hot it is; or 0 for
// none. `to_eye`: the way back up.
const DOME = 11.0;

fn lava_dome(xz: vec2<f32>, to_eye: vec3<f32>) -> vec4<f32> {
    let side = WAVE_PERIOD / LAVA_CELLS;
    // Along the view, by how high it is over the surface.
    let k = to_eye.xz / max(to_eye.y, 0.02);
    let way = select(vec2(-1.0), vec2(1.0), k >= vec2(0.0));
    let each = side / max(abs(k), vec2(1e-4));
    var c = floor(xz / side);
    var next = ((c + max(way, vec2(0.0))) * side - xz) * way / max(abs(k), vec2(1e-4));
    var best = vec4(0.0);
    var most = 0.0;
    for (var i = 0; i < 9; i++) {
        let b = lava_bubble(c);
        let bursts = 0.6;
        // (Torn open from the top once it bursts, and sinking back.)
        let torn = clamp((b.w - bursts) / 0.07, 0.0, 1.0);
        if b.z > DOME && torn < 1.0 {
            let grown = min(b.w / bursts, 1.0);
            let r = b.z * sqrt(grown);
            let tall = r * mix(0.25, 1.15, grown);
            let cut = select(tall, tall * 0.9 * (1.0 - torn), torn > 0.0);
            let p = xz - b.xy;
            let qa = dot(k, k) / (r * r) + 1.0 / (tall * tall);
            let qb = dot(p, k) / (r * r);
            let qc = dot(p, p) / (r * r) - 1.0;
            let root = qb * qb - qa * qc;
            if root > 0.0 {
                var y = (-qb + sqrt(root)) / qa;
                var inside = false;
                if y > cut {
                    // In through the hole, to the far wall.
                    y = (-qb - sqrt(root)) / qa;
                    inside = true;
                }
                if y > most && y <= cut {
                    most = y;
                    let q = p + k * y;
                    var n = normalize(vec3(q.x / (r * r), y / (tall * tall), q.y / (r * r)));
                    let high = y / tall;
                    // Skin drawn thin over the melt: dark in patches that
                    // slide off it, and brighter as it's about to go.
                    let round = vec2(q.x, q.y) * (1.0 + 0.6 * high) + b.xy;
                    let skin = tiled_noise(round, 700.0) * 0.6 + tiled_noise(round + 50.0, 1500.0) * 0.4;
                    var heat = 0.3 + 0.5 * exp(-5.0 * high) + 0.55 * (skin - 0.5) + 0.32 * smoothstep(0.7, 1.0, grown);
                    if inside {
                        n = -n;
                        heat = 0.95 - 0.2 * high;
                    } else if torn > 0.0 {
                        heat = max(heat, 0.95 - 0.5 * (cut - y) / tall);
                    }
                    best = vec4(n, clamp(heat, 0.12, 0.97));
                }
            }
        }
        // On to the next cell, unless the view's over all of them by there.
        let up = min(next.x, next.y);
        if up > 27.0 {
            break;
        }
        if next.x < next.y {
            c.x += way.x;
            next.x += each.x;
        } else {
            c.y += way.y;
            next.y += each.y;
        }
    }
    return best;
}

// Bubbles coming up through lava at `xz` (carried with it): each swells
// under the skin, bursts, and leaves a hole of bare melt that closes. How
// the surface slopes (xy), how much of it's a bubble's (z) and how hot that
// is (w).
fn lava_bubbles(xz: vec2<f32>) -> vec4<f32> {
    let b = lava_bubble(floor(xz * LAVA_CELLS / WAVE_PERIOD));
    let big = b.z;
    let age = b.w;
    if big <= 0.0 {
        return vec4(0.0);
    }
    let off = xz - b.xy;
    let d = length(off);
    let bursts = 0.6;
    if age < bursts {
        // Swelling, the skin stretched thin and glowing round its foot.
        let r = big * sqrt(age / bursts);
        if d > r * 1.3 {
            return vec4(0.0);
        }
        // (`lava_dome` draws a big one itself.)
        let in_it = select(1.0 - smoothstep(0.92 * r, r, d), 0.0, big > DOME);
        let slope = -off / max(r, 0.5) * 1.5 * in_it;
        let foot = exp(-pow((d - r) / max(0.16 * r, 0.6), 2.0));
        let thin = smoothstep(0.75, 1.0, age / bursts) * in_it * 0.3;
        return vec4(slope, max(in_it, foot), 0.34 + 0.5 * foot + thin);
    }
    // Burst: the hole runs out and skins over.
    let gone = (age - bursts) / (1.0 - bursts);
    let r = big * (1.0 + 0.7 * sqrt(gone));
    let hole = (1.0 - smoothstep(0.7 * r, r, d)) * (1.0 - smoothstep(0.15, 1.0, gone));
    let ring = exp(-pow((d - r) / 2.2, 2.0)) * (1.0 - gone);
    return vec4(off / max(d, 0.5) * ring * 0.9, max(hole, 0.7 * ring), 0.98 - 0.3 * gone);
}

// Lava's surface at camera-relative `rel`, before fog. `contact`: 1 right
// against rock, to 0. `footprint`: units a pixel covers.
fn lava_surface(rel: vec3<f32>, contact: f32, footprint: f32) -> vec3<f32> {
    let t = g.water.x;
    let at = rel.xz + g.water.yz;
    let off = lava_shore(rel.xz).y;
    let swell = lava_swell(at, off);
    let lap = lava_lap(at, off);

    // Carried along slowly, and drawn into swirls.
    let turn = vec2(tiled_noise(at + vec2(0.0, 6.4 * t), 40.0), tiled_noise(at - vec2(6.4 * t, 0.0), 43.0)) - 0.5;
    let curl = vec2(tiled_noise(at + vec2(6.4 * t, 0.0), 130.0), tiled_noise(at + vec2(0.0, 6.4 * t), 137.0)) - 0.5;
    let xz = at + vec2(6.4, -6.4) * t + turn * 130.0 + curl * 26.0;

    // Where it's hot enough to lie open: in broad patches, where the swell
    // lifts and stretches the crust, and where it breaks on the rock.
    let patches = 0.65 * tiled_noise(xz - turn * 60.0, 17.0) + 0.35 * tiled_noise(xz, 47.0);
    var hot = smoothstep(0.36, 0.68, patches + 0.022 * swell.z);
    let shore = min(1.6 * exp(-off / 75.0), 1.0);
    hot = clamp(hot + shore * (0.72 + 0.28 * lap), 0.0, 1.0);

    let big = plates(xz, 128.0);
    let small = plates(xz + 300.0, 260.0);
    // Units from the nearest seam: small plates only break up where it's
    // warm.
    let seam = min(big.x * 50.0, small.x * 25.0 + 9.0 * (1.0 - hot));
    let open = mix(1.2, 19.0, hot * hot);
    // Too fine to see from afar: evened out to what it comes to there.
    let fine = 1.0 - smoothstep(5.0, 26.0, footprint);
    let edge = max(1.5, footprint);
    let bare = mix(mix(0.12, 0.8, hot), 1.0 - smoothstep(open - edge, open + edge, seam), fine);

    // The melt: streaks of it brighter, brightest in the middle of a seam.
    let streak = tiled_noise(xz + curl * 40.0, 330.0) * 0.6 + tiled_noise(xz + turn * 90.0, 151.0) * 0.4;
    let deep = clamp(1.0 - seam / max(open, 1.0), 0.0, 1.0);
    let melt = min(0.55 + 0.12 * hot + 0.55 * (mix(0.5, streak, fine) - 0.5) + 0.12 * deep * fine + 0.012 * swell.z, 0.94);

    // The crust: it glows dully by its seams, and each plate lies its own
    // way, on the swell and wrinkled, catching the light.
    let halo = exp(-max(seam - open, 0.0) / mix(5.0, 11.0, hot)) * fine;
    let warm = 0.07 + 0.2 * hot + 0.34 * halo;
    let wrinkle = vec2(
        tiled_noise(xz + vec2(2.0, 0.0), 520.0) - tiled_noise(xz - vec2(2.0, 0.0), 520.0),
        tiled_noise(xz + vec2(0.0, 2.0), 520.0) - tiled_noise(xz - vec2(0.0, 2.0), 520.0),
    ) * (1.0 - smoothstep(1.5, 6.0, footprint));
    let tilt = vec2(cos(big.y * 40.0), sin(big.y * 40.0)) * 0.16 * fine;
    var bubble = vec4(0.0);
    let clear = (1.0 - smoothstep(2.0, 7.0, footprint)) * smoothstep(0.1, 0.4, hot);
    if clear > 0.0 {
        bubble = lava_bubbles(at + vec2(6.4, -6.4) * t) * vec4(1.0, 1.0, clear, 1.0);
    }
    let n = normalize(vec3(-swell.xy * 7.0 - (wrinkle * 0.55 - tilt) * (1.0 - bubble.z) - bubble.xy * clear, 1.0).xzy);
    let to_eye = normalize(-rel);
    let sheen = pow(1.0 - clamp(dot(n, to_eye), 0.0, 1.0), 4.0);
    let key = max(dot(n, normalize(vec3(0.55, 0.6, 0.35))), 0.0);
    let crust = vec3(0.05, 0.03, 0.026) * (0.2 + 1.2 * key * key)
        + mix(vec3(0.5, 0.2, 0.1), g.sky.rgb, 0.5) * sheen * 0.22
        + lava_glow(warm);

    var col = mix(crust, lava_glow(melt), bare);
    // (A bubble's skin catches the light too.)
    col = mix(col, lava_glow(bubble.w) + vec3(0.5, 0.25, 0.12) * (sheen + 0.5 * key * key) * 0.35, bubble.z);
    // The big ones, standing over it.
    let dist = length(rel);
    if rel.y < 0.0 && dist < 2600.0 {
        let dome = lava_dome(at + vec2(6.4, -6.4) * t, to_eye);
        if dome.w > 0.0 {
            let shine = pow(1.0 - clamp(dot(dome.xyz, to_eye), 0.0, 1.0), 3.0);
            let side = max(dot(dome.xyz, normalize(vec3(0.55, 0.6, 0.35))), 0.0);
            let skin = lava_glow(dome.w) * (0.75 + 0.35 * side)
                + vec3(0.5, 0.25, 0.12) * (0.5 * shine + 0.35 * pow(side, 6.0));
            col = mix(col, skin, 1.0 - smoothstep(1700.0, 2600.0, dist));
        }
    }
    // Hot where it touches rock (hotter, not lighter: a blend with the crust
    // would come out pale).
    return max(col, lava_glow(contact * (0.78 + 0.1 * lap + 0.14 * streak)));
}

// The crust of lava going down a slope, `across` and `down` it: how far (in
// plates) the nearest seam is (x), and ropes of it, drawn out the way it goes
// (y, 0 to 1).
fn lava_crust(across: f32, down: f32) -> vec2<f32> {
    let bend = 34.0 * (tiled_noise(vec2(across, 0.5 * down), 130.0) - 0.5);
    let p = vec2(across + bend, down);
    let rope = 0.6 * tiled_noise(p * vec2(2.0, 1.0), 210.0) + 0.4 * tiled_noise(p * vec2(3.0, 1.0), 400.0);
    let big = plates(p * vec2(2.0, 1.0), 150.0);
    let small = plates(p * vec2(2.0, 1.0) + 300.0, 370.0);
    return vec2(min(big.x, 0.45 * small.x + 0.12), rope);
}

// Lava creeping down a slope at camera-relative `rel`, before fog. `slope`: how
// its surface does along x and z. `heat`: how fast it goes, 0 to 1; `edge`: 1
// at its edge, where it's cold, to 0.
fn lava_creeps(rel: vec3<f32>, slope: vec2<f32>, heat: f32, edge: f32, footprint: f32) -> vec3<f32> {
    let at = rel.xz + g.water.yz;
    let steep = length(slope);
    // (By its height, so it needn't be known which way it goes: all of it
    // comes down alike. Whole times 6.4 units a second fit CLOCK.)
    let down = 2.0 * (rel.y + g.refract.y) + 25.6 * g.water.x;
    // Down x it's drawn out along that, and down z along z.
    let along = smoothstep(0.3, 0.7, slope.x * slope.x / max(steep * steep, 1e-4));
    var crust = vec2(0.0);
    if along < 1.0 {
        crust += (1.0 - along) * lava_crust(at.x, down);
    }
    if along > 0.0 {
        crust += along * lava_crust(at.y + 1900.0, down);
    }
    let patches = tiled_noise(at + vec2(0.0, 0.5 * down), 90.0);
    let cold = edge * (0.75 + 0.5 * patches);
    let hot = clamp(0.2 + 0.75 * heat + 0.55 * (patches - 0.5) + 0.5 * (crust.y - 0.5) - 0.9 * cold, 0.0, 1.0);
    // Seams of it lie open, the wider the hotter it is.
    let fine = 1.0 - smoothstep(5.0, 22.0, footprint);
    let open = mix(0.03, 0.62, hot * hot);
    let soft = max(0.05, footprint / 30.0);
    let bare = mix(smoothstep(0.1, 0.8, hot), 1.0 - smoothstep(open - soft, open + soft, crust.x), fine);
    let melt = lava_glow(0.56 + 0.3 * hot + 0.3 * (crust.y - 0.5));
    let halo = exp(-max(crust.x - open, 0.0) / 0.12) * fine;
    // Its crust lies in folds, drawn up where it goes slower, and catches the
    // light.
    let bow = 110.0 * (patches - 0.5) + 26.0 * crust.y;
    let fold = sin((down + bow) * (TAU / WAVE_PERIOD) * 850.0) * (1.0 - smoothstep(1.0, 4.0, footprint));
    let grain = tiled_noise(at + vec2(0.0, down), 1700.0) - 0.5;
    let out = normalize(slope + 1e-4);
    let rough = vec2(crust.y - 0.5, patches - 0.5) * 0.9 * fine + out * 0.3 * fold + grain * 0.7 * fine;
    let n = normalize(vec3(rough.x - slope.x, 1.0, rough.y - slope.y));
    let key = max(dot(n, normalize(vec3(0.55, 0.6, 0.35))), 0.0);
    let skin = vec3(0.05, 0.036, 0.033) * (0.15 + 1.4 * key * key) * (0.8 + 0.8 * grain)
        + lava_glow(0.05 + 0.2 * hot + 0.3 * halo + 0.05 * fold * hot);
    return mix(skin, melt, bare);
}

// Rock by the lava sea, `lit` (before fog) at camera-relative `rel`, as
// the lava laps over it: under it up to where it reaches now, and still
// glowing from it for a little above. Streamed terrain only (`side` 1).
fn lapped(lit: vec3<f32>, rel: vec3<f32>, side: f32, footprint: f32) -> vec3<f32> {
    let above = rel.y - g.shore.z;
    if side < 0.5 || g.realm.y == 0.0 || above > LAVA_REACH + 8.0 || above < -LAVA_REACH - 6.0 {
        return lit;
    }
    let near = lava_shore(rel.xz).x * (1.0 - smoothstep(0.5 * g.lod_fade.x, g.lod_fade.x, length(rel)));
    if near <= 0.0 {
        return lit;
    }
    let depth = lava_rise(rel.xz) - above;
    let film = smoothstep(-0.25, 0.25, depth) * near;
    // Lit by it from below, and hot where it's just been.
    let lick = exp(min(depth, 0.0) / 3.0) * near;
    var c = lit + vec3(0.55, 0.09, 0.008) * lick;
    if film > 0.0 {
        c = mix(c, lava_surface(rel, 0.0, footprint), film);
        shaded *= 1.0 - film;
    }
    return c;
}

// The glow of a half-molten rock, from its flat colour `base`: heat moves
// slowly about in it.
fn smoulder(base: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let t = 6.4 * g.water.x;
    let xz = rel.xz + g.water.yz + rel.y + g.refract.y;
    let heat = 0.6 * tiled_noise(xz + vec2(t, 0.0), 71.0) + 0.4 * tiled_noise(xz - vec2(0.0, 2.0 * t), 190.0);
    return mix(base, lava_glow(mix(0.4, 0.74, smoothstep(0.2, 0.85, heat))), 0.8);
}

// Seconds till lava that went cold is dark (cooling.rs).
const COOLS = 30.0;

// What rock glows that was lava till `hardened` (`Cooled::stamp`): less and
// less, and longest in the cracks of its crust.
fn still_hot(hardened: u32, rel: vec3<f32>) -> vec3<f32> {
    var age = g.water.x - f32(hardened - 1u) / 8.0;
    age = max(select(age, age + CLOCK, age < -0.5 * CLOCK), 0.0);
    if age >= COOLS {
        return vec3(0.0);
    }
    let xz = rel.xz + g.water.yz + 0.7 * (rel.y + g.refract.y);
    // (Not all of it as fast.)
    let cold = clamp(age / COOLS * mix(1.3, 0.9, tiled_noise(xz, 130.0)), 0.0, 1.0);
    let seam = plates(xz, 420.0).x;
    let crack = 1.0 - smoothstep(0.02, 0.3 - 0.2 * cold, seam);
    // (It had its crust already as it ran.)
    let skin = 0.4 * exp(-4.0 * cold);
    let heat = mix(skin, max(0.86 - 0.5 * cold, skin), crack);
    return lava_glow(heat) * (1.0 - smoothstep(0.7, 1.0, cold));
}
