//! Cables (§5.4) as tubes: meshed with the section that keeps them, and
//! found under the crosshair.

use brickstead_common::cable::{self, Cable, CableKind, Mooring};
use brickstead_common::colour;
use brickstead_common::lattice::{SectionPos, WorldBox};
use brickstead_common::shape::Colour;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;
use glam::{DVec3, I64Vec3, Vec3};

/// A corner of a cable's triangles, as `cable.wgsl` reads it: section-
/// local position, unit normal packed 3 × 10 bits (signed), colour index.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CableVertex {
    pub pos: [f32; 3],
    pub normal: u32,
    pub colour: u32,
}

/// Sides of a cable's tube.
const SIDES: usize = 8;
/// Strands a rope's twisted of, and how many go by in a unit along it.
const STRANDS: usize = 3;
const TWIST: f32 = 0.42;

fn pack_normal(n: Vec3) -> u32 {
    let q = |v: f32| ((v.clamp(-1.0, 1.0) * 511.0).round() as i32 & 1023) as u32;
    q(n.x) | q(n.y) << 10 | q(n.z) << 20
}

fn vertex(p: Vec3, n: Vec3, colour: Colour) -> CableVertex {
    CableVertex {
        pos: p.to_array(),
        normal: pack_normal(n),
        colour: colour.0 as u32,
    }
}

/// A tube along `pts`, `radii` thick at each, closed at the ends if `caps`.
fn tube(out: &mut Vec<CableVertex>, pts: &[Vec3], radii: &[f32], colour: Colour, caps: bool) {
    twisted(out, pts, radii, colour, caps, 0.0);
}

/// The same, of strands twisted `twist` times round a unit of length: each
/// corner's turn round them goes in its colour's upper half (`cable.wgsl`).
fn twisted(
    out: &mut Vec<CableVertex>,
    pts: &[Vec3],
    radii: &[f32],
    colour: Colour,
    caps: bool,
    twist: f32,
) {
    if pts.len() < 2 {
        return;
    }
    let tangent = |i: usize| {
        let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(pts.len() - 1)]);
        (b - a).normalize_or(Vec3::Z)
    };
    // Frames carried along the curve, so the tube doesn't twist.
    let t0 = tangent(0);
    let mut n = if t0.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let mut rings: Vec<[(Vec3, Vec3); SIDES]> = Vec::with_capacity(pts.len());
    for (i, &p) in pts.iter().enumerate() {
        let t = tangent(i);
        n = (n - t * n.dot(t)).normalize_or(t.any_orthonormal_vector());
        let b = t.cross(n);
        rings.push(std::array::from_fn(|k| {
            let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
            let d = n * a.cos() + b * a.sin();
            (p + d * radii[i], d)
        }));
    }
    let mut along = 0.0;
    for (i, w) in rings.windows(2).enumerate() {
        let next = along + pts[i].distance(pts[i + 1]);
        for k in 0..SIDES {
            let k1 = (k + 1) % SIDES;
            let (a, b, c, d) = (w[0][k], w[0][k1], w[1][k1], w[1][k]);
            // Strands passed by here, in 32nds.
            let turn = |s: f32, k: usize| {
                if twist == 0.0 {
                    return 0;
                }
                let t = s * twist + (STRANDS * k) as f32 / SIDES as f32;
                ((t * 32.0).round() as u32).min(0x7fff) << 16 | 1 << 31
            };
            let corners = [
                (a, turn(along, k)),
                (b, turn(along, k + 1)),
                (c, turn(next, k + 1)),
                (d, turn(next, k)),
            ];
            for i in [0, 1, 2, 0, 2, 3] {
                let ((p, nn), t) = corners[i];
                let mut v = vertex(p, nn, colour);
                v.colour |= t;
                out.push(v);
            }
        }
        along = next;
    }
    if caps {
        for (ring, i, flip) in [
            (&rings[0], 0, true),
            (&rings[rings.len() - 1], pts.len() - 1, false),
        ] {
            let t = tangent(i) * if flip { -1.0 } else { 1.0 };
            for k in 0..SIDES {
                let (a, b) = (ring[k].0, ring[(k + 1) % SIDES].0);
                let (a, b) = if flip { (b, a) } else { (a, b) };
                for p in [pts[i], a, b] {
                    out.push(vertex(p, t, colour));
                }
            }
        }
    }
}

