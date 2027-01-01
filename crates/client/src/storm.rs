//! Lightning: strikes to the ground, from cloud to cloud, inside clouds
//! (only the cloud's glow is seen of those) and in volcanoes' smoke, and
//! the thunder that follows. Bolts are lines of light with branches, drawn
//! by `bolts.wgsl`; the clouds light up round them in `clouds.wgsl`.

use glam::{DVec3, Vec3};

use crate::peaks::Plume;
use crate::sound::{Rng, Sound};

/// How fast thunder comes, units per second.
const SOUND: f64 = 34_300.0;
/// Furthest a strike is from the camera, across the ground.
pub const FAR: f64 = 120_000.0;
/// How high the clouds' underside is (`CLOUD_BASE` in `layers.wgsl`).
const BASE: f64 = 5200.0;
/// Most strikes the clouds are lit by at once (as in `layers.wgsl`).
pub const FLASHES: usize = 4;
/// Most pieces of bolts drawn at once.
pub const PIECES: usize = 1024;
/// How long the way down takes, before it's all lit (seconds).
const LEADS: f32 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ground,
    /// From one cloud to another, along their undersides.
    Across,
    /// Inside one.
    Within,
    Smoke,
}

/// A straight piece of a bolt: its ends, how thick it is (1 for the trunk),
/// and how far along the bolt it is (0 to 1).
#[derive(Clone, Copy, Debug)]
struct Piece {
    from: DVec3,
    to: DVec3,
    wide: f32,
    along: f32,
}

struct Strike {
    kind: Kind,
    /// The middle of its glow, and how strong that is.
    at: DVec3,
    power: f32,
    pieces: Vec<Piece>,
    /// When it flashes (seconds) and how brightly.
    beats: Vec<(f32, f32)>,
    age: f32,
}

impl Strike {
    fn bright(&self) -> f32 {
        let beat = |&(t, amp): &(f32, f32)| match self.age - t {
            since if since < 0.0 => 0.0,
            since => amp * (-since / 0.075).exp(),
        };
        self.beats.iter().map(beat).fold(0.0, f32::max)
    }

    fn done(&self) -> bool {
        self.beats.last().is_none_or(|b| self.age > b.0 + 0.5)
    }
}

/// What to draw of them now.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// Glows in the clouds: where (camera-relative) and how bright.
    pub flashes: Vec<(Vec3, f32)>,
    /// Pieces of bolts: one end (camera-relative) and how thick, the other
    /// and how bright.
    pub pieces: Vec<[f32; 8]>,
    /// How much it all lights the land here, 0 to 1.
    pub light: f32,
}

/// Something heard: how loud, and where from.
pub type Heard = (Sound, f32, DVec3);

#[derive(Default)]
pub struct Storm {
    strikes: Vec<Strike>,
    /// Seconds until the next one, once stormy, and in smoke.
    next: f64,
    next_smoke: f64,
    /// Thunder on its way: seconds until it's heard, and what.
    thunder: Vec<(f64, Heard)>,
    rng: Rng,
}

impl Storm {
    pub fn clear(&mut self) {
        self.strikes.clear();
        self.thunder.clear();
    }

    fn chance(&mut self) -> f64 {
        self.rng.next() as f64
    }

    /// From -1 to 1.
    fn either(&mut self) -> f64 {
        2.0 * self.chance() - 1.0
    }

    fn any_way(&mut self) -> DVec3 {
        DVec3::new(self.either(), self.either(), self.either())
    }

