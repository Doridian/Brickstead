//! Constructs far from everyone, put away. One in the world has a body, a
//! place in every loop over them, and every player has it: some 120 kB and
//! 4 µs a tick, asleep or not, so a server left to itself for months would
//! come to a standstill (`what_wreckage_costs`). Put away it's what's saved
//! of it and no more, and is fetched as someone comes near.
//!
//! As the world's opened all of them are away.
//!
//! They're saved in [`FILES`] files by where they are, and only those with
//! one more or less in them are written: so however many there are, a save
//! costs no more than what's come and gone since the last.
//!
//! In the browser files are written one after the other, and the tab may be
//! closed between any two, but nothing may be lost by it or be there twice.
//! So:
//! - Those files are written before `constructs.bin`. What's just been put
//!   away is in both for a moment, and then the one there counts.
//! - What's been fetched stays in its file, a [`Leaving`], until a
//!   `constructs.bin` that has it, or says that it's gone, is surely written.
//!   It says so by the copy's stamp ([`Stored::stamp`]): should the same thing
//!   be put away again, that's a newer one, and of two copies the newer counts.

use std::collections::BTreeMap;

use brickstead_common::quick::{Map, Set};
use glam::{DVec3, IVec2};

use crate::Server;
use crate::constructs::{Construct, WATCHED};
use crate::saving::Stored;

/// How near (units, across the ground) somebody has to come at least.
const FETCHED: f64 = 4.0 * WATCHED;
/// Big ones from further off, so many times how far they reach from their
/// middle: players see loose things however far they are, and from there one's
/// 5 pixels long (1080 of them high, looking 70° up and down).
const SEEN: f64 = 300.0;
/// How much further than that everyone has to be for it to be put away.
const LEFT: f64 = 1.25;
/// Those with some of them as near as this are fetched first, the nearest
/// before the others, and in as few ticks as can be: what lies on top of
/// others would fall if they came later, so till all are there none's let go
/// (`Server::let_go_near`).
const AT_ONCE: f64 = 1.5 * WATCHED;
/// So many of them a tick: at some 40 µs each to read, make and tell of.
const NEAR_A_TIME: usize = 100;
/// Of the others so many each time it's looked: each is told to everyone.
const A_TIME: usize = 24;
/// Put away each time it's looked, at about as much each.
const LEAVE_A_TIME: usize = 100;
/// How often (ticks) it's looked who has come near what, and who's left.
const COMING: u64 = 6;
const LEAVING: u64 = 60;

/// Those put away, by how far off they're seen: under `k` what's seen from
/// at most [`FETCHED`] × 2^`k`, by squares as wide as that.
#[derive(Default)]
pub(crate) struct Away {
    sizes: BTreeMap<i32, Map<IVec2, Vec<Stored>>>,
    /// The files to be written again, a bit each.
    pub unsaved: u64,
    /// What's been fetched and is still in a file, by its id and the file's
    /// bit.
    leaving: Map<(u32, u64), Leaving>,
    /// The last stamp there is, and the last that may be in a file.
    stamps: u64,
    filed: u64,
    /// Whether there's more to be fetched from right by somebody.
    pub coming: bool,
}

/// How many may yet be fetched this tick, of those near and of the others.
struct Most {
    near: usize,
    others: usize,
}

/// A copy in a file of what isn't there any more.
struct Leaving {
    it: Stored,
    /// `constructs.bin` has been saved since, so it isn't needed once that's
    /// written.
    told: bool,
}

/// How many files they're saved in.
pub(crate) const FILES: u32 = 64;

/// The bit of the file those in `square` are in: neighbours are in others,
/// and each is as full as any.
fn file(size: i32, square: IVec2) -> u64 {
    let (x, z) = (square.x + 3 * size, square.y + 5 * size);
    1 << (x.rem_euclid(8) + 8 * z.rem_euclid(8))
}

/// From how far off one's seen that reaches so far.
fn seen_from(reach: f64) -> f64 {
    (SEEN * reach).max(FETCHED)
}

fn square(size: i32, at: DVec3) -> IVec2 {
    let of = |v: f64| (v / FETCHED / f64::from(size).exp2()).floor() as i32;
    IVec2::new(of(at.x), of(at.z))
}

/// The size of the squares `it` is in, and which of them.
fn place_of(it: &Stored) -> (i32, IVec2) {
    let size = (seen_from(it.reach) / FETCHED).log2().ceil() as i32;
    (size, square(size, DVec3::from_array(it.at)))
}

fn file_of(it: &Stored) -> u64 {
    let (size, at) = place_of(it);
    file(size, at)
}

impl Away {
    /// Put `it` away.
    pub fn put(&mut self, mut it: Stored) {
        self.stamps += 1;
        it.stamp = self.stamps;
        self.unsaved |= self.lay(it);
    }

