//! Those that live on the bottom: garden eels that sink into the sand when
//! somebody comes, crabs, starfish, seahorses among the weeds, and an octopus
//! that turns red and jets off.

use std::f64::consts::TAU;

use glam::DVec3;

use super::kinds::Kind;
use super::swimming::Fright;
use super::water::Water;
use crate::flocks::Random;

/// How near (units) one comes before they mind.
fn shy(kind: Kind) -> f64 {
    match kind {
        Kind::Eel => 150.0,
        Kind::Crab => 95.0,
        Kind::Octopus => 105.0,
        Kind::Seahorse => 70.0,
        _ => 0.0,
    }
}

/// How many live together, how far apart (units), and how level a place they
/// need: within how many units.
fn company(kind: Kind) -> ((u64, u64), f64, f64) {
    match kind {
        Kind::Eel => ((9, 18), 85.0, 30.0),
        Kind::Crab => ((2, 4), 90.0, 4.0),
        Kind::Starfish => ((2, 4), 110.0, 1.0),
        Kind::Seahorse => ((2, 4), 32.0, 30.0),
        _ => ((1, 1), 0.0, 4.0),
    }
}

/// How high over its foot a seahorse hangs.
const HANGS: f64 = 21.0;
/// How high an octopus rises on its way, at the most, and how much room it
/// takes.
const RISES: f64 = 60.0;
const OCTOPUS: f64 = 14.0;

/// On its way somewhere.
#[derive(Clone, Copy)]
struct Trip {
    from: DVec3,
    over: DVec3,
    to: DVec3,
    /// How far along it is, 0 to 1, and how much of that a second.
    done: f64,
    pace: f64,
}

impl Trip {
    fn at(&self, t: f64) -> DVec3 {
        let (a, b) = (self.from.lerp(self.over, t), self.over.lerp(self.to, t));
        a.lerp(b, t)
    }
}

pub struct Dweller {
    /// Its foot.
    pub at: DVec3,
    pub yaw: f64,
    pub own: f64,
    /// How far out it is, or swimming, 0 to 1.
    pub out: f64,
    /// Which way it's going, a unit long, while it's on its way.
    pub way: DVec3,
    /// How far through its steps or strokes it is (turns).
    pub beat: f64,
    trip: Option<Trip>,
    /// Seconds till it does something else, and till it looks what's under
    /// it.
    until: f64,
    look: f64,
    pub lost: f64,
}

pub struct Colony {
    pub kind: Kind,
    pub all: Vec<Dweller>,
    pub home: DVec3,
    pub age: f64,
    /// How frightened they are, 0 to 1.
    pub alarm: f64,
}

/// Where one can sit near `at`, on what's level over `wide` units.
fn seat(water: &dyn Water, at: DVec3, wide: f64, level: f64) -> Option<DVec3> {
    let from = at + DVec3::Y * 45.0;
    let y = water.under(from, 110.0)?;
    let spot = at.with_y(y);
    water.room(spot + DVec3::Y * 6.0, 10.0)?;
    let sides = [DVec3::X, DVec3::NEG_X, DVec3::Z, DVec3::NEG_Z];
    let flat = sides.into_iter().all(|s| {
        let under = water.under(from.with_y(y + 30.0) + s * wide, 30.0 + level);
        under.is_some_and(|u| (u - y).abs() < level)
    });
    flat.then_some(spot)
}

impl Colony {
    pub fn new(kind: Kind, home: DVec3, water: &dyn Water, rng: &mut Random) -> Option<Self> {
        let ((few, most), wide, level) = company(kind);
        let many = few + (rng.chance() * (most - few + 1) as f64) as u64;
        let mut all: Vec<Dweller> = Vec::new();
        for _ in 0..3 * many {
            let (a, far) = (rng.chance() * TAU, wide * rng.chance().sqrt());
            let at = home + DVec3::new(a.sin(), 0.0, a.cos()) * far;
            let Some(at) = seat(water, at, 9.0, level) else {
                continue;
            };
            let apart = 0.13 * wide;
            if all.len() == many as usize || all.iter().any(|d| d.at.distance(at) < apart) {
                continue;
            }
            all.push(Dweller {
                at,
                yaw: match kind {
                    // (They all look into the current.)
                    Kind::Eel => 0.7 * rng.chance() + home.x * 0.01,
                    _ => rng.chance() * TAU,
                },
                own: rng.chance(),
                out: if kind == Kind::Eel { 1.0 } else { 0.0 },
                way: DVec3::Y,
                beat: rng.chance(),
                trip: None,
                until: 20.0 * rng.chance(),
                look: rng.chance(),
                lost: 0.0,
            });
        }
        (!all.is_empty()).then_some(Self {
            kind,
            all,
            home,
            age: 0.0,
            alarm: 0.0,
        })
    }

