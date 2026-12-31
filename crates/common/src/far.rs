//! What players have changed, as it's seen from afar (§11.1): a section as a
//! grid of cubes, and coarser grids made from that one.
//!
//! The client makes far terrain itself, in nodes as fine as they're near.
//! What's in a changed section it can't know, so the server makes these of
//! each and sends every client those it can see, as fine as it needs them. A
//! section's faces lie between cubes at every level, so each has its own
//! grids, and an edit changes no others'.

use glam::DVec2;

use crate::compress;
use crate::lattice::SECTION_SIZE;
use crate::shape::Colour;

/// The coarsest level of far terrain: a node there covers 32 × 32 columns.
pub const LEVELS: u8 = 6;
/// A node is split while the camera is closer than this many node widths.
pub const SPLIT: f64 = 4.0;
/// Coarsest nodes are drawn out to this many node widths.
pub const VIEW: f64 = 6.0;

/// Cubes along a section's side at level 1, where they're a stud wide: half
/// as wide as far terrain's own cells, as walls are often no thicker.
pub const SIDE: usize = 64;
/// A cube's side there, in units.
pub const CUBE: i64 = SECTION_SIZE as i64 / SIDE as i64;

/// What's changed is kept track of, and sent, by squares of so many columns,
/// which are those of a region file.
pub const PLOT: i32 = crate::region::REGION_SIZE;
/// How much further (columns) the camera may be than was last heard, and the
/// client's choice of nodes behind it.
const SLACK: f64 = 2.0;

/// The finest level a client may draw what's `columns` away at, wherever in
/// its node that is.
pub fn level_at(columns: f64) -> u8 {
    // (A node of level n is there because the one it's a quarter of is less
    // than `SPLIT` of its widths away, and that's up to a diagonal wider.)
    let near = (columns - SLACK).max(0.0) / (SPLIT + std::f64::consts::SQRT_2);
    (1..LEVELS)
        .find(|&n| near < (1u32 << n) as f64)
        .unwrap_or(LEVELS)
}

/// How far off (columns) anything is drawn.
pub fn range() -> f64 {
    (VIEW + std::f64::consts::SQRT_2) * (1u32 << (LEVELS - 1)) as f64 + SLACK
}

/// How far plot `at` is from `p`, both in columns.
pub fn distance(at: glam::IVec2, p: DVec2) -> f64 {
    let lo = (at * PLOT).as_dvec2();
    p.distance(p.clamp(lo, lo + PLOT as f64))
}

/// A section in cubes, each of the colour of what fills it, or empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    level: u8,
    /// Colours, and one more than each: 0 is empty. Up first, then along x.
    cubes: Box<[u16]>,
}

/// How many cubes there are along the side of a grid of level `level`.
pub fn side(level: u8) -> usize {
    SIDE >> (level - 1)
}

impl Grid {
    /// An empty one.
    pub fn new(level: u8) -> Self {
        let n = side(level);
        Self {
            level,
            cubes: vec![0; n * n * n].into(),
        }
    }

    /// One of level 1, `cubes` being as it keeps them: colours and one more
    /// than each, up first, then along x.
    pub fn of(cubes: Vec<u16>) -> Self {
        assert_eq!(cubes.len(), SIDE.pow(3));
        Self {
            level: 1,
            cubes: cubes.into(),
        }
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn side(&self) -> usize {
        side(self.level)
    }

    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        let n = self.side();
        debug_assert!(x < n && y < n && z < n);
        y + n * (x + n * z)
    }

    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<Colour> {
        let c = self.cubes[self.index(x, y, z)];
        c.checked_sub(1).map(Colour)
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, c: Option<Colour>) {
        let i = self.index(x, y, z);
        self.cubes[i] = c.map_or(0, |c| c.0 + 1);
    }

    /// The cubes over (x, z), from the bottom up: colours and one more than
    /// each, 0 for none.
    pub fn column(&self, x: usize, z: usize) -> &[u16] {
        let i = self.index(x, 0, z);
        &self.cubes[i..i + self.side()]
    }

    pub fn is_empty(&self) -> bool {
        self.cubes.iter().all(|&c| c == 0)
    }

    /// The next coarser one. A cube's there if half of what it's made of is,
    /// so a wall or a floor stays, however thin; and it has the colour most
    /// of that has, what's on top before what's under it, so that turf
    /// doesn't turn to soil.
    pub fn halved(&self) -> Self {
        let mut out = Self::new(self.level + 1);
        let n = out.side();
        for z in 0..n {
            for x in 0..n {
                let from = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .map(|(i, k)| self.column(2 * x + i, 2 * z + k));
                for y in 0..n {
                    let all = from.map(|c| [c[2 * y], c[2 * y + 1]]);
                    let c = most(all);
                    if c != 0 {
                        let i = out.index(x, y, z);
                        out.cubes[i] = c;
                    }
                }
            }
        }
        out
    }