    /// Have `it` where it belongs. Returns the bit of its file.
    fn lay(&mut self, it: Stored) -> u64 {
        let (size, at) = place_of(&it);
        let squares = self.sizes.entry(size).or_default();
        squares.entry(at).or_default().push(it);
        file(size, at)
    }

    /// Those read from the files, each with its file's number. What's in
    /// `near` too, or has `left` by the stamp given there, isn't away, and of
    /// two copies the newer is.
    pub fn read(all: Vec<(u32, Stored)>, near: &[Stored], left: &[(u32, u64)]) -> Self {
        let near: Set<u32> = near.iter().map(|it| it.id).collect();
        let (mut gone, mut newest) = (Map::<u32, u64>::default(), Map::default());
        for &(id, stamp) in left {
            let last = gone.entry(id).or_default();
            *last = stamp.max(*last);
        }
        for (k, it) in &all {
            let last = newest.entry(it.id).or_insert((it.stamp, *k));
            *last = (it.stamp, *k).max(*last);
        }
        let stamps = (left.iter().map(|l| l.1)).chain(newest.values().map(|n| n.0));
        let last = stamps.max().unwrap_or(0);
        let mut out = Self {
            stamps: last,
            filed: last,
            ..Self::default()
        };
        for (k, it) in all {
            let told = near.contains(&it.id) || gone.get(&it.id).is_some_and(|g| it.stamp <= *g);
            if told || newest[&it.id] != (it.stamp, k) {
                out.leaving.insert((it.id, 1 << k), Leaving { it, told });
            } else if file_of(&it) == 1 << k {
                out.lay(it);
            } else {
                // (They've come to be shared out otherwise.)
                out.put(it.clone());
                out.leaving.insert((it.id, 1 << k), Leaving { it, told });
            }
        }
        out
    }

    /// As a save begins: if all of those before are `written`, the copies
    /// `constructs.bin` has told of needn't be kept.
    pub fn forget(&mut self, written: bool) {
        self.filed = self.stamps;
        if written {
            let unsaved = &mut self.unsaved;
            self.leaving.retain(|(_, file), l| {
                *unsaved |= if l.told { *file } else { 0 };
                !l.told
            });
        }
    }

    /// The copies in files that don't count, for `constructs.bin` to tell of.
    pub fn left(&self) -> Vec<(u32, u64)> {
        (self.leaving.values())
            .map(|l| (l.it.id, l.it.stamp))
            .collect()
    }

    /// It has been saved with those.
    pub fn told(&mut self) {
        self.leaving.values_mut().for_each(|l| l.told = true);
    }

    /// Whether it has yet to be.
    pub fn untold(&self) -> bool {
        self.leaving.values().any(|l| !l.told)
    }

    /// What's to be in file `k`.
    pub fn in_file(&self, k: u32) -> impl Iterator<Item = &Stored> {
        let leaving = (self.leaving.iter()).filter(move |((_, file), _)| *file == 1 << k);
        let squares = (self.sizes.iter()).flat_map(|(n, all)| all.iter().map(move |s| (*n, s)));
        let its = squares.filter(move |(size, (at, _))| file(*size, **at) == 1 << k);
        its.flat_map(|(_, (_, all))| all)
            .chain(leaving.map(|(_, l)| &l.it))
    }

    pub fn all(&self) -> impl Iterator<Item = &Stored> {
        self.sizes.values().flat_map(Map::values).flatten()
    }

    /// Those that aren't `kept` go. How many.
    pub fn sift(&mut self, kept: impl Fn(&Stored) -> bool) -> usize {
        let before = self.all().count();
        for (&size, squares) in &mut self.sizes {
            squares.retain(|&at, all| {
                let were = all.len();
                all.retain(&kept);
                if all.len() < were {
                    self.unsaved |= file(size, at);
                }
                !all.is_empty()
            });
        }
        before - self.all().count()
    }

    /// Take out those to be fetched for someone at `p`, the nearest first, as
    /// many as there may be yet.
    fn take_near(&mut self, p: DVec3, most: &mut Most) -> Vec<Stored> {
        let mut near = Vec::new();
        for (&size, squares) in &self.sizes {
            let mid = square(size, p);
            for d in (-1..=1).flat_map(|x| (-1..=1).map(move |z| IVec2::new(x, z))) {
                for it in squares.get(&(mid + d)).into_iter().flatten() {
                    let far = (DVec3::from_array(it.at) - p).with_y(0.0).length();
                    // (To its edge: one may be stood on far from its middle.)
                    let gap = far - it.reach;
                    if gap < AT_ONCE || far < seen_from(it.reach) {
                        near.push((gap, it.id, (size, mid + d)));
                    }
                }
            }
        }
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut out = Vec::new();
        for (gap, id, (size, at)) in near {
            let is_near = gap < AT_ONCE;
            let left = if is_near {
                &mut most.near
            } else {
                &mut most.others
            };
            if *left == 0 {
                self.coming |= is_near;
                continue;
            }
            *left -= 1;
            let squares = self.sizes.get_mut(&size).expect("just seen");
            let all = squares.get_mut(&at).expect("just seen");
            let k = all.iter().position(|it| it.id == id).expect("just seen");
            let it = all.swap_remove(k);
            if all.is_empty() {
                squares.remove(&at);
            }
            // (One put away since the last save isn't in a file.)
            if it.stamp <= self.filed {
                let (it, told) = (it.clone(), false);
                let key = (it.id, file(size, at));
                self.leaving.insert(key, Leaving { it, told });
            }
            out.push(it);
        }
        out
    }

