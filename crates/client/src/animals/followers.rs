//! The others of a herd, a flock or a swarm: on land, too, most of them are
//! one band to the server (`common/src/fauna/band/`), which says of each only
//! where it stands and what it does there, or where it's off to. Here each is
//! an animal like any other, that's been told so all the time.

use brickstead_common::fauna::band::{Band, BandNews, own, young};
use brickstead_common::fauna::{Act, Bond, Info, Place, Species, Who};
use glam::DVec3;

use super::models::Gait;
use super::{Animal, Animals, Rig, wrapped};
use crate::terrain::Terrain;

/// From this far off (units) on it's not looked what they stand on: the
/// server's word for that is a rough one.
const STANDS: f64 = 1300.0;
/// How often (seconds) it is, as they go and as they stand.
const LOOKS: (f64, f64) = (0.1, 1.5);

/// One of them.
pub(super) struct Follower {
    pub animal: Animal,
    /// How much higher what it stands on is than it's said to be, by the last
    /// look and as it's shown, and how long (seconds) that's good for.
    found: f64,
    lift: f64,
    looks: f64,
}

/// A band of them.
pub(super) struct Herd {
    id: u16,
    band: Band,
    /// By their place in it: those that have come out of it, too.
    all: Vec<Follower>,
}

impl Herd {
    pub fn shown(&self) -> impl Iterator<Item = (usize, &Animal)> {
        self.band
            .members()
            .filter_map(|k| Some((k, &self.all.get(k)?.animal)))
    }

    pub fn shown_mut(&mut self) -> impl Iterator<Item = &mut Animal> {
        let here = self.band.here();
        let all = self.all.iter_mut().enumerate();
        all.filter(move |(k, _)| here >> k & 1 == 1)
            .map(|(_, f)| &mut f.animal)
    }

    /// Whether one of `species` was there just now: it comes out of this band,
    /// and hasn't come from nowhere.
    pub fn had(&self, species: Species, at: DVec3) -> bool {
        let near = |f: &Follower| f.animal.at.distance_squared(at) < 60.0 * 60.0;
        self.band.species == species && self.all.iter().any(near)
    }
}

/// What the one a band's member `k` is as an animal.
fn info(id: u16, band: &Band, k: usize) -> Info {
    Info {
        // (Only for what's each one's own.)
        id: id.wrapping_mul(64).wrapping_add(k as u16),
        species: band.species,
        variant: band.variant,
        young: young(band.species, band.seed, k),
        bond: Bond::Wild,
        grade: 0,
        name: None,
    }
}

impl Animals {
    /// What the server says of bands.
    pub fn told_of_bands(&mut self, news: &BandNews) {
        let clock = news.tick as f64;
        // (One that's gone far is another band from then on, of the same.)
        let mut left = Vec::new();
        for id in &news.gone {
            if let Some(k) = self.herds.iter().position(|h| h.id == *id) {
                left.push(self.herds.swap_remove(k));
            }
        }
        for (id, band) in &news.come {
            if matches!(band.species, Species::Sea | Species::Flock) {
                continue;
            }
            let same = |h: &Herd| {
                (h.band.seed, h.band.species, h.band.variant)
                    == (band.seed, band.species, band.variant)
            };
            let old = left.iter().position(same);
            let all = old.map_or(Vec::new(), |k| left.swap_remove(k).all);
            self.herds.retain(|h| h.id != *id);
            self.herds.push(Herd {
                id: *id,
                band: band.clone(),
                all,
            });
        }
        for (id, change) in &news.news {
            if let Some(h) = self.herds.iter_mut().find(|h| h.id == *id) {
                h.band.change(change.clone());
            }
        }
        for k in 0..self.herds.len() {
            let h = &self.herds[k];
            let mut new = Vec::new();
            for m in h.all.len().. {
                let Some(at) = h.band.place(m, clock) else {
                    break;
                };
                let info = info(h.id, &h.band, m);
                let rig = self.rig_of(&info);
                let act = h.band.seat_at(m, clock).map_or(Act::Idle, |s| s.act);
                let seen = own(h.band.seed, m, 21);
                let yaw = h.band.seat(m).and_then(|s| s.faces());
                let yaw = yaw.unwrap_or(std::f64::consts::TAU * seen);
                let place = Place::new(at, yaw, 0.0, act, false);
                new.push(Follower {
                    animal: Animal::new(info, rig, &place),
                    found: 0.0,
                    lift: 0.0,
                    looks: 0.0,
                });
            }
            self.herds[k].all.extend(new);
        }
    }