    /// The same at `level`: coarser, or as good as it gets.
    pub fn at(&self, level: u8) -> Self {
        if level <= self.level {
            let mut out = Self::new(level);
            let (n, by) = (out.side(), self.level - level);
            for z in 0..n {
                for x in 0..n {
                    let from = self.column(x >> by, z >> by);
                    let i = out.index(x, 0, z);
                    for (y, c) in out.cubes[i..i + n].iter_mut().enumerate() {
                        *c = from[y >> by];
                    }
                }
            }
            return out;
        }
        let mut out = self.halved();
        while out.level < level {
            out = out.halved();
        }
        out
    }
}

/// The colour of a cube made of these four columns of two, lower first.
fn most(of: [[u16; 2]; 4]) -> u16 {
    let first = of[0][0];
    if of == [[first; 2]; 4] {
        return first;
    }
    if of.iter().flatten().filter(|&&c| c != 0).count() < 4 {
        return 0;
    }
    let share = |c: u16| -> u32 {
        let one = |two: &[u16; 2]| 2 * (two[0] == c) as u32 + 3 * (two[1] == c) as u32;
        of.iter().map(one).sum()
    };
    let there = of.iter().flatten().copied().filter(|&c| c != 0);
    there.max_by_key(|&c| (share(c), c)).expect("at least four")
}

/// Something in a section that gives light by night.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Light {
    /// Where, from the section's corner (units).
    pub at: [i16; 3],
    /// How many lamps it stands for.
    pub lamps: u16,
    pub fire: bool,
}

/// Lights nearer to one another than so many cubes are one.
const APART: i64 = 4;

/// `lights` as they're seen at `level`.
pub fn merged(lights: &[Light], level: u8) -> Vec<Light> {
    let wide = (APART * CUBE) << (level - 1);
    let key = |l: &Light| (l.at.map(|v| (v as i64).div_euclid(wide)), l.fire);
    let mut all = lights.to_vec();
    all.sort_by_key(|l| (key(l), l.at));
    let one = |of: &[Light]| {
        let n: i64 = of.iter().map(|l| l.lamps as i64).sum();
        let mid = |k: usize| {
            of.iter()
                .map(|l| l.at[k] as i64 * l.lamps as i64)
                .sum::<i64>()
        };
        Light {
            at: [0, 1, 2].map(|k| (mid(k) / n.max(1)) as i16),
            lamps: n.min(u16::MAX as i64) as u16,
            fire: of[0].fire,
        }
    };
    all.chunk_by(|a, b| key(a) == key(b)).map(one).collect()
}

/// How a changed section looks from afar.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub grid: Grid,
    pub lights: Vec<Light>,
}

/// As it's sent: runs of cubes of one colour, in their order.
#[derive(bitcode::Encode, bitcode::Decode)]
struct Packed {
    level: u8,
    palette: Vec<u16>,
    colours: Vec<u8>,
    lengths: Vec<u8>,
    lights: Vec<Light>,
}

/// More colours than this in a section aren't told apart.
const COLOURS: usize = 256;
/// What `Packed` can come to, unpacked: more isn't from us.
const MOST: usize = 4 << 20;

impl Shown {
    /// Itself a level coarser.
    pub fn halved(&self) -> Self {
        Self {
            grid: self.grid.halved(),
            lights: merged(&self.lights, self.grid.level + 1),
        }
    }

    pub fn pack(&self) -> Vec<u8> {
        let mut palette: Vec<u16> = Vec::new();
        let (mut colours, mut lengths) = (Vec::new(), Vec::new());
        for run in self.grid.cubes.chunk_by(|a, b| a == b) {
            let known = palette.iter().position(|&c| c == run[0]);
            let k = known.unwrap_or_else(|| {
                if palette.len() < COLOURS {
                    palette.push(run[0]);
                }
                palette.len() - 1
            });
            for part in run.chunks(256) {
                colours.push(k as u8);
                lengths.push((part.len() - 1) as u8);
            }
        }
        let raw = bitcode::encode(&Packed {
            level: self.grid.level,
            palette,
            colours,
            lengths,
            lights: self.lights.clone(),
        });
        // (The coarse ones are but a few bytes.)
        let small = (raw.len() > 64).then(|| compress::compress(&raw));
        match small.filter(|s| s.len() < raw.len()) {
            Some(s) => [&[1], &s[..]].concat(),
            None => [&[0], &raw[..]].concat(),
        }
    }

