//! Going down a slide: whoever's on its wet plastic is pulled the way it
//! falls, and only steers a little.

use super::*;

/// How hard (units/s²) it pulls where it falls as far as it goes along, and
/// how fast (units a second) one gets on it at most.
const PULL: f64 = 1000.0;
const FASTEST: f64 = 460.0;
/// How far round (units) the feet it's looked at which way it falls: as far
/// as a slope is long, as feet and rays take it for a step.
const ROUND: i32 = 30;
/// What's this much higher at the side is a rail, and what's this much lower
/// is past the slide's edge (units).
const RAIL: f64 = 4.0;
const EDGE: f64 = 26.0;

/// How far the ground at `feet` falls, and which way: level, as long as it
/// falls for each unit along.
fn falls(t: &Terrain, feet: DVec3) -> DVec3 {
    let height = |by: DVec3| {
        let from = feet + by + DVec3::Y * RAIL;
        let hit = t.raycast_firm(from, DVec3::NEG_Y, RAIL + EDGE);
        hit.map(|(.., far)| RAIL - far)
    };
    let Some(here) = height(DVec3::ZERO) else {
        return DVec3::ZERO;
    };
    let along = |a: DVec3| {
        // (A ray that starts in something, as a rail, has gone no way at
        // all.)
        let last = (10..=ROUND)
            .step_by(10)
            .map_while(|k| height(a * k as f64).filter(|h| *h < RAIL - 0.1))
            .last();
        a * last.map_or(0.0, |h| (here - h).max(0.0)) / ROUND as f64
    };
    along(DVec3::X) + along(DVec3::NEG_X) + along(DVec3::Z) + along(DVec3::NEG_Z)
}

impl FlyController {
    /// `dt` seconds of being pulled down the slide at `feet`, if they're on
    /// one.
    pub(super) fn slide(&mut self, t: &Terrain, feet: DVec3, dt: f64) {
        let on = self.on_ice && under(t, feet) == Some(brickstead_common::colour::SLIDE);
        if on {
            self.skid = (self.skid + falls(t, feet) * PULL * dt).clamp_length_max(FASTEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use brickstead_common::colour;
    use brickstead_common::lattice::{SectionPos, WorldBox};
    use brickstead_worldgen::realms::rooms::{Floor, Kind};
    use glam::{I64Vec3, IVec3};

    use super::*;

    /// The first floor of pools there is, 4 × 4 sections of it.
    fn pools() -> (Terrain, WorldBox) {
        let seed = 55;
        let is = |f: &Floor| f.kind == Kind::Pools;
        let floor = (1..=6)
            .flat_map(|d| Floor::all(seed, d))
            .find(is)
            .expect("one");
        let at = SectionPos::containing(I64Vec3::new(0, floor.floor, 0)).0;
        let near = (0..16).map(|k| SectionPos(at + IVec3::new(k % 4, 0, k / 4)));
        let all = WorldBox {
            min: I64Vec3::new(0, floor.floor - 60, 0),
            max: I64Vec3::new(4 * 640, floor.floor + 120, 4 * 640),
        };
        (Terrain::made(seed, near), all)
    }

    /// Whoever only stands at the top of a pools' slide is at its foot soon
    /// after, and quicker than one walks.
    #[test]
    fn one_goes_down_a_slide_by_itself() {
        let (t, all) = pools();
        let mut top: Option<I64Vec3> = None;
        t.world.query(t.registry(), all, |_, b| {
            if b.kind.colour == colour::SLIDE && top.is_none_or(|p| b.pos.y > p.y) {
                top = Some(b.pos);
            }
        });
        let top = top.expect("a slide").as_dvec3();
        let from = top + DVec3::new(20.0, 13.0, 6.0);
        let mut camera = Camera::new(from + DVec3::Y * EYE);
        let mut fly = FlyController {
            walking: true,
            ..Default::default()
        };
        let mut fastest: f64 = 0.0;
        for _ in 0..90 {
            let was = camera.pos;
            fly.update(&mut camera, 1.0 / 60.0, Some(&t));
            fastest = fastest.max((camera.pos - was).with_y(0.0).length() * 60.0);
        }
        let went = camera.pos - DVec3::Y * EYE - from;
        assert!(went.z > 150.0 && went.y < -50.0, "{went}");
        assert!(went.x.abs() < 15.0, "{went}");
        assert!(fastest > 1.3 * WALK_SPEED, "{fastest}");
    }
}
