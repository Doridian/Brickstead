// The finished picture without its jagged edges, before text and menus come
// on it, and that stretched to the window where it was drawn smaller.
// (`smooth.rs`.)
//
// Smoothing is after SMAA (Jimenez et al. 2012): first where colours change
// from pixel to pixel (`fs_edges`), then for each such edge how far it runs
// and which way it turns at its ends, so where the line it stands for goes
// and how much of the pixels beside it that covers (`fs_cover`), and then
// they're mixed by that (`fs_mix`). How much is covered is reckoned here,
// where SMAA looks it up in a picture.

// (As post.rs lays it out.)
@group(0) @binding(0) var from_tex: texture_2d<f32>;
@group(0) @binding(3) var cover_tex: texture_2d<f32>;

struct Screen {
    @builtin(position) at: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4(uv * 2.0 - 1.0, 0.0, 1.0), vec2(uv.x, 1.0 - uv.y));
}

fn within(p: vec2<i32>) -> vec2<i32> {
    return clamp(p, vec2(0), vec2<i32>(textureDimensions(from_tex)) - 1);
}

// A colour about as the eye tells its shades apart.
fn seen(p: vec2<i32>) -> vec3<f32> {
    return sqrt(max(textureLoad(from_tex, within(p), 0).rgb, vec3(0.0)));
}

fn grey(c: vec3<f32>) -> f32 {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

fn apart(a: vec3<f32>, b: vec3<f32>) -> f32 {
    let d = abs(a - b);
    return max(d.r, max(d.g, d.b));
}

// How far apart two colours are for there to be an edge, and how many times
// as far others close by may be for it to count beside them.
const EDGE = 0.07;
const BESIDE = 2.0;

// Whether there's an edge at the pixel's left (red) and top (green).
@fragment
fn fs_edges(in: Screen) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.at.xy);
    let c = seen(p);
    let left = seen(p - vec2(1, 0));
    let top = seen(p - vec2(0, 1));
    let d = vec2(apart(c, left), apart(c, top));
    var e = step(vec2(EDGE), d);
    if e.x + e.y == 0.0 {
        return vec4(0.0);
    }
    let right = apart(c, seen(p + vec2(1, 0)));
    let below = apart(c, seen(p + vec2(0, 1)));
    let left2 = apart(left, seen(p - vec2(2, 0)));
    let top2 = apart(top, seen(p - vec2(0, 2)));
    let most = max(max(max(d.x, d.y), max(right, below)), max(left2, top2));
    e *= step(vec2(most), BESIDE * d);
    return vec4(e, 0.0, 0.0);
}

// How far an edge is followed either way, in pixels.
const FAR = 24;

// Whether there are edges at `p`, its left and its top; `turned`, for an
// edge that runs down rather than across, with x and y the other way round.
fn edges(p: vec2<i32>, turned: bool) -> vec2<f32> {
    let e = textureLoad(from_tex, within(select(p, p.yx, turned)), 0).rg;
    return select(e, e.yx, turned);
}

// Which way the line goes at an end of an edge, `p` being the pixel under it
// right of that end: half a pixel up (0.5) or down, or neither.
fn turn_at(p: vec2<i32>, turned: bool) -> f32 {
    return 0.5 * (edges(p - vec2(0, 1), turned).x - edges(p, turned).x);
}

fn crossed(p: vec2<i32>, turned: bool) -> bool {
    return edges(p, turned).x + edges(p - vec2(0, 1), turned).x > 0.0;
}

// How much of the pixel above the edge at the top of `p` the line covers,
// and of `p` itself.
fn covers(p: vec2<i32>, turned: bool) -> vec2<f32> {
    var before = 0;
    while before < FAR && !crossed(p - vec2(before, 0), turned)
        && edges(p - vec2(before + 1, 0), turned).y > 0.0 {
        before++;
    }
    var after = 0;
    while after < FAR && !crossed(p + vec2(after + 1, 0), turned)
        && edges(p + vec2(after + 1, 0), turned).y > 0.0 {
        after++;
    }
    // From how far up it is at one end to nothing at the middle, and on to
    // how far up it is at the other.
    let ends = vec2(turn_at(p - vec2(before, 0), turned), turn_at(p + vec2(after + 1, 0), turned));
    let long = f32(before + after + 1);
    let a = vec2(f32(before), f32(after));
    // (Past the middle there's nothing left of an end's half.)
    let b = max(a, min(a + 1.0, vec2(long * 0.5)));
    let part = ends * (b - a) * (1.0 - (a + b) / long);
    let up = max(part, vec2(0.0));
    let down = max(-part, vec2(0.0));
    return vec2(up.x + up.y, down.x + down.y);
}

// For the edge at the pixel's top, how much of the one above and of itself
// is covered by the other's colour, and the same for that at its left.
@fragment
fn fs_cover(in: Screen) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.at.xy);
    let e = textureLoad(from_tex, p, 0).rg;
    var out = vec4(0.0);
    if e.g > 0.0 {
        out = vec4(covers(p, false), 0.0, 0.0);
    }
    if e.r > 0.0 {
        out = vec4(out.xy, covers(p.yx, true));
    }
    return out;
}

