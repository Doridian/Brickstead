//! Who's near: all the animals as they were when the tick began, found by
//! kind and by where they are, so that nobody has to look at all of them.

use std::sync::LazyLock;

use glam::{DVec3, IVec2};
use superbrick_common::fauna::{Act, Species};

use super::manners::avoids;
use super::mind::hunts;
use super::{Animal, Mode};

/// An animal as the others see it.
#[derive(Clone, Copy)]
pub(super) struct Peek {
    pub id: u16,
    pub species: Species,
    pub young: bool,
    pub at: DVec3,
    pub yaw: f64,
    pub speed: f64,
    pub act: Act,
    pub mode: Mode,
    pub group: u16,
    pub pet: bool,
}

/// How wide (units) a cell is: a few to the furthest anyone's afraid from,
/// and one or two to most looks.
const CELL: f64 = 400.0;
const NOBODY: u32 = u32::MAX;

/// Each place in the list is that of the animal in `Fauna::animals`.
pub(super) struct Crowd {
    all: Vec<Peek>,
    /// Those of a kind in a cell hang in a chain: the first in each bucket,
    /// and who's next after each.
    first: Vec<u32>,
    next: Vec<u32>,
    /// How many there are of each kind.
    many: [u32; Species::ALL.len()],
}

fn cell(x: f64, z: f64) -> IVec2 {
    IVec2::new((x / CELL).floor() as i32, (z / CELL).floor() as i32)
}

// (By hand: an array this long has no default of its own.)
impl Default for Crowd {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            first: Vec::new(),
            next: Vec::new(),
            many: [0; Species::ALL.len()],
        }
    }
}

impl Crowd {
    /// Look at them all anew.
    pub fn look(&mut self, animals: &[Animal]) {
        self.all.clear();
        self.next.clear();
        self.many.fill(0);
        self.first.clear();
        let buckets = (2 * animals.len()).next_power_of_two().max(64);
        self.first.resize(buckets, NOBODY);
        for (i, a) in animals.iter().enumerate() {
            self.all.push(Peek {
                id: a.id,
                species: a.species,
                young: a.young,
                at: a.at,
                yaw: a.yaw,
                speed: a.speed,
                act: a.act,
                mode: a.mode,
                group: a.group,
                pet: a.pet.is_some(),
            });
            self.many[a.species as usize] += 1;
            let b = self.bucket(a.species, cell(a.at.x, a.at.z));
            self.next
                .push(std::mem::replace(&mut self.first[b], i as u32));
        }
    }

    fn bucket(&self, species: Species, c: IVec2) -> usize {
        let n = (c.x as u32 as u64) << 32 | c.y as u32 as u64;
        let n = (n ^ (species as u64) << 27).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (n >> 32) as usize & (self.first.len() - 1)
    }

    pub fn get(&self, i: usize) -> Option<&Peek> {
        self.all.get(i)
    }

    /// Those of `species` within `far` of `at`.
    pub fn near(&self, species: Species, at: DVec3, far: f64) -> impl Iterator<Item = &Peek> {
        // (None of its kind at all is soon said.)
        let none = self.many[species as usize] == 0 || far <= 0.0;
        let lo = cell(at.x - far, at.z - far);
        let hi = if none {
            lo - 1
        } else {
            cell(at.x + far, at.z + far)
        };
        let cells = (lo.x..=hi.x).flat_map(move |x| (lo.y..=hi.y).map(move |z| IVec2::new(x, z)));
        cells.flat_map(move |c| {
            let mut k = self.first[self.bucket(species, c)];
            std::iter::from_fn(move || {
                while k != NOBODY {
                    let p = &self.all[k as usize];
                    k = self.next[k as usize];
                    // (Other cells may have the same bucket.)
                    if p.species == species
                        && p.at.distance_squared(at) < far * far
                        && cell(p.at.x, p.at.z) == c
                    {
                        return Some(p);
                    }
                }
                None
            })
        })
    }

    /// As `near`, of any kind.
    pub fn near_any(&self, at: DVec3, far: f64) -> impl Iterator<Item = &Peek> {
        (Species::ALL.into_iter()).flat_map(move |s| self.near(s, at, far))
    }

    /// Who's too near one of `species` at `at` for its liking.
    pub fn feared(&self, species: Species, at: DVec3) -> impl Iterator<Item = &Peek> {
        (FEARS[species as usize].iter())
            .flat_map(move |&(s, hunts, avoids)| {
                let far = move |p: &Peek| avoids.max(hunts * noticed(p.act));
                let near = self.near(s, at, avoids.max(hunts));
                near.filter(move |p| p.at.distance_squared(at) < far(p) * far(p))
            })
            .filter(|p| !p.pet)
    }
}

/// Whom each kind keeps away from: how far off, for being hunted by them
/// and for not liking them.
static FEARS: LazyLock<Vec<Vec<(Species, f64, f64)>>> = LazyLock::new(|| {
    let of = |one: Species| {
        (Species::ALL.into_iter())
            .map(|s| (s, hunts(s, one), avoids(one, s)))
            .filter(|f| f.1 > 0.0 || f.2 > 0.0)
            .collect()
    };
    Species::ALL.into_iter().map(of).collect()
});

/// How much of that's left when the hunter's doing `act`: one creeping up
/// isn't noticed so soon, and one asleep is no danger.
fn noticed(act: Act) -> f64 {
    match act {
        Act::Stalk => 0.4,
        Act::Sleep | Act::Sit | Act::Huddle => 0.35,
        _ => 1.0,
    }
}
