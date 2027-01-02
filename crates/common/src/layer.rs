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
pub const HELL_TO: i32 = -31;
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

/// Where the backrooms begin, under hell's floor: one section to each of
/// their storeys, and on down to the end of the world. The first few are
/// solid rock, with only the stairs down through them.
pub const ROOMS_TO: i32 = HELL_FROM - 1;
pub const CRUST: i32 = 4;
/// Where space begins, over the islands, and how many sections there are to
/// each of its storeys: they go on up to the end of the world.
pub const SPACE_FROM: i32 = 120;
pub const SPACE_STOREY: i32 = 8;
/// No section's further up or down than this.
const LAST: i32 = (crate::lattice::FURTHEST / SIZE) as i32 + 1;

/// A slab of the world's heights. It's all one world: these only say what
/// is streamed together, each on its own as somebody comes near it (or
/// goes away), up and down as they do sideways. They're cut where the
/// generator leaves empty air, or in the deep and the backrooms, which are
/// solid but for what runs through them; what players build may cross.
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
    /// A storey of the backrooms: -1 is the one right under hell, and
    /// there's always one more under it.
    Rooms(i32),
    /// The burning land under everything one can see.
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
    /// The thinning air over those.
    Rim,
    /// A storey of space: 0 is the lowest, and there's always one more.
    Space(i32),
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
    /// The one sections `y` high are in.
    pub fn of(y: i32) -> Self {
        match y {
            ..=ROOMS_TO => Layer::Rooms(y - HELL_FROM),
            HELL_FROM..=HELL_TO => Layer::Hell,
            DEEP_FROM..=DEEP_TO => Layer::Deep(((y - DEEP_FROM) / STOREY) as u8),
            GROUND_FROM..=GROUND_TO => Layer::Ground,
            _ if y < SKY_FROM => Layer::Air,
            SKY_FROM..=SKY_TO => Layer::Sky,
            _ if y < SPACE_FROM => Layer::Rim,
            _ => Layer::Space((y - SPACE_FROM) / SPACE_STOREY),
        }
    }

    /// The one height `y` (units) is in.
    pub fn at(y: f64) -> Self {
        let y = (y / SIZE as f64).floor();
        Self::of(y.clamp(-LAST as f64, LAST as f64) as i32)
    }

    /// Its first and last sections.
    pub fn span(self) -> (i32, i32) {
        match self {
            Layer::Rooms(k) => {
                let y = HELL_FROM + k.clamp(-LAST, -1);
                (y, y)
            }
            Layer::Hell => (HELL_FROM, HELL_TO),
            Layer::Deep(k) => {
                let first = DEEP_FROM + k as i32 * STOREY;
                (first, first + STOREY - 1)
            }
            Layer::Ground => (GROUND_FROM, GROUND_TO),
            Layer::Air => (GROUND_TO + 1, SKY_FROM - 1),
            Layer::Sky => (SKY_FROM, SKY_TO),
            Layer::Rim => (SKY_TO + 1, SPACE_FROM - 1),
            Layer::Space(k) => {
                let first = SPACE_FROM + k.clamp(0, LAST / SPACE_STOREY) * SPACE_STOREY;
                (first, first + SPACE_STOREY - 1)
            }
        }
    }

    /// Whether there is one: a peer may say any number.
    pub fn exists(self) -> bool {
        Self::of(self.span().0) == self
    }

    pub fn is_deep(self) -> bool {
        matches!(self, Layer::Deep(_))
    }

    pub fn is_rooms(self) -> bool {
        matches!(self, Layer::Rooms(_))
    }

    pub fn is_space(self) -> bool {
        matches!(self, Layer::Space(_))
    }

    /// Whether there's no sky over it, only rock.
    pub fn is_under(self) -> bool {
        matches!(self, Layer::Rooms(_) | Layer::Hell | Layer::Deep(_))
    }

    /// The next one up.
    pub fn above(self) -> Self {
        Self::of(self.span().1 + 1)
    }

    /// The next one down.
    pub fn below(self) -> Self {
        Self::of(self.span().0 - 1)
    }

    /// Those less than `within` (units) from height `y`, from the bottom up.
    pub fn near(y: f64, within: f64) -> impl Iterator<Item = Self> {
        let last = Self::at(y + within);
        let mut next = Some(Self::at(y - within));
        std::iter::from_fn(move || {
            let here = next?;
            next = (here < last).then(|| here.above());
            Some(here)
        })
        .filter(move |l| l.distance(y) < within)
    }

    /// How far height `y` (units) is from it.
    pub fn distance(self, y: f64) -> f64 {
        let (lo, hi) = self.span();
        let (lo, hi) = (lo as f64 * SIZE as f64, (hi as f64 + 1.0) * SIZE as f64);
        (lo - y).max(y - hi).max(0.0)
    }

    /// How near height `y` (units) has to be for it to be there in full:
    /// `usual`, but the backrooms and what's over them hardly show from one
    /// storey to the next.
    pub fn within(self, y: f64, usual: f64) -> f64 {
        if self.is_rooms() || Self::at(y).is_rooms() {
            usual.min(ROOMS_NEAR)
        } else {
            usual
        }
    }

    /// Whether its far terrain shows to somebody at height `y`.
    pub fn seen_from(self, y: f64) -> bool {
        match self {
            Layer::Ground => (FLOOR as f64 - 1000.0..SKY_NEAR).contains(&y),
            // (From far out in space they're lost in the haze under one.)
            Layer::Sky => (SKY_NEAR - 6000.0..SPACE_NEAR + 60_000.0).contains(&y),
            Layer::Hell => (HELL_FROM as f64 * SIZE as f64 - 100.0..HELL_NEAR).contains(&y),
            Layer::Space(_) => y > SPACE_NEAR && self.distance(y) < SPACE_VIEW,
            Layer::Rooms(_) | Layer::Deep(_) | Layer::Air | Layer::Rim => false,
        }
    }

    /// The same of what players have built or changed in it: there may be
    /// some between the ground and the islands, and over those.
    pub fn changes_seen_from(self, y: f64) -> bool {
        match self {
            Layer::Air => Layer::Ground.seen_from(y) || Layer::Sky.seen_from(y),
            Layer::Rim => Layer::Sky.seen_from(y) || y > SPACE_NEAR,
            _ => self.seen_from(y),
        }
    }

    /// Whether anything in it is ever seen from afar.
    pub fn shows_afar(self) -> bool {
        !self.is_rooms() && !self.is_deep()
    }
}