    pub fn step(&mut self, dt: f64, water: &dyn Water, frights: &[Fright], rng: &mut Random) {
        let dt = dt.min(0.1);
        self.age += dt;
        let shy = shy(self.kind);
        let mut worst: f64 = 0.0;
        for d in &mut self.all {
            // Who's nearest, if that's near.
            let near = (frights.iter())
                .map(|f| (f.at, f.at.distance(d.at)))
                .filter(|f| f.1 < shy * (0.8 + 0.4 * d.own))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((_, far)) = near {
                worst = worst.max(1.0 - 0.6 * far / shy);
            }
            let from = near.map(|n| n.0);
            d.look -= dt;
            d.until -= dt;
            if d.look < 0.0 && d.trip.is_none() {
                d.look = 0.9 + 0.3 * d.own;
                // What it sits on may have been taken away, or something put
                // on it, or the water let out.
                let there = water.room(d.at + DVec3::Y * 4.0, 10.0);
                d.lost = if there.is_some_and(|r| r.0 > 0.0) {
                    0.0
                } else {
                    d.lost + 0.5
                };
                match water.under(d.at + DVec3::Y * 4.0, 200.0) {
                    Some(y) => d.at.y = y,
                    None => d.lost = 1.0,
                }
            }
            match self.kind {
                Kind::Eel => {
                    let quick = if from.is_some() { 5.0 } else { 0.35 };
                    if from.is_some() {
                        d.until = 1.5 + 4.0 * d.own;
                    }
                    let to = if d.until > 0.0 && from.is_some() || self.alarm > 0.3 {
                        0.0
                    } else {
                        1.0
                    };
                    d.out += (to - d.out).clamp(-quick * dt, quick * dt);
                }
                Kind::Seahorse => {
                    // Slowly round, now this way, now that.
                    d.yaw += 0.25 * (0.31 * self.age + TAU * d.own).sin() * dt;
                    d.beat = (d.beat + 6.0 * dt).fract();
                }
                Kind::Crab => d.scuttle(dt, water, self.home, from, rng),
                Kind::Octopus => d.jet(dt, water, self.home, from, rng),
                _ => {}
            }
        }
        self.alarm = (self.alarm - 0.22 * dt).max(worst);
        self.all.retain(|d| d.lost < 1.0);
    }
}

impl Dweller {
    /// One that's just to be looked at.
    pub fn shown_at(at: DVec3, yaw: f64) -> Self {
        Self {
            at,
            yaw,
            own: 0.5,
            out: 1.0,
            way: DVec3::Y,
            beat: 0.0,
            trip: None,
            until: 0.0,
            look: 0.0,
            lost: 0.0,
        }
    }

    /// Where it's drawn: a seahorse hangs in the water.
    pub fn shown(&self, age: f64) -> DVec3 {
        let t = age + 40.0 * self.own;
        let sway = DVec3::new((0.41 * t).sin(), 0.0, (0.33 * t).cos()) * 5.0;
        self.at + DVec3::Y * (HANGS + 6.0 * self.own + 2.5 * (0.7 * t).sin()) + sway
    }

    /// A crab: sideways, a little at a time.
    fn scuttle(
        &mut self,
        dt: f64,
        water: &dyn Water,
        home: DVec3,
        from: Option<DVec3>,
        rng: &mut Random,
    ) {
        let hurry = from.is_some();
        if self.trip.is_none() && (self.until < 0.0 || hurry) {
            self.until = 1.0 + 7.0 * rng.chance();
            let a = match from {
                Some(p) => {
                    let off = self.at - p;
                    off.x.atan2(off.z) + 1.6 * (rng.chance() - 0.5)
                }
                None => rng.chance() * TAU,
            };
            let far = 18.0 + 45.0 * rng.chance();
            let to = self.at + DVec3::new(a.sin(), 0.0, a.cos()) * far;
            let up = DVec3::Y * 9.0;
            let fits = to.with_y(home.y).distance(home) < 220.0;
            if fits
                && let Some(to) = seat(water, to, 6.0, 4.0)
                && (to.y - self.at.y).abs() < 14.0
                && water.open(self.at + up, to + up)
            {
                let pace = if hurry { 90.0 } else { 26.0 } / far;
                self.trip = Some(Trip {
                    from: self.at,
                    over: self.at.lerp(to, 0.5),
                    to,
                    done: 0.0,
                    pace,
                });
                // Its side to where it's going.
                self.yaw = a + TAU / 4.0;
            }
        }
        let Some(mut trip) = self.trip.take() else {
            self.out = (self.out - 3.0 * dt).max(0.0);
            return;
        };
        self.out = (self.out + 5.0 * dt).min(1.0);
        trip.done += trip.pace * dt;
        let at = trip.at(trip.done.min(1.0));
        self.beat = (self.beat + at.distance(self.at) / 14.0).fract();
        // (Over the steps in the ground between.)
        let y = water.under(at + DVec3::Y * 16.0, 60.0);
        let y = y.filter(|y| (y - at.y).abs() < 15.0).unwrap_or(at.y);
        self.at = at.with_y(self.at.y + (y - self.at.y) * (14.0 * dt).min(1.0));
        if trip.done < 1.0 {
            self.trip = Some(trip);
        } else {
            self.at = trip.to;
        }
    }