fn plain(p: vec2<i32>) -> vec3<f32> {
    return textureLoad(from_tex, within(p), 0).rgb;
}

@fragment
fn fs_mix(in: Screen) -> @location(0) vec4<f32> {
    let p = vec2<i32>(in.at.xy);
    let c = plain(p);
    let own = textureLoad(cover_tex, p, 0);
    let last = vec2<i32>(textureDimensions(from_tex)) - 1;
    // (Those of the edges at its bottom and right are with the pixels there.)
    let below = select(0.0, textureLoad(cover_tex, within(p + vec2(0, 1)), 0).r, p.y < last.y);
    let right = select(0.0, textureLoad(cover_tex, within(p + vec2(1, 0)), 0).b, p.x < last.x);
    let upright = vec2(own.g, below);
    let across = vec2(own.a, right);
    if max(max(upright.x, upright.y), max(across.x, across.y)) == 0.0 {
        return vec4(c, 1.0);
    }
    // Only the way that covers more, or corners would go soft.
    let sideways = max(across.x, across.y) > max(upright.x, upright.y);
    let w = select(upright, across, sideways);
    let way = select(vec2(0, 1), vec2(1, 0), sideways);
    let mixed = c * (1.0 - w.x - w.y) + plain(p - way) * w.x + plain(p + way) * w.y;
    return vec4(mixed, 1.0);
}

// The stretch: each pixel is made of the twelve round where it is in the
// smaller picture, by a filter that's turned and drawn out along whatever
// edge runs there. It's the first pass (EASU) of AMD's FidelityFX Super
// Resolution 1, put in our own words, which is under this licence:
//
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

// Which way it gets brighter at a pixel (`c`, between `l` and `r`, `t` and
// `b`), and how clear an edge that is, both ways added up.
fn slope(t: f32, l: f32, c: f32, r: f32, b: f32) -> vec3<f32> {
    let d = vec2(r - l, b - t);
    let steepest = max(max(abs(vec2(r, b) - c), abs(c - vec2(l, t))), vec2(1e-5));
    let clear = clamp(abs(d) / steepest, vec2(0.0), vec2(1.0));
    return vec3(d, dot(clear, clear));
}

struct Kernel {
    along: vec2<f32>,
    size: vec2<f32>,
    lobe: f32,
};

fn weight(k: Kernel, off: vec2<f32>) -> f32 {
    let v = vec2(dot(off, k.along), dot(off, vec2(-k.along.y, k.along.x))) * k.size;
    let d = min(dot(v, v), 1.0 / k.lobe);
    let b = 0.4 * d - 1.0;
    let a = k.lobe * d - 1.0;
    return (1.5625 * b * b - 0.5625) * a * a;
}

@fragment
fn fs_stretch(in: Screen) -> @location(0) vec4<f32> {
    let at = in.uv * vec2<f32>(textureDimensions(from_tex)) - 0.5;
    let p = vec2<i32>(floor(at));
    let f = at - floor(at);
    //     b c
    //   e f g h
    //   i j k l
    //     n o
    var off = array(
        vec2(0, -1), vec2(1, -1),
        vec2(-1, 0), vec2(0, 0), vec2(1, 0), vec2(2, 0),
        vec2(-1, 1), vec2(0, 1), vec2(1, 1), vec2(2, 1),
        vec2(0, 2), vec2(1, 2),
    );
    var c: array<vec3<f32>, 12>;
    var g: array<f32, 12>;
    for (var i = 0; i < 12; i++) {
        c[i] = seen(p + off[i]);
        g[i] = grey(c[i]);
    }
    let s = slope(g[0], g[2], g[3], g[4], g[7]) * (1.0 - f.x) * (1.0 - f.y)
        + slope(g[1], g[3], g[4], g[5], g[8]) * f.x * (1.0 - f.y)
        + slope(g[3], g[6], g[7], g[8], g[10]) * (1.0 - f.x) * f.y
        + slope(g[4], g[7], g[8], g[9], g[11]) * f.x * f.y;
    let steep = dot(s.xy, s.xy);
    let along = select(vec2(1.0, 0.0), s.xy / sqrt(max(steep, 1e-9)), steep > 1.0 / 32768.0);
    let clear = s.z * s.z * 0.25;
    // (Longer on the slant, where pixels are further apart.)
    let slant = 1.0 / max(abs(along.x), abs(along.y));
    let k = Kernel(along, vec2(1.0 + (slant - 1.0) * clear, 1.0 - 0.5 * clear), 0.5 - 0.29 * clear);
    var sum = vec3(0.0);
    var all = 0.0;
    for (var i = 0; i < 12; i++) {
        let w = weight(k, vec2<f32>(off[i]) - f);
        sum += c[i] * w;
        all += w;
    }
    // No brighter or darker than the four round it, or edges would ring.
    let low = min(min(c[3], c[4]), min(c[7], c[8]));
    let high = max(max(c[3], c[4]), max(c[7], c[8]));
    let out = clamp(sum / all, low, high);
    return vec4(out * out, 1.0);
}
