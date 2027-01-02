//! The room inside boats, and anything else loose that keeps water out: the
//! sea is one surface that knows nothing of them, so what of it lies in there
//! isn't drawn (`in_hull` in parts/hulls.wgsl).

use brickstead_common::lattice::{UNITS_PER_PLATE, UNITS_PER_STUD};
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::World;
use glam::{DQuat, DVec3, I64Vec3};

/// How many are drawn at once at most, and how many columns they may have
/// together (four to a texel).
pub const MOST: usize = 8;
pub const COLUMNS: usize = 16384;
/// Texels all of it takes: how many there are, three for each, their columns.
pub const TEXELS: usize = 1 + 3 * MOST + COLUMNS / 4;
/// How far (units) from the eye they're looked for: past that, the water in
/// one is a few pixels.
const SEEN: f64 = 3000.0;
/// Of bigger ones (cells) the room inside isn't worked out.
const CELLS: i64 = 2_000_000;

const STUD: i64 = UNITS_PER_STUD as i64;
const PLATE: i64 = UNITS_PER_PLATE as i64;

/// The dry room in a construct, by stud column, in its own frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Hull {
    /// Its first column's corner, at the bottom.
    corner: I64Vec3,
    /// Columns along x and z.
    size: (usize, usize),
    /// From which plate to which it's dry, a row along x after another.
    columns: Vec<(u16, u16)>,
}

impl Hull {
    /// Whether `p`, in its own frame, is in there.
    pub fn holds(&self, p: DVec3) -> bool {
        let at = (p - self.corner.as_dvec3()) / DVec3::new(STUD as f64, PLATE as f64, STUD as f64);
        if at.min_element() < 0.0 || at.x >= self.size.0 as f64 || at.z >= self.size.1 as f64 {
            return false;
        }
        let (from, to) = self.columns[at.z as usize * self.size.0 + at.x as usize];
        (from as f64..to as f64).contains(&at.y)
    }
}

