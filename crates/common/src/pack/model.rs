//! Models: nothing but faces, each with its four corners and its colour. How
//! many there are follows from how long the file is, so there's nothing in it
//! that could be wrong but where they are.

use std::f32::consts::TAU;

use bitcode::{Decode, Encode};
use glam::{DVec3, IVec3, Vec3};

use super::within;

/// A mesh holds whole numbers, so models are meshed so many times their size.
pub const FINE: f32 = 8.0;
/// Where a model's (or a part of a figure's) own middle is in its mesh, in the
/// mesh's units (all three axes).
pub const MIDDLE: f32 = 512.0;
/// Most units it can be across, in the mesh it's given.
pub const WIDEST: u8 = (2.0 * MIDDLE / FINE) as u8;

/// Most faces in a model.
pub const FACES: usize = 2000;
/// How many bytes one takes.
const FACE: usize = 18;

/// A face: its corners as meshes have them (`x | y << 10 | z << 20`),
/// counter-clockwise from outside, and its colour. The first three aren't in a
/// line; the last two may be the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub corners: [u32; 4],
    pub colour: u16,
}

/// Corners `at` as a mesh has them. None if there's nothing to see of the
/// face, or it's past what a mesh can hold.
pub fn packed(at: [Vec3; 4]) -> Option<[u32; 4]> {
    let at = at.map(|p| (p * FINE + MIDDLE).round());
    if !(at.iter()).all(|p| p.min_element() >= 0.0 && p.max_element() < 1024.0) {
        return None;
    }
    let [a, b, d, e] = at.map(|p| {
        let p = p.as_uvec3();
        p.x | p.y << 10 | p.z << 20
    });
    // The first three mustn't be in a line (the shader takes the way it
    // faces from them).
    let q = match () {
        _ if a == b => [b, d, e, e],
        _ if b == d => [a, b, e, e],
        _ if a == e => [a, b, d, d],
        _ => [a, b, d, e],
    };
    let [a, b, d, e] = q;
    [q, [b, d, e, a], [d, e, a, b], [e, a, b, d]]
        .into_iter()
        .find(faces_somewhere)
}

/// Whether the first three corners aren't in a line, so that there's a way it
/// faces.
fn faces_somewhere(q: &[u32; 4]) -> bool {
    let at = |c: u32| {
        IVec3::new(
            c as i32 & 1023,
            c as i32 >> 10 & 1023,
            c as i32 >> 20 & 1023,
        )
    };
    let [a, b, c] = [at(q[0]), at(q[1]), at(q[2])];
    (b - a).cross(c - a) != IVec3::ZERO
}

/// The faces of a solid through `rings` (outlines with as many points each,
/// all going round the same way, from one end to the other), closed at both
/// ends: each goes to `face`.
pub fn loft(rings: &[Vec<Vec3>], mut face: impl FnMut([Vec3; 4])) {
    let middle = |r: &[Vec3]| r.iter().sum::<Vec3>() / r.len() as f32;
    let axis = middle(&rings[rings.len() - 1]) - middle(&rings[0]);
    // Whether the outlines go round so the sides face out as they are.
    let r = &rings[rings.len() / 2];
    let m = middle(r);
    let round: Vec3 = (0..r.len())
        .map(|k| (r[k] - m).cross(r[(k + 1) % r.len()] - m))
        .sum();
    let out = round.dot(axis) > 0.0;
    let mut face = |mut q: [Vec3; 4]| {
        if !out {
            q.reverse();
        }
        face(q);
    };
    for pair in rings.windows(2) {
        let n = pair[0].len();
        for k in 0..n {
            let l = (k + 1) % n;
            face([pair[0][k], pair[0][l], pair[1][l], pair[1][k]]);
        }
    }
    for (r, top) in [(&rings[0], false), (&rings[rings.len() - 1], true)] {
        for k in (1..r.len() - 1).step_by(2) {
            let last = r[(k + 2).min(r.len() - 1)];
            let mut q = [r[0], r[k], r[k + 1], last];
            if !top {
                q.reverse();
            }
            face(q);
        }
    }
}

/// An outline of `n` points at `r` from `at`, square to `along`.
pub fn ring(at: Vec3, along: Vec3, r: f32, n: usize) -> Vec<Vec3> {
    let u = along.cross(Vec3::X).normalize_or(Vec3::Z);
    let u = u.cross(along).normalize();
    let v = along.cross(u);
    (0..n)
        .map(|k| {
            let (s, c) = ((k as f32 + 0.5) / n as f32 * TAU).sin_cos();
            at + (u * c + v * s) * r
        })
        .collect()
}

/// `faces` as a file.
pub fn file(faces: &[Face]) -> Vec<u8> {
    let mut out = Vec::with_capacity(faces.len() * FACE);
    for f in faces {
        f.corners.iter().for_each(|c| out.extend(c.to_le_bytes()));
        out.extend(f.colour.to_le_bytes());
    }
    out
}

/// What's in such a file; none if that's not a model.
pub fn faces(file: &[u8]) -> Option<Vec<Face>> {
    let (each, rest) = file.as_chunks::<FACE>();
    if !rest.is_empty() || each.is_empty() || each.len() > FACES {
        return None;
    }
    let face = |b: &[u8; FACE]| {
        let corner = |k: usize| u32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
        let f = Face {
            corners: [corner(0), corner(4), corner(8), corner(12)],
            colour: u16::from_le_bytes([b[16], b[17]]),
        };
        let fits = f.corners.iter().all(|c| c >> 30 == 0);
        (fits && faces_somewhere(&f.corners) && super::is_colour(f.colour)).then_some(f)
    };
    each.iter().map(face).collect()
}

/// Where a model is held, and what else it has a place for, in its own units.
/// It points along -Z.
#[derive(Clone, Copy, Debug, PartialEq, Encode, Decode)]
pub struct Grips {
    /// How big it's drawn.
    pub scale: f32,
    /// Where the right palm is.
    pub grip: [f32; 3],
    /// And the left one, if it takes both hands.
    pub fore: Option<[f32; 3]>,
    /// Where what it fires leaves.
    pub muzzle: [f32; 3],
    /// Where one looks along it, aiming.
    pub sight: [f32; 3],
}

impl Grips {
    pub fn at(p: [f32; 3]) -> DVec3 {
        Vec3::from_array(p).as_dvec3()
    }

    pub(super) fn check(&self) -> Result<(), String> {
        within("a model's scale", self.scale, 0.05, 1.0)?;
        let most = MIDDLE / FINE;
        [
            Some(self.grip),
            self.fore,
            Some(self.muzzle),
            Some(self.sight),
        ]
        .into_iter()
        .flatten()
        .flatten()
        .try_for_each(|v| within("where a model's held", v, -most, most))
    }
}
