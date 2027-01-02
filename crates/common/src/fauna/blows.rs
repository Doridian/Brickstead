//! Blows of foes, as those near are told of them when they come down: what
//! they hit and how, so that everybody sees and hears the same there at the
//! same moment. Whom they hurt is told to them alone (`ServerMsg::Health`).

use glam::DVec3;

use super::BoltKind;

/// So many are told of in a tick at most, of each kind: the nearest.
pub const MOST_TOLD: usize = 8;
/// How long (ticks) bricks crack after a blow before they give.
pub const GIVES: u64 = 8;
/// How far (units) from where one lands bricks go for it.
pub const SPREAD: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum How {
    /// Teeth.
    Bite,
    /// Claws, or the tines of a rake.
    Rake,
    /// Run over, by thorns.
    Roll,
    /// Both of a wrecker's arms.
    Club,
    /// A colossus's foot: the ground shakes all round.
    Stomp,
    /// Something thrown, bursting.
    Burst(BoltKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, bitcode::Encode, bitcode::Decode)]
pub enum On {
    /// The ground, or what's built.
    Bricks,
    Body,
    /// What somebody rides in.
    Vehicle,
}

#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Blow {
    pub how: How,
    pub on: On,
    pub at: [f64; 3],
    /// Which way it goes (127: a whole unit).
    pub way: [i8; 3],
    /// How much it breaks (seconds of mining).
    pub strength: f32,
    /// Whose it is, if they struck it with their own hands.
    pub by: Option<u16>,
}

impl Blow {
    pub fn new(how: How, on: On, at: DVec3, way: DVec3) -> Self {
        let way = way.normalize_or_zero() * 127.0;
        Self {
            how,
            on,
            at: at.to_array(),
            way: way.to_array().map(|v| v.round() as i8),
            strength: 0.0,
            by: None,
        }
    }

    pub fn at(&self) -> DVec3 {
        DVec3::from_array(self.at)
    }

    /// Which way it goes, a unit long, or nothing.
    pub fn way(&self) -> DVec3 {
        let [x, y, z] = self.way.map(|v| v as f64);
        DVec3::new(x, y, z).normalize_or_zero()
    }
}

/// Bricks that have given, by a blow a moment before.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Given {
    at: [f64; 3],
    /// Where each was from there, and its colour.
    bricks: Vec<([i8; 3], u16)>,
}

impl Given {
    pub fn new(at: DVec3, bricks: impl Iterator<Item = (DVec3, u16)>) -> Self {
        let near = |p: DVec3| {
            let off = (p - at).clamp(DVec3::splat(-127.0), DVec3::splat(127.0));
            off.to_array().map(|v| v as i8)
        };
        Self {
            at: at.to_array(),
            bricks: bricks.map(|(p, c)| (near(p), c)).collect(),
        }
    }

    pub fn at(&self) -> DVec3 {
        DVec3::from_array(self.at)
    }

    /// Where each was, and its colour.
    pub fn bricks(&self) -> impl Iterator<Item = (DVec3, u16)> + '_ {
        let to = |&(d, c): &([i8; 3], u16)| {
            let [x, y, z] = d.map(|v| v as f64);
            (self.at() + DVec3::new(x, y, z), c)
        };
        self.bricks.iter().map(to)
    }
}

/// What a tick's blows did, near a player.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Blows {
    pub fell: Vec<Blow>,
    pub gave: Vec<Given>,
}

#[cfg(test)]
impl Given {
    pub fn nothing() -> Self {
        Self {
            at: [0.0; 3],
            bricks: Vec::new(),
        }
    }
}

impl Blows {
    /// Some how many bytes of memory the lists in it take up.
    pub fn room(&self) -> usize {
        let bricks = self.gave.iter().map(|g| size_of_val(&g.bricks[..]));
        size_of_val(&self.fell[..]) + size_of_val(&self.gave[..]) + bricks.sum::<usize>()
    }

    /// Those that count for somebody at `eye`: within `far` units, the
    /// nearest if there are many. None if there are none.
    pub fn near(&self, eye: DVec3, far: f64) -> Option<Self> {
        fn some<T: Clone>(all: &[T], off: impl Fn(&T) -> f64, far: f64) -> Vec<T> {
            let mut near: Vec<(f64, &T)> = (all.iter())
                .map(|b| (off(b), b))
                .filter(|b| b.0 < far)
                .collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let near = near.into_iter().take(MOST_TOLD);
            near.map(|b| b.1.clone()).collect()
        }
        let near = Self {
            fell: some(&self.fell, |b| b.at().distance(eye), far),
            gave: some(&self.gave, |g| g.at().distance(eye), far),
        };
        let any = !near.fell.is_empty() || !near.gave.is_empty();
        any.then_some(near)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_nearest_of_many_are_told() {
        let at = |k: usize| DVec3::X * 100.0 * k as f64;
        let blow = |k| Blow::new(How::Club, On::Bricks, at(k), DVec3::Z);
        let given = |k| Given::new(at(k), std::iter::repeat_n((at(k), 4), 14));
        let all = Blows {
            fell: (0..30).rev().map(blow).collect(),
            gave: (0..30).rev().map(given).collect(),
        };
        let told = all.near(DVec3::ZERO, 5000.0).unwrap();
        assert_eq!((told.fell.len(), told.gave.len()), (MOST_TOLD, MOST_TOLD));
        assert_eq!((told.fell[0].at(), told.gave[7].at()), (at(0), at(7)));
        // A horde's worst tick stays small.
        let size = bitcode::encode(&told).len();
        assert!(size < 1200, "{size} bytes");
        assert_eq!(all.near(DVec3::X * -1000.0, 900.0), None);
    }

    #[test]
    fn a_blow_keeps_its_way_and_bricks_their_place() {
        let blow = Blow::new(How::Bite, On::Body, DVec3::ONE, DVec3::new(3.0, 0.0, 4.0));
        assert!(blow.way().distance(DVec3::new(0.6, 0.0, 0.8)) < 0.01);
        let (at, off) = (DVec3::splat(1e6), DVec3::new(-20.0, 4.0, 60.0));
        let given = Given::new(at, std::iter::once((at + off, 7)));
        assert_eq!(given.bricks().next(), Some((at + off, 7)));
    }
}
