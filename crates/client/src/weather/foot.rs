//! What tornadoes stand on, and so what they throw up: the dust of a field
//! or a beach, snow, chips of ice, a lake's spray.

use brickstead_common::colour;
use brickstead_common::season::{self, Year};
use brickstead_common::shape::{Colour, ShapeRegistry};
use brickstead_common::water;
use brickstead_common::world::World;
use brickstead_worldgen::noise::smoothstep;
use brickstead_worldgen::weather::whirl::Twister;
use brickstead_worldgen::{SEA_LEVEL, WorldGen, biome};
use glam::{DVec3, Vec3};

/// The foot of a tornado.
#[derive(Clone, Copy, Debug)]
pub struct Foot {
    /// How high (units, world) the ground or water is there.
    pub ground: f64,
    /// The colour of what's thrown up, in linear light.
    pub dust: Vec3,
}

/// What water's thrown up as, snow and ice, and the earth under grass. (More
/// than white: light goes about in them till it comes out again, where dust
/// swallows it.)
const SPRAY: Vec3 = Vec3::new(1.05, 1.2, 1.3);
const POWDER: Vec3 = Vec3::new(1.45, 1.52, 1.6);
const EARTH: Vec3 = Vec3::new(0.4, 0.31, 0.22);

/// Seconds between looks at the ground, and it takes about as many to change
/// over to what was seen.
const LOOK: f64 = 0.25;
const EASE: f64 = 0.8;

/// The feet of the tornadoes near, as they move over the land.
#[derive(Default)]
pub struct Feet {
    /// Where each was, in the order they're given, as it's shown, and as it
    /// was last seen to be.
    were: Vec<(DVec3, Foot, Foot)>,
    wait: f64,
}

impl Feet {
    /// What each of `twisters` stands on, `dt` seconds on. `land` says it of
    /// a place, if anything's known of it.
    pub fn under(
        &mut self,
        dt: f64,
        twisters: Vec<Twister>,
        land: impl Fn(f64, f64) -> Option<Foot>,
    ) -> Vec<(Twister, Foot)> {
        self.wait -= dt;
        let look = self.wait <= 0.0;
        if look {
            self.wait = LOOK;
        }
        let ease = 1.0 - (-dt / EASE).exp();
        let were = std::mem::take(&mut self.were);
        (twisters.into_iter())
            .map(|t| {
                let at = DVec3::new(t.x, 0.0, t.z);
                // (A new one may come in before it: known by where it is.)
                let was = were.iter().find(|w| w.0.distance(at) < 800.0);
                let to = match was {
                    Some(w) if !look => w.2,
                    _ => around(&t, &land),
                };
                let mut now = was.map_or(to, |w| w.1);
                now.ground += (to.ground - now.ground) * ease;
                now.dust += (to.dust - now.dust) * ease as f32;
                self.were.push((at, now, to));
                (t, now)
            })
            .collect()
    }
}

/// What's under `t` and round its foot, taken together.
fn around(t: &Twister, land: impl Fn(f64, f64) -> Option<Foot>) -> Foot {
    let r = t.wide;
    let places = [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)];
    let feet: Vec<Foot> = (places.iter())
        .filter_map(|(x, z)| land(t.x + x, t.z + z))
        .collect();
    let many = feet.len().max(1) as f32;
    let dust = feet.iter().map(|f| f.dust).sum::<Vec3>() / many;
    match feet.first() {
        Some(f) => Foot {
            ground: f.ground,
            dust,
        },
        None => Foot {
            ground: SEA_LEVEL as f64,
            dust: EARTH,
        },
    }
}

/// What's at (x, z): as it is, where that's here, or else as it's made.
pub fn land(
    x: f64,
    z: f64,
    made: &WorldGen,
    world: Option<(&ShapeRegistry, &World)>,
    year: &Year,
) -> Option<Foot> {
    let (ix, iz) = (x.floor() as i64, z.floor() as i64);
    let far = made.far(ix, iz);
    let mut wet = far.water.map(|w| w as f64);
    let (mut ground, mut top) = (far.height as f64, far.colour);
    // (From over a tall house, down to the bottom of a pit.)
    const OVER: f64 = 900.0;
    const DOWN: f64 = 1500.0;
    if let Some((reg, world)) = world {
        let from = DVec3::new(x, wet.unwrap_or(ground).max(ground) + OVER, z);
        // (Trees and plants are in its way, not under it.)
        let firm = |b: &brickstead_common::world::Brick| {
            let leaves = colour::finish(b.kind.colour) == colour::Finish::Leaf
                || matches!(b.kind.colour, colour::BARK | colour::BARK_DARK);
            !leaves && reg.get(b.kind.shape).is_some_and(|s| !s.is_soft())
        };
        let hit = world.raycast_by(reg, from, DVec3::NEG_Y, DOWN, firm);
        if let Some(hit) = hit
            && let Some(brick) = world.get(hit.brick)
        {
            ground = from.y - hit.t;
            top = brick.kind.colour;
            let (lo, hi) = (ground as i64 * water::Q, from.y as i64 * water::Q);
            let stud = brickstead_common::lattice::UNITS_PER_STUD as i64;
            let spans = world.water_spans(ix.div_euclid(stud), iz.div_euclid(stud), lo, hi);
            let tops = spans.iter().map(|s| s.1 as f64 / water::Q as f64);
            wet = tops.reduce(f64::max);
        }
    }
    if let Some(level) = wet
        && level > ground
    {
        let iced = far.colour == colour::ICE;
        return Some(Foot {
            ground: level,
            dust: if iced { POWDER } else { SPRAY },
        });
    }
    // Snow that lies there in winter.
    let warm = biome::temperature(made.seed(), x, z);
    let cold = smoothstep(0.1, 0.26, season::colder(year, warm) - warm) as f32;
    let lies = if year.chill > 0.0 { cold } else { 0.0 };
    Some(Foot {
        ground,
        dust: dust(top).lerp(POWDER, lies),
    })
}

/// What's thrown up off a ground of colour `top`.
fn dust(top: Colour) -> Vec3 {
    if top == colour::SNOW || top == colour::ICE {
        return POWDER;
    }
    let own = (crate::gi::palette().get(top.0 as usize)).map_or(EARTH, |c| c.min(Vec3::ONE));
    // Grass is torn up with the earth it's in, and any dust is paler than
    // what it's from.
    let much = if colour::finish(top) == colour::Finish::Turf {
        0.25
    } else {
        0.6
    };
    EARTH.lerp(own.powf(0.8), much)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_tornado_throws_up_is_what_it_stands_on() {
        let made = WorldGen::new(1, &ShapeRegistry::builtin());
        let year = Year::default();
        let mut seen = [0; 3];
        for (x, z) in (-60..60).flat_map(|z| (-60..60).map(move |x| (x * 1600, z * 1600))) {
            let far = made.far(x, z);
            let foot = land(x as f64, z as f64, &made, None, &year).expect("land");
            if let Some(level) = far.water {
                assert_eq!(foot.ground, level as f64);
                let iced = far.colour == colour::ICE;
                assert_eq!(foot.dust, if iced { POWDER } else { SPRAY });
                seen[0] += 1;
            } else if far.colour == colour::SNOW {
                assert_eq!((foot.ground, foot.dust), (far.height as f64, POWDER));
                seen[1] += 1;
            } else {
                assert!(foot.dust.max_element() < 1.0, "{:?}", far.colour);
                seen[2] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n > 20), "{seen:?}");
    }
}
