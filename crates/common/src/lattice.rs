//! The world lattice: a cubic grid where 1 unit = 1/10 stud = 1/4 plate.

use glam::{I64Vec3, IVec3};

pub const UNITS_PER_STUD: i32 = 10;
pub const UNITS_PER_PLATE: i32 = 4;
pub const UNITS_PER_BRICK: i32 = 12;

/// Edge length of a section, in units (64 studs, 160 plates).
pub const SECTION_SIZE: i32 = 640;
/// Nothing's further than this from the origin, along any axis (units, some
/// 700,000 km): what a peer says of places past it isn't so much as looked
/// up, and sums with those there are don't overflow.
pub const FURTHEST: i64 = 1 << 36;

/// Whether `p` is somewhere there can be anything.
pub fn exists(p: I64Vec3) -> bool {
    p.cmpge(I64Vec3::splat(-FURTHEST)).all() && p.cmple(I64Vec3::splat(FURTHEST)).all()
}
/// Largest extent of any brick shape along any axis, in units (32 studs).
/// A brick therefore reaches at most one section past its origin's section.
pub const MAX_BRICK_EXTENT: i32 = 320;

/// Position of a section in the world, in sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub struct SectionPos(pub IVec3);

impl SectionPos {
    /// The section containing a world-space unit position.
    pub fn containing(pos: I64Vec3) -> Self {
        let s = SECTION_SIZE as i64;
        Self(IVec3::new(
            pos.x.div_euclid(s) as i32,
            pos.y.div_euclid(s) as i32,
            pos.z.div_euclid(s) as i32,
        ))
    }

    /// Whether any of it is somewhere there can be anything ([`exists`]).
    pub fn exists(self) -> bool {
        const LAST: i32 = (FURTHEST / SECTION_SIZE as i64) as i32;
        self.0.cmpge(IVec3::splat(-LAST - 1)).all() && self.0.cmple(IVec3::splat(LAST)).all()
    }

    /// World-space position of this section's minimum corner.
    pub fn origin(self) -> I64Vec3 {
        self.0.as_i64vec3() * SECTION_SIZE as i64
    }
}

/// A position inside a section, packed as 3 × 10 bits (each 0..640).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LocalPos(u32);

impl LocalPos {
    pub fn new(pos: IVec3) -> Self {
        assert!(
            pos.cmpge(IVec3::ZERO).all() && pos.cmplt(IVec3::splat(SECTION_SIZE)).all(),
            "local position out of range: {pos}"
        );
        Self(pos.x as u32 | (pos.y as u32) << 10 | (pos.z as u32) << 20)
    }

    pub fn get(self) -> IVec3 {
        IVec3::new(
            (self.0 & 0x3ff) as i32,
            (self.0 >> 10 & 0x3ff) as i32,
            (self.0 >> 20 & 0x3ff) as i32,
        )
    }
}

/// Split a world position into its section and the position within it.
pub fn split(pos: I64Vec3) -> (SectionPos, LocalPos) {
    let section = SectionPos::containing(pos);
    let local = (pos - section.origin()).as_ivec3();
    (section, LocalPos::new(local))
}

/// An axis-aligned box in units, `min` inclusive, `max` exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UnitBox {
    pub min: IVec3,
    pub max: IVec3,
}

impl UnitBox {
    pub fn new(min: IVec3, max: IVec3) -> Self {
        debug_assert!(min.cmplt(max).all(), "empty box {min}..{max}");
        Self { min, max }
    }

    pub fn size(self) -> IVec3 {
        self.max - self.min
    }

    pub fn volume(self) -> i64 {
        let s = self.size().as_i64vec3();
        s.x * s.y * s.z
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min.cmplt(other.max).all() && other.min.cmplt(self.max).all()
    }

    pub fn translate(self, by: IVec3) -> Self {
        Self::new(self.min + by, self.max + by)
    }

    pub fn to_world(self, origin: I64Vec3) -> WorldBox {
        WorldBox {
            min: origin + self.min.as_i64vec3(),
            max: origin + self.max.as_i64vec3(),
        }
    }
}

/// An axis-aligned box in world units, `min` inclusive, `max` exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldBox {
    pub min: I64Vec3,
    pub max: I64Vec3,
}

impl WorldBox {
    pub fn intersects(self, other: Self) -> bool {
        self.min.cmplt(other.max).all() && other.min.cmplt(self.max).all()
    }

    /// This box relative to `origin`. The result must fit in i32.
    pub fn relative_to(self, origin: I64Vec3) -> UnitBox {
        UnitBox::new(
            (self.min - origin).as_ivec3(),
            (self.max - origin).as_ivec3(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_handles_negative_positions() {
        let (s, l) = split(I64Vec3::new(-1, 0, 640));
        assert_eq!(s, SectionPos(IVec3::new(-1, 0, 1)));
        assert_eq!(l.get(), IVec3::new(639, 0, 0));
        assert_eq!(s.origin() + l.get().as_i64vec3(), I64Vec3::new(-1, 0, 640));
    }

    #[test]
    fn local_pos_round_trips() {
        for p in [IVec3::ZERO, IVec3::new(639, 1, 320), IVec3::splat(639)] {
            assert_eq!(LocalPos::new(p).get(), p);
        }
    }

    #[test]
    #[should_panic]
    fn local_pos_rejects_out_of_range() {
        LocalPos::new(IVec3::new(640, 0, 0));
    }

    #[test]
    fn boxes_touching_do_not_intersect() {
        let a = UnitBox::new(IVec3::ZERO, IVec3::splat(10));
        assert!(!a.intersects(a.translate(IVec3::X * 10)));
        assert!(a.intersects(a.translate(IVec3::X * 9)));
    }
}
