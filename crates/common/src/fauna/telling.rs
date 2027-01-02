//! How players are told of the animals: kept small, since there may be
//! thousands.
//!
//! Both ends remember where each animal was last said to be (`Known`), so
//! that only what's changed since goes over the wire: some four bytes for
//! one that's walking, and nothing for one that stands still. Those near
//! by are told of often and those further off more rarely, the more so the
//! more there are (`told_every`); the client has them glide in between.

use glam::DVec3;

use super::{Act, Bond, Species};
use crate::quick;

/// An animal come into sight, or changed.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Info {
    pub id: u16,
    pub species: Species,
    pub variant: u8,
    pub young: bool,
    pub bond: Bond,
    /// How strong a foe it is (`GRADES`).
    pub grade: u8,
    pub name: Option<String>,
}

/// What's new of the animals (§15) near a player.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct News {
    /// Those come into sight or changed, and those gone.
    pub here: Vec<Info>,
    pub gone: Vec<u16>,
    /// How crowded it is, in `CROWDS`ths.
    crowd: u8,
    /// Where those that moved are now (`Known::write`).
    moves: Vec<u8>,
}

impl News {
    /// Those `here` have come into sight.
    pub fn come(here: Vec<Info>) -> Self {
        Self {
            here,
            ..Self::default()
        }
    }

    /// How many bytes say where they are.
    pub fn told(&self) -> usize {
        self.moves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.here.is_empty() && self.gone.is_empty() && self.moves.is_empty()
    }

    /// How crowded it is, as `told_every` wants it.
    pub fn crowd(&self) -> f64 {
        self.crowd as f64 / CROWDS
    }

    pub fn set_crowd(&mut self, crowd: f64) {
        self.crowd = (crowd * CROWDS).round() as u8;
    }
}

/// Where an animal is and what it's doing, as finely as it's told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// In `STEPS`ths of a unit.
    at: [i64; 3],
    /// Which way it faces, in 256ths of a turn.
    yaw: u8,
    /// How far its nose is up, or down, on a slope: in `LEANS`ths of a
    /// radian.
    lean: i8,
    pub act: Act,
    /// It's in the water, and goes up and down with it.
    pub afloat: bool,
}

/// Places are told in this many steps a unit; or, if it's gone further
/// than a byte of those says, in whole units.
const STEPS: i64 = 4;
/// And leans in this many a radian.
const LEANS: f64 = 100.0;
const CROWDS: f64 = 32.0;
/// Animals are seen within this of a player (units).
pub const SEEN: f64 = 5000.0;

/// How crowded it is with so many animals in sight: from 1, as long as
/// there are no more than the wild has.
pub fn crowd(seen: usize) -> f64 {
    (seen as f64 / 150.0).sqrt().clamp(1.0, 4.0)
}

/// Those `far` (units) from a player are told of every so many tenths of a
/// second, if they've moved: so many times further off, in a `crowd`.
pub fn told_every(far: f64, crowd: f64) -> u32 {
    match far * crowd {
        f if f < 1800.0 => 1,
        f if f < 3200.0 => 2,
        f if f < 5500.0 => 4,
        _ => 8,
    }
}

impl Place {
    /// `yaw` and `lean` (nose up) in radians.
    pub fn new(at: DVec3, yaw: f64, lean: f64, act: Act, afloat: bool) -> Self {
        Self {
            at: (at * STEPS as f64).round().as_i64vec3().to_array(),
            yaw: (yaw / std::f64::consts::TAU * 256.0)
                .round()
                .rem_euclid(256.0) as u8,
            lean: (lean * LEANS).round() as i8,
            act,
            afloat,
        }
    }

    pub fn at(&self) -> DVec3 {
        glam::I64Vec3::from_array(self.at).as_dvec3() / STEPS as f64
    }

    /// Which way it faces: radians about +Y, 0 along -Z, as players.
    pub fn facing(&self) -> f64 {
        self.yaw as f64 / 256.0 * std::f64::consts::TAU
    }

    pub fn lean(&self) -> f64 {
        self.lean as f64 / LEANS
    }

    /// Whether it's been told well enough by `told`, to one `far` (units)
    /// off: a hair more or less is no news.
    pub fn is_as(&self, told: &Self, far: f64) -> bool {
        let most = STEPS as f64 * (0.2 + 0.0004 * far);
        let off = |k: usize| ((self.at[k] - told.at[k]) as f64).powi(2);
        let turned = self.yaw.wrapping_sub(told.yaw) as i8;
        (self.act, self.afloat) == (told.act, told.afloat)
            && off(0) + off(1) + off(2) <= most * most
            && turned.unsigned_abs() < 2
            && self.lean.abs_diff(told.lean) < 3
    }
}