    #[cfg(test)]
    pub fn take_all(&mut self) -> Vec<Stored> {
        let filed = self.all().filter(|it| it.stamp <= self.filed);
        for it in filed.cloned().collect::<Vec<_>>() {
            let (key, told) = ((it.id, file_of(&it)), false);
            self.leaving.insert(key, Leaving { it, told });
        }
        let mut all: Vec<Stored> = std::mem::take(&mut self.sizes)
            .into_values()
            .flat_map(Map::into_values)
            .flatten()
            .collect();
        all.sort_by_key(|it| it.id);
        all
    }
}

impl Server {
    /// Fetch what someone's come near, and put away what all have left.
    pub(crate) fn tend_away(&mut self) {
        let look = self.ticks.is_multiple_of(COMING);
        if std::mem::take(&mut self.away.coming) || look {
            let mut most = Most {
                near: NEAR_A_TIME,
                others: if look { A_TIME } else { 0 },
            };
            // (Not always the same player's first.)
            let n = self.clients.len();
            let first = self.ticks as usize;
            for i in (0..n).map(|k| (first + k) % n) {
                if let Some(p) = self.clients[i].pos {
                    for it in self.away.take_near(p, &mut most) {
                        self.fetch(it);
                    }
                }
            }
        }
        if self.ticks.is_multiple_of(LEAVING) {
            self.put_far_away();
        }
    }

    /// Have `it` in the world again, held still till somebody's near enough
    /// to see it move.
    pub(crate) fn fetch(&mut self, it: Stored) {
        self.constructs_unsaved = true;
        self.beams.back(it.id);
        let saved = match it.read(&self.reg) {
            Ok(saved) => saved,
            Err(err) => {
                log::error!("reading construct {}: {err}", it.id);
                if let Some(saves) = &mut self.saves
                    && let Err(err) = it.put_aside(saves.as_mut())
                {
                    log::error!("keeping construct {}: {err}", it.id);
                }
                return;
            }
        };
        let Some(c) = Construct::saved(saved, it.tended, &self.reg, &mut self.physics) else {
            return;
        };
        let spawned = c.spawned_msgs(&self.physics);
        for client in &mut self.clients {
            spawned.iter().for_each(|m| client.send(m.clone()));
        }
        self.constructs.push(c);
    }

    pub(crate) fn put_far_away(&mut self) {
        let is_far = |s: &Self, c: &Construct| {
            let stays = c.ride.is_some() || c.machine.is_some() || c.rotor.is_some();
            // (Of a berth's boat or a crumb nothing's saved.)
            let stays = stays || c.berth.is_some() || c.crumb.is_some();
            let (at, _) = s.physics.pose(c.body);
            // (Someone who hasn't said where they are may be near.)
            let far = LEFT * seen_from(s.physics.reach(c.body));
            let near = |p: DVec3| (p - at).with_y(0.0).length() < far;
            !stays && !s.clients.iter().any(|c| c.pos.is_none_or(near))
        };
        // What it touches, maybe lying on it, goes with it or it stays. (Or a
        // bit later: nobody's near, so till then it's held.)
        let stay: Set<u32> = (self.constructs.iter())
            .filter(|c| !is_far(self, c))
            .map(|c| self.physics.yard_of(c.body))
            .collect();
        let mut most = LEAVE_A_TIME;
        for k in (0..self.constructs.len()).rev() {
            if stay.contains(&self.physics.yard_of(self.constructs[k].body)) {
                continue;
            }
            if most == 0 {
                // (Or what it rests on, going, would wake it.)
                self.physics.hold_saved(self.constructs[k].body);
                continue;
            }
            most -= 1;
            let c = self.constructs.remove(k);
            self.leave_beams(&c);
            self.away.put(c.stored(&self.physics, &self.reg));
            self.take_away(&c);
            self.constructs_unsaved = true;
        }
    }

    /// Construct `c`, just taken off the list, is gone for everyone.
    pub(crate) fn take_away(&mut self, c: &Construct) {
        self.physics.remove_body(c.body);
        for client in &mut self.clients {
            client.send(brickstead_common::protocol::ServerMsg::ConstructGone {
                id: c.id,
                landed: None,
            });
        }
    }

    /// Have all of them in the world, for a test to look at.
    #[cfg(test)]
    pub(crate) fn fetch_all(&mut self) {
        for it in self.away.take_all() {
            self.fetch(it);
        }
    }
}