    /// `dt` seconds on, seen from `cam`. `stormy`: how much it storms where
    /// it does most round about, and `at` how much at a place; `ground` is
    /// how high the land is; `smoke` the volcanoes' round about.
    pub fn step(
        &mut self,
        dt: f64,
        cam: DVec3,
        stormy: f32,
        at: impl Fn(DVec3) -> f32,
        ground: impl Fn(f64, f64) -> f64,
        smoke: &[Plume],
    ) -> Vec<Heard> {
        for s in &mut self.strikes {
            s.age += dt as f32;
        }
        self.strikes.retain(|s| !s.done());
        self.next -= dt * stormy as f64;
        if self.next <= 0.0 && stormy > 0.0 {
            self.next = 1.2 + 6.5 * self.chance();
            // Dev aid: `BRICKSTEAD_LIGHTNING` has it strike all the time.
            #[cfg(not(target_arch = "wasm32"))]
            if std::env::var_os("BRICKSTEAD_LIGHTNING").is_some() {
                self.next = 0.12;
            }
            // Somewhere stormy: try a few places and take the first. (More
            // of them near than far.)
            for _ in 0..8 {
                let a = self.chance() * std::f64::consts::TAU;
                let r = (0.04 + 0.96 * self.chance().powi(2)) * FAR;
                let p = DVec3::new(cam.x + r * a.cos(), 0.0, cam.z + r * a.sin());
                if at(p) > 0.5 * self.rng.next() + 0.25 {
                    let kind = match self.chance() {
                        k if k < 0.32 => Kind::Ground,
                        k if k < 0.6 => Kind::Across,
                        _ => Kind::Within,
                    };
                    self.strike(kind, p, ground(p.x, p.z), cam);
                    break;
                }
            }
        }
        // The angriest volcano's smoke crackles all the time.
        let angry = smoke.iter().filter(|p| p.fury > 0.75);
        let near = |p: &&Plume| p.at.distance_squared(cam);
        if let Some(p) = angry.min_by(|a, b| near(a).total_cmp(&near(b))) {
            self.next_smoke -= dt * ((p.fury - 0.6) / 0.4) as f64;
            if self.next_smoke <= 0.0 {
                self.next_smoke = 3.0 + 21.0 * self.chance().powi(2);
                self.in_smoke(p, cam);
            }
        }
        let mut heard = Vec::new();
        self.thunder.retain_mut(|(t, what)| {
            *t -= dt;
            if *t <= 0.0 {
                heard.push(*what);
            }
            *t > 0.0
        });
        heard
    }

    /// Lightning of some kind over `p`, where the land's `ground` high.
    fn strike(&mut self, kind: Kind, p: DVec3, ground: f64, cam: DVec3) {
        let up = |y: f64| p.with_y(y);
        let mut pieces = Vec::new();
        let (at, power) = match kind {
            Kind::Ground => {
                let lean = DVec3::new(self.either(), 0.0, self.either()) * 1300.0;
                let top = up(BASE + 250.0) + lean;
                self.bolt(top, up(ground), 1.0, 6, &mut pieces);
                (top + DVec3::Y * 500.0, 1.0)
            }
            Kind::Across | Kind::Smoke => {
                let a = self.chance() * std::f64::consts::TAU;
                let half = DVec3::new(a.cos(), 0.0, a.sin()) * (1800.0 + 3600.0 * self.chance());
                // (Just under them, or it wouldn't be seen.)
                let y = BASE - 60.0 + 260.0 * self.either();
                let bend = up(y - 200.0) + self.any_way() * 500.0;
                self.bolt(bend, up(y) - half, 0.8, 5, &mut pieces);
                self.bolt(bend, up(y) + half, 0.8, 5, &mut pieces);
                (up(BASE + 600.0), 0.8)
            }
            Kind::Within => {
                let y = BASE + 700.0 + 3200.0 * self.chance();
                (up(y), 0.7 + 0.5 * self.rng.next())
            }
        };
        self.add(kind, at, power, pieces, cam);
    }

