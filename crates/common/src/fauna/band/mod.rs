//! Shoals and flocks as one thing: what kind they are, how many, where they
//! are and head, and what frightens them. Where each of them is follows from
//! that and the clock, so the server and everybody who looks at them have it
//! in the same place without a word about it.
//!
//! The middle of a band goes from knot to knot ([`Knot`]), which the server
//! lays a moment before they're needed. Each member has a place about it that
//! changes slowly, and follows a little later than the one in front, so that
//! a turn runs through all of them. What they fear pushes them apart round it
//! ([`Fear`]), and they close up again behind it. Those on the bottom sit in
//! their seats instead, and go from one to another ([`Seat`]); and so do those
//! on land, and those that go from flower to flower or tree to tree.
//!
//! All of this is sums, products and roots, which are the same everywhere:
//! no sines from a library here ([`wave`]).

use glam::DVec3;

use super::{Act, Species};
use sea::Kind;

pub mod air;
pub mod sea;

/// Ticks a second, as the server counts them.
const HZ: f64 = 30.0;
/// Places are told in so many steps a unit, from the band's home; and speeds
/// in so many a unit a second.
const FINE: f64 = 2.0;
/// The last of them is this much (seconds) later at a knot than the first.
const LATE: f64 = 0.8;
/// How near (units) to what frightens them is right next to it.
const CLOSE: f64 = 80.0;
/// How long (ticks) what's past is of use: a member that's late, and
/// somebody's word for where one was.
pub const PAST: u32 = 120;
/// Most members: there's a bit for each.
pub const MOST: usize = 64;
/// Most that frighten a band at once.
pub const FEARS: usize = 4;

type Spot = [i16; 3];

fn spot(v: DVec3) -> Spot {
    let fine = |v: f64| (v * FINE).round().clamp(-32_000.0, 32_000.0) as i16;
    [fine(v.x), fine(v.y), fine(v.z)]
}

fn of_spot(s: Spot) -> DVec3 {
    DVec3::new(s[0] as f64, s[1] as f64, s[2] as f64) / FINE
}

/// Where the middle of a band is at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Knot {
    pub tick: u32,
    at: Spot,
    vel: Spot,
    /// How far (units) it's clear round it, and how far down and up from
    /// `at` they can go.
    clear: u16,
    down: u16,
    up: u16,
    /// How frightened they are, in 255ths.
    alarm: u8,
}

/// What a knot says, in the world's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lead {
    pub at: DVec3,
    /// Units a second.
    pub vel: DVec3,
    pub clear: f64,
    pub down: f64,
    pub up: f64,
    pub alarm: f64,
}

impl Lead {
    fn mix(&self, to: &Self, k: f64) -> Self {
        let of = |a: f64, b: f64| a + (b - a) * k;
        Self {
            at: self.at.lerp(to.at, k),
            vel: self.vel.lerp(to.vel, k),
            clear: of(self.clear, to.clear),
            down: of(self.down, to.down),
            up: of(self.up, to.up),
            alarm: of(self.alarm, to.alarm),
        }
    }
}

/// Something they keep away from, at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Fear {
    pub tick: u32,
    at: Spot,
    /// How much they mind it, in 255ths.
    hard: u8,
}

/// Where one sits or stands, or is off to since `tick`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub struct Seat {
    pub tick: u32,
    from: Spot,
    to: Spot,
    /// How long that takes it (ticks), and how high it rises on its way.
    takes: u16,
    rises: u8,
    /// What it does once it's there, and which way it faces then, in 256ths of
    /// a turn: on its way, that way.
    pub act: Act,
    face: Option<u8>,
}

/// What's new of a band.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Change {
    Knot(Knot),
    /// The first or another of what they fear.
    Fear(u8, Fear),
    Seat(u8, Seat),
    /// Who's there, a bit for each.
    Here(u64),
}

/// What's new of the bands near a player, as of `tick`.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct BandNews {
    pub tick: u32,
    pub come: Vec<(u16, Band)>,
    pub gone: Vec<u16>,
    pub news: Vec<(u16, Change)>,
}