    /// An octopus: sits, and now and then, or when somebody comes, swims
    /// over to somewhere else.
    fn jet(
        &mut self,
        dt: f64,
        water: &dyn Water,
        home: DVec3,
        from: Option<DVec3>,
        rng: &mut Random,
    ) {
        let hurry = from.is_some();
        self.beat = (self.beat + if hurry { 1.4 } else { 0.8 } * dt).fract();
        if self.trip.is_none() && (self.until < 0.0 || hurry) {
            // (Looked for again soon, if there's none.)
            self.until = 0.3;
            let a = match from {
                Some(p) => {
                    let off = self.at - p;
                    off.x.atan2(off.z) + 2.4 * (rng.chance() - 0.5)
                }
                None => rng.chance() * TAU,
            };
            let far = if hurry { 170.0 } else { 60.0 } + 130.0 * rng.chance();
            let to = self.at + DVec3::new(a.sin(), 0.0, a.cos()) * far;
            if to.with_y(home.y).distance(home) < 600.0
                && let Some(to) = seat(water, to, 9.0, 4.0)
            {
                let trip = Trip {
                    from: self.at,
                    over: self
                        .at
                        .midpoint(to)
                        .with_y(self.at.y.max(to.y) + 2.0 * RISES),
                    to,
                    done: 0.0,
                    pace: if hurry { 190.0 } else { 55.0 } / far,
                };
                let up = DVec3::Y * OCTOPUS;
                let clear = (0..8).all(|k| {
                    let (a, b) = (
                        trip.at(k as f64 / 8.0) + up,
                        trip.at((k + 1) as f64 / 8.0) + up,
                    );
                    let fits = k == 7 || water.room(b, 20.0).is_some_and(|r| r.0 > 0.7 * OCTOPUS);
                    fits && water.open(a, b)
                });
                if clear {
                    self.trip = Some(trip);
                }
            }
        }
        let Some(mut trip) = self.trip.take() else {
            self.out = (self.out - 2.0 * dt).max(0.0);
            return;
        };
        // In thrusts, as it squeezes the water out.
        let thrust = 0.75 + 0.5 * (TAU * self.beat).sin();
        trip.done += trip.pace * thrust * dt;
        self.out = (4.0 * trip.done.min(1.0 - trip.done)).clamp(0.0, 1.0);
        let at = trip.at(trip.done.min(1.0));
        self.way = (at - self.at).normalize_or(self.way);
        self.at = at;
        if trip.done < 1.0 {
            self.trip = Some(trip);
        } else {
            self.at = trip.to;
            self.until = 15.0 + 30.0 * rng.chance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::swimming::tests::POOL;
    use super::*;

    const HOME: DVec3 = DVec3::new(300.0, 0.0, 100.0);

    fn colony(kind: Kind) -> (Colony, Random) {
        let mut rng = Random::new(5);
        let c = Colony::new(kind, HOME, &POOL, &mut rng).expect("room for it");
        (c, rng)
    }

    #[test]
    fn eels_sink_into_the_sand_when_somebody_comes_and_look_out_again() {
        let (mut c, mut rng) = colony(Kind::Eel);
        assert!(c.all.len() > 5);
        let near = [Fright {
            at: HOME + DVec3::Y * 30.0,
            reach: 400.0,
        }];
        for _ in 0..60 {
            c.step(1.0 / 60.0, &POOL, &near, &mut rng);
        }
        assert!(c.all.iter().all(|d| d.out == 0.0));
        for _ in 0..12 * 60 {
            c.step(1.0 / 60.0, &POOL, &[], &mut rng);
        }
        assert!(c.all.iter().all(|d| d.out == 1.0));
    }

    #[test]
    fn crabs_and_octopuses_get_about_and_stay_in_the_water() {
        for kind in [Kind::Crab, Kind::Octopus] {
            let (mut c, mut rng) = colony(kind);
            let from: Vec<DVec3> = c.all.iter().map(|d| d.at).collect();
            let mut far: f64 = 0.0;
            for k in 0..60 * 60 {
                let near = [Fright {
                    at: c.all[0].at + DVec3::new(40.0, 10.0, 0.0),
                    reach: 400.0,
                }];
                let frights = if k > 40 * 60 { &near[..] } else { &[] };
                c.step(1.0 / 60.0, &POOL, frights, &mut rng);
                for (d, from) in c.all.iter().zip(&from) {
                    far = far.max(d.at.distance(*from));
                    let room = POOL.room(d.at + DVec3::Y, 50.0).map_or(-1.0, |r| r.0);
                    assert!(room > 0.0, "{kind:?} at {}", d.at);
                }
            }
            assert!(far > 30.0, "{kind:?} went {far}");
        }
    }

    #[test]
    fn starfish_stay_where_they_are() {
        let (mut c, mut rng) = colony(Kind::Starfish);
        let from: Vec<DVec3> = c.all.iter().map(|d| d.at).collect();
        for _ in 0..600 {
            c.step(1.0 / 60.0, &POOL, &[], &mut rng);
        }
        assert!(c.all.iter().zip(from).all(|(d, f)| d.at == f));
    }
}
