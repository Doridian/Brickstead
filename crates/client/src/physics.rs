//! Moving a box through bricks: swept, one axis at a time, against the
//! bricks' occupancy boxes. Used for walking.

use brickstead_common::lattice::WorldBox;
use brickstead_common::runoff;
use brickstead_common::water::{Fluid, Q};
use brickstead_worldgen::SEA_LEVEL;
use brickstead_worldgen::swell::{self, Sea, Sizes};
use glam::{DVec3, I64Vec3};

use crate::terrain::Terrain;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb {
    pub fn intersects(self, b: WorldBox) -> bool {
        let (min, max) = (b.min.as_dvec3(), b.max.as_dvec3());
        self.min.cmplt(max).all() && min.cmplt(self.max).all()
    }

    pub fn translate(self, d: DVec3) -> Self {
        Self {
            min: self.min + d,
            max: self.max + d,
        }
    }
}

/// Whether `b` is in water.
pub fn wet(terrain: &Terrain, b: Aabb) -> bool {
    fluid(terrain, b) == Some(Fluid::Water)
}

/// The sea's surface as it moves now, near the camera: its swell, and how
/// far wakes and splashes raise it there.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    /// The swell at the camera.
    pub sea: Sea,
    /// How high its waves are round about, if not alike, and the wind.
    pub sizes: Option<(Sizes, [f32; 2])>,
    /// On the weather clock.
    pub secs: f64,
    pub wake: f64,
}

impl Surface {
    /// The swell at (x, z).
    pub fn sea_at(&self, x: f64, z: f64) -> Sea {
        match &self.sizes {
            // (None where it's frozen over.)
            Some((sizes, wind)) if self.sea.most() > 0.0 => {
                Sea::sized(sizes.at(x, z), *wind).surging()
            }
            _ => self.sea,
        }
    }

    /// How much of `sea`, the swell at (x, z), the water there has in
    /// `terrain`.
    pub(crate) fn part(sea: &Sea, terrain: &Terrain, x: f64, z: f64) -> f64 {
        let cell = |cx, cz| crate::mesh::cell_share(terrain.registry(), terrain.world(), cx, cz);
        let corner = |gx, gz| swell::corner(cell, gx, gz);
        sea.part(swell::share_at(corner, x, z))
    }

    /// How far (units) the sea stands over its level at (x, z).
    fn rise(&self, terrain: &Terrain, x: f64, z: f64) -> f64 {
        Self::part(&self.sea, terrain, x, z) * self.sea.height(x, z, self.secs) + self.wake
    }

    /// The most it can stand over or under it.
    fn most(&self) -> f64 {
        self.sea.most() + self.wake.abs()
    }
}

/// How far (units) the player may have gone since they were seen to be in a
/// boat's hold.
const IN_HOLD: f64 = 20.0;

/// The fluid `b` is in, if it is in one: in the sea, as high as its waves
/// stand there now.
pub fn fluid(terrain: &Terrain, b: Aabb) -> Option<Fluid> {
    fluid_in(terrain, b).map(|(f, _)| f)
}

/// The same, and how high (y) the highest of it goes.
pub fn fluid_in(terrain: &Terrain, b: Aabb) -> Option<(Fluid, f64)> {
    let mid = (b.min + b.max) / 2.0;
    if terrain.in_hold.is_some_and(|p| p.distance(mid) < IN_HOLD) {
        return None;
    }
    let level = SEA_LEVEL as f64;
    // (Only near its surface do they matter.)
    let sea = terrain
        .surface
        .filter(|s| b.min.y < level + s.most() && b.max.y > level - s.most());
    let most = sea.map_or(0.0, |s| s.most() + 1.0);
    let rise = sea.map_or(0.0, |s| s.rise(terrain, mid.x, mid.z));
    let region = WorldBox {
        min: (b.min - DVec3::Y * most).floor().as_i64vec3(),
        max: (b.max + DVec3::Y * most).ceil().as_i64vec3(),
    };
    let mut found: Option<(Fluid, f64)> = None;
    terrain.fluid_boxes(region, |w, f| {
        let mut top = w.max.y as f64;
        if f == Fluid::Water && w.max.y == SEA_LEVEL {
            top += rise;
        }
        let over = |a: usize| b.min[a] < w.max[a] as f64 && b.max[a] > w.min[a] as f64;
        let here = over(0) && over(2) && b.min.y < top && b.max.y > w.min.y as f64;
        if here && found.is_none_or(|(_, was)| was < top) {
            found = Some((f, top));
        }
    });
    found
}

