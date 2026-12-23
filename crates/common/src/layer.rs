//! The world's heights in slabs: the ground, and the realms far over and
//! under it.

use glam::IVec2;

use crate::lattice::{SECTION_SIZE, SectionPos};

const SIZE: i64 = SECTION_SIZE as i64;

/// The bottom of the world: nothing is generated below it, and its
/// lowest courses are black bedrock.
pub const FLOOR: i64 = -3240;

/// The first section (its y) of the sky, and the last of the depths.
pub const SKY_FROM: i32 = 80;
pub const SKY_TO: i32 = SKY_FROM + 15;
pub const HELL_TO: i32 = -75;
pub const HELL_FROM: i32 = HELL_TO - 8;

/// The ground's lowest and highest sections: nothing the generator makes
/// there reaches higher (the highest peaks end in the seventh).
const GROUND_FROM: i32 = FLOOR.div_euclid(SIZE) as i32;
const GROUND_TO: i32 = 8;

/// A slab of the world's heights. It's all one world: these only say what
/// is streamed together, each on its own as somebody comes near it (or
/// goes away), up and down as they do sideways. They're cut where the
/// generator leaves empty air, though what players build may cross.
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
    /// The burning land under the bedrock.
    Hell,
    /// The empty dark between it and the bedrock.
    Void,
    #[default]
    Ground,
    /// The open air up to the islands.
    Air,
    /// Islands over the clouds.
    Sky,
}

/// A layer's part of a column: what's sent, and forgotten, at once.
pub type Slab = (Layer, IVec2);

/// The slab section `pos` is in.
pub fn slab(pos: SectionPos) -> Slab {
    (Layer::of(pos.0.y), IVec2::new(pos.0.x, pos.0.z))
}

impl Layer {
    pub const ALL: [Layer; 5] = [
        Layer::Hell,
        Layer::Void,
        Layer::Ground,
        Layer::Air,
        Layer::Sky,
    ];

    /// The one sections `y` high are in.
    pub fn of(y: i32) -> Self {
        Self::ALL
            .into_iter()
            .find(|l| y <= l.span().1)
            .expect("the last has no end")
    }

    /// Its first and last sections.
    pub fn span(self) -> (i32, i32) {
        match self {
            Layer::Hell => (i32::MIN, HELL_TO),
            Layer::Void => (HELL_TO + 1, GROUND_FROM - 1),
            Layer::Ground => (GROUND_FROM, GROUND_TO),
            Layer::Air => (GROUND_TO + 1, SKY_FROM - 1),
            Layer::Sky => (SKY_FROM, i32::MAX),
        }
    }

    /// The next one up.
    pub fn above(self) -> Option<Self> {
        Self::ALL.get(self as usize + 1).copied()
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
            Layer::Void | Layer::Air => false,
        }
    }
}

/// By these heights the sky, or the depths, is all there is to see; there's
/// a long way of empty air to them from the ground.
pub const SKY_NEAR: f64 = SKY_FROM as f64 * SIZE as f64 - 7000.0;
pub const HELL_NEAR: f64 = (HELL_TO + 1) as f64 * SIZE as f64 + 9000.0;
