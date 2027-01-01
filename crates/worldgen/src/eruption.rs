//! When volcanoes erupt, how strongly, and where their rocks come down: from
//! the seed's volcanoes and the weather's clock alone, so the server and all
//! players have the same.
//!
//! A volcano that rages (`volcano::fury`) smokes black and shakes the ground
//! for some minutes ([`WARNS`]), and then erupts. Those under the sea only
//! bubble.

use brickstead_common::weather::{Forced, Weather};
use glam::DVec3;

use super::biome;
use super::noise::smoothstep;
use super::volcano::{self, MOOD, RAGES, Volcano, lot};

/// How long (seconds) it rages before it erupts.
pub const WARNS: f64 = 300.0;
/// How long the weakest goes on, and how much longer the strongest.
const LASTS: f64 = 300.0;
const LONGER: f64 = 480.0;
/// One that was asked for: how long it warns and lasts (within the time the
/// server forces weather for), and how strong it is.
const ASKED_WARNS: f64 = 30.0;
const ASKED_LASTS: f64 = 230.0;
const ASKED_STRONG: f64 = 0.8;
/// How long it takes to get going and to die down.
const BEGINS: f64 = 8.0;
const ENDS: f64 = 45.0;
/// Further ahead than so many moods nobody can tell.
const AHEAD: i64 = 200;
/// A rock's thrown out every so many seconds, more often by strong ones.
const ROCKS: f64 = 2.6;
/// How long at most one flies.
const FLIES: f64 = 7.5;

/// An eruption of some volcano, or the minutes before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eruption {
    /// From when to when (seconds on the weather's clock).
    pub from: f64,
    pub to: f64,
    /// 0 for the weakest to 1.
    pub strong: f64,
}

/// What a volcano asked to erupt gets, if it's this one.
fn asked(v: &Volcano, forced: Option<Forced>) -> Option<Eruption> {
    let f = forced.filter(|f| f.kind == Weather::Eruption)?;
    (f.x == v.x as f64 && f.z == v.z as f64).then_some(Eruption {
        from: f.since + ASKED_WARNS,
        to: f.since + ASKED_WARNS + ASKED_LASTS,
        strong: ASKED_STRONG,
    })
}

/// That of mood `k`, if it's one that rages.
fn of_mood(v: &Volcano, k: i64) -> Option<Eruption> {
    let u = lot(v.x, v.z, k);
    if v.underwater || u < RAGES {
        return None;
    }
    let strong = (u - RAGES) / (1.0 - RAGES);
    let from = (k as f64 - lot(v.x, v.z, i64::MAX)) * MOOD + WARNS;
    Some(Eruption {
        from,
        to: from + LASTS + LONGER * strong,
        strong,
    })
}

/// Which mood `v` is in at `secs`.
fn mood(v: &Volcano, secs: f64) -> i64 {
    (secs / MOOD + lot(v.x, v.z, i64::MAX)).floor() as i64
}

/// The eruption `v` is in at `secs`, or that's about to come.
pub fn now(v: &Volcano, secs: f64, forced: Option<Forced>) -> Option<Eruption> {
    let natural = of_mood(v, mood(v, secs)).filter(|e| secs < e.to);
    let asked = asked(v, forced).filter(|e| secs < e.to);
    // (One that was on when it was asked isn't put off.)
    let on = |e: &Eruption| asked.is_none_or(|a| e.from <= a.from - ASKED_WARNS);
    natural.filter(on).or(asked)
}

/// The next of `v` after `secs` that comes by itself, or the one it's in.
pub fn next(v: &Volcano, secs: f64) -> Option<Eruption> {
    let k = mood(v, secs);
    (k..k + AHEAD)
        .filter_map(|k| of_mood(v, k))
        .find(|e| secs < e.to)
}

/// How angry `v` is: as `volcano::fury` has it, and all it can be when it's
/// asked to erupt.
pub fn fury(v: &Volcano, secs: f64, forced: Option<Forced>) -> f32 {
    let own = volcano::fury(v.x, v.z, secs);
    let Some(e) = asked(v, forced) else {
        return own;
    };
    let on = smoothstep(e.from - ASKED_WARNS, e.from, secs)
        * (1.0 - smoothstep(e.to, e.to + 0.5 * ENDS, secs));
    own.max((0.97 * on) as f32)
}