/// How the sea moves what floats at `p` in it (units a second); nothing in
/// other water.
pub fn carried(terrain: &Terrain, p: DVec3) -> DVec3 {
    let Some(s) = terrain.surface else {
        return DVec3::ZERO;
    };
    let level = SEA_LEVEL as f64;
    let stud = brickstead_common::lattice::UNITS_PER_STUD as f64;
    // The sea's there if it's wet just under its level.
    let at = DVec3::new(p.x, level - 1.0, p.z);
    let region = WorldBox {
        min: at.floor().as_i64vec3(),
        max: at.floor().as_i64vec3() + I64Vec3::new(1, 2, 1),
    };
    let mut open = false;
    terrain.fluid_boxes(region, |w, f| {
        open |= f == Fluid::Water && w.max.y == SEA_LEVEL
    });
    if !open || p.y > level + s.most() + stud {
        return DVec3::ZERO;
    }
    let top = level + s.rise(terrain, p.x, p.z);
    let deep = top - p.y;
    let sea = s.sea.there(p.x, p.z, s.secs);
    Surface::part(&s.sea, terrain, p.x, p.z) * (sea.motion(deep) + sea.roller(deep))
}

/// How the water at `p` runs (units a second): a river's current, or how what
/// has run somewhere slopes (`runoff.rs`).
pub fn current(terrain: &Terrain, p: DVec3) -> DVec3 {
    let column = runoff::column(p);
    let top = |c: (i64, i64), y: f64, down: i64, up: i64| {
        let y = y.floor() as i64;
        (terrain
            .world()
            .water_spans(c.0, c.1, (y - down) * Q, (y + up) * Q)
            .iter())
        .map(|s| s.1 as f64 / Q as f64)
        .min_by(|a, b| (a - y as f64).abs().total_cmp(&(b - y as f64).abs()))
    };
    let Some(here) = top(column, p.y, 60, 60) else {
        return DVec3::ZERO;
    };
    if (here - SEA_LEVEL as f64).abs() < 1.0 {
        return DVec3::ZERO;
    }
    match brickstead_worldgen::rivers::at(terrain.seed(), p.x, p.z) {
        Some(r) if r.stands_at(here.round() as i64) => {
            DVec3::new(r.dir.x * r.speed, 0.0, r.dir.y * r.speed)
        }
        _ => {
            let told = runoff::told_in(terrain.world(), column, here);
            let [x, z] = told.unwrap_or_else(|| {
                let [x, z, _] = runoff::sloping(column, here, top);
                [x, z]
            });
            DVec3::new(x as f64, 0.0, z as f64)
        }
    }
}

/// Move `b` by up to `delta`: vertically first, then along x and z, each
/// stopped by the first brick in the way, the world's or a loose
/// construct's. Returns how far it moved and on which axes it was stopped.
/// Boxes it already overlaps don't stop it, so it can always get out of a
/// brick placed on it.
pub fn sweep(terrain: &Terrain, b: Aabb, delta: DVec3) -> (DVec3, [bool; 3]) {
    let (moved, blocked, _) = sweep_by(terrain, b, delta);
    (moved, blocked)
}

/// As [`sweep`], and which construct stopped it across (along x or z), if
/// one did.
pub fn sweep_by(terrain: &Terrain, b: Aabb, delta: DVec3) -> (DVec3, [bool; 3], Option<u32>) {
    let (moved, blocked, by) = sweep_past(terrain, b, delta, true);
    (moved, blocked, by[2].or(by[0]))
}