    /// Where they all are at `clock`, `dt` seconds on.
    pub(super) fn herds_go(&mut self, dt: f64, clock: f64, eye: DVec3, terrain: Option<&Terrain>) {
        for h in &mut self.herds {
            h.band.forget(clock.max(0.0) as u32);
            let here = h.band.here();
            for (k, f) in h.all.iter_mut().enumerate() {
                if here >> k & 1 == 1 {
                    f.goes(&h.band, k, &self.rigs[f.animal.rig], (dt, clock));
                    f.stands(dt, eye, terrain);
                }
            }
        }
    }

    /// All that are shown, and how to tell the server which is meant.
    pub(super) fn everyone(&self) -> impl Iterator<Item = (Who, &Animal)> {
        let own = self.all.iter().map(|(&id, a)| (Who::One(id), a));
        let others = self.herds.iter().flat_map(|h| {
            h.shown().map(|(k, a)| {
                let who = Who::Member {
                    band: h.id,
                    member: k as u8,
                    when: self.clock,
                };
                (who, a)
            })
        });
        own.chain(others)
    }
}

impl Follower {
    fn goes(&mut self, band: &Band, k: usize, rig: &Rig, (dt, clock): (f64, f64)) {
        let (Some(at), Some(seat)) = (band.place(k, clock), band.seat_at(k, clock)) else {
            return;
        };
        let a = &mut self.animal;
        let flies = !matches!(rig.gait, Gait::Beast);
        let t = a.info.species.traits();
        let going = seat.going(clock);
        let act = match going {
            None => seat.act,
            // (On foot birds hop, so they only fly what's further.)
            Some(_) if flies && seat.pace() > 30.0 => Act::Fly,
            Some(_) if !flies && seat.pace() > 0.6 * t.run => Act::Flee,
            Some(_) => Act::Idle,
        };
        if act != a.act {
            (a.act, a.acting) = (act, 0.0);
            a.naps += u32::from(act == Act::Sleep);
        }
        let yaw = match going {
            Some((_, way)) if way.with_y(0.0).length() > 0.05 => (-way.x).atan2(-way.z),
            Some(_) => a.yaw,
            None => seat.faces().unwrap_or(a.yaw),
        };
        // (Quicker, the quicker it goes.)
        let quick = if going.is_some() { 5.0 } else { 3.5 } + a.speed / 60.0;
        let yaw = a.yaw + wrapped(yaw - a.yaw) * (1.0 - (-quick * dt).exp());
        // Its nose up or down by how it climbs.
        let lean = if going.is_some() && !flies && a.speed > 8.0 {
            a.climb.atan2(a.speed).clamp(-0.5, 0.5)
        } else {
            a.lean
        };
        let lean = a.lean + (lean - a.lean) * (4.0 * dt).min(1.0);
        a.to = (at, yaw, lean);
        (a.from, a.takes, a.since) = (a.to, 1.0, 1.0);
    }

    /// What it stands on is looked up, and it's put there.
    fn stands(&mut self, dt: f64, eye: DVec3, terrain: Option<&Terrain>) {
        let a = &mut self.animal;
        let up = matches!(a.act, Act::Fly | Act::Hide)
            || !matches!(a.info.species, Species::Deer | Species::Songbird);
        if up {
            (self.found, self.looks) = (0.0, 0.0);
        }
        self.looks -= dt;
        if !up
            && self.looks < 0.0
            && a.to.0.distance_squared(eye) < STANDS * STANDS
            && let Some(t) = terrain
        {
            let moves = a.speed > 5.0;
            self.looks = if moves { LOOKS.0 } else { LOOKS.1 };
            let down = t.raycast_firm(a.to.0 + DVec3::Y * 24.0, DVec3::NEG_Y, 60.0);
            self.found = down.map_or(0.0, |d| 24.0 - d.2);
        }
        self.lift += (self.found - self.lift) * (12.0 * dt).min(1.0);
        a.to.0.y += self.lift;
        a.from.0 = a.to.0;
    }
}
