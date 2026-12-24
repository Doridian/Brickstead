//! What sticks out into the ways in through hell's roof: shelves of rock,
//! one under another and off to other sides, so that a way in winds, and who
//! falls down one doesn't fall all of it (it's near 2000 units, and as much
//! again to the ground).

use super::*;
use crate::kept::Kept;

/// How far apart the shelves are, about.
const APART: f64 = 270.0;
/// How many there may be in one.
const MOST: u64 = 8;

/// How thick they are at most, and the room left to get by one.
const THICKEST: f64 = 80.0;
const ROOM_BY: f64 = 120.0;

/// A shelf: it covers the side of its shaft that's towards `to`.
#[derive(Clone, Copy)]
struct Shelf {
    at: DVec2,
    r: f64,
    to: DVec2,
    /// How far past the shaft's middle it comes, as a share of `r`.
    from: f64,
    /// The height of its top.
    top: f64,
    seed: u64,
}

/// The shelves that may reach into a section.
pub(super) struct Shelves(Vec<Shelf>);

/// All of a shaft's.
fn planned(seed: u64, gx: i64, gz: i64) -> Arc<Vec<Shelf>> {
    static KEPT: Kept<Arc<Vec<Shelf>>> = Kept::new(256);
    KEPT.get((seed, gx, gz), || {
        let shaft = Round::shaft(seed, gx, gz);
        let mut heading = rnd(shaft.seed, 60) % 16;
        let shelves = (0..MOST).filter_map(|k| {
            let h = rnd(shaft.seed, 61 + k);
            heading = (heading + 6 + h % 5) % 16;
            let (x, z) = crate::underground::HEADINGS[heading as usize];
            let to = DVec2::new(x, z);
            // (Room to get by at the far side, however ragged that is.)
            let far = edge(seed, shaft.at, -to)?.0;
            Shelf {
                at: shaft.at,
                r: shaft.r,
                to,
                from: pick(h, 2, -0.3, -0.05).max((ROOM_BY - far) / shaft.r),
                top: HELL_TOP as f64 - 260.0 - APART * k as f64 + pick(h, 1, -20.0, 20.0),
                seed: h,
            }
            .held(seed)
        });
        Arc::new(shelves.collect())
    })
}

/// The edge of the way in round `at`, towards `to`: how far off, and the
/// rock there.
fn edge(seed: u64, at: DVec2, to: DVec2) -> Option<(f64, Rock)> {
    (0..40).map(|k| 10.0 * k as f64).find_map(|far| {
        let p = at + to * far;
        let rock = hell_ground(seed, p.x as i64, p.y as i64);
        (rock.edge > 0.0).then_some((far, rock))
    })
}

impl Shelves {
    pub fn near(seed: u64, origin: I64Vec3) -> Self {
        let (lo, hi) = (origin.as_dvec3(), (origin + SIZE).as_dvec3());
        let mut out = Vec::new();
        if hi.y >= LAVA_LEVEL as f64 + ROOF * 0.5 {
            for (gx, gz) in ways(lo.xz(), hi.xz(), 320.0) {
                let of = planned(seed, gx, gz);
                let here = |s: &&Shelf| s.top + 20.0 > lo.y && s.top - THICKEST - 20.0 < hi.y;
                out.extend(of.iter().filter(here).copied());
            }
        }
        Self(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The rock of them in the column at `p`, of a way in: from and to.
    pub fn over(&self, p: DVec2) -> impl Iterator<Item = (i64, i64)> {
        self.0.iter().filter_map(move |s| s.over(p))
    }
}

impl Shelf {
    /// Itself, if there's rock at its side for it to grow out of, and not a
    /// cave, or the open under the roof.
    fn held(self, seed: u64) -> Option<Self> {
        let (lo, hi) = ((self.top - THICKEST) as i64, self.top as i64);
        let solid = |side: f64| {
            let to = (self.to + self.to.perp() * side).normalize();
            edge(seed, self.at, to).is_some_and(|(_, r)| {
                r.roof < lo && (r.loft >= r.vault || r.loft > hi || r.vault < lo)
            })
        };
        [-0.5, 0.0, 0.5].into_iter().all(solid).then_some(self)
    }

    fn over(&self, p: DVec2) -> Option<(i64, i64)> {
        let v = (p - self.at) / self.r;
        let wave = |k: u64, long: f64| gradient2(self.seed ^ k, p.x / long, p.y / long);
        // How far onto it from its edge, in units.
        let on = (v.dot(self.to) - self.from + 0.12 * wave(1, 150.0)) * self.r;
        // (Past its own shaft there may be another.)
        if on < 0.0 || v.length_squared() > 1.6 * 1.6 {
            return None;
        }
        let top = self.top - 20.0 + 40.0 * wave(2, 90.0).min(0.5);
        let thick = (26.0 + 0.5 * on + 50.0 * wave(3, 70.0)).clamp(16.0, THICKEST);
        Some(((top - thick) as i64, top as i64))
    }
}
