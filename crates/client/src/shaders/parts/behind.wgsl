// What's behind something see-through: the scene drawn before it, bent,
// mirrored, or seen through water.

// How far (units) red, green and blue light get through the water before
// most of it is gone.
const WATER_CLEAR = vec3(45.0, 110.0, 170.0);

// How far (units along the view ray) the nearest water surface is at
// each pixel, and how much of what's behind it it lets show besides what
// the water takes out (the water pass writes them; far, and all, where
// there's none).
@group(3) @binding(2) var water_near: texture_2d<f32>;

// The scene as it was before what's see-through (water, glass) was drawn.
@group(3) @binding(1) var scene_colour: texture_2d<f32>;
// And how deep.
@group(3) @binding(0) var scene_depth: texture_depth_2d;
// How deep the nearest glass is.
@group(3) @binding(3) var glass_depth: texture_depth_2d;

// How much of glass at camera-relative `rel`, drawn at pixel `pix`, shows
// through the water in front of it (glass is drawn after the water, so
// the water can't tint it): all of it if none is.
fn through_water(rel: vec3<f32>, pix: vec2<f32>) -> f32 {
    let near = textureLoad(water_near, vec2<i32>(pix), 0).rg;
    let thick = length(rel) - near.x;
    if thick <= 0.0 {
        return 1.0;
    }
    let t = min(exp(-thick / WATER_CLEAR), SHALLOW);
    return (t.x + t.y + t.z) / 3.0 * max(near.y, 0.0);
}

// The most light even the shallowest water lets through, so a puddle a
// unit deep still looks like water, not a pane of glass.
const SHALLOW = vec3(0.72, 0.84, 0.88);

// Where on the screen (pixels) camera-relative `rel` is, kept on it.
fn pixel_of(rel: vec3<f32>) -> vec2<i32> {
    let c = g.view_proj * vec4(rel, 1.0);
    let uv = clamp(vec2(c.x, -c.y) / max(c.w, 1.0) * 0.5 + 0.5, vec2(0.0), vec2(0.9999));
    return vec2<i32>(uv * g.screen.xy);
}

// The way to look for what's reflected towards `to_eye` by water facing
// `n`: as if its waves were lower than they are, so the shore's reflection
// wavers but holds together, rather than breaking into specks.
fn mirrored(to_eye: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let d = reflect(-to_eye, normalize(vec3(n.x * 0.22, n.y, n.z * 0.22)));
    // Never into the water itself.
    return normalize(vec3(d.x, max(d.y, 0.004), d.z));
}

// What the reflected ray `dir` from camera-relative `rel` meets of the
// scene drawn so far: its colour, and how much to believe it (0 where it
// leaves the screen, meets only sky, or goes behind something). Marched in
// longer and longer steps, then narrowed down. (All pixels step alike:
// starting each somewhere else speckles the edges of what's reflected.)
const SSR_STEPS = 28;
// Without fine detail.
const FEW_SSR_STEPS = 12;

