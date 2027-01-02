// How many layers of glass there are, one behind the other: counted for
// every few pixels, by how far behind the nearest they are.

// How many pixels across one place they're counted for is (`PART` in
// renderer/deep_glass.rs).
const LAYERS_PART = 4;
// What one layer adds to a count, which is a byte.
const ONE_LAYER = 1.0 / 255.0;
// The steps layers are told apart by. The first is `LAYERS_FROM` units deep
// (less than lies from one plate to the next but one), and each goes
// `LAYERS_GROW` times as far as the last: a row of evenly spaced panes isn't
// drawn much further than it has to be. What's past them all, some 44 m
// behind the nearest, isn't told apart.
const LAYER_STEPS = 16;
const LAYERS_FROM = 4.0;
const LAYERS_GROW = 1.65;

// How far behind the nearest glass step `k` ends.
fn layers_to(k: i32) -> f32 {
    return LAYERS_FROM * pow(LAYERS_GROW, f32(k));
}

// Which step is this far behind it.
fn layer_step(behind: f32) -> i32 {
    let k = ceil(log2(max(behind, 1e-3) / LAYERS_FROM) / log2(LAYERS_GROW));
    return clamp(i32(k), 0, LAYER_STEPS - 1);
}

// The pixel in the middle of those that `place` stands for.
fn counted_at(place: vec2<i32>) -> vec2<i32> {
    return min(place * LAYERS_PART + LAYERS_PART / 2, vec2<i32>(g.screen.xy) - 1);
}

struct Counted {
    @location(0) a: vec4<f32>,
    @location(1) b: vec4<f32>,
    @location(2) c: vec4<f32>,
    @location(3) d: vec4<f32>,
};

// One more at `clip`, in its step.
fn counted(clip: vec4<f32>) -> Counted {
    let near = textureLoad(glass_depth, counted_at(vec2<i32>(clip.xy)), 0);
    let k = layer_step(view_depth(clip.z) - view_depth(near));
    let own = select(vec4(0.0), vec4(ONE_LAYER), vec4(k & 3) == vec4(0, 1, 2, 3));
    let none = vec4(0.0);
    let picture = k >> 2u;
    return Counted(
        select(none, own, picture == 0),
        select(none, own, picture == 1),
        select(none, own, picture == 2),
        select(none, own, picture == 3),
    );
}
