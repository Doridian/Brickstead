//! What a server clears away by itself, so that it can run for months: small
//! debris nobody has seen to for so long, as the world's rules say
//! (docs/survival.md §1). Anything bigger stays for good: far from everyone
//! it costs next to nothing (`away.rs`). Players' games needn't know of the
//! rule, so they aren't told with the others.

use brickstead_common::cable::Mooring;
use brickstead_common::shape::BrickShape;

use crate::constructs::Construct;
use crate::{Server, TICK_HZ};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Upkeep {
    /// After how many hours debris goes; none, it stays.
    pub debris: Option<u16>,
}

/// Loose things of up to so many bricks are debris, unless somebody can sit
/// in them or they're tied up. (That's 4 in 10 of the pieces that crashes and
/// falls leave, `what_days_leave_behind`. Up to twice as many bricks there
/// are few more, as most of those have a seat.)
const FEW: usize = 12;

pub(crate) fn is_debris<'a, B>(
    bricks: &[B],
    ropes: &[Mooring],
    shape: impl Fn(&B) -> Option<&'a BrickShape>,
) -> bool {
    let seat = |b: &B| shape(b).is_some_and(|s| s.is_seat());
    bricks.len() <= FEW && ropes.is_empty() && !bricks.iter().any(seat)
}

const STAYS: &str = "stays";
const HOURS: std::ops::RangeInclusive<u16> = 1..=10_000;

/// How often it's looked (ticks).
const EVERY: u64 = 10 * TICK_HZ as u64;

impl Upkeep {
    pub const NAME: &str = "debris";

    pub fn get(self, name: &str) -> Option<String> {
        let is = || self.debris.map_or(STAYS.into(), |h| h.to_string());
        (name == Self::NAME).then(is)
    }

    /// Set the rule called `name`, if it's this one; the error says what it
    /// could have been.
    pub fn set(&mut self, name: &str, value: &str) -> Option<Result<(), String>> {
        if name != Self::NAME {
            return None;
        }
        self.debris = match value.parse() {
            _ if value == STAYS => None,
            Ok(hours) if HOURS.contains(&hours) => Some(hours),
            _ => {
                let most = HOURS.end();
                let could = format!("it can be {STAYS}, or 1 to {most} hours");
                return Some(Err(could));
            }
        };
        Some(Ok(()))
    }

    /// As kept in the world's file with its other rules.
    pub fn to_text(self) -> String {
        let is = self.get(Self::NAME).unwrap_or_default();
        format!("{}={is}\n", Self::NAME)
    }

    pub fn from_text(text: &str) -> Self {
        let mut out = Self::default();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let _ = out.set(name.trim(), value.trim());
        }
        out
    }

    /// Whether debris last seen to at tick `tended` goes at tick `now`.
    fn is_due(&self, tended: u64, now: u64) -> bool {
        let ticks = |h| u64::from(h) * 3600 * u64::from(TICK_HZ);
        (self.debris).is_some_and(|h| now.saturating_sub(tended) >= ticks(h))
    }
}

impl Server {
    /// Clear away what debris nobody has seen to for as long as the rule
    /// says.
    pub(crate) fn clear_debris(&mut self) {
        let (rule, now) = (self.upkeep, self.ticks);
        if !now.is_multiple_of(EVERY) || rule.debris.is_none() {
            return;
        }
        let far = (self.away).sift(|it| !(it.debris && rule.is_due(it.tended, now)));
        if far > 0 {
            self.beams
                .only_of(self.away.all().map(|it| it.id).collect());
        }
        let mut near = 0;
        for k in (0..self.constructs.len()).rev() {
            let c = &self.constructs[k];
            // (Crumbs go sooner, and boats at their berths of themselves.)
            let stays = c.ride.is_some() || c.rotor.is_some();
            let stays = stays || c.berth.is_some() || c.crumb.is_some();
            if stays || !rule.is_due(c.tended, now) || !self.is_debris(c) {
                continue;
            }
            let c = self.constructs.remove(k);
            self.take_away(&c);
            self.constructs_unsaved = true;
            near += 1;
        }
        if far + near > 0 {
            log::info!("cleared away {} bits of debris", far + near);
        }
    }

    fn is_debris(&self, c: &Construct) -> bool {
        let shape = |b: &brickstead_common::world::Brick| self.reg.get(b.kind.shape);
        is_debris(&c.bricks, &c.ropes, shape)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upkeep_is_written_and_read_back_and_stays_as_it_is_by_default() {
        let mut upkeep = Upkeep::default();
        assert_eq!(upkeep.get("debris").as_deref(), Some("stays"));
        assert_eq!(upkeep.set("debris", "24"), Some(Ok(())));
        assert_eq!(Upkeep::from_text(&upkeep.to_text()), upkeep);
        assert_eq!(Upkeep::from_text("mode=survival\n"), Upkeep::default());
        for wrong in ["0", "-3", "never", "99999"] {
            assert!(upkeep.set("debris", wrong).unwrap().is_err());
        }
        assert_eq!(upkeep.set("gravity", "1"), None);
        assert_eq!(upkeep.debris, Some(24));
    }
}
