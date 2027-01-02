//! Which lighthouses there are. Piers in cities, piers of harbour towns and
//! open coasts may each have one, and none of them knows of the others, so
//! who may is settled here: of any two too near each other one gives way, by
//! what the seed alone says of the two, in whatever order they're asked about.
//! Piers come before coasts.

use glam::{I64Vec3, IVec2};

use super::features::{self, Piece};
use super::harbour::Docks;
use super::kept::Kept;
use super::structures::CELL;
use super::{COURSE, STUD, WorldGen, city, towns};
use brickstead_common::beam::{Beam, Turn};
use brickstead_common::orientation::{Dir, Orientation};
use brickstead_common::threads::OnceLock;
use brickstead_common::{colour, kinetic};

/// How far apart they are at least (units): further than a beam is bright,
/// so that a place has the one, or two far from each other.
pub const APART: i64 = 8000;

/// Where one may be (x, z), and how it ranks among those near it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub at: (i64, i64),
    pub rank: u64,
}

impl Site {
    /// Whether `other` is too near, and comes first.
    fn yields_to(&self, other: &Site) -> bool {
        near(self.at, other.at) && (self.rank, self.at) < (other.rank, other.at)
    }
}

fn near(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2) < APART * APART
}

/// An area `APART` out from `at` on all sides, along x and z.
fn about(at: (i64, i64)) -> [(i64, i64); 2] {
    [at.0, at.1].map(|v| (v - APART, v + APART + 1))
}

/// Docks without a lighthouse, and with one if they may have it.
#[derive(Debug)]
pub struct Pier {
    dark: Docks,
    lit: Option<(Docks, Site)>,
    stands: OnceLock<bool>,
}

impl Pier {
    /// `plan` lays them out, with a lighthouse if it's told so and there's
    /// room; whether they `may` have one is up to the place.
    pub(super) fn new(may: bool, rank: u64, plan: impl Fn(bool) -> Docks) -> Self {
        let lit = may.then(|| plan(true)).and_then(|docks| {
            let (at, _) = docks.lighthouse()?;
            let at = (at.x, at.z);
            Some((docks, Site { at, rank }))
        });
        Self {
            dark: plan(false),
            lit,
            stands: OnceLock::new(),
        }
    }

    /// As they were planned, whether or not there's a lighthouse on them.
    pub(super) fn plain(&self) -> &Docks {
        &self.dark
    }

    /// As they are.
    pub(super) fn docks(&self, seed: u64) -> &Docks {
        match &self.lit {
            Some((docks, site)) if *self.stands.get_or_init(|| on_pier(seed, site)) => docks,
            _ => &self.dark,
        }
    }

    /// Where their lighthouse would be.
    pub(super) fn site(&self) -> Option<Site> {
        self.lit.as_ref().map(|l| l.1)
    }
}

/// Whether the one that `site` on a pier may have is there.
fn on_pier(seed: u64, site: &Site) -> bool {
    !any_pier(seed, site.at, |other| site.yields_to(other))
}

/// Whether `is` holds for any that piers near `at` may have.
fn any_pier(seed: u64, at: (i64, i64), mut is: impl FnMut(&Site) -> bool) -> bool {
    let [x, z] = about(at);
    let mut found = false;
    let mut look = |site: Site| found |= is(&site);
    city::light_sites(seed, x, z, &mut look);
    towns::light_sites(seed, x, z, &mut look);
    found
}

/// Those that the coast may have, by cell.
static COASTS: Kept<bool> = Kept::new(1 << 13);
static STANDS: Kept<bool> = Kept::new(1 << 12);

/// Where that of structure cell (cx, cz) would be, if it's one of those that
/// may have one: whether the land there lets it (`fits`) takes far longer to
/// find out.
fn coast_site(wg: &WorldGen, cx: i64, cz: i64) -> Option<Site> {
    let rank = features::light_rank(wg, cx, cz)?;
    let at = features::light_place(wg, cx, cz);
    Some(Site { at, rank })
}

fn fits(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    COASTS.get((wg.seed, cx, cz), || features::light_fits(wg, cx, cz))
}

/// Whether the lighthouse that the coast in structure cell (cx, cz) may have
/// is there.
pub(super) fn on_coast(wg: &WorldGen, cx: i64, cz: i64) -> bool {
    let Some(site) = coast_site(wg, cx, cz) else {
        return false;
    };
    STANDS.get((wg.seed, cx, cz), || {
        if !fits(wg, cx, cz) {
            return false;
        }
        let [x, z] = about(site.at);
        let cells = |(a, b): (i64, i64)| a.div_euclid(CELL)..=b.div_euclid(CELL);
        let beaten = cells(z).any(|cz| {
            cells(x).any(|cx| {
                let before = coast_site(wg, cx, cz).is_some_and(|other| site.yields_to(&other));
                before && fits(wg, cx, cz)
            })
        });
        !beaten
            && !any_pier(wg.seed, site.at, |o| {
                near(site.at, o.at) && on_pier(wg.seed, o)
            })
    })
}