/// The dry room in `world`, a construct's bricks; none if water gets
/// everywhere. Water is let in from all sides and climbs over the lowest rim
/// it finds: a cell it only gets into from higher up is dry until then.
pub fn of(reg: &ShapeRegistry, world: &World) -> Option<Hull> {
    let mut boxes = Vec::new();
    for (pos, section) in world.sections() {
        for (_, b) in section.iter() {
            let Some(shape) = reg.get(b.kind.shape).filter(|s| !s.is_soft()) else {
                continue;
            };
            let at = pos.origin() + b.pos.get().as_i64vec3();
            boxes.extend(shape.placed_solid(b.orient).map(|x| x.to_world(at)));
        }
    }
    let cell = I64Vec3::new(STUD, PLATE, STUD);
    // (What only reaches a unit into a cell doesn't fill it.)
    let cells: Vec<(I64Vec3, I64Vec3)> = (boxes.iter())
        .map(|b| ((b.min + 1).div_euclid(cell), (b.max - 2).div_euclid(cell)))
        .filter(|(lo, hi)| lo.cmple(*hi).all())
        .collect();
    let lo = cells.iter().map(|c| c.0).reduce(I64Vec3::min)?;
    let n = cells.iter().map(|c| c.1).reduce(I64Vec3::max)? - lo + 1;
    // (None so long that the product of its sides overflows.)
    if n.max_element() > CELLS
        || n.element_product() > CELLS
        || n.x * n.z > COLUMNS as i64
        || n.y > u16::MAX as i64
    {
        return None;
    }
    let index = |c: I64Vec3| (c.x + n.x * (c.z + n.z * c.y)) as usize;
    let mut solid = vec![false; n.element_product() as usize];
    for (a, b) in cells {
        for y in a.y..=b.y {
            for z in a.z..=b.z {
                let row = index(I64Vec3::new(a.x, y, z) - lo);
                solid[row..=row + (b.x - a.x) as usize].fill(true);
            }
        }
    }
    // How high water has to stand outside to get into each cell.
    let mut spill = vec![u16::MAX; solid.len()];
    let mut next: Vec<Vec<I64Vec3>> = vec![Vec::new(); n.y as usize];
    for y in 0..n.y {
        for z in 0..n.z {
            for x in 0..n.x {
                let c = I64Vec3::new(x, y, z);
                // (Not from the top: that's over every rim.)
                let last = I64Vec3::new(n.x - 1, -1, n.z - 1);
                let side = c.cmpeq(I64Vec3::ZERO).any() || c.cmpeq(last).any();
                if side && !solid[index(c)] {
                    spill[index(c)] = y as u16;
                    next[y as usize].push(c);
                }
            }
        }
    }
    const WAYS: [I64Vec3; 6] = [
        I64Vec3::X,
        I64Vec3::Y,
        I64Vec3::Z,
        I64Vec3::NEG_X,
        I64Vec3::NEG_Y,
        I64Vec3::NEG_Z,
    ];
    for level in 0..n.y as usize {
        while let Some(c) = next[level].pop() {
            for to in WAYS.map(|w| c + w) {
                if to.cmplt(I64Vec3::ZERO).any() || to.cmpge(n).any() || solid[index(to)] {
                    continue;
                }
                let at = level.max(to.y as usize);
                if (at as u16) < spill[index(to)] {
                    spill[index(to)] = at as u16;
                    next[at].push(to);
                }
            }
        }
    }
    // What stands in there is in the dry too, or water would show round the
    // foot of a round mast, in the corners of the studs it's on.
    let dry = |c: I64Vec3| {
        let k = index(c);
        if !solid[k] {
            return spill[k] as i64 > c.y;
        }
        [I64Vec3::X, I64Vec3::Z, I64Vec3::NEG_X, I64Vec3::NEG_Z]
            .into_iter()
            .map(|w| c + w)
            .all(|b| {
                b.cmpge(I64Vec3::ZERO).all()
                    && b.cmplt(n).all()
                    && (solid[index(b)] || spill[index(b)] as i64 > b.y)
            })
    };
    let mut any = false;
    let mut columns = Vec::with_capacity((n.x * n.z) as usize);
    for z in 0..n.z {
        for x in 0..n.x {
            let at = |y| I64Vec3::new(x, y, z);
            // (Down from its highest dry cell to the first that's not.)
            let top = (0..n.y).rev().find(|&y| dry(at(y)));
            columns.push(top.map_or((0, 0), |top| {
                let wet = (0..top).rev().find(|&y| !dry(at(y)));
                let from = wet.map_or(0, |y| y + 1);
                any |= (from..=top).any(|y| !solid[index(at(y))]);
                (from as u16, top as u16 + 1)
            }));
        }
    }
    any.then_some(Hull {
        corner: lo * cell,
        size: (n.x as usize, n.z as usize),
        columns,
    })
}

/// One as it's drawn: which, its room, the point it turns about as built, and
/// how far from there it's gone and how it's turned.
pub type Placed<'a> = (u32, &'a Hull, DVec3, (DVec3, DQuat));

type Texels = Vec<[f32; 4]>;

/// What the water shader's told of the hulls near the eye.
#[derive(Default)]
pub struct Near {
    /// Whose columns it has, in order.
    has: Vec<u32>,
}

impl Near {
    /// Construct `id`'s hull isn't what it was.
    pub fn changed(&mut self, id: u32) {
        if self.has.contains(&id) {
            // (No construct's: all are sent again.)
            self.has = vec![u32::MAX];
        }
    }