/// As [`sweep`] down (or up), and which construct it came down on.
pub fn drop_onto(terrain: &Terrain, b: Aabb, dy: f64) -> (DVec3, [bool; 3], Option<u32>) {
    let (moved, blocked, by) = sweep_past(terrain, b, DVec3::Y * dy, true);
    (moved, blocked, by[1])
}

/// Something this little (units) into a construct only touches it: turning a
/// touch, a deck comes up by as much under whoever stands on it.
const TOUCH: f64 = 1e-3;

/// How far `b` goes by `delta` if only the world's own bricks are in its
/// way: when it's a construct that moves it.
pub fn carry(terrain: &Terrain, b: Aabb, delta: DVec3) -> DVec3 {
    sweep_past(terrain, b, delta, false).0
}

/// How far `b` has to go to be out of the constructs that have moved into
/// it: up onto what's come up under its feet by `step` or less, or else
/// the shortest way. As far as the world lets it.
pub fn pushed_out(terrain: &Terrain, b: Aabb, step: f64) -> DVec3 {
    let mut out = DVec3::ZERO;
    for _ in 0..4 {
        let b = b.translate(out);
        // The way out of the one it's deepest in.
        let mut worst: Option<DVec3> = None;
        terrain.construct_boxes(b.min + TOUCH, b.max - TOUCH, |_, lo, hi| {
            let up = hi.y - b.min.y;
            let ways = [
                DVec3::Y * up,
                DVec3::X * (hi.x - b.min.x),
                DVec3::X * (lo.x - b.max.x),
                DVec3::Z * (hi.z - b.min.z),
                DVec3::Z * (lo.z - b.max.z),
                DVec3::Y * (lo.y - b.max.y),
            ];
            let way = if up <= step {
                ways[0]
            } else {
                let far = |v: &&DVec3| v.length_squared();
                *(ways.iter())
                    .min_by(|a, b| far(a).total_cmp(&far(b)))
                    .expect("six ways")
            };
            if worst.is_none_or(|w| way.length_squared() > w.length_squared()) {
                worst = Some(way);
            }
        });
        let Some(way) = worst else {
            break;
        };
        out += carry(terrain, b, way);
    }
    out
}