/// A lighthouse, as generated.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighthouse {
    /// Its lamp's brick.
    pub lamp: I64Vec3,
    /// What it throws, as `beam::thrown` and the server's grid find it from
    /// its bricks.
    pub beam: Beam,
}

/// How fast its motor, as it's built, turns the hood (radians a second), and
/// how far a lamp of its kind throws light with a mirror behind it.
const SPEED: f32 = -std::f32::consts::TAU * 1.5 / kinetic::TURNTABLE_RATIO;
const REACH: u16 = 4596;

impl Lighthouse {
    /// The one whose lamp's middle is at `at`, turned a quarter `turn` times.
    fn new(at: I64Vec3, turn: u8) -> Self {
        let along = Orientation::yaw(turn).apply_dir(Dir::PosZ).vec();
        Self {
            lamp: at - I64Vec3::new(STUD, COURSE / 2, STUD),
            beam: Beam {
                at: at.as_dvec3().to_array(),
                along: along.as_vec3().to_array(),
                reach: REACH,
                mirror: true,
                turn: Some(Turn {
                    axis: 1,
                    speed: SPEED,
                }),
            },
        }
    }

    /// The middle of its lamp.
    pub fn at(&self) -> I64Vec3 {
        self.lamp + I64Vec3::new(STUD, COURSE / 2, STUD)
    }
}

/// The lighthouses whose lamps are in an area.
pub fn each(wg: &WorldGen, x: (i64, i64), z: (i64, i64), mut emit: impl FnMut(Lighthouse)) {
    let mut inside = |at: I64Vec3, turn: u8| {
        if (x.0..x.1).contains(&at.x) && (z.0..z.1).contains(&at.z) {
            emit(Lighthouse::new(at, turn));
        }
    };
    piers(wg.seed, x, z, |docks| {
        if let Some((at, turn)) = docks.lighthouse() {
            inside(at, turn);
        }
    });
    for cz in z.0.div_euclid(CELL)..=(z.1 - 1).div_euclid(CELL) {
        for cx in x.0.div_euclid(CELL)..=(x.1 - 1).div_euclid(CELL) {
            if on_coast(wg, cx, cz)
                && let Some(at) = super::structures::standing(wg, cx, cz)
                    .iter()
                    .find_map(lamp)
            {
                inside(at, 0);
            }
        }
    }
}

/// Lighthouses are asked for by squares this many units across, and drawn as
/// far off as squares this far round one's own are.
pub const SQUARE: i64 = 12_800;
pub const ROUND: i32 = 3;

/// Those in square `at`.
pub fn in_square(wg: &WorldGen, at: IVec2) -> Vec<Lighthouse> {
    let side = |v: i32| (v as i64 * SQUARE, (v as i64 + 1) * SQUARE);
    let mut out = Vec::new();
    each(wg, side(at.x), side(at.y), |l| out.push(l));
    out
}

/// The square with `x`, `z` in it.
pub fn square(x: i64, z: i64) -> IVec2 {
    IVec2::new(x.div_euclid(SQUARE) as i32, z.div_euclid(SQUARE) as i32)
}

/// The squares about `home` they're to be known in, the nearest first.
pub fn squares_round(home: IVec2) -> impl Iterator<Item = IVec2> {
    (0..=ROUND).flat_map(move |r| {
        let all = (-r..=r).flat_map(move |y| (-r..=r).map(move |x| IVec2::new(x, y)));
        all.filter(move |d| d.abs().max_element() == r)
            .map(move |d| home + d)
    })
}

/// The middle of the lamp that's the piece `p` of a lighthouse, if it is.
fn lamp(p: &Piece) -> Option<I64Vec3> {
    (p.3 == colour::LAMP).then(|| p.0 + I64Vec3::new(STUD, COURSE / 2, STUD))
}

/// The docks in an area, as they are.
fn piers(seed: u64, x: (i64, i64), z: (i64, i64), mut f: impl FnMut(&Docks)) {
    city::each_pier(seed, x, z, |p| f(p.docks(seed)));
    towns::each_pier(seed, x, z, |p| f(p.docks(seed)));
}