    /// The texels for those of `all` nearest to `eye`: how many and where they
    /// are, and their columns if it hasn't got those. None if there are none
    /// and it knows that.
    pub fn take<'a>(
        &mut self,
        all: impl Iterator<Item = Placed<'a>>,
        eye: DVec3,
    ) -> Option<(Texels, Option<Texels>)> {
        let mut near: Vec<(f64, Placed)> = all
            .map(|p| ((p.2 + p.3.0).distance(eye), p))
            .filter(|(far, _)| *far < SEEN)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut room = COLUMNS;
        near.retain(|(_, p)| {
            // (Each starts on a texel of its own.)
            let takes = p.1.columns.len().next_multiple_of(4);
            let fits = takes <= room;
            room -= if fits { takes } else { 0 };
            fits
        });
        near.truncate(MOST);
        if near.is_empty() && self.has.is_empty() {
            return None;
        }
        // (In an order that stays as one goes about among them.)
        near.sort_by_key(|(_, p)| p.0);
        let ids: Vec<u32> = near.iter().map(|(_, p)| p.0).collect();
        let mut heads = vec![[near.len() as f32, 0.0, 0.0, 0.0]];
        let mut columns = Vec::new();
        for (_, (_, hull, centre, (offset, rot))) in &near {
            let at = *centre + *offset + *rot * (hull.corner.as_dvec3() - *centre) - eye;
            let at = at.as_vec3();
            heads.push([at.x, at.y, at.z, columns.len() as f32]);
            heads.push(rot.as_quat().to_array());
            heads.push([hull.size.0 as f32, hull.size.1 as f32, 0.0, 0.0]);
            columns.extend(hull.columns.chunks(4).map(|four| {
                // (A float holds 24 bits whole: 12 for each end.)
                let packed = |c: &(u16, u16)| c.0.min(4095) as f32 + 4096.0 * c.1.min(4095) as f32;
                std::array::from_fn(|k| four.get(k).map_or(0.0, packed))
            }));
        }
        let new = ids != self.has;
        self.has = ids;
        Some((heads, new.then_some(columns)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::section::BrickFlags;
    use brickstead_common::shape::{BrickKind, Colour};
    use brickstead_common::world::Brick;

    /// A boat 6 by 4 studs: a floor a plate thick, walls a brick high round it,
    /// but for the brick at `gap`.
    fn boat(gap: Option<(i64, i64)>) -> World {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut put = |name: &str, x: i64, y: i64, z: i64| {
            let brick = Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: Colour(0),
                },
                pos: I64Vec3::new(x * STUD, y * PLATE, z * STUD),
                orient: Orientation::IDENTITY,
                flags: BrickFlags::default(),
                state: 0,
            };
            world.place(&reg, brick).unwrap();
        };
        for (x, z) in (0..24).map(|k| (k % 6, k / 6)) {
            put("plate_1x1", x, 0, z);
            if (x == 0 || x == 5 || z == 0 || z == 3) && gap != Some((x, z)) {
                put("brick_1x1", x, 1, z);
            }
        }
        world
    }

    #[test]
    fn a_boat_is_dry_inside_up_to_its_rim() {
        let reg = ShapeRegistry::builtin();
        let hull = of(&reg, &boat(None)).unwrap();
        assert_eq!(hull.size, (6, 4));
        for (k, &c) in hull.columns.iter().enumerate() {
            let inside = (1..5).contains(&(k % 6)) && (1..3).contains(&(k / 6));
            // (As high as its walls, its floor with it.)
            assert_eq!(c, if inside { (0, 4) } else { (0, 0) }, "column {k}");
        }
    }

    #[test]
    fn who_stands_in_a_boat_is_in_its_hold_and_who_swims_beside_it_is_not() {
        let hull = of(&ShapeRegistry::builtin(), &boat(None)).unwrap();
        let low = hull.corner.as_dvec3();
        assert!(hull.holds(low + DVec3::new(25.0, 10.0, 15.0)));
        assert!(!hull.holds(low + DVec3::new(25.0, 10.0, -5.0)), "beside");
        assert!(!hull.holds(low + DVec3::new(25.0, 20.0, 15.0)), "over it");
    }

    #[test]
    fn a_boat_with_a_hole_in_its_side_is_wet_inside() {
        assert_eq!(of(&ShapeRegistry::builtin(), &boat(Some((3, 0)))), None);
    }

    #[test]
    fn hulls_are_sent_again_only_when_others_are_near() {
        let hull = of(&ShapeRegistry::builtin(), &boat(None)).unwrap();
        let here = (DVec3::ZERO, DQuat::IDENTITY);
        let mut near = Near::default();
        assert!(near.take(std::iter::empty(), DVec3::ZERO).is_none());
        let one = || std::iter::once((7, &hull, DVec3::ZERO, here));
        let (heads, columns) = near.take(one(), DVec3::ZERO).unwrap();
        assert_eq!((heads.len(), columns.unwrap().len()), (4, 6));
        assert!(near.take(one(), DVec3::Y).unwrap().1.is_none());
        near.changed(7);
        assert!(near.take(one(), DVec3::Y).unwrap().1.is_some());
        // Gone: it's told so, once.
        let far = DVec3::splat(1e5);
        assert_eq!(near.take(one(), far).unwrap().0, [[0.0; 4]]);
        assert!(near.take(one(), far).is_none());
    }
}
