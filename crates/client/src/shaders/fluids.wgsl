// The faces that are fluid (water, lava, aether): how they look, for
// terrain.wgsl, which this goes with, and the passes that draw them.
//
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

// Which way (x and z) the open edge lies that top `in` is nearest to.
fn nearest_open_edge(in: VsOut) -> vec2<f32> {
    let x = vec2(open_edge_distance(in, 1u), open_edge_distance(in, 2u));
    let y = vec2(open_edge_distance(in, 4u), open_edge_distance(in, 8u));
    if min(x.x, x.y) < min(y.x, y.y) {
        return in.tu.xz * select(1.0, -1.0, x.x < x.y);
    }
    return in.tv.xz * select(1.0, -1.0, y.x < y.y);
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
fn fs_water(sent: Sent, @builtin(front_facing) front: bool) -> WaterOut {
    let in = whole(sent);
    // (Derivatives need uniform control flow: before any branch.)
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    if hidden(in.clip) {
        discard;
    }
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
    // And from in an aquarium one looks out through its panes.
    let stands = in.face_edges_colour.x != 2u && (in.under & 0x4000u) != 0u;
    if blended_out(in.side, in.rel, in.clip.xy) || ((past || stands) && !front) || in_hull(in.rel) {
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

// White water running fast at `rel`, drawn out along the way it runs, so that
// one sees where it goes: the mean of some noise along the line it takes there
// and on from there, bends and all, with more of the weight moving along that.
// (Moved as `carried` does it, it would be torn apart in a whirl, whose way
// changes within a few studs.)
// (With a funnel's whirl filling the view the water takes the GPU 0.47 ms, and
// 0.18 when less of it was wet and none drawn out: RX 7900 XTX, 720p.)
fn drawn_out(rel: vec2<f32>, footprint: f32) -> f32 {
    // (The steps are shorter than the noise is coarse, or it isn't drawn out.)
    const GRAIN = 0.19;
    const FAR = 8;
    const STEP = 5.0;
    // How far it is from one of the heaviest parts to the next, and how many
    // go by a second.
    const WAVE = 70.0;
    const RATE = 2.1;
    let wrapped = g.water.yz;
    let moved = TAU * fract(RATE * g.water.x);
    var sum = foam_noise((rel + wrapped) * GRAIN) * (1.0 + cos(moved));
    var of_ = 1.0 + cos(moved);
    let here = current_at(rel).xy;
    for (var side = -1.0; side <= 1.0; side += 2.0) {
        var p = rel;
        var v = here;
        for (var k = 1; k <= FAR; k++) {
            // (Its points are far apart next to a step: every second does.)
            if k % 2 == 1 && k > 1 {
                v = current_at(p).xy;
            }
            p += v * (side * STEP / max(length(v), 1.0));
            let at = side * STEP * f32(k);
            let much = (1.0 - f32(k) / f32(FAR + 1)) * (1.0 + cos(TAU * at / WAVE - moved));
            sum += foam_noise((p + wrapped) * GRAIN) * much;
            of_ += much;
        }
    }
    return smoothstep(0.43, 0.64, sum / max(of_, 0.1)) * (1.0 - 0.5 * smoothstep(4.0, 20.0, footprint));
}

// Lava: a sea or pool of it (`lava_surface`), or a fall, drawn out and
// hotter as it runs down. `contact`: 1 right against rock, to 0.
fn lava(in: VsOut, contact: f32, footprint: f32) -> vec4<f32> {
    if in.face_edges_colour.x == 2u {
        // What has run there creeps on, by how it slopes and how hot it is; a
        // pool of it at rest looks as any does.
        var creeps = 0.0;
        if (in.under >> 16u) != 0u {
            creeps = smoothstep(0.0, 0.5, length(in.waters.zw) + 2.0 * in.at.z);
            creeps = max(creeps, f32((in.under >> 12u) & 1u));
        }
        var c = vec3(0.0);
        if creeps < 1.0 {
            c = lava_surface(in.rel, contact, footprint);
        }
        if creeps > 0.0 {
            c = mix(c, lava_creeps(in.rel, in.waters.zw, in.at.z, in.at.x, footprint), creeps);
        }
        return vec4(fogged_glow(c, in.rel), 1.0);
    }
    // (The low sides of what creeps are crust.)
    let up = select(in.size.y, in.size.x, abs(in.tu.y) > 0.5) * in.scale;
    if in.face_edges_colour.x != 3u && up <= 14.0 {
        return vec4(fogged_glow(lava_creeps(in.rel, -3.0 * in.normal.xz, 0.1, 0.6, footprint), in.rel), 1.0);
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
    return fogged(mix(sea, 0.9 * foam_light(), w.foam), rel);
}

// Far terrain's water again, over itself, with what it reflects of the
// scene (which is only there to read once the rest is drawn).
@fragment
fn fs_far_water(sent: Sent) -> WaterOut {
    let in = whole(sent);
    let footprint = max(length(fwidth(in.rel.xz)), 1e-3);
    if hidden(in.clip) || blended_out(in.side, in.rel, in.clip.xy) {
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

// The clouds as they're seen from under flat water (`fs_main` in clouds.wgsl,
// smoothed): light added, and what's let through.
@group(3) @binding(4) var clouds_out: texture_2d<f32>;

// Those along `out`, a way out of the water: where on screen flat water shows
// that, between the four pixels round it.
fn clouds_along(out: vec3<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(clouds_out));
    let c = g.view_proj * vec4(refract(out, vec3(0.0, -1.0, 0.0), 1.0 / 1.33), 0.0);
    let uv = clamp(vec2(c.x, -c.y) / max(c.w, 1e-3) * 0.5 + 0.5, vec2(0.0), vec2(1.0));
    let p = uv * size - 0.5;
    let base = vec2<i32>(floor(p));
    let f = p - floor(p);
    let last = vec2<i32>(size) - 1;
    var rows: array<vec4<f32>, 2>;
    for (var j = 0; j < 2; j++) {
        let a = textureLoad(clouds_out, clamp(base + vec2(0, j), vec2(0), last), 0);
        let b = textureLoad(clouds_out, clamp(base + vec2(1, j), vec2(0), last), 0);
        rows[j] = mix(a, b, f.x);
    }
    return mix(rows[0], rows[1], f.y);
}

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
    var under = haze_colour(in.rel) * mix(1.0, 0.45, clamp(-mirror.y, 0.0, 1.0));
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
        over = open_here * dusky(g.over.rgb * mix(vec3(1.25), vec3(0.8, 0.9, 1.1), sqrt(up)), out);
        // The sun, dancing.
        let lit = max(dot(out, normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0))), 0.0);
        over += open_here * vec3(1.0, 0.95, 0.85) * length(g.sun.xyz) * (6.0 * pow(lit, 900.0) + 0.5 * pow(lit, 30.0));
        if g.refract.w > 0.5 && out.y > 0.0 {
            let cloud = clouds_along(out);
            over = over * cloud.a + open_here * cloud.rgb;
        }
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

// The top of some water as the wind, its current, rain and what disturbs it
// have it: which way it faces, how churned up it is, and how far it's
// falling rather than lying there, 0 to 1.
struct Ruffled {
    n: vec3<f32>,
    churn: f32,
    fall: f32,
}

// `xz`: where that is in wrapped world units.
fn ruffled(in: VsOut, xz: vec2<f32>, footprint: f32) -> Ruffled {
    // On a river, its current here, foam by falls and its spring.
    let flows = f32(in.under >> 16u);
    let cur = current_at(in.rel.xz) * flows;
    let flow = cur.xy;
    let speed = length(flow);
    var churn = 0.0;
    var fall = 0.0;
    // Faster than any river, and the streaks it's drawn in then.
    let swift = smoothstep(90.0, 160.0, speed);
    var streaked = 0.0;
    if swift > 0.0 {
        streaked = drawn_out(in.rel.xz, footprint);
    }
    // Wakes and splashes: their slope made more of (they're long and
    // low next to the small waves), and foam on their highest crests.
    let wake = waves_at(in.rel.xz);
    var s = ripple_slope(in.rel.xz) + in.waters.x * swell_slope(in.rel.xz) + wake.zw * 4.0;
    churn = 0.9 * smoothstep(0.4, 2.0, wake.x)
        * smoothstep(0.1, 0.6, sin(0.31 * xz.x + 1.3 * sin(0.17 * xz.y)) * sin(0.23 * xz.y + 1.1 * sin(0.19 * xz.x)) * 0.5 + 0.5);
    if flows > 0.0 {
        // The waves and foam carried downstream, at two set speeds
        // blended by the current's. Not at the current's own: where
        // that changes along the river, a pattern moved by it is
        // squeezed and stretched, and seems to run back upstream.
        // Their own motion, whichever way each wave goes, is slowed
        // so it doesn't outrun the river. A stand has the still waves.
        let runs = smoothstep(0.0, 15.0, speed);
        let dir = flow / max(speed, 1e-3);
        var river = carried(xz, dir * 100.0, 1.2, footprint);
        if speed < 100.0 {
            let slow = carried(xz, dir * 35.0, 2.4, footprint);
            river = mix(slow, river, smoothstep(35.0, 100.0, speed));
        }
        s += mix(wave_slope(xz, g.water.x, footprint) * in.waters.y, river.xy * (1.0 + speed / 60.0), runs);
        let froth = river.z * runs;
        // More of it the faster it runs, and below and above falls.
        let amount = max(smoothstep(40.0, 120.0, speed) * 0.6, cur.z * 0.9);
        let blobs = smoothstep(1.0 - amount, 1.15 - 0.5 * amount, froth) * 0.9;
        churn = max(churn, mix(blobs, streaked * 0.8, swift));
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
        let open = smoothstep(0.8, 0.98, light_at(lying_still(in), vec3(0.0, 1.0, 0.0), in.origin, in.part).x);
        s += drop_rings(xz, footprint) * g.weather.y * (1.0 - g.weather.z) * open * 0.45;
    }
    // Running down steeply it falls: white, streaked as a wall of it is.
    let steep = length(in.waters.zw);
    if steep > 0.05 || in.at.x > 0.0 {
        // (As far along as down: by its height alone, what's nearly level would be
        // white and clear by turns, all of it at once.)
        // (Where it's level yet, it goes the way it runs.)
        let up = select(-flow, in.waters.zw, steep > 0.05);
        let down = in.rel.y + g.refract.y + sign(up) * xz + 140.0 * g.water.x;
        fall = smoothstep(0.0, 0.8, in.at.x);
        // (Streaked the way it slopes: down x, they lie beside one another
        // along z.)
        let along = up.x * up.x / max(dot(up, up), 1e-4);
        // (Running down a bowl it's streaked the way it goes round that.)
        let runs_on = swift * (1.0 - smoothstep(1.2, 2.5, steep));
        let streaks = mix(mix(falling(xz.x, down.y), falling(xz.y, down.x), along), streaked, runs_on);
        churn = max(churn, fall * streaks);
        // (Too broken up to shine: the studs it's made of would show.)
        // (Levels are whole units: one of them down a stud is next to none, and
        // mustn't shine like a facet.)
        let tilt = smoothstep(0.05, 0.3, steep) * min(1.0, 0.6 / max(steep, 0.1));
        s = s * (1.0 - 0.7 * fall) + in.waters.zw * tilt * (1.0 - 0.7 * fall);
    }
    let n = normalize(vec3(-s.x, 1.0, -s.y));
    // Going white towards the lip of a fall (a top's open edges are
    // where it drops away), so it meets the white water below
    // without a line.
    // On a river, only as far as it really falls there: running down
    // a slope a plate at a time, every step has such an edge.
    var lip = 1.0 - smoothstep(0.0, 14.0, open_edge_distance(in, 15u));
    lip *= mix(1.0, 0.25 + 0.75 * cur.z, flows);
    if lip > 0.0 {
        var froth = 0.0;
        if speed > 1.0 {
            froth = carried(xz, flow / speed * 60.0, 1.6, footprint).z * 0.5 + 0.5;
        } else {
            froth = foam_noise(xz * 0.2 + vec2(0.0, 1.5 * g.water.x)) * 0.5 + 0.5;
        }
        // (Coming down already, it has the streaks of the fall below by then.)
        let out = nearest_open_edge(in);
        let across = select(xz.x, xz.y, abs(out.x) > 0.5);
        let down = in.rel.y + g.refract.y - dot(out, xz) + 140.0 * g.water.x;
        churn = mix(max(churn, lip * lip * froth), falling(across, down), lip * fall);
    }
    // Where it has just come: white at its front, breaking up into lace.
    churn = max(churn, lace(xz, in.at.z * (2.0 - in.at.z), footprint));
    return Ruffled(n, churn, fall);
}

// Where that bit of water is when the sea lies still, which is what its light
// is worked out for: in a trough it would be as dark as deep down.
fn lying_still(in: VsOut) -> vec3<f32> {
    return in.rel - vec3(0.0, in.at.y, 0.0);
}

// How much water (units) one looks through at most from the side, through
// glass: how thick it is there isn't known.
const AQUARIUM = 140.0;

// The same where it's known to be thin: a sheet that runs or falls, with the
// land far below behind it.
const SHEET = 24.0;

// How strongly lamps glint in it.
const LAMP_GLINT = 0.5;

// How much its ripples gather and spread the light of lamps on what's under it,
// and how deep that reaches (units).
const GATHERS = 2.2;
const GATHERS_TO = 30.0;

// `footprint`: units a pixel covers here (`fwidth`, taken before any
// branch).
fn water(in: VsOut, front: bool, footprint: f32) -> vec4<f32> {
    let base = colours[in.face_edges_colour.z].rgb;
    let to_eye = normalize(-in.rel);
    var n = in.normal;
    let xz = in.rel.xz + g.water.yz;
    // How churned up it is: foam on fast water, by falls and down them.
    var churn = 0.0;
    var wall = false;
    // Behind a pane of glass (`STANDS` in mesh/side.rs) it stands still.
    let stands = in.face_edges_colour.x != 2u && in.face_edges_colour.x != 3u && (in.under & 0x4000u) != 0u;
    // (`thin` in `Quad::slope`, mesh/water.rs.)
    let sheet = in.face_edges_colour.x == 2u && (in.under >> 16u) != 0u && (in.under & 0x1000u) != 0u;
    // How far it's falling rather than lying there, 0 to 1.
    var fall = 0.0;
    // Waves on top faces only; walls of water stay flat.
    if in.face_edges_colour.x == 2u {
        let top = ruffled(in, xz, footprint);
        n = top.n;
        churn = top.churn;
        fall = top.fall;
    } else if stands {
        wall = true;
    } else if in.face_edges_colour.x != 3u {
        // A wall of water facing the open is falling: white water,
        // streaks of it running down.
        wall = true;
        // (Across it and down as on the sheet that comes over the edge above it,
        // so they go on from there.)
        let across = select(xz.x, xz.y, abs(in.normal.x) > 0.5);
        let down = in.rel.y + g.refract.y - dot(in.normal.xz, xz) + 140.0 * g.water.x;
        churn = falling(across, down);
        fall = 1.0;
        // A low one is only the edge of a film or a step, not a fall.
        let tall = select(in.size.y, in.size.x, abs(in.tu.y) > 0.5);
        churn *= smoothstep(1.5, 6.0, tall);
    }
    // Water has no corners: where a face meets no more water (an edge
    // the mesher marked open), it curves round over `ROUND` units, half
    // way on each face, so a top and the wall below it share their normal
    // where they meet. (Against glass it's as flat as that.)
    if !stands {
        n = round_edges(n, in);
    }
    if !front && wall {
        n = -n;
    }
    // From under water its foam is a bright patch of bubbles in the surface, and
    // what falls in there a part of that, or it would be a bar of light.
    if !front && g.water.w > 0.5 && !stands {
        let lit = light_at(lying_still(in), vec3(0.0, 1.0, 0.0), in.origin, in.part);
        let under = from_under(in, select(n, vec3(0.0, 1.0, 0.0), wall), to_eye);
        let bubbles = vec3(0.65, 0.83, 0.86) * (foam_light() * open_here + glow_of(lit));
        return vec4(mix(under, fogged(bubbles, in.rel), 0.5 * churn), 1.0);
    }
    // Seen from underneath (falling water looks the same from behind).
    if !front && !wall {
        // (What's lit from over it shows through: where it runs close over
        // rock there's no light under it at all.)
        let there = max(light_at(lying_still(in), vec3(0.0, -1.0, 0.0), in.origin, in.part),
            light_at(lying_still(in), vec3(0.0, 1.0, 0.0), in.origin, in.part));
        let lit = base * ((0.3 + 0.5 * g.sun.w) * open_here + glow_of(there) + hand_lights(in.rel, vec3(0.0, -1.0, 0.0), vec3(0.0, -1.0, 0.0)));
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
    // One sees the land through an aquarium, however far off it is.
    if stands {
        thick = min(thick, AQUARIUM);
    } else if wall || sheet {
        thick = min(thick, SHEET);
    } else {
        // (And the steeper it comes down, the less it's a pool.)
        thick = min(thick, SHEET / max(fall, 1e-4));
    }
    // Where far terrain takes over, its water lies just behind this: that's
    // not a shore, but the same deep water.
    let far = nearly_far(in.rel) > 0.95;
    if far && !stands && thick < 6.0 + 0.012 * dist {
        thick = 1e5;
    }
    // And short of there it's harder and harder to see into, so there's no
    // ring where that ends.
    let through = min(exp(-thick / WATER_CLEAR), SHALLOW) * (1.0 - nearly_far(in.rel));

    // The sky reflected, more of it towards grazing angles, and the sun.
    let rough = select(0.0, unseen_waves(xz, footprint, in.waters.y), in.face_edges_colour.x == 2u);
    let cos_v = clamp(dot(n, to_eye) + rough, 0.0, 1.0);
    let lit = light_at(lying_still(in), vec3(0.0, 1.0, 0.0), in.origin, in.part);
    // (Away from the sky there's none of it to reflect, but what's about,
    // which is as dark or light as what's seen through the water.)
    let fresnel = (0.02 + 0.98 * pow(1.0 - cos_v, 5.0)) * (1.0 - select(0.85 * fall, 0.0, wall)) * lit.x;
    let refl = normalize(reflect(-to_eye, n) + vec3(0.0, rough, 0.0));
    var reflected = sky_along(refl);
    // And the land and what stands on it, where they're on screen (not
    // where so little's reflected that it wouldn't show).
    let fog = haze(in.rel);
    if g.refract.x > 0.5 && !wall && fresnel * (1.0 - fog) > 0.025 {
        let seen = reflected_scene(in.rel, mirrored(to_eye, n));
        reflected = mix(reflected, seen.rgb, seen.a);
    }
    let sunlit = sunlight(in.rel, vec3(0.0, 1.0, 0.0));
    let sun_dir = normalize(g.sun.xyz + vec3(0.0, 1e-4, 0.0));
    let sun_strength = length(g.sun.xyz);
    let glint = sun_on_water(refl, xz, footprint) * sunlit;

    // Lamps in it: what they light all round, more of it at a slant, and their
    // own glint off the ripples. Where there's no sky nothing else would show
    // that it moves.
    var lamps = vec3(0.0);
    if !wall && lit.y + lit.z + lit.w > 0.0 {
        let much = (0.02 + 0.98 * pow(1.0 - cos_v, 5.0)) * (1.0 - lit.x);
        lamps = glow_of(lit) * much * 0.6;
        let sure = length(round_lamps);
        if sure > 0.01 {
            let to = max(dot(reflect(-to_eye, n), round_lamps / sure), 0.0);
            lamps += glow_of(lit) * sure * (1.0 - lit.x) * LAMP_GLINT * pow(to, 60.0);
        }
    }

    // Light scattered back out of the water, and foam where it meets the
    // shore.
    // In a cave, only what light reaches it.
    let glow = glow_of(lit) + hand_lights(in.rel, n, vec3(0.0, 1.0, 0.0));
    let light = (g.sun.w * 1.5 + max(sun_dir.y, 0.0) * sun_strength * sunlit) * lit.x * lit.x + DARK * open_here + dot(glow, vec3(0.33));
    let deep = water_deep() * light;
    // A thin line of it where the water meets what's in it (the sea's
    // swash draws its own up the beach, `swash`).
    let foam = max((1.0 - smoothstep(0.0, 1.5, thick))
        * (0.35 + 0.25 * sin(0.4 * (in.rel.x + g.water.y) + 0.3 * (in.rel.z + g.water.z) + 2.0 * g.water.x)), churn);
    // (As white as what's round it: by lamps most of that is off the walls.)
    let foam_colour = 0.9 * (foam_light() * open_here + glow + BOUNCE * round_glow);

    if g.refract.x > 0.5 {
        // What's behind, bent, absorbed and filled in by the water's own
        // light.
        water_keep = (1.0 - fresnel) * (1.0 - foam * mix(0.6, 0.95, fall)) * (1.0 - fog);
        // (By the sky its shine shows its ripples. By lamps alone a thin sheet
        // would be as good as not there.)
        var gathered = 1.0;
        if !wall {
            let slope = (n.x + n.z) / max(n.y, 0.3);
            gathered += clamp(GATHERS * slope, -0.35, 0.6) * exp(-thick / GATHERS_TO) * (1.0 - lit.x);
        }
        let scene = textureLoad(scene_colour, spx, 0).rgb * gathered;
        var body = scene * through + deep * (1.0 - through);
        body = mix(body, foam_colour, foam * mix(0.6, 0.95, fall));
        let rgb = body * (1.0 - fresnel) + reflected * fresnel + glint * lit.x + lamps;
        return vec4(mix(rgb, haze_colour(in.rel), fog), 1.0);
    }

    // Without the scene: blend over it, premultiplied, always a little
    // blue even where it's shallow.
    let foamy = foam * mix(0.6, 0.95, fall);
    let cover = max(max(1.0 - dot(through, vec3(1.0 / 3.0)), 0.18), foamy);
    let own = mix(mix(deep, base * 0.5 * light, 0.5), foam_colour, foamy);
    let rgb = own * cover * (1.0 - fresnel) + reflected * fresnel + glint * lit.x + lamps;
    let alpha = 1.0 - (1.0 - cover) * (1.0 - fresnel);
    water_keep = (1.0 - alpha) * (1.0 - fog);
    return vec4(mix(rgb, haze_colour(in.rel) * alpha, fog), alpha);
}
