//! The rotation gizmo round the placement preview: for each key that
//! turns the piece, an arc with an arrowhead round the axis it turns it
//! about, the way it turns it, with the key on its last arrowhead; and
//! the box round the preview its glow is drawn round.

use glam::DVec3;
use superbrick_common::lattice::SectionPos;
use superbrick_common::orientation::{Dir, Orientation};
use superbrick_common::shape::Colour;

use crate::mesh::{FreeQuad, SectionMesh, pack_pos};

/// A key that turns the piece: about which axis, by which step, its
/// letter and the arc's colour.
pub struct Turn {
    pub axis: Dir,
    pub step: Orientation,
    pub key: char,
    pub colour: Colour,
}

/// The gizmo's mesh (relative to `section`'s origin) and where its keys'
/// letters go.
pub struct Gizmo {
    pub section: SectionPos,
    pub mesh: SectionMesh,
    pub keys: Vec<(DVec3, char)>,
}

/// Half the arc's thickness, in units.
const THICK: f64 = 1.5;

struct Builder {
    origin: DVec3,
    quads: Vec<FreeQuad>,
}

impl Builder {
    /// A flat face (corners in either winding) facing `out`, edges drawn
    /// all round.
    fn face(&mut self, mut c: [DVec3; 4], out: DVec3, colour: Colour) {
        if (c[1] - c[0]).cross(c[2] - c[0]).dot(out) < 0.0 {
            c.swap(1, 3);
            if c[1] == c[2] {
                // A triangle given as a b c c: keep the repeat last.
                c = [c[0], c[2], c[3], c[3]];
            }
        }
        let corners = c.map(|p| {
            let l = (p - self.origin).round().as_ivec3();
            pack_pos(
                l.clamp(glam::IVec3::ZERO, glam::IVec3::splat(1023))
                    .to_array(),
            )
        });
        self.quads.push(FreeQuad {
            corners,
            colour_edges: colour.0 as u32 | 0b1111 << 16,
        });
    }

    /// A box from `lo` to `hi`, faces out.
    fn cuboid(&mut self, lo: DVec3, hi: DVec3, colour: Colour) {
        let c = (lo + hi) / 2.0;
        let h = (hi - lo) / 2.0;
        let axes = [DVec3::X, DVec3::Y, DVec3::Z];
        for k in 0..3 {
            let (a, b, n) = (
                axes[(k + 1) % 3] * h[(k + 1) % 3],
                axes[(k + 2) % 3] * h[(k + 2) % 3],
                axes[k] * h[k],
            );
            for s in [-1.0, 1.0] {
                let m = c + n * s;
                self.face([m - a - b, m + a - b, m + a + b, m - a + b], n * s, colour);
            }
        }
    }
}

/// The box round a piece whose bounds are `lo`..`hi` (world units), for
/// its glow: drawn only as a mask, so its colour doesn't matter.
pub fn outline(lo: DVec3, hi: DVec3) -> (SectionPos, SectionMesh) {
    let centre = (lo + hi) / 2.0;
    let section = SectionPos::containing((centre - 300.0).round().as_i64vec3());
    let mut b = Builder {
        origin: section.origin().as_dvec3(),
        quads: Vec::new(),
    };
    b.cuboid(lo, hi, superbrick_common::colour::WHITE);
    let mesh = SectionMesh {
        free: b.quads,
        ..Default::default()
    };
    (section, mesh)
}

/// The gizmo round a piece whose bounds are `lo`..`hi` (world units).
pub fn gizmo(lo: DVec3, hi: DVec3, turns: &[Turn]) -> Gizmo {
    let centre = (lo + hi) / 2.0;
    let section = SectionPos::containing((centre - 300.0).round().as_i64vec3());
    let mut b = Builder {
        origin: section.origin().as_dvec3(),
        quads: Vec::new(),
    };
    let mut keys = Vec::new();
    let end = 1.5 * std::f64::consts::PI;
    // The plane each turns in, from where its arc starts (`u`) the way it
    // turns (`v`), by the sense of its step.
    let planes: Vec<(DVec3, DVec3)> = turns
        .iter()
        .map(|t| {
            let axis = t.axis.vec().as_dvec3();
            let u = if axis.y.abs() > 0.5 {
                DVec3::X
            } else {
                DVec3::Y
            };
            let (step_axis, angle) = t.step.quat().to_axis_angle();
            (u, axis.cross(u) * (step_axis.dot(axis) * angle).signum())
        })
        .collect();
    // Arcs about the vertical start (keycap and all) opposite where an
    // arc about a horizontal axis ends, so neither covers the other.
    let ends: Vec<DVec3> = planes
        .iter()
        .zip(turns)
        .filter(|(_, t)| t.axis.vec().y == 0)
        .map(|((u, v), _)| *u * end.cos() + *v * end.sin())
        .collect();
    for (k, t) in turns.iter().enumerate() {
        let axis = t.axis.vec().as_dvec3();
        let (mut u, mut v) = planes[k];
        if axis.y.abs() > 0.5
            && let Some(e) = ends.first()
            && DVec3::new(e.x, 0.0, e.z).length() > 0.5
        {
            let sense = v.dot(axis.cross(u)).signum();
            u = -DVec3::new(e.x, 0.0, e.z).normalize();
            v = axis.cross(u) * sense;
        }
        // Round the piece, clear of it, a little further for each turn.
        let half = (hi - lo) / 2.0;
        let flat = half - axis * half.dot(axis);
        let r = flat.length() + 10.0 + 6.0 * k as f64;
        let at = |a: f64| centre + (u * a.cos() + v * a.sin()) * r;
        let n = 36;

        let pts: Vec<DVec3> = (0..=n).map(|i| at(end * i as f64 / n as f64)).collect();
        // A square tube along the arc.
        let radial = |p: DVec3| (p - centre).normalize();
        for w in pts.windows(2) {
            let (p, q) = (w[0], w[1]);
            let a = axis * THICK;
            let (b0, b1) = (radial(p) * THICK, radial(q) * THICK);
            for s in [-1.0, 1.0] {
                b.face(
                    [
                        p + a * s - b0,
                        q + a * s - b1,
                        q + a * s + b1,
                        p + a * s + b0,
                    ],
                    axis * s,
                    t.colour,
                );
                b.face(
                    [
                        p + b0 * s - a,
                        q + b1 * s - a,
                        q + b1 * s + a,
                        p + b0 * s + a,
                    ],
                    radial(p) * s,
                    t.colour,
                );
            }
        }
        // Arrowheads pointing on round, half way along and at the end.
        for a in [end / 2.0, end] {
            let tip_at = at(a);
            let along = (v * a.cos() - u * a.sin()).normalize();
            let out_dir = (tip_at - centre).normalize();
            let head = 5.0;
            let base = [axis * head, out_dir * head];
            let point = tip_at + along * 2.0 * head;
            let corners = [
                tip_at + base[0] + base[1],
                tip_at - base[0] + base[1],
                tip_at - base[0] - base[1],
                tip_at + base[0] - base[1],
            ];
            for i in 0..4 {
                let (c0, c1) = (corners[i], corners[(i + 1) % 4]);
                let out = (c0 + c1) / 2.0 - tip_at;
                b.face([point, c0, c1, c1], out + along, t.colour);
            }
            b.face(corners, -along, t.colour);
        }
        // The key on the last arrowhead.
        let along = (v * end.cos() - u * end.sin()).normalize();
        keys.push((at(end) + along * 5.0, t.key));
    }
    let mesh = SectionMesh {
        free: b.quads,
        ..Default::default()
    };
    Gizmo {
        section,
        mesh,
        keys,
    }
}