impl Eruption {
    /// How hard it goes at `secs`, 0 to 1: in surges, and nothing before.
    pub fn power(&self, secs: f64) -> f64 {
        if secs <= self.from || secs >= self.to {
            return 0.0;
        }
        let on = ((secs - self.from) / BEGINS).min(1.0) * ((self.to - secs) / ENDS).min(1.0);
        let t = secs - self.from;
        // (Any two that don't go together.)
        let surge = 0.75 + 0.15 * (t * 0.19).sin() + 0.1 * (t * 0.53 + 1.0).sin();
        on * surge * (0.6 + 0.4 * self.strong)
    }

    /// Where lava breaks out on the slopes of `v`, under its rim: in the
    /// gullies, on other sides each time.
    pub fn vents(&self, seed: u64, v: &Volcano) -> Vec<(i64, i64)> {
        const SIDES: i64 = 3;
        const TRIES: i64 = 8;
        let from = lot(v.x, v.z, self.from as i64 ^ 0x1a7a);
        let out = 1.25 * v.rim() as f64;
        let at = |k: i64| {
            let turn = (from + k as f64 / (SIDES * TRIES) as f64) * std::f64::consts::TAU;
            let (x, z) = (v.x as f64 + out * turn.cos(), v.z as f64 + out * turn.sin());
            (biome::natural_height(seed, x, z), (x as i64, z as i64))
        };
        let n = 1 + (self.strong * 2.99) as i64;
        (0..n.min(SIDES))
            .filter_map(|side| {
                let tries = (side * TRIES..(side + 1) * TRIES).map(at);
                tries.min_by(|a, b| a.0.total_cmp(&b.0)).map(|t| t.1)
            })
            .collect()
    }

    fn every(&self) -> f64 {
        ROCKS / (1.0 + self.strong)
    }

    /// The `k`th rock `v` throws out.
    fn rock(&self, v: &Volcano, k: i64) -> Rock {
        // (Each eruption throws others.)
        let key = (self.from as i64).wrapping_mul(1_000_003).wrapping_add(k);
        let [turn, far, high, size, late] =
            [1, 2, 3, 4, 5].map(|n| lot(v.x ^ (n * 7919), v.z, key));
        let turn = turn * std::f64::consts::TAU;
        // Most come down on the cone, a few beyond its foot.
        let out = v.radius() as f64 * (0.3 + 0.95 * far * (0.4 + 0.6 * self.strong));
        let way = DVec3::new(turn.cos(), 0.0, turn.sin());
        let from = DVec3::new(v.x as f64, v.lava as f64, v.z as f64);
        Rock {
            k,
            from: from + way * 0.3 * v.pool() as f64,
            to: from + way * out,
            rises: 500.0 + 900.0 * high,
            since: self.from + (k as f64 + late) * self.every(),
            flies: 4.5 + (FLIES - 4.5) * high,
            size: 12.0 + 18.0 * size * size,
        }
    }

    /// The rocks thrown out from `t0` up to `t1`.
    fn thrown<'a>(&'a self, v: &'a Volcano, t0: f64, t1: f64) -> impl Iterator<Item = Rock> + 'a {
        let on = |t: f64| ((t.clamp(self.from, self.to) - self.from) / self.every()).floor() as i64;
        // (Not as it dies down.)
        let last = self.to - 0.5 * ENDS;
        (on(t0) - 1..=on(t1))
            .filter(|k| *k >= 0)
            .map(|k| self.rock(v, k))
            .filter(move |r| (t0..t1).contains(&r.since) && r.since < last)
    }

    /// The rocks in the air at `secs`.
    pub fn rocks<'a>(&'a self, v: &'a Volcano, secs: f64) -> impl Iterator<Item = Rock> + 'a {
        self.thrown(v, secs - FLIES, secs)
            .filter(move |r| secs < r.lands())
    }

    /// Those that come down from `t0` up to `t1`.
    pub fn landing<'a>(
        &'a self,
        v: &'a Volcano,
        t0: f64,
        t1: f64,
    ) -> impl Iterator<Item = Rock> + 'a {
        self.thrown(v, t0 - FLIES, t1)
            .filter(move |r| (t0..t1).contains(&r.lands()))
    }
}

/// A rock on its way from a crater. (How high it comes down is for those who
/// know the land there: `to` is as high as `from`.)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rock {
    pub k: i64,
    from: DVec3,
    pub to: DVec3,
    rises: f64,
    pub since: f64,
    flies: f64,
    /// How wide it is (units).
    pub size: f64,
}

impl Rock {
    pub fn lands(&self) -> f64 {
        self.since + self.flies
    }