/// Where cable `c` runs in `world`, relative to `origin`, draped over
/// what's in its way, and whether it's clear (see [`Cable::path`]).
/// A belt runs round its pulleys' rims, where both are there.
pub fn draped(reg: &ShapeRegistry, world: &World, c: &Cable, origin: I64Vec3) -> (Vec<Vec3>, bool) {
    if c.kind() == CableKind::Belt
        && let (Some(ra), Some(rb)) = (rim(reg, world, c.a()), rim(reg, world, c.b()))
    {
        let (a, b) = ((c.a() - origin).as_vec3(), (c.b() - origin).as_vec3());
        // Just outside the rims.
        let r = CableKind::Belt.radius();
        let axis = c.dir_a().vec().as_vec3().abs();
        let mut pts = cable::belt_loop(a, ra + r, b, rb + r, axis, 16);
        if let Some(&first) = pts.first() {
            pts.push(first);
            return (pts, true);
        }
    }
    c.path(origin, |x, z, lo, hi| {
        cable::column_top(reg, world, x, z, lo, hi)
    })
}

/// The radius of the pulley whose middle is at `p`.
fn rim(reg: &ShapeRegistry, world: &World, p: I64Vec3) -> Option<f32> {
    let mut found = None;
    world.query(reg, WorldBox { min: p, max: p + 1 }, |_, b| {
        if let Some(brickstead_common::kinetic::KineticKind::Pulley(r)) = reg
            .get(b.kind.shape)
            .and_then(|s| s.kinetic)
            .map(|k| k.kind)
        {
            found = Some(r as f32);
        }
    });
    found
}

/// The triangles of cable `c` running along `pts` (from [`draped`]),
/// relative to `origin`.
/// Cable `c`'s triangles: what's solid into `out`, a fibre's clear glass
/// (lit or not) into `glass`.
pub fn mesh_cable(
    out: &mut Vec<CableVertex>,
    glass: &mut Vec<CableVertex>,
    c: &Cable,
    origin: I64Vec3,
    pts: Vec<Vec3>,
) {
    let kind = c.kind();
    let r = kind.radius();
    let mut pts = pts;
    let (a, b) = ((c.a() - origin).as_vec3(), (c.b() - origin).as_vec3());
    let (da, db) = (c.dir_a().vec().as_vec3(), c.dir_b().vec().as_vec3());
    match kind {
        CableKind::Wire => {
            tube(out, &pts, &vec![r; pts.len()], c.colour(), false);
            // A boot where it leaves each connector, tapering into it.
            for (p, d) in [(a, da), (b, db)] {
                let boot: Vec<Vec3> = (0..=3).map(|i| p + d * (i as f32 * 1.5)).collect();
                let radii = [2.4, 2.3, 1.9, r];
                tube(out, &boot, &radii, colour::DARK_GREY, false);
            }
        }
        CableKind::Belt => tube(out, &pts, &vec![r; pts.len()], c.colour(), false),
        CableKind::Rope => {
            twisted(out, &pts, &vec![r; pts.len()], c.colour(), true, TWIST);
            // Wound round each stud it's tied to.
            for (p, d) in [(a, da), (b, db)] {
                coil(out, p, d, c.colour());
            }
        }
        CableKind::Hose => {
            tube(out, &pts, &vec![r; pts.len()], c.colour(), true);
            // A metal coupling at each end, with a ring round it.
            for (p, d) in [(a, da), (b, db)] {
                let coupling = [p - d * 0.5, p + d * 4.0];
                tube(out, &coupling, &[3.0, 2.8], colour::METAL, true);
                let ring = [p + d * 0.8, p + d * 2.2];
                tube(out, &ring, &[3.5, 3.5], colour::DARK_GREY, true);
            }
        }
        CableKind::Fiber => {
            // The tips go into the holders' holes.
            pts.insert(0, a - da * 3.0);
            pts.push(b - db * 3.0);
            tube(glass, &pts, &vec![r; pts.len()], c.colour(), true);
            // A metal collar at each hole's mouth.
            for (p, d) in [(a, da), (b, db)] {
                tube(
                    out,
                    &[p - d * 0.5, p + d * 2.0],
                    &[1.5, 1.5],
                    colour::METAL,
                    true,
                );
            }
        }
    }
}