    fn in_smoke(&mut self, plume: &Plume, cam: DVec3) {
        let place = |u: f64, off: DVec3| {
            let h = u * plume.tall;
            let out = 0.75 * plume.wide + plume.tall * (0.08 * u.sqrt() + 0.10 * u);
            plume.at + plume.middle(h) + DVec3::Y * h + off.with_y(0.0) * 0.55 * out
        };
        let u = 0.04 + 0.3 * self.chance();
        let v = u + 0.08 + 0.2 * self.chance();
        let (a, b) = (self.any_way(), self.any_way());
        let (from, to) = (place(u, a), place(v, b));
        let mut pieces = Vec::new();
        self.bolt(from, to, 0.7, 5, &mut pieces);
        self.add(Kind::Smoke, (from + to) / 2.0, 0.6, pieces, cam);
    }

    fn add(&mut self, kind: Kind, at: DVec3, power: f32, pieces: Vec<Piece>, cam: DVec3) {
        // A few strokes down the same way; inside clouds it flickers on.
        let more = match kind {
            Kind::Within => 2.0 + 5.0 * self.rng.next(),
            Kind::Across => 1.0 + 3.0 * self.rng.next(),
            _ => 3.0 * self.rng.next(),
        };
        let mut beats = vec![(0.0, 1.0)];
        for _ in 0..more as usize {
            let last = beats.last().map_or(0.0, |b| b.0);
            let on = 0.05 + 0.16 * self.rng.next();
            beats.push((last + on, 0.35 + 0.65 * self.rng.next()));
        }
        let far = at.distance(cam);
        let near = (1.0 - far / FAR).clamp(0.0, 1.0) as f32;
        let (sound, loud) = match kind {
            Kind::Ground => (
                Sound::Thunder { near },
                0.25 + 0.75 * near.powi(3).max(0.4 * near),
            ),
            Kind::Across => (Sound::SkyThunder, 0.15 + 0.5 * near * near),
            Kind::Within => (Sound::Thunder { near: 0.0 }, 0.1 + 0.35 * near * near),
            Kind::Smoke => (Sound::Thunder { near }, 0.9 * near.powi(6)),
        };
        // (Not one on top of another without end.)
        if self.thunder.len() < 12 {
            self.thunder.push((far / SOUND, (sound, loud, at)));
        }
        self.strikes.push(Strike {
            kind,
            at,
            power,
            pieces,
            beats,
            age: 0.0,
        });
    }

    /// A jagged way from `from` to `to`, halved `times` times, with
    /// branches off it.
    fn bolt(&mut self, from: DVec3, to: DVec3, wide: f32, times: u32, out: &mut Vec<Piece>) {
        let mut way = vec![from, to];
        for _ in 0..times {
            let mut next = Vec::with_capacity(2 * way.len());
            for w in way.windows(2) {
                let off = self.any_way() * 0.19 * w[0].distance(w[1]);
                next.extend([w[0], (w[0] + w[1]) / 2.0 + off]);
            }
            next.push(to);
            way = next;
        }
        let n = way.len() - 1;
        let long = from.distance(to);
        for i in 0..n {
            let along = i as f32 / n as f32;
            out.push(Piece {
                from: way[i],
                to: way[i + 1],
                wide,
                along,
            });
            // Branches off the trunk go on its way, but aside, and thin.
            if times >= 4 && i > 1 && self.chance() < 3.5 / n as f64 {
                let on = (to - from).normalize_or_zero();
                let aside = (on + 0.9 * self.any_way()).normalize_or_zero();
                let end = way[i] + aside * long * (0.12 + 0.25 * self.chance());
                let start = out.len();
                self.bolt(way[i], end, 0.4 * wide, times - 2, out);
                for p in &mut out[start..] {
                    p.along = along + 0.3 * p.along;
                }
            }
        }
    }

