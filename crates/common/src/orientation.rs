//! The 24 axis-aligned orientations a brick can be placed in.
//!
//! Orientation `i` maps local +Y ("up") to `UP_ORDER[i / 4]` and then
//! turns the brick `i % 4` quarter turns around that axis. Index 0 is the
//! identity, and indices 0..4 are the four ordinary studs-up rotations.

use crate::threads::OnceLock;

use glam::IVec3;

use crate::lattice::UnitBox;

/// One of the six axis directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    PosX,
    NegX,
    PosY,
    NegY,
    PosZ,
    NegZ,
}

impl Dir {
    pub const ALL: [Dir; 6] = [
        Dir::PosX,
        Dir::NegX,
        Dir::PosY,
        Dir::NegY,
        Dir::PosZ,
        Dir::NegZ,
    ];

    pub fn vec(self) -> IVec3 {
        match self {
            Dir::PosX => IVec3::X,
            Dir::NegX => IVec3::NEG_X,
            Dir::PosY => IVec3::Y,
            Dir::NegY => IVec3::NEG_Y,
            Dir::PosZ => IVec3::Z,
            Dir::NegZ => IVec3::NEG_Z,
        }
    }

    /// The direction of a unit axis vector.
    pub fn from_vec(v: IVec3) -> Option<Dir> {
        Dir::ALL.into_iter().find(|d| d.vec() == v)
    }
}

const UP_ORDER: [Dir; 6] = [
    Dir::PosY,
    Dir::NegY,
    Dir::PosX,
    Dir::NegX,
    Dir::PosZ,
    Dir::NegZ,
];

/// A rotation matrix with integer entries, stored as its columns (the
/// images of local X, Y and Z).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mat([IVec3; 3]);

impl Mat {
    fn apply(self, v: IVec3) -> IVec3 {
        self.0[0] * v.x + self.0[1] * v.y + self.0[2] * v.z
    }
}

struct Tables {
    mats: [Mat; 24],
    compose: [[u8; 24]; 24],
    inverse: [u8; 24],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(work_out)
}

fn work_out() -> Tables {
    let mats: [Mat; 24] = std::array::from_fn(|i| {
        let up = UP_ORDER[i / 4].vec();
        let mut forward = if up.z == 0 { IVec3::Z } else { IVec3::Y };
        for _ in 0..i % 4 {
            forward = up.cross(forward);
        }
        Mat([up.cross(forward), up, forward])
    });
    let index = |m: Mat| mats.iter().position(|&x| x == m).expect("group is closed") as u8;
    let compose = std::array::from_fn(|a| {
        std::array::from_fn(|b| index(Mat(mats[b].0.map(|c| mats[a].apply(c)))))
    });
    let inverse = std::array::from_fn(|a| {
        (0..24u8)
            .find(|&b| compose[a][b as usize] == 0)
            .expect("every rotation has an inverse")
    });
    Tables {
        mats,
        compose,
        inverse,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Orientation(u8);

impl Orientation {
    pub const IDENTITY: Orientation = Orientation(0);
    pub const COUNT: u8 = 24;

    pub fn new(index: u8) -> Option<Self> {
        (index < Self::COUNT).then_some(Self(index))
    }

    /// An ordinary studs-up placement, turned `quarter_turns` × 90° around +Y.
    pub const fn yaw(quarter_turns: u8) -> Self {
        Self(quarter_turns % 4)
    }

    pub fn index(self) -> u8 {
        self.0
    }

    pub fn all() -> impl Iterator<Item = Orientation> {
        (0..Self::COUNT).map(Orientation)
    }

    pub fn apply(self, v: IVec3) -> IVec3 {
        tables().mats[self.0 as usize].apply(v)
    }

    pub fn apply_dir(self, d: Dir) -> Dir {
        Dir::from_vec(self.apply(d.vec())).expect("rotations map axes to axes")
    }

    /// Rotate a box around the origin.
    pub fn apply_box(self, b: UnitBox) -> UnitBox {
        let a = self.apply(b.min);
        let c = self.apply(b.max);
        UnitBox::new(a.min(c), a.max(c))
    }

    /// `self.then(other)` applies `self` first, then `other`.
    pub fn then(self, other: Orientation) -> Orientation {
        Orientation(tables().compose[other.0 as usize][self.0 as usize])
    }

    pub fn inverse(self) -> Orientation {
        Orientation(tables().inverse[self.0 as usize])
    }

    /// The rotation as a quaternion.
    pub fn quat(self) -> glam::DQuat {
        let col = |v: IVec3| self.apply(v).as_dvec3();
        glam::DQuat::from_mat3(&glam::DMat3::from_cols(
            col(IVec3::X),
            col(IVec3::Y),
            col(IVec3::Z),
        ))
    }

    /// The orientation closest to the rotation `q`.
    pub fn nearest(q: glam::DQuat) -> Orientation {
        Orientation::all()
            .max_by(|a, b| {
                let (da, db) = (a.quat().dot(q).abs(), b.quat().dot(q).abs());
                da.total_cmp(&db)
            })
            .expect("24 orientations")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn quaternions_round_trip_and_snap() {
        for o in Orientation::all() {
            let q = o.quat();
            assert_eq!(Orientation::nearest(q), o);
            // Matches apply on a vector.
            let v = IVec3::new(1, 2, 3);
            let r = q * v.as_dvec3();
            assert!((r - o.apply(v).as_dvec3()).length() < 1e-9, "{o:?}");
            // A few degrees off still snaps back.
            let off =
                glam::DQuat::from_axis_angle(glam::DVec3::new(1.0, 2.0, 0.5).normalize(), 0.2);
            assert_eq!(Orientation::nearest(off * q), o);
        }
    }

    #[test]
    fn identity_is_zero() {
        let v = IVec3::new(1, 2, 3);
        assert_eq!(Orientation::IDENTITY.apply(v), v);
    }

    #[test]
    fn all_24_are_distinct_proper_rotations() {
        let mats: HashSet<_> = Orientation::all()
            .map(|o| tables().mats[o.0 as usize].0)
            .collect();
        assert_eq!(mats.len(), 24);
        for o in Orientation::all() {
            let [x, y, z] = tables().mats[o.0 as usize].0;
            assert_eq!(x.cross(y), z, "{o:?} is not right-handed");
        }
    }

    #[test]
    fn yaw_keeps_up() {
        for t in 0..4 {
            assert_eq!(Orientation::yaw(t).apply(IVec3::Y), IVec3::Y);
        }
        // Right-handed: a quarter turn around +Y takes +Z to +X.
        assert_eq!(Orientation::yaw(1).apply(IVec3::Z), IVec3::X);
    }

    #[test]
    fn compose_and_inverse() {
        let v = IVec3::new(1, 2, 3);
        for a in Orientation::all() {
            assert_eq!(a.then(a.inverse()), Orientation::IDENTITY);
            for b in Orientation::all() {
                assert_eq!(a.then(b).apply(v), b.apply(a.apply(v)));
            }
        }
    }

    #[test]
    fn rotated_box_keeps_volume() {
        let b = UnitBox::new(IVec3::ZERO, IVec3::new(20, 12, 40));
        for o in Orientation::all() {
            assert_eq!(o.apply_box(b).volume(), b.volume());
        }
    }
}
