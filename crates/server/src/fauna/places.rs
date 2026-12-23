//! Places to go: somewhere that suits, a tree to sit in, a flower, a bank to
//! drink from.

use glam::DVec3;
use superbrick_common::fauna::{Act, Species};

use super::way::{ahead, towards};
use super::{Fauna, medium};

impl Fauna {
    /// Somewhere about `far` units from `from`, roughly along `dir` if
    /// that's given, where `species` can be.
    pub(super) fn somewhere(
        &mut self,
        species: Species,
        from: DVec3,
        dir: Option<DVec3>,
        far: (f64, f64),
        suits: impl Fn(&super::Spot) -> bool,
    ) -> Option<DVec3> {
        let m = medium(species);
        let body = species.body(Act::Idle, false);
        // (The first there is, if there's none with room to turn round.)
        let mut tight = None;
        let found = (0..9).find_map(|k| {
            let d = match dir {
                // Wider off it each time.
                Some(d) => {
                    let off = 0.3 * k as f64 * self.rng.range(-1.0, 1.0);
                    ahead(towards(d) + off)
                }
                None => self.rng.way(),
            };
            let p = from + d * self.rng.range(far.0, far.1) * (1.0 - 0.06 * k as f64);
            let s = self.map.at(p).filter(|s| m.holds(s) && suits(s))?;
            // (Not up on somebody's house, nor down a hole.)
            let steep = (s.ground - from.y).abs() > 40.0 + 0.6 * far.1;
            if steep && species != Species::Duck {
                return None;
            }
            let p = p.with_y(super::surface(species, &s));
            let look = super::Look::new(&self.map, p.y);
            if (body.as_ref()).is_none_or(|b| super::body::roomy(&look, b, p)) {
                return Some(p);
            }
            tight = tight.or(Some(p));
            None
        });
        found.or(tight)
    }

    /// A place on top of a tree about `far` from `from`.
    pub(super) fn perch(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let all: Vec<DVec3> = (self.map.near(from, 3))
            .flat_map(|t| t.perches.iter().map(|p| p.as_dvec3()))
            .filter(|p| (far.0..far.1).contains(&(*p - from).with_y(0.0).length()))
            .collect();
        (!all.is_empty()).then(|| all[self.rng.below(all.len())])
    }

    /// As `perch`, or on a post or the edge of a roof: crows aren't choosy.
    pub(super) fn lookout(&mut self, from: DVec3, far: (f64, f64)) -> Option<DVec3> {
        let near = |p: &DVec3| {
            (far.0..far.1).contains(&(*p - from).with_y(0.0).length())
                && (p.y - from.y).abs() < 700.0
        };
        let all: Vec<DVec3> = (self.map.near(from, 2))
            .flat_map(|t| t.lookouts.iter().map(|p| p.as_dvec3()))
            .filter(near)
            .collect();
        if all.is_empty() || self.rng.chance(0.4) {
            return self
                .perch(from, far)
                .or_else(|| all.get(self.rng.below(all.len())).copied());
        }
        Some(all[self.rng.below(all.len())])
    }

    pub(super) fn flower(&mut self, from: DVec3, far: f64) -> Option<DVec3> {
        let all: Vec<DVec3> = (self.map.near(from, 1))
            .flat_map(|t| t.flowers.iter().map(|p| p.as_dvec3()))
            .filter(|p| p.distance(from) < far && p.distance(from) > 8.0)
            .collect();
        (!all.is_empty()).then(|| all[self.rng.below(all.len())])
    }

    /// The nearest trunk to `p`: its middle, how thick it is (half), its
    /// foot's height, and how high it's bare.
    pub(super) fn trunk(&self, p: DVec3) -> Option<(DVec3, f64)> {
        let all = self.map.near(p, 1).flat_map(|t| t.trunks.iter());
        let (foot, bare) =
            all.min_by_key(|t| (t.0.as_dvec3() - p).with_y(0.0).length_squared() as i64)?;
        Some((foot.as_dvec3(), *bare as f64))
    }

    /// Dry land by the water near `p`, facing it: where, and the water.
    pub(super) fn bank(&mut self, p: DVec3, far: f64) -> Option<(DVec3, DVec3)> {
        for _ in 0..10 {
            let d = self.rng.way();
            // Out from here, to where it changes.
            let wet = self.map.at(p)?.water.is_some();
            let mut last = p;
            let mut r = 12.0;
            while r < far {
                let q = p + d * r;
                let Some(s) = self.map.at(q) else { break };
                if s.water.is_some() != wet {
                    let (dry, water) = if wet { (q + d * 9.0, last) } else { (last, q) };
                    let Some(land) = self.map.at(dry) else { break };
                    if land.water.is_none() && (land.ground - p.y).abs() < 40.0 {
                        return Some((dry.with_y(land.ground), water));
                    }
                    break;
                }
                (last, r) = (q, r + 12.0);
            }
        }
        None
    }
}