impl BandNews {
    /// Some how many bytes of memory the lists in it take up.
    pub fn room(&self) -> usize {
        let of = |b: &Band| {
            let fears = b.fears.iter().map(|f| size_of_val(&f[..]));
            size_of_val(&b.knots[..]) + size_of_val(&b.seats[..]) + fears.sum::<usize>()
        };
        size_of_val(&self.come[..])
            + size_of_val(&self.gone[..])
            + size_of_val(&self.news[..])
            + self.come.iter().map(|(_, b)| of(b)).sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Band {
    pub species: Species,
    pub variant: u8,
    pub seed: u32,
    /// Where they live; all else is told from there.
    home: [i64; 3],
    /// Half as wide as they are, with nothing in their way.
    wide: f32,
    /// Who's there, a bit for each. It's never another's bit: whoever's
    /// taken from among them, the others stay where they are.
    here: u64,
    knots: Vec<Knot>,
    fears: [Vec<Fear>; FEARS],
    /// Each one's last but one, till the last begins, and its last.
    seats: Vec<[Seat; 2]>,
}

/// One with nobody in it, and nothing said.
#[cfg(test)]
pub fn nobody() -> Band {
    Band {
        species: Species::ALL[0],
        variant: 0,
        seed: 0,
        home: [0; 3],
        wide: 0.0,
        here: 0,
        knots: Vec::new(),
        fears: Default::default(),
        seats: Vec::new(),
    }
}

/// How a kind keeps together. Lengths in units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Manner {
    /// How much room each keeps.
    pub room: f64,
    /// How far off it is when it takes fright (0: nothing scares it).
    pub shy: f64,
    /// How often (a second) one's place among them changes.
    pub stirs: f64,
    /// How high they are, next to how wide.
    pub flat: f64,
    /// How far they go to and fro among each other, as a share of that.
    pub sways: f64,
    /// They fly in a V, each behind the one before.
    pub vee: bool,
}

impl Manner {
    /// How those of `species` do, if they go about in bands.
    pub fn of(species: Species, variant: u8) -> Option<Self> {
        let still = Self {
            room: 0.0,
            shy: 0.0,
            stirs: 0.0,
            flat: 1.0,
            sways: 0.13,
            vee: false,
        };
        if species == Species::Flock {
            let (kind, t) = (air::Kind::of(variant), air::Kind::of(variant).traits());
            return Some(Self {
                room: t.room,
                stirs: 0.11,
                flat: 0.5,
                sways: 0.34,
                vee: kind == air::Kind::Goose,
                ..still
            });
        }
        // (The others that go about in bands do so from seat to seat.)
        if species != Species::Sea {
            return Some(still);
        }
        let t = sea_kind(variant).swims();
        Some(t.map_or(still, |t| Self {
            room: t.room,
            shy: t.shy,
            // (Quick ones change places in some eight seconds.)
            stirs: (0.045 + t.speed / t.room * 0.02).min(0.14),
            flat: 0.6,
            ..still
        }))
    }
}

/// `variant` of [`Species::Sea`] says which kind and which of its looks.
pub fn sea_variant(kind: Kind, look: u8) -> u8 {
    kind as u8 | look << 5
}

pub fn sea_kind(variant: u8) -> Kind {
    let k = (variant & 31) as usize;
    Kind::ALL.get(k).copied().unwrap_or(Kind::Herring)
}

pub fn sea_look(variant: u8) -> u8 {
    (variant >> 5).min(sea_kind(variant).looks() - 1)
}

/// Up and down once as `turns` goes on by one, from -1 to 1: near enough a
/// sine, and the same on every machine.
pub fn wave(turns: f64) -> f64 {
    let t = 2.0 * (turns - turns.floor());
    let (x, sign) = if t < 1.0 { (t, 1.0) } else { (t - 1.0, -1.0) };
    let k = x * (1.0 - x);
    sign * 16.0 * k / (5.0 - 4.0 * k)
}

/// The number `n` that's a member's own, 0 up to 1.
pub fn own(seed: u32, member: usize, n: u32) -> f64 {
    let mut h = (seed as u64) << 32 | (member as u64) << 8 | n as u64;
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Whether member `k` of a herd of `species` is a young one, which keeps by the
/// one before it. (That one never is.)
pub fn young(species: Species, seed: u32, k: usize) -> bool {
    species == Species::Deer && !k.is_multiple_of(2) && own(seed, k, 30) < 0.45
}

/// Where member `k` is among them, as they're wide: no two too near each
/// other.
fn among(seed: u32, k: usize) -> DVec3 {
    // (Steps that fill a cube evenly, whatever their number.)
    const STEPS: DVec3 = DVec3::new(0.819_172_513_4, 0.671_043_606_7, 0.549_700_477_9);
    let from = DVec3::new(own(seed, 99, 0), own(seed, 99, 1), own(seed, 99, 2));
    let p = (from + STEPS * k as f64).fract() * 2.0 - 1.0;
    // The cube drawn in to a ball.
    let s = p * p;
    let to = |a: f64, b: f64, c: f64| a * (1.0 - b / 2.0 - c / 2.0 + b * c / 3.0).sqrt();
    DVec3::new(to(p.x, s.y, s.z), to(p.y, s.z, s.x), to(p.z, s.x, s.y))
}

impl Seat {
    /// Whether it's sat down again by `now`.
    pub fn is_over(&self, now: u32) -> bool {
        self.ends() <= now
    }

    /// How far it is on its way at `t`, 0 to 1, and which way that is, a unit
    /// long; none if it sits.
    pub fn going(&self, t: f64) -> Option<(f64, DVec3)> {
        let k = between(t, self.tick, self.ends());
        let way = of_spot(self.to) - of_spot(self.from);
        (k > 0.0 && k < 1.0).then(|| (k, way.normalize_or(DVec3::Y)))
    }

    /// Which way it faces once it's there, if that's been said: radians about
    /// +Y, 0 along -Z.
    pub fn faces(&self) -> Option<f64> {
        let turn = |f: u8| f as f64 / 256.0 * std::f64::consts::TAU;
        self.face.map(turn)
    }

    /// Where it's off to, if it isn't there by `now`: how fast (units a
    /// second), level.
    pub fn pace(&self) -> f64 {
        self.long() * HZ / self.takes.max(1) as f64
    }

    pub fn ends(&self) -> u32 {
        self.tick.saturating_add(self.takes as u32)
    }

    /// The same, doing `act` once it's there, and facing `yaw` then, if that
    /// matters.
    pub fn then(self, act: Act, yaw: Option<f64>) -> Self {
        let turns = |yaw: f64| (yaw / std::f64::consts::TAU * 256.0).round();
        let face = yaw.map(|y| turns(y).rem_euclid(256.0) as u8);
        Self { act, face, ..self }
    }

    /// How far (units) it goes.
    pub fn long(&self) -> f64 {
        of_spot(self.to).distance(of_spot(self.from))
    }
}

impl Fear {
    /// How much they mind it, 0 to 1.
    pub fn hard(&self) -> f64 {
        self.hard as f64 / 255.0
    }
}

/// How far on `t` is from one tick to another, 0 to 1.
fn between(t: f64, from: u32, to: u32) -> f64 {
    let long = to.saturating_sub(from).max(1) as f64;
    ((t - from as f64) / long).clamp(0.0, 1.0)
}

/// Those of `all` before and after `t`, by their ticks.
fn round<T: Copy>(all: &[T], t: f64, tick: impl Fn(&T) -> u32) -> Option<(T, T)> {
    let next = all.partition_point(|k| tick(k) as f64 <= t);
    let last = all.len().checked_sub(1)?;
    Some((all[next.saturating_sub(1).min(last)], all[next.min(last)]))
}

/// Whether it's worth keeping at `now`: the last of what's past, and all
/// that's later.
fn drop_past<T>(all: &mut Vec<T>, now: u32, tick: impl Fn(&T) -> u32) {
    let past = all.partition_point(|k| tick(k) + PAST <= now);
    all.drain(..past.saturating_sub(1));
}

impl Band {
    /// One of `many` at `home`. `wide` is how far apart they keep.
    pub fn new(
        (species, variant): (Species, u8),
        seed: u32,
        home: DVec3,
        many: usize,
        wide: f64,
    ) -> Self {
        let many = many.min(MOST);
        Self {
            species,
            variant,
            seed,
            home: home.floor().as_i64vec3().to_array(),
            wide: if many > 1 { wide as f32 } else { 0.0 },
            here: u64::MAX.checked_shr((MOST - many) as u32).unwrap_or(0),
            knots: Vec::new(),
            fears: Default::default(),
            seats: Vec::new(),
        }
    }

    pub fn home(&self) -> DVec3 {
        glam::I64Vec3::from_array(self.home).as_dvec3()
    }

    /// Whether they live anywhere there is: a server may say anything.
    pub fn exists(&self) -> bool {
        crate::lattice::exists(self.home.into()) && self.wide.is_finite()
    }

    pub fn wide(&self) -> f64 {
        self.wide as f64
    }

    /// How many there are.
    pub fn many(&self) -> usize {
        self.here.count_ones() as usize
    }

    pub fn here(&self) -> u64 {
        self.here
    }

    pub fn has(&self, member: usize) -> bool {
        member < MOST && self.here >> member & 1 == 1
    }

    pub fn members(&self) -> impl Iterator<Item = usize> + use<> {
        let here = self.here;
        (0..MOST).filter(move |k| here >> k & 1 == 1)
    }

    /// Those that sit on the bottom do so in seats.
    pub fn sits(&self) -> bool {
        !self.seats.is_empty()
    }

    pub fn last_knot(&self) -> Option<&Knot> {
        self.knots.last()
    }

    pub fn last_fear(&self, slot: usize) -> Option<&Fear> {
        self.fears.get(slot)?.last()
    }

    /// The last that's been said of where one sits.
    pub fn seat(&self, member: usize) -> Option<&Seat> {
        self.seats.get(member).map(|s| &s[1])
    }

    /// The one that counts at `t`.
    pub fn seat_at(&self, member: usize, t: f64) -> Option<&Seat> {
        let [was, last] = self.seats.get(member)?;
        Some(if t < last.tick as f64 { was } else { last })
    }

    /// Where the last word has it going.
    pub fn bound(&self, member: usize) -> Option<DVec3> {
        Some(self.home() + of_spot(self.seat(member)?.to))
    }

    /// A knot to lay.
    pub fn knot(&self, tick: u32, lead: &Lead) -> Knot {
        let units = |v: f64| v.clamp(0.0, 60_000.0) as u16;
        Knot {
            tick,
            at: spot(lead.at - self.home()),
            vel: spot(lead.vel),
            clear: units(lead.clear),
            down: units(lead.down),
            up: units(lead.up),
            alarm: (lead.alarm.clamp(0.0, 1.0) * 255.0) as u8,
        }
    }

    pub fn fear(&self, tick: u32, at: DVec3, hard: f64) -> Fear {
        Fear {
            tick,
            at: spot(at - self.home()),
            hard: (hard.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }

    /// Off from one place to another in `takes` ticks, `rises` high between.
    pub fn trip(&self, tick: u32, from: DVec3, to: DVec3, takes: u16, rises: f64) -> Seat {
        Seat {
            tick,
            from: spot(from - self.home()),
            to: spot(to - self.home()),
            takes,
            rises: rises.clamp(0.0, 255.0) as u8,
            act: Act::Idle,
            face: None,
        }
    }

    pub fn lead_of(&self, k: &Knot) -> Lead {
        Lead {
            at: self.home() + of_spot(k.at),
            vel: of_spot(k.vel),
            clear: k.clear as f64,
            down: k.down as f64,
            up: k.up as f64,
            alarm: k.alarm as f64 / 255.0,
        }
    }

    pub fn fear_at(&self, f: &Fear) -> DVec3 {
        self.home() + of_spot(f.at)
    }

    /// Take in what's new. (What makes no sense is let be.)
    pub fn change(&mut self, change: Change) {
        match change {
            Change::Knot(k) => {
                if self.knots.last().is_none_or(|l| l.tick < k.tick) {
                    self.knots.push(k);
                }
            }
            Change::Fear(slot, f) => {
                if let Some(all) = self.fears.get_mut(slot as usize)
                    && all.last().is_none_or(|l| l.tick <= f.tick)
                {
                    all.push(f);
                }
            }
            Change::Seat(k, s) => {
                let (k, many) = (k as usize, self.seats.len());
                if let Some(seat) = self.seats.get_mut(k) {
                    *seat = [seat[1], s];
                } else if k == many && many < MOST {
                    self.seats.push([s, s]);
                }
            }
            Change::Here(here) => self.here = here,
        }
    }

    /// Forget what's no longer of use at `now`.
    pub fn forget(&mut self, now: u32) {
        drop_past(&mut self.knots, now, |k| k.tick);
        for all in &mut self.fears {
            drop_past(all, now, |f| f.tick);
            // (What they no longer mind is nothing.)
            if let [f] = all[..]
                && f.hard == 0
                && f.tick + PAST <= now
            {
                all.clear();
            }
        }
    }

    /// The middle of them at `t` (ticks, and parts of one).
    pub fn lead(&self, t: f64) -> Option<Lead> {
        let (a, b) = round(&self.knots, t, |k| k.tick)?;
        let (from, to) = (self.lead_of(&a), self.lead_of(&b));
        let k = between(t, a.tick, b.tick);
        let secs = b.tick.saturating_sub(a.tick) as f64 / HZ;
        // From one to the next as fast as either says, and that way.
        let (k2, k3) = (k * k, k * k * k);
        let at = from.at * (2.0 * k3 - 3.0 * k2 + 1.0)
            + from.vel * secs * (k3 - 2.0 * k2 + k)
            + to.at * (3.0 * k2 - 2.0 * k3)
            + to.vel * secs * (k3 - k2);
        Some(Lead {
            at,
            ..from.mix(&to, k)
        })
    }

    /// What they fear at `t`: where, and how much they mind it.
    pub fn feared(&self, t: f64) -> impl Iterator<Item = (DVec3, f64)> {
        self.fears.iter().filter_map(move |all| {
            let (a, b) = round(all, t, |f| f.tick)?;
            let k = between(t, a.tick, b.tick);
            let hard = a.hard() + (b.hard() - a.hard()) * k;
            // (Before the first there was nothing.)
            let known = hard > 0.0 && t >= a.tick as f64;
            known.then(|| (self.fear_at(&a).lerp(self.fear_at(&b), k), hard))
        })
    }

    /// Where `member` is at `t`, whether it's among them now or not.
    pub fn place(&self, member: usize, t: f64) -> Option<DVec3> {
        if let Some(s) = self.seat_at(member, t) {
            let k = between(t, s.tick, s.ends());
            let up = 4.0 * s.rises as f64 * k * (1.0 - k);
            return Some(self.home() + of_spot(s.from).lerp(of_spot(s.to), k) + DVec3::Y * up);
        }
        let how = Manner::of(self.species, self.variant)?;
        if how.vee {
            return self.in_line(member, how.room, t);
        }
        let own = |n: u32| own(self.seed, member, n);
        let lead = self.lead(t - LATE * HZ * own(0))?;
        let secs = t / HZ;
        let stir = |n: u32| wave(secs * how.stirs * (0.7 + 0.6 * own(n)) + own(n + 3));
        let place = among(self.seed, member) + how.sways * DVec3::new(stir(1), stir(2), stir(3));
        // As much room as there is, and as they're frightened.
        let wide = self.wide() * (1.0 + 0.45 * lead.alarm);
        let across = wide.min(lead.clear);
        let (down, up) = (lead.down, lead.up);
        let high = (how.flat * wide).min(0.5 * (down + up));
        // (Not all pressed against the bottom, or the surface.)
        let mid = 0.0_f64.max(high - down).min(up - high);
        let mut off = DVec3::new(place.x * across, mid + place.y * high, place.z * across);
        if how.shy > 0.0 {
            for (at, hard) in self.feared(t) {
                off += pushed(lead.at + off - at, how.shy, hard, place, own(8));
            }
        }
        let flat = off.with_y(0.0).length();
        let most = lead.clear.max(across);
        if flat > most {
            let k = most / flat;
            (off.x, off.z) = (off.x * k, off.z * k);
        }
        off.y = off.y.min(up).max(-down);
        Some(lead.at + off)
    }

    /// Its place in the V behind the first of them, `room` from the next.
    fn in_line(&self, member: usize, room: f64, t: f64) -> Option<DVec3> {
        let lead = self.lead(t)?;
        let way = lead.vel.with_y(0.0).normalize_or(DVec3::X);
        let right = DVec3::new(-way.z, 0.0, way.x);
        let k = member.div_ceil(2) as f64;
        let side = if member.is_multiple_of(2) { 1.0 } else { -1.0 };
        let own = |n: u32| own(self.seed, member, n);
        // (Never quite in its place.)
        let off = |n: u32| 0.16 * wave(t / HZ * (0.1 + 0.1 * own(n)) + own(n + 3));
        let off = DVec3::new(off(1), off(2), off(3));
        Some(lead.at + ((right * side - way) * k + off) * room)
    }

    /// How far (units) from the middle any of them may be.
    pub fn reach(&self) -> f64 {
        let shy = Manner::of(self.species, self.variant).map_or(0.0, |m| m.shy);
        1.8 * self.wide() + shy
    }
}

/// How far one goes from what it's `off` of, minding it `hard`. (It's pushed
/// the more the nearer it is, but never past one that was further off.)
fn pushed(off: DVec3, shy: f64, hard: f64, place: DVec3, own: f64) -> DVec3 {
    let reach = shy * (0.8 + 0.45 * own);
    let far = off.length();
    if far >= reach {
        return DVec3::ZERO;
    }
    // (Close by, each goes its own way, and where that's back the way it came
    // hardly at all: none's flung from one side of it to the other.)
    let near = (1.0 - far / CLOSE).max(0.0);
    let way = off / far.max(CLOSE) + place * near;
    let k = 1.0 - far / reach;
    way * (0.49 * reach * hard * k * k)
}

#[cfg(test)]
mod tests;