    /// What's to be drawn, from `cam`.
    pub fn seen(&self, cam: DVec3) -> Seen {
        let mut seen = Seen::default();
        for s in &self.strikes {
            let bright = s.bright() * s.power;
            let far = s.at.distance(cam);
            let share = match s.kind {
                Kind::Ground => 1.0,
                Kind::Across => 0.8,
                Kind::Within => 0.5,
                Kind::Smoke => 0.25,
            };
            seen.light += bright * share / (1.0 + (far / 30_000.0).powi(2)) as f32;
            seen.flashes.push(((s.at - cam).as_vec3(), bright));
            // Reaching out at first, then all at once, stroke by stroke.
            let come = s.age / LEADS;
            let through = (-far / 90_000.0).exp() as f32;
            for p in s.pieces.iter().filter(|p| p.along <= come) {
                if seen.pieces.len() == PIECES {
                    break;
                }
                let (a, b) = ((p.from - cam).as_vec3(), (p.to - cam).as_vec3());
                let bright = bright * through * p.wide.sqrt();
                seen.pieces
                    .push([a.x, a.y, a.z, p.wide, b.x, b.y, b.z, bright]);
            }
        }
        seen.flashes.sort_by(|a, b| b.1.total_cmp(&a.1));
        seen.flashes.truncate(FLASHES);
        seen.light = seen.light.min(1.0);
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn angry() -> Plume {
        Plume {
            at: DVec3::new(6000.0, 3000.0, 0.0),
            wide: 400.0,
            thick: 0.9,
            fury: 1.0,
            erupts: 0.0,
            tall: 14_000.0,
            way: (1.0, 0.0),
        }
    }

    #[test]
    fn storms_have_lightning_of_every_kind() {
        let mut storm = Storm::default();
        let (mut kinds, mut heard) = (Vec::new(), 0);
        for _ in 0..60 * 120 {
            heard += storm
                .step(1.0 / 60.0, DVec3::ZERO, 1.0, |_| 1.0, |_, _| 0.0, &[])
                .len();
            let seen = storm.seen(DVec3::ZERO);
            assert!(seen.light <= 1.0 && seen.pieces.len() <= PIECES);
            for s in &storm.strikes {
                if !kinds.contains(&s.kind) {
                    kinds.push(s.kind);
                }
                // Inside a cloud there's nothing to see but its glow.
                assert_eq!(s.pieces.is_empty(), s.kind == Kind::Within);
                if s.kind == Kind::Ground {
                    let low = s.pieces.iter().map(|p| p.to.y).fold(f64::MAX, f64::min);
                    assert!(low < 400.0, "it ends at {low}");
                }
            }
        }
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        assert!((10..80).contains(&heard), "{heard} in two minutes");
    }

    #[test]
    fn angry_smoke_has_lightning_on_a_clear_day() {
        let mut storm = Storm::default();
        let mut any = 0;
        for _ in 0..60 * 120 {
            storm.step(
                1.0 / 60.0,
                DVec3::ZERO,
                0.0,
                |_| 0.0,
                |_, _| 0.0,
                &[angry()],
            );
            for s in &storm.strikes {
                any += 1;
                assert_eq!(s.kind, Kind::Smoke);
                assert!(s.at.y > angry().at.y, "{} is under it", s.at.y);
            }
        }
        assert!(any > 0);
        let calm = Plume {
            fury: 0.2,
            ..angry()
        };
        let mut storm = Storm::default();
        for _ in 0..60 * 60 {
            storm.step(1.0 / 60.0, DVec3::ZERO, 0.0, |_| 0.0, |_, _| 0.0, &[calm]);
            assert!(storm.strikes.is_empty());
        }
    }

    #[test]
    fn thunder_follows_later_from_further_off() {
        let mut storm = Storm::default();
        for far in [10_000.0, 80_000.0] {
            storm.strike(
                Kind::Ground,
                DVec3::new(far, 0.0, 0.0),
                0.0,
                DVec3::new(0.0, 5000.0, 0.0),
            );
        }
        assert!(storm.thunder[1].0 > 4.0 * storm.thunder[0].0);
        assert!(storm.thunder[0].1.1 > storm.thunder[1].1.1);
    }
}