    /// Where it is at `secs`, coming down `ground` high.
    pub fn at(&self, secs: f64, ground: f64) -> DVec3 {
        let u = ((secs - self.since) / self.flies).clamp(0.0, 1.0);
        let to = self.to.with_y(ground);
        self.from.lerp(to, u) + DVec3::Y * (4.0 * self.rises * u * (1.0 - u))
    }
}

/// The volcano on land nearest to (x, z), up to so far off (units).
pub fn nearest(seed: u64, x: f64, z: f64, reach: i64) -> Option<Volcano> {
    let (ix, iz) = (x as i64, z as i64);
    let far = |v: &Volcano| (v.x as f64 - x).hypot(v.z as f64 - z);
    // (Near by first: each has to be worked out.)
    let mut r = (reach / 8).max(1);
    loop {
        let found = volcano::near(seed, (ix - r, ix + r), (iz - r, iz + r), 0)
            .filter(|v| !v.underwater && far(v) <= r as f64)
            .min_by(|a, b| far(a).total_cmp(&far(b)));
        if found.is_some() || r >= reach {
            return found;
        }
        r = (2 * r).min(reach);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Volcano> {
        let r = (-100_000, 100_000);
        volcano::near(55, r, r, 0).collect()
    }

    #[test]
    fn a_volcano_rages_for_minutes_before_it_erupts_and_till_it_is_over() {
        let mut seen = 0;
        for v in some().iter().filter(|v| !v.underwater) {
            let Some(e) = next(v, 0.0) else { continue };
            seen += 1;
            for t in [e.from - 0.6 * WARNS, e.from, e.to] {
                assert!(volcano::fury(v.x, v.z, t) >= 0.84, "{e:?} at {t}");
            }
            assert_eq!(now(v, e.from - 100.0, None), Some(e), "it's seen to come");
            assert_eq!(e.power(e.from - 1.0), 0.0);
            assert!(e.power(e.from + 60.0) > 0.25);
            assert_eq!(e.power(e.to + 1.0), 0.0);
        }
        assert!(seen > 5);
    }

    #[test]
    fn eruptions_come_every_few_hours_and_never_under_the_sea() {
        let all = some();
        let hours = 200.0;
        for v in all.iter().filter(|v| v.underwater) {
            assert_eq!(next(v, 0.0), None);
        }
        let land: Vec<_> = all.iter().filter(|v| !v.underwater).collect();
        let n: usize = (land.iter())
            .map(|v| {
                let moods = mood(v, 0.0)..mood(v, hours * 3600.0);
                moods.filter(|k| of_mood(v, *k).is_some()).count()
            })
            .sum();
        let apart = hours * land.len() as f64 / n as f64;
        assert!((3.0..6.0).contains(&apart), "{apart} hours");
    }

    #[test]
    fn the_one_asked_for_erupts_and_no_other() {
        let all = some();
        let land: Vec<_> = all.iter().filter(|v| !v.underwater).collect();
        let secs = 1000.0;
        let mut f = Forced::from(Weather::Eruption);
        (f.x, f.z, f.since) = (land[0].x as f64, land[0].z as f64, secs);
        let e = now(land[0], secs, Some(f)).unwrap();
        assert!(e.power(secs + 100.0) > 0.3);
        assert!(fury(land[0], secs + 100.0, Some(f)) > 0.9);
        assert_eq!(now(land[1], secs, Some(f)), now(land[1], secs, None));
    }

    /// The server asks tick by tick which come down, players frame by frame
    /// which are up.
    #[test]
    fn every_rock_that_flies_lands_once() {
        let all = some();
        let (v, e) = (all.iter()).find_map(|v| Some((v, next(v, 0.0)?))).unwrap();
        let (mut up, mut down) = (std::collections::BTreeSet::new(), Vec::new());
        let mut t = e.from - 1.0;
        while t < e.to + FLIES {
            up.extend(e.rocks(v, t).map(|r| r.k));
            down.extend(e.landing(v, t, t + 0.5).map(|r| r.k));
            t += 0.5;
        }
        let n = down.len();
        down.sort_unstable();
        down.dedup();
        assert_eq!(n, down.len(), "none twice");
        assert_eq!(down, up.into_iter().collect::<Vec<_>>());
        assert!(n > 60, "{n}");
        let r = e.rock(v, 3);
        assert_eq!(r.at(r.lands(), 77.0), r.to.with_y(77.0));
        assert!(r.at(r.since + 0.5 * r.flies, 0.0).y > r.from.y.min(0.0) + 300.0);
    }
}