fn reflected_scene(rel: vec3<f32>, d: vec3<f32>) -> vec4<f32> {
    let dist = length(rel);
    let start = 3.0 + dist * 0.004;
    // Out to well past what's in view from here.
    let steps = select(SSR_STEPS, FEW_SSR_STEPS, cheaply());
    let grow = pow((4000.0 + dist * 6.0) / start, 1.0 / f32(steps));
    var t = start;
    var before = 0.0;
    // How far off what's drawn at the last step is.
    var drawn = SSR_SKY;
    // (Along a line it's a line in clip space, too.)
    let from_ = g.view_proj * vec4(rel, 1.0);
    let along = g.view_proj * vec4(d, 0.0);
    for (var i = 0; i < steps; i++) {
        let at = ssr_look(from_ + along * t);
        if at.x < 0.0 {
            return vec4(0.0);
        }
        // How far behind what's drawn there the ray has got.
        var met = at.z > 0.0;
        // Further off now than what it was in front of: it may have gone
        // in behind that and be past its edge already, so look between.
        let depth = at.z + at.w;
        if met || (at.w > depth && depth > drawn) {
            var lo = before;
            var hi = t;
            var uv = at.xy;
            var behind = at.z;
            for (var k = 0; k < 6; k++) {
                let mid = (lo + hi) * 0.5;
                let m = ssr_look(from_ + along * mid);
                if m.z > 0.0 {
                    met = true;
                    hi = mid;
                    uv = m.xy;
                    behind = m.z;
                } else if !met && m.w > depth {
                    // Past the edge.
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            // Passing far behind something near isn't meeting it.
            if met && behind < 12.0 + (hi - lo) * 2.0 + hi * 0.04 {
                let edge = min(min(uv.x, 1.0 - uv.x) * 8.0, min(uv.y, 1.0 - uv.y) * 12.0);
                let c = textureLoad(scene_colour, vec2<i32>(uv * g.screen.xy), 0).rgb;
                return vec4(c, clamp(edge, 0.0, 1.0));
            }
        }
        before = t;
        drawn = at.w;
        t *= grow;
    }
    return vec4(0.0);
}

// As far off as sky counts.
const SSR_SKY = 1e7;

// Where on screen (0 to 1) what's at `c` in clip space is, and how far (units of
// view depth) it's behind what's drawn there, and how far off that is; x
// under 0 off the screen.
fn ssr_look(c: vec4<f32>) -> vec4<f32> {
    if c.w <= 1.0 {
        return vec4(-1.0);
    }
    let uv = vec2(c.x, -c.y) / c.w * 0.5 + 0.5;
    if any(uv <= vec2(0.0)) || any(uv >= vec2(1.0)) {
        return vec4(-1.0);
    }
    let z = textureLoad(scene_depth, vec2<i32>(uv * g.screen.xy), 0);
    if z <= 0.0 {
        return vec4(uv, c.w - SSR_SKY, SSR_SKY);
    }
    let far = view_depth(z);
    return vec4(uv, c.w - far, far);
}

// Whether what's drawn at `clip` is the nearest glass there. Glass behind
// other glass is drawn first, not bending anything; the nearest then bends
// all there is behind it, that glass too.
fn nearest_glass(clip: vec4<f32>) -> bool {
    return clip.z * 1.0005 >= textureLoad(glass_depth, vec2<i32>(clip.xy), 0);
}

// How far behind `rel` the scene is, and how much of it the water in front
// of that lets through (the scene's as it is without any).
fn scene_beyond(rel: vec3<f32>, pix: vec2<f32>) -> vec2<f32> {
    let dist = length(rel);
    let z = textureLoad(scene_depth, vec2<i32>(pix), 0);
    let end = min(view_depth(z) * dist / (g.view_proj * vec4(rel, 1.0)).w, 1e5);
    return vec2(max(end - dist, 0.0), through_water(rel / max(dist, 1e-3) * end, pix));
}

// What's behind a see-through face, bent by it, over what's there straight
// on (which is what's been drawn). It's `deep` behind.
fn bent_scene(rel: vec3<f32>, n: vec3<f32>, deep: f32, pix: vec2<f32>) -> vec3<f32> {
    let view = normalize(rel);
    let bent = refract(view, n, 0.75);
    let own = vec2<i32>(pix);
    let shift = pixel_of(rel + bent * deep) - pixel_of(rel + view * deep);
    let to = clamp(own + shift, vec2(0), vec2<i32>(g.screen.xy) - 1);
    // (Not what's in front of it.)
    let far = textureLoad(scene_depth, to, 0);
    if far > 0.0 && view_depth(far) <= (g.view_proj * vec4(rel, 1.0)).w {
        return vec3(0.0);
    }
    return textureLoad(scene_colour, to, 0).rgb - textureLoad(scene_colour, own, 0).rgb;
}

// Whether what's solid hides a surface at `clip`. The GPU tests that too, but
// only once it's shaded, where the shader has a `discard`.
fn hidden(clip: vec4<f32>) -> bool {
    return clip.z * 1.00001 < textureLoad(scene_depth, vec2<i32>(clip.xy), 0);
}
