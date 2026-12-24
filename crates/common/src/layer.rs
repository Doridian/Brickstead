//! The world's heights in slabs: the ground, and the realms far over and
//! under it.

use glam::IVec2;

use crate::lattice::{SECTION_SIZE, SectionPos};

const SIZE: i64 = SECTION_SIZE as i64;

/// Where the ordinary ground ends, and the deep's hard dark rock begins:
/// from here down to hell's roof, which is part of it.
pub const FLOOR: i64 = -3240;

/// The first section (its y) of the sky, and the last of the depths.
pub const SKY_FROM: i32 = 80;
pub const SKY_TO: i32 = SKY_FROM + 15;
pub const HELL_TO: i32 = -75;
pub const HELL_FROM: i32 = HELL_TO - 8;

/// The ground's lowest and highest sections: nothing the generator makes
/// there reaches higher (the highest peaks end in the seventh).
pub const GROUND_FROM: i32 = FLOOR.div_euclid(SIZE) as i32;
const GROUND_TO: i32 = 8;

/// The first and last sections of the deep, and how many of them there are
/// to each of its storeys.
pub const DEEP_FROM: i32 = HELL_TO + 1;
pub const DEEP_TO: i32 = GROUND_FROM - 1;
pub const STOREY: i32 = 4;
/// How many storeys it has.
pub const STOREYS: usize = ((DEEP_TO - DEEP_FROM + 1) / STOREY) as usize;
const _: () = assert!((DEEP_TO - DEEP_FROM + 1) % STOREY == 0);

/// A slab of the world's heights. It's all one world: these only say what
/// is streamed together, each on its own as somebody comes near it (or
/// goes away), up and down as they do sideways. They're cut where the
/// generator leaves empty air, or in the deep, which is solid but for what
/// runs through it here and there; what players build may cross.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    bitcode::Encode,
    bitcode::Decode,
)]
pub enum Layer {
    /// The burning land under everything.
    Hell,
    /// The hard rock between it and the ground, a storey of it (the lowest
    /// is 0). Hardly any of its sections have anything to show, so only
    /// those that do are sent ([`Mask`]).
    Deep(u8),
    #[default]
    Ground,
    /// The open air up to the islands.
    Air,
    /// Islands over the clouds.
    Sky,
}

/// A layer's part of a column: what's sent, and forgotten, at once.
pub type Slab = (Layer, IVec2);

/// Which sections of one of the deep's storeys, a bit each, the lowest
/// first.
pub type Mask = u8;
/// All of them.
pub const WHOLE_STOREY: Mask = (1 << STOREY) - 1;

/// The storey section `y` is on and its bit in that one's [`Mask`], if it's
/// in the deep.
pub fn storey(y: i32) -> Option<(u8, Mask)> {
    (DEEP_FROM..=DEEP_TO).contains(&y).then(|| {
        let up = y - DEEP_FROM;
        ((up / STOREY) as u8, 1 << (up % STOREY))
    })
}

/// Which of storey `layer`'s sections are from `lo` to `hi`.
pub fn mask(layer: Layer, lo: i32, hi: i32) -> Mask {
    let (first, last) = layer.span();
    (lo.max(first)..=hi.min(last)).fold(0, |m, y| m | 1 << (y - first))
}

/// The slab section `pos` is in.
pub fn slab(pos: SectionPos) -> Slab {
    (Layer::of(pos.0.y), IVec2::new(pos.0.x, pos.0.z))
}

impl Layer {
    /// How many there are.
    pub const COUNT: usize = STOREYS + 4;

    /// All of them, from the bottom up.
    pub const ALL: [Layer; Self::COUNT] = {
        let mut all = [Layer::Hell; Self::COUNT];
        let mut k = 0;
        while k < STOREYS {
            all[1 + k] = Layer::Deep(k as u8);
            k += 1;
        }
        all[STOREYS + 1] = Layer::Ground;
        all[STOREYS + 2] = Layer::Air;
        all[STOREYS + 3] = Layer::Sky;
        all
    };

    /// Which of [`Self::ALL`] it is.
    pub fn index(self) -> usize {
        match self {
            Layer::Hell => 0,
            Layer::Deep(k) => 1 + k as usize,
            Layer::Ground => STOREYS + 1,
            Layer::Air => STOREYS + 2,
            Layer::Sky => STOREYS + 3,
        }
    }

    /// The one sections `y` high are in.
    pub fn of(y: i32) -> Self {
        match y {
            ..=HELL_TO => Layer::Hell,
            DEEP_FROM..=DEEP_TO => Layer::Deep(((y - DEEP_FROM) / STOREY) as u8),
            GROUND_FROM..=GROUND_TO => Layer::Ground,
            _ if y < SKY_FROM => Layer::Air,
            _ => Layer::Sky,
        }
    }

    /// Its first and last sections.
    pub fn span(self) -> (i32, i32) {
        match self {
            Layer::Hell => (i32::MIN, HELL_TO),
            Layer::Deep(k) => {
                let first = DEEP_FROM + k as i32 * STOREY;
                (first, first + STOREY - 1)
            }
            Layer::Ground => (GROUND_FROM, GROUND_TO),
            Layer::Air => (GROUND_TO + 1, SKY_FROM - 1),
            Layer::Sky => (SKY_FROM, i32::MAX),
        }
    }

    pub fn is_deep(self) -> bool {
        matches!(self, Layer::Deep(_))
    }

    /// The next one up.
    pub fn above(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    /// How far height `y` (units) is from it.
    pub fn distance(self, y: f64) -> f64 {
        let (lo, hi) = self.span();
        let (lo, hi) = (lo as f64 * SIZE as f64, (hi as f64 + 1.0) * SIZE as f64);
        (lo - y).max(y - hi).max(0.0)
    }

    /// Whether its far terrain shows to somebody at height `y`.
    pub fn seen_from(self, y: f64) -> bool {
        match self {
            Layer::Ground => (FLOOR as f64 - 1000.0..SKY_NEAR).contains(&y),
            Layer::Sky => y > SKY_NEAR - 6000.0,
            Layer::Hell => y < HELL_NEAR,
            Layer::Deep(_) | Layer::Air => false,
        }
    }
}

/// By this height the sky is all there is to see; there's a long way of empty
/// air to it from the ground.
pub const SKY_NEAR: f64 = SKY_FROM as f64 * SIZE as f64 - 7000.0;
/// Where hell ends, and how far up the chimneys in its roof its glow comes.
pub const HELL_TOP: i64 = (HELL_TO + 1) as i64 * SIZE;
pub const HELL_NEAR: f64 = HELL_TOP as f64 + 2600.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_height_is_in_one_layer() {
        for (k, l) in Layer::ALL.into_iter().enumerate() {
            assert_eq!(l.index(), k);
            let (lo, hi) = l.span();
            assert_eq!((Layer::of(lo), Layer::of(hi)), (l, l));
            assert_eq!(l.above(), Layer::ALL.get(k + 1).copied());
            if let Some(up) = l.above() {
                assert_eq!(up.span().0, hi + 1);
            }
        }
        for y in HELL_TO - 3..=GROUND_FROM + 3 {
            let deep = storey(y).map(|(k, bit)| {
                let (first, _) = Layer::Deep(k).span();
                assert_eq!(bit, 1 << (y - first));
                Layer::Deep(k)
            });
            assert_eq!(deep, Some(Layer::of(y)).filter(|l| l.is_deep()));
        }
    }
}