/// How near (units) a storey of the backrooms has to be to be there.
const ROOMS_NEAR: f64 = 700.0;
/// From where on up rocks in space are seen, and how far (units) up and
/// down.
pub const SPACE_NEAR: f64 = SPACE_FROM as f64 * SIZE as f64 - 14_000.0;
pub const SPACE_VIEW: f64 = 15_000.0;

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
        let mut l = Layer::Rooms(-20);
        while l != Layer::Space(20) {
            let (lo, hi) = l.span();
            assert_eq!((Layer::of(lo), Layer::of(hi)), (l, l));
            assert_eq!(l.above().span().0, hi + 1);
            assert_eq!(l.above().below(), l);
            assert!(l < l.above());
            l = l.above();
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

    #[test]
    fn there_is_always_another_storey_to_the_end_of_the_world() {
        for y in [-crate::lattice::FURTHEST, crate::lattice::FURTHEST] {
            let l = Layer::at(y as f64);
            let (lo, hi) = l.span();
            assert!((lo..=hi).contains(&(y.div_euclid(SIZE) as i32)));
            assert_eq!(l.distance(y as f64), 0.0);
        }
        // (What nobody should say does no harm.)
        for l in [Layer::Rooms(i32::MIN), Layer::Space(i32::MAX)] {
            assert!(l.span().0 <= l.span().1);
        }
        assert_eq!(Layer::at(f64::INFINITY), Layer::at(1e30));
    }

    #[test]
    fn whats_near_is_told_from_the_bottom_up() {
        let near = |y, within| Layer::near(y, within).collect::<Vec<_>>();
        assert_eq!(near(0.0, 1000.0), [Layer::Ground]);
        let y = HELL_FROM as f64 * SIZE as f64;
        assert_eq!(
            near(y, 700.0),
            [Layer::Rooms(-2), Layer::Rooms(-1), Layer::Hell]
        );
    }
}
