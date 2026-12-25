//! What building much at once takes in survival (docs/building.md §1): how
//! far, how fast and how much with bare hands, and with each trowel. The best
//! one they have comes to hand by itself, as the tools for mining do.

use super::bag::Bag;

#[derive(Debug, PartialEq)]
pub struct Trowel {
    /// The part's name; none for bare hands.
    pub name: Option<&'static str>,
    /// From the eye to the nearest of a piece (units).
    pub reach: f64,
    /// Pieces a second.
    pub speed: f64,
    /// The most pieces in one job.
    pub most: usize,
}

/// From bare hands to the best there is.
pub const TROWELS: [Trowel; 4] = [
    Trowel {
        name: None,
        reach: crate::protocol::REACH,
        speed: 6.0,
        most: 16,
    },
    Trowel {
        name: Some("trowel"),
        reach: 800.0,
        speed: 10.0,
        most: 256,
    },
    Trowel {
        name: Some("steel_trowel"),
        reach: 1600.0,
        speed: 20.0,
        most: 2048,
    },
    Trowel {
        name: Some("golden_trowel"),
        reach: 3200.0,
        speed: 40.0,
        most: crate::plan::MAX_BRICKS,
    },
];

/// The best they have.
pub fn best(bag: &Bag) -> &'static Trowel {
    let has = |t: &&Trowel| t.name.is_none_or(|n| bag.holds(n));
    TROWELS.iter().rev().find(has).unwrap_or(&TROWELS[0])
}

/// The plainest that does a job of so many pieces.
pub fn for_job(pieces: usize) -> Option<&'static Trowel> {
    TROWELS.iter().find(|t| t.most >= pieces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_trowel_in_the_bag_is_the_one_used() {
        let mut bag = Bag::default();
        assert_eq!(best(&bag).name, None);
        for t in &TROWELS[1..] {
            bag.parts.insert(t.name.unwrap().into(), 1);
            assert_eq!(best(&bag), t);
        }
        bag.parts.remove("trowel");
        assert_eq!(best(&bag), &TROWELS[3]);
    }

    #[test]
    fn each_is_better_than_the_last_in_everything() {
        for t in TROWELS.windows(2) {
            assert!(t[0].reach < t[1].reach && t[0].speed < t[1].speed && t[0].most < t[1].most);
        }
        assert_eq!(for_job(17), Some(&TROWELS[1]));
        assert_eq!(for_job(crate::plan::MAX_BRICKS + 1), None);
    }
}