/// The same, with or without `constructs` in its way; and which of them
/// stopped it on each axis.
fn sweep_past(
    terrain: &Terrain,
    b: Aabb,
    delta: DVec3,
    constructs: bool,
) -> (DVec3, [bool; 3], [Option<u32>; 3]) {
    let mut b = b;
    let mut moved = DVec3::ZERO;
    let mut blocked = [false; 3];
    let mut by = [None; 3];
    for axis in [1, 0, 2] {
        let want = delta[axis];
        if want == 0.0 {
            continue;
        }
        let mut step = DVec3::ZERO;
        step[axis] = want;
        let reach = b.translate(step);
        let region = WorldBox {
            min: b.min.min(reach.min).floor().as_i64vec3() - I64Vec3::ONE,
            max: b.max.max(reach.max).ceil().as_i64vec3() + I64Vec3::ONE,
        };
        let mut d = want;
        // How far a box lets it go (as far as it wants, if it's not in
        // the way, or in it by more than `eps` already).
        let allows = |omin: DVec3, omax: DVec3, eps: f64| -> f64 {
            // Only boxes overlapping on the other two axes can stop us.
            let across = (0..3)
                .filter(|&a| a != axis)
                .all(|a| omin[a] < b.max[a] && b.min[a] < omax[a]);
            if !across {
                want
            } else if want > 0.0 && omin[axis] >= b.max[axis] - eps {
                want.min(omin[axis] - b.max[axis])
            } else if want < 0.0 && omax[axis] <= b.min[axis] + eps {
                want.max(omax[axis] - b.min[axis])
            } else {
                want
            }
        };
        // Nearer along the way it's going.
        let nearer = |a: f64, b: f64| if want > 0.0 { a < b } else { a > b };
        terrain.solid_boxes(region, |o| {
            let a = allows(o.min.as_dvec3(), o.max.as_dvec3(), 1e-6);
            if nearer(a, d) {
                d = a;
            }
        });
        let mut loose = (want, None);
        if constructs {
            let (min, max) = (region.min.as_dvec3(), region.max.as_dvec3());
            terrain.construct_boxes(min, max, |id, omin, omax| {
                let a = allows(omin, omax, 1.01 * TOUCH);
                if nearer(a, loose.0) {
                    loose = (a, Some(id));
                }
            });
        }
        // A construct stopping it across at least as soon as the world does
        // is what it walked into.
        if loose.1.is_some() && !nearer(d, loose.0) {
            d = loose.0;
            by[axis] = loose.1;
        }
        if d != want {
            blocked[axis] = true;
        }
        b.min[axis] += d;
        b.max[axis] += d;
        moved[axis] = d;
    }
    (moved, blocked, by)
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::orientation::Orientation;
    use brickstead_common::protocol::{Moved, ServerMsg, WireBrick};
    use brickstead_common::shape::BrickKind;
    use brickstead_common::world::Brick;
    use glam::I64Vec3;

    use super::*;

    #[test]
    fn running_water_carries_swimmers_down_its_slope() {
        let mut t = Terrain::new(1);
        for (x, z) in (0..20).flat_map(|x| (0..6).map(move |z| (x, z))) {
            let top = 40_000 - 2 * x;
            let water = [((top - 30) * Q, top * Q, false)];
            t.world.set_water(x, z, 39_000 * Q, 41_000 * Q, &water);
        }
        let way = current(&t, DVec3::new(95.0, 39_980.0, 35.0));
        assert!(way.x > 30.0 && way.z.abs() < 1.0, "{way}");
        let over = current(&t, DVec3::new(95.0, 40_400.0, 35.0));
        assert_eq!(over, DVec3::ZERO, "not who's high over it");
    }

    /// A loose 2 × 2 brick stops a box walked into it, and says which
    /// construct it was; turned a quarter round, it still does, where it
    /// lies now.
    #[test]
    fn constructs_stop_what_walks_into_them() {
        let mut t = Terrain::new(1);
        let brick = Brick {
            kind: BrickKind {
                shape: t.registry().by_name("brick_2x2").unwrap(),
                colour: colour::RED,
            },
            pos: I64Vec3::new(0, 1000, 0),
            orient: Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        };
        t.handle(
            ServerMsg::ConstructSpawn {
                id: 7,
                bricks: vec![WireBrick::new(&brick)],
                centre: [10, 1006, 10],
                cables: Vec::new(),
            },
            &mut |_| {},
        );
        let body = Aabb {
            min: DVec3::new(-40.0, 1000.0, 5.0),
            max: DVec3::new(-30.0, 1010.0, 15.0),
        };
        let (moved, blocked, by) = sweep_by(&t, body, DVec3::new(100.0, 0.0, 0.0));
        assert!((moved.x - 30.0).abs() < 1e-6, "{moved}");
        assert!(blocked[0]);
        assert_eq!(by, Some(7));
        // Moved 50 along +x: it stops the box that much later.
        t.handle(
            ServerMsg::ConstructsMove(vec![Moved::new(
                7,
                DVec3::new(50.0, 0.0, 0.0),
                glam::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            )]),
            &mut |_| {},
        );
        let (moved, _, by) = sweep_by(&t, body, DVec3::new(200.0, 0.0, 0.0));
        assert!((moved.x - 80.0).abs() < 1e-3, "{moved}");
        assert_eq!(by, Some(7));
        // Nothing else stops it.
        let (moved, _, by) = sweep_by(&t, body.translate(DVec3::Y * 100.0), DVec3::X * 200.0);
        assert_eq!((moved.x, by), (200.0, None));
    }
}