    /// What was packed; None if it makes no sense.
    pub fn unpack(data: &[u8]) -> Option<Self> {
        let p: Packed = match data.split_first()? {
            (0, raw) => bitcode::decode(raw).ok()?,
            (1, small) => bitcode::decode(&compress::decompress_upto(small, MOST).ok()?).ok()?,
            _ => return None,
        };
        if !(1..=LEVELS).contains(&p.level) || p.colours.len() != p.lengths.len() {
            return None;
        }
        let known = |&c: &u16| c == 0 || crate::colour::get(Colour(c - 1)).is_some();
        if !p.palette.iter().all(known) {
            return None;
        }
        let n = side(p.level).pow(3);
        let mut cubes = Vec::with_capacity(n);
        for (&k, &len) in p.colours.iter().zip(&p.lengths) {
            let c = *p.palette.get(k as usize)?;
            cubes.resize(cubes.len() + len as usize + 1, c);
            if cubes.len() > n {
                return None;
            }
        }
        (cubes.len() == n).then(|| Self {
            grid: Grid {
                level: p.level,
                cubes: cubes.into(),
            },
            lights: p.lights,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{RED, SOIL, TURF, WHITE};

    fn filled(level: u8, c: impl Fn(usize, usize, usize) -> Option<Colour>) -> Grid {
        let mut g = Grid::new(level);
        let n = g.side();
        for k in 0..n * n * n {
            let (x, y, z) = (k % n, k / n % n, k / n / n);
            g.set(x, y, z, c(x, y, z));
        }
        g
    }

    #[test]
    fn a_thin_wall_stands_at_every_level() {
        let mut g = filled(1, |x, y, _| (x == 21 && y < 40).then_some(RED));
        while g.level() < LEVELS {
            g = g.halved();
            let n = g.side();
            let there = (0..n).filter(|&x| g.get(x, 0, 0).is_some()).count();
            assert_eq!(there, 1, "level {}", g.level());
        }
    }

    #[test]
    fn turf_stays_on_top_however_far_off() {
        for top in [30, 31, 32, 33] {
            let mut g = filled(1, |_, y, _| match y {
                y if y < top => Some(SOIL),
                y if y == top => Some(TURF),
                _ => None,
            });
            while g.level() < LEVELS {
                g = g.halved();
                let highest = g.column(0, 0).iter().rfind(|&&c| c != 0);
                assert_eq!(highest, Some(&(TURF.0 + 1)), "{top} at {}", g.level());
            }
        }
    }

    #[test]
    fn whats_packed_comes_back() {
        let lights = vec![Light {
            at: [5, 600, 7],
            lamps: 3,
            fire: false,
        }];
        for level in 1..=LEVELS {
            let grid = filled(level, |x, y, z| match (x * 7 + y * 3 + z) % 5 {
                0 => Some(WHITE),
                1 => Some(RED),
                _ => None,
            });
            let lights = lights.clone();
            let shown = Shown { grid, lights };
            assert_eq!(Shown::unpack(&shown.pack()), Some(shown));
        }
    }

    #[test]
    fn nonsense_is_refused() {
        let shown = Shown {
            grid: filled(3, |x, _, _| (x > 3).then_some(RED)),
            lights: Vec::new(),
        };
        let good = shown.pack();
        assert!(Shown::unpack(&[]).is_none());
        assert!(Shown::unpack(&good[..good.len() / 2]).is_none());
        for i in 0..good.len() {
            for bit in 0..8 {
                let mut bad = good.clone();
                bad[i] ^= 1 << bit;
                // (Whatever comes of it is whole.)
                if let Some(s) = Shown::unpack(&bad) {
                    assert_eq!(s.grid.cubes.len(), s.grid.side().pow(3));
                }
            }
        }
    }

    #[test]
    fn a_grid_can_be_had_at_any_level() {
        let g = filled(3, |x, y, z| (x + y + z < 9).then_some(RED));
        assert_eq!(g.at(3), g);
        assert_eq!(g.at(5), g.halved().halved());
        assert_eq!(g.at(1).at(3), g);
    }

    #[test]
    fn lamps_close_together_are_one_light() {
        let lamp = |x| Light {
            at: [x, 0, 0],
            lamps: 1,
            fire: false,
        };
        let all = [lamp(0), lamp(10), lamp(300)];
        let near = merged(&all, 1);
        assert_eq!(near.iter().map(|l| l.lamps).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(merged(&all, LEVELS).len(), 1);
    }
}