/// What a move says, in its first byte: how much on its id is from the one
/// before (0: by one; else so many bytes of it follow), which of the rest
/// follow, and how far it's gone.
const GAP: u8 = 0b11;
const YAW: u8 = 1 << 2;
const LEAN: u8 = 1 << 3;
const ACT: u8 = 1 << 4;
const UP: u8 = 1 << 5;
/// Not at all along x and z; in steps; in units; or all of where it is.
const FAR_AT: u32 = 6;
const STILL: u8 = 0;
const STEP: u8 = 1;
const UNIT: u8 = 2;
const ALL: u8 = 3;
/// Set in the byte that says what it's doing, if it's afloat.
const AFLOAT: u8 = 1 << 7;

/// Where animals were last said to be, as the end that says so and the one
/// that's told both remember it.
#[derive(Clone, Debug, Default)]
pub struct Known {
    all: quick::Map<u16, Place>,
    /// The last id in the news that's being written.
    last: u16,
}

impl Known {
    pub fn get(&self, id: u16) -> Option<&Place> {
        self.all.get(&id)
    }

    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Forget those that `gone` says are, and say so in `news`.
    pub fn forget(&mut self, news: &mut News, gone: impl Fn(u16) -> bool) {
        self.all.retain(|&id, _| {
            let gone = gone(id);
            if gone {
                news.gone.push(id);
            }
            !gone
        });
    }

    /// Say in `news` that animal `id` is at `to` now.
    pub fn write(&mut self, news: &mut News, id: u16, to: Place) {
        if news.moves.is_empty() {
            self.last = 0;
        }
        let out = &mut news.moves;
        let first = out.len();
        out.push(0);
        let gap = id.wrapping_sub(self.last);
        self.last = id;
        let mut head = match gap {
            1 => 0,
            g if g < 256 => {
                out.push(g as u8);
                1
            }
            g => {
                out.extend(g.to_le_bytes());
                2
            }
        };
        let was = self.all.get(&id).copied();
        let mut told = to;
        let by = was.map(|w| [0, 1, 2].map(|k| to.at[k] - w.at[k]));
        // As few bytes as say it.
        let small = |per: i64| {
            let by = by?.map(|d| (d as f64 / per as f64).round() as i64);
            let fit = by.map(|d| i8::try_from(d).ok());
            Some([fit[0]?, fit[1]?, fit[2]?])
        };
        let (how, per, by) = match (small(1), small(STEPS)) {
            (Some([0, y, 0]), _) => (STILL, 1, Some([0, y, 0])),
            (Some(d), _) => (STEP, 1, Some(d)),
            (_, Some(d)) => (UNIT, STEPS, Some(d)),
            _ => (ALL, 1, None),
        };
        head |= how << FAR_AT;
        // (All of it is said anew, then.)
        let was = was.filter(|_| how != ALL);
        if let (Some(d), Some(was)) = (by, was) {
            if how != STILL {
                out.extend([d[0] as u8, d[2] as u8]);
            }
            if d[1] != 0 {
                head |= UP;
                out.push(d[1] as u8);
            }
            told.at = std::array::from_fn(|k| was.at[k] + d[k] as i64 * per);
        } else {
            out.extend(to.at.iter().flat_map(|v| v.to_le_bytes()));
        }
        if was.is_none_or(|w| w.yaw != to.yaw) {
            head |= YAW;
            out.push(to.yaw);
        }
        if was.is_none_or(|w| w.lean != to.lean) {
            head |= LEAN;
            out.push(to.lean as u8);
        }
        if was.is_none_or(|w| (w.act, w.afloat) != (to.act, to.afloat)) {
            head |= ACT;
            out.push(to.act as u8 | if to.afloat { AFLOAT } else { 0 });
        }
        out[first] = head;
        self.all.insert(id, told);
    }

    /// Where the animals `news` tells of are now. None if it makes no
    /// sense, up to there.
    pub fn read(&mut self, news: &News) -> (Vec<(u16, Place)>, bool) {
        for id in &news.gone {
            self.all.remove(id);
        }
        let mut bytes = &news.moves[..];
        let (mut out, mut id) = (Vec::new(), 0u16);
        while !bytes.is_empty() {
            let Some(place) = self.read_one(&mut bytes, &mut id) else {
                return (out, false);
            };
            self.all.insert(id, place);
            out.push((id, place));
        }
        (out, true)
    }