/// Rope wound round the stud at `p` that sticks up along `d`.
fn coil(out: &mut Vec<CableVertex>, p: Vec3, d: Vec3, colour: Colour) {
    let u = d.any_orthonormal_vector();
    let v = d.cross(u);
    let n = 28;
    let pts: Vec<Vec3> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let (sin, cos) = (t * 2.0 * std::f32::consts::TAU).sin_cos();
            p + (u * cos + v * sin) * 3.7 + d * (0.6 + 1.4 * t)
        })
        .collect();
    twisted(out, &pts, &vec![0.8; pts.len()], colour, true, TWIST);
}

/// What a mooring rope is wound round a stud that's upright at the origin
/// as: the same for all of them, so it's only made once.
pub fn mooring_coil() -> Vec<CableVertex> {
    let mut out = Vec::new();
    coil(&mut out, Vec3::ZERO, Vec3::Y, colour::TAN);
    out
}

/// The triangles of `rope` itself, hanging from `a` to `b` (where its ends
/// are now), round the `posts` that are in its way.
pub fn mesh_mooring(
    out: &mut Vec<CableVertex>,
    rope: &Mooring,
    a: Vec3,
    b: Vec3,
    posts: &[(Vec3, Vec3)],
) {
    let r = CableKind::Rope.radius();
    let pts = round_posts(rope.hangs(a, b), posts, r);
    twisted(
        out,
        &pts,
        &vec![r; pts.len()],
        rope.rope.colour(),
        true,
        TWIST,
    );
}

/// The line `pts`, bent round any of `posts` (boxes) it would go through,
/// `r` clear of them. (Its ends stay where they are.)
fn round_posts(pts: Vec<Vec3>, posts: &[(Vec3, Vec3)], r: f32) -> Vec<Vec3> {
    let way_out = |p: Vec3| {
        posts.iter().find_map(|&(lo, hi)| {
            let (lo, hi) = (lo - r, hi + r);
            if !(p.cmpgt(lo).all() && p.cmplt(hi).all()) {
                return None;
            }
            // Over it or to a side, whichever's nearest: never down.
            [
                Vec3::Y * (hi.y - p.y),
                Vec3::X * (hi.x - p.x),
                Vec3::X * (lo.x - p.x),
                Vec3::Z * (hi.z - p.z),
                Vec3::Z * (lo.z - p.z),
            ]
            .into_iter()
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        })
    };
    // Finer, or it'd cut their corners.
    let mut fine = vec![pts[0]];
    for w in pts.windows(2) {
        fine.extend((1..=3).map(|k| w[0].lerp(w[1], k as f32 / 3.0)));
    }
    let n = fine.len();
    if !fine[1..n - 1].iter().any(|&p| way_out(p).is_some()) {
        return pts;
    }
    // How far each point's moved: eased along it, then out of the posts.
    let mut off = vec![Vec3::ZERO; n];
    for _ in 0..24 {
        for i in 1..n - 1 {
            let eased = 0.5 * off[i] + 0.25 * (off[i - 1] + off[i + 1]);
            off[i] = eased + way_out(fine[i] + eased).unwrap_or_default();
        }
    }
    fine.iter().zip(&off).map(|(&p, &d)| p + d).collect()
}

/// The triangles of the cables section `pos` keeps: the solid ones, then
/// the glass of its fibres, and how many of those.
pub fn mesh(reg: &ShapeRegistry, world: &World, pos: SectionPos) -> (Vec<CableVertex>, u32) {
    let (mut out, mut glass) = (Vec::new(), Vec::new());
    if let Some(s) = world.section(pos) {
        for c in s.cables() {
            let c = c.world(pos);
            let (pts, _) = draped(reg, world, &c, pos.origin());
            mesh_cable(&mut out, &mut glass, &c, pos.origin(), pts);
        }
    }
    let n = glass.len() as u32;
    out.extend(glass);
    (out, n)
}

