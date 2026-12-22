//! What sees the sky (§5.2): a solar panel makes power only with nothing
//! solid straight over it. Each stud of a panel is a [`Point`], looked at
//! from straight above; what lets light through (glass, water, plants
//! that give way) shades nothing.

use glam::{I64Vec3, IVec3};

use crate::colour;
use crate::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, UNITS_PER_STUD, UnitBox};
use crate::power::{CELL, Part};
use crate::section::Section;
use crate::shape::ShapeRegistry;

/// The middle of a stud of a panel, at its top (units), and whether
/// something is known to be over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub at: I64Vec3,
    pub shaded: bool,
}

/// The studs of panel `p`.
pub fn points(p: &Part) -> impl Iterator<Item = Point> + use<> {
    let (lo, hi) = (p.lo * CELL, p.hi * CELL);
    let stud = UNITS_PER_STUD as usize;
    let half = stud as i64 / 2;
    (lo.z + half..hi.z).step_by(stud).flat_map(move |z| {
        (lo.x + half..hi.x).step_by(stud).map(move |x| Point {
            at: I64Vec3::new(x, hi.y, z),
            shaded: false,
        })
    })
}

/// How much of `points` is open to the sky, 0 to 1.
pub fn open_share(points: &[Point]) -> f32 {
    let open = points.iter().filter(|p| !p.shaded).count();
    open as f32 / points.len().max(1) as f32
}

/// The sections whose bricks can be over any of `points`, up to `top` (a
/// section's y): lowest first, and at each height those they're in before
/// those whose bricks only reach over them.
pub fn sections_over(points: &[Point], top: i32) -> impl Iterator<Item = SectionPos> + use<> {
    let size = I64Vec3::splat(SECTION_SIZE as i64);
    let lo = points.iter().map(|p| p.at).min_by_key(|p| p.y);
    let y0 = lo.map_or(0, |p| p.y);
    let ends = |f: fn(I64Vec3) -> i64| {
        let of = |p: &Point| f(p.at);
        (
            points.iter().map(of).min().unwrap_or(0),
            points.iter().map(of).max().unwrap_or(0),
        )
    };
    let ((x0, x1), (z0, z1)) = (ends(|p| p.x), ends(|p| p.z));
    let reach = MAX_BRICK_EXTENT as i64;
    let from = (I64Vec3::new(x0, y0, z0) - reach)
        .div_euclid(size)
        .as_ivec3();
    let to = I64Vec3::new(x1, y0, z1).div_euclid(size).as_ivec3();
    let top = if points.is_empty() { i32::MIN } else { top };
    (from.y..=top).flat_map(move |y| {
        (from.z..=to.z).rev().flat_map(move |z| {
            (from.x..=to.x)
                .rev()
                .map(move |x| SectionPos(IVec3::new(x, y, z)))
        })
    })
}

/// Mark those of `points` that something solid in `section` (at `pos`) is
/// over.
pub fn shade(reg: &ShapeRegistry, pos: SectionPos, section: &Section, points: &mut [Point]) {
    if section.is_empty() {
        return;
    }
    let most = SECTION_SIZE + MAX_BRICK_EXTENT;
    for p in points.iter_mut().filter(|p| !p.shaded) {
        let at = p.at - pos.origin();
        let near = |v: i64| (0..most as i64).contains(&v);
        if !near(at.x) || !near(at.z) || at.y >= most as i64 {
            continue;
        }
        let at = at.max(I64Vec3::new(0, -1, 0)).as_ivec3();
        let over = UnitBox::new(at, IVec3::new(at.x + 1, most, at.z + 1));
        section.query(reg, over, |_, b| {
            let c = b.kind.colour;
            if p.shaded || colour::is_clear(c) || colour::is_crystal(c) {
                return;
            }
            let Some(shape) = reg.get(b.kind.shape).filter(|s| s.sway.is_none()) else {
                return;
            };
            p.shaded = shape
                .placed_solid(b.orient)
                .any(|s| s.translate(b.pos.get()).intersects(over));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::power::{self, Role, Roles};
    use crate::shape::{BrickKind, Colour};
    use crate::world::{Brick, World};

    /// How open to the sky a 2 × 2 panel at the origin is, with `over`
    /// (shape, colour, corner) about it.
    fn open(over: &[(&str, Colour, [i64; 3])]) -> f32 {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let panel = ("solar_panel_2x2", colour::DARK_BLUE, [0, 0, 0]);
        for &(name, colour, pos) in [panel].iter().chain(over) {
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour,
                },
                pos: I64Vec3::from_array(pos),
                orient: Default::default(),
                flags: Default::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
        }
        let roles = Roles::new(&reg);
        let s = world.section(SectionPos(IVec3::ZERO)).unwrap();
        let parts = power::parts(&reg, &roles, I64Vec3::ZERO, s.iter().map(|(_, b)| b));
        let panel = parts.iter().find(|p| matches!(p.role, Role::Panel(_)));
        let mut points: Vec<Point> = points(panel.unwrap()).collect();
        assert_eq!(points.len(), 4);
        for pos in sections_over(&points, 5) {
            if let Some(s) = world.section(pos) {
                shade(&reg, pos, s, &mut points);
            }
        }
        open_share(&points)
    }

    #[test]
    fn only_solid_things_straight_above_shade_a_panel() {
        use crate::colour::*;
        assert_eq!(open(&[]), 1.0, "in the open");
        assert_eq!(open(&[("brick_4x4", RED, [0, 200, 0])]), 0.0, "roofed");
        assert_eq!(open(&[("brick_1x4", RED, [0, 200, 0])]), 0.5, "half");
        assert_eq!(open(&[("brick_4x4", GLASS, [0, 200, 0])]), 1.0, "glass");
        assert_eq!(open(&[("vine", GREEN, [0, 200, 0])]), 1.0, "a vine");
        assert_eq!(open(&[("brick_4x4", RED, [20, 0, 0])]), 1.0, "beside it");
        assert_eq!(open(&[("brick_4x4", RED, [0, -40, 0])]), 1.0, "under it");
        // Far up, and from the sections beside, that only reach over it.
        assert_eq!(open(&[("brick_4x4", RED, [0, 3000, 0])]), 0.0, "far up");
        assert_eq!(open(&[("brick_4x4", RED, [-20, 640, -20])]), 0.0);
    }
}