    fn read_one(&self, bytes: &mut &[u8], id: &mut u16) -> Option<Place> {
        fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
            let (one, rest) = bytes.split_first_chunk::<N>()?;
            *bytes = rest;
            Some(*one)
        }
        let one = |bytes: &mut &[u8]| take::<1>(bytes).map(|[b]| b);
        let head = one(bytes)?;
        let gap = match head & GAP {
            0 => 1,
            1 => one(bytes)? as u16,
            _ => u16::from_le_bytes(take(bytes)?),
        };
        *id = id.wrapping_add(gap);
        let mut p = match head >> FAR_AT {
            ALL => {
                let mut at = [0; 3];
                for v in &mut at {
                    *v = i64::from_le_bytes(take(bytes)?);
                }
                Place {
                    at,
                    yaw: 0,
                    lean: 0,
                    act: Act::Idle,
                    afloat: false,
                }
            }
            how => {
                let mut p = *self.all.get(id)?;
                let per = if how == UNIT { STEPS } else { 1 };
                let mut go = |k: usize, bytes: &mut &[u8]| {
                    let d = one(bytes)? as i8 as i64 * per;
                    p.at[k] = p.at[k].wrapping_add(d);
                    Some(())
                };
                if how != STILL {
                    go(0, bytes)?;
                    go(2, bytes)?;
                }
                if head & UP != 0 {
                    go(1, bytes)?;
                }
                p
            }
        };
        if head & YAW != 0 {
            p.yaw = one(bytes)?;
        }
        if head & LEAN != 0 {
            p.lean = one(bytes)? as i8;
        }
        if head & ACT != 0 {
            let b = one(bytes)?;
            p.act = *Act::ALL.get((b & !AFLOAT) as usize)?;
            p.afloat = b & AFLOAT != 0;
        }
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Told of a herd as it goes, one knows where each is, to a few
    /// millimetres, whatever way it goes.
    #[test]
    fn moves_are_small_and_close_enough() {
        let (mut mine, mut yours) = (Known::default(), Known::default());
        let start = DVec3::new((1i64 << 40) as f64, -160.0, -77.0);
        let mut bytes = 0;
        for t in 0..50 {
            let mut news = News::default();
            let mut now = Vec::new();
            for k in 0..40u16 {
                // From a crawl to as fast as any, and one that's put
                // somewhere else.
                let speed = [2.0, 4.0, 7.3, 45.0][k as usize % 4];
                let away = if k == 7 && t > 20 { 9000.0 } else { 0.0 };
                let yaw = 0.7 * k as f64 + 0.04 * t as f64;
                let go = DVec3::new(-yaw.sin(), 0.02, -yaw.cos()) * speed * t as f64;
                let at = start + go + DVec3::X * (30.0 * k as f64 + away);
                let act = Act::ALL[(t / 9 + k as usize) % Act::ALL.len()];
                let to = Place::new(at, yaw, 0.1, act, k % 3 == 0);
                mine.write(&mut news, 9 + k * 7, to);
                now.push((at, yaw, act, k % 3 == 0));
            }
            if t > 0 {
                bytes += crate::protocol::to_wire(&news).len();
            }
            let news: News = crate::protocol::from_wire(&crate::protocol::to_wire(&news)).unwrap();
            let (moves, all) = yours.read(&news);
            assert!(all && moves.len() == 40);
            for ((k, p), (at, yaw, act, afloat)) in moves.iter().enumerate().zip(now) {
                assert_eq!(p.0, 9 + k as u16 * 7);
                assert!((p.1.at() - at).length() < 1.0, "{} {at}", p.1.at());
                let turn = (p.1.facing() - yaw).rem_euclid(std::f64::consts::TAU);
                assert!(!(0.02..std::f64::consts::TAU - 0.02).contains(&turn));
                assert!((p.1.lean() - 0.1).abs() < 0.006);
                assert_eq!((p.1.act, p.1.afloat), (act, afloat));
                assert_eq!(mine.get(p.0), Some(&p.1));
            }
        }
        assert!(bytes < 49 * 40 * 6, "{} each", bytes as f64 / 49.0 / 40.0);
    }

    #[test]
    fn those_gone_are_forgotten_and_nonsense_is_no_harm() {
        let (mut mine, mut yours) = (Known::default(), Known::default());
        let mut news = News::default();
        let at = Place::new(DVec3::X, 0.0, 0.0, Act::Sit, false);
        for id in [3, 900, 65_535] {
            mine.write(&mut news, id, at);
        }
        assert_eq!(yours.read(&news).0.len(), 3);
        let mut news = News::default();
        mine.forget(&mut news, |id| id == 900);
        assert_eq!(news.gone, [900]);
        yours.read(&news);
        assert!(yours.get(900).is_none() && yours.len() == 2);
        // Cut short, or of someone nobody's heard of.
        for moves in [
            vec![0b1100_0000, 1, 2],
            vec![0b0100_0000, 5, 5],
            vec![255; 40],
        ] {
            let news = News {
                moves,
                ..News::default()
            };
            assert_eq!(yours.read(&news), (Vec::new(), false));
        }
    }
}