/// The cable under the crosshair, nearer than `max` along the ray from
/// `eye` along unit `dir`, and how far.
pub fn aimed(
    reg: &ShapeRegistry,
    world: &World,
    eye: DVec3,
    dir: DVec3,
    max: f64,
) -> Option<(Cable, f64)> {
    let mut best: Option<(Cable, f64)> = None;
    let here = SectionPos::containing(eye.floor().as_i64vec3());
    for c in world.cables_near(here, 2) {
        let origin = c.a();
        let o = origin.as_dvec3();
        let (pts, _) = draped(reg, world, &c, origin);
        let reach = c.kind().radius() as f64 + 2.0;
        let max = best.map_or(max, |b| b.1);
        if let Some(s) = along(&pts, eye - o, dir, reach, max) {
            best = Some((c, s));
        }
    }
    best
}

/// How far along the ray from `eye` along unit `dir` it first comes within
/// `reach` of the line through `pts`, if that's nearer than `max`.
pub fn along(pts: &[Vec3], eye: DVec3, dir: DVec3, reach: f64, max: f64) -> Option<f64> {
    let mut best = None;
    for w in pts.windows(2) {
        let (p, q) = (w[0].as_dvec3(), w[1].as_dvec3());
        // Closest points between the ray and the segment.
        let u = q - p;
        let w0 = eye - p;
        let (a, b, cc, d, e) = (dir.dot(dir), dir.dot(u), u.dot(u), dir.dot(w0), u.dot(w0));
        let den = a * cc - b * b;
        let s = if den.abs() < 1e-9 {
            0.0
        } else {
            ((b * e - cc * d) / den).max(0.0)
        };
        let t = if cc < 1e-9 {
            0.0
        } else {
            ((e + b * s) / cc).clamp(0.0, 1.0)
        };
        let gap = (eye + dir * s - (p + u * t)).length();
        if gap < reach && s < best.unwrap_or(max) {
            best = Some(s);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::orientation::Dir;

    /// A mooring rope with a post in its way goes round it, in one gentle
    /// bend, and its ends stay tied.
    #[test]
    fn mooring_ropes_go_round_posts() {
        let line: Vec<Vec3> = (0..=12).map(|i| Vec3::X * (i as f32 * 8.0)).collect();
        let post = (Vec3::new(40.0, -50.0, -14.0), Vec3::new(60.0, 20.0, 6.0));
        let bent = round_posts(line.clone(), &[post], 1.0);
        assert_eq!((bent[0], bent[bent.len() - 1]), (line[0], line[12]));
        for p in &bent {
            let inside = p.x > 40.0 && p.x < 60.0 && p.z > -14.0 && p.z < 6.0;
            assert!(!inside, "{p}");
        }
        assert!(
            bent.windows(2).all(|w| w[0].distance(w[1]) < 8.0),
            "{bent:?}"
        );
        // One that's clear of it is left alone.
        let clear = (post.0 + Vec3::Z * 40.0, post.1 + Vec3::Z * 40.0);
        assert_eq!(round_posts(line.clone(), &[clear], 1.0), line);
    }

    #[test]
    fn cables_mesh_and_are_aimed_at() {
        let a = I64Vec3::new(100, 50, 100);
        let b = I64Vec3::new(300, 50, 100);
        let c = Cable::new(
            (a, Dir::PosX),
            (b, Dir::NegX),
            CableKind::Wire,
            colour::BLACK,
        );
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        world.add_cable(&c).unwrap();
        let (tris, glass) = mesh(&reg, &world, c.section());
        assert!(tris.len() > 100 && tris.len().is_multiple_of(3));
        assert_eq!(glass, 0, "a wire is solid");
        // A fibre's tube is glass; its collars are solid.
        let f = Cable::new(
            (a, Dir::PosX),
            (b, Dir::NegX),
            CableKind::Fiber,
            colour::FIBER_OFF,
        );
        let mut fibre = World::new();
        fibre.add_cable(&f).unwrap();
        let (all, glass) = mesh(&reg, &fibre, f.section());
        assert!(glass > 100 && (glass as usize) < all.len() && glass.is_multiple_of(3));
        // Looking down at its middle, where it hangs.
        let mid = c.curve(I64Vec3::ZERO, 2)[1].as_dvec3();
        let eye = mid + DVec3::new(0.0, 100.0, 0.0);
        let (hit, t) = aimed(&reg, &world, eye, DVec3::NEG_Y, 400.0).unwrap();
        assert!(hit.same(&c));
        assert!((t - 100.0).abs() < 4.0);
        assert!(aimed(&reg, &world, eye + DVec3::Z * 30.0, DVec3::NEG_Y, 400.0).is_none());
    }
}
