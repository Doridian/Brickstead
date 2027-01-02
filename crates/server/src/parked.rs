//! What goes on aboard with nobody driving (§5.5): lamps left on run the
//! battery down and panels charge it, whether anybody is near or it has been
//! put away (`away.rs`), whose lamps' beams are seen from afar for as long as
//! they're lit.
//!
//! Nothing happens to it by itself but what follows from the time of day and
//! what's in its batteries, so it's worked out for all the time gone by
//! ([`Machine::rest`]) every so often, and not each tick. Only logic that
//! never comes to rest is run on, while somebody is near.

use std::collections::{BTreeMap, HashMap};

use brickstead_common::beam::{self, Beam};
use brickstead_common::cable::Cable;
use brickstead_common::machine::Machine;
use brickstead_common::protocol;
use brickstead_common::shape::ShapeRegistry;
use brickstead_common::world::{Brick, World};
use brickstead_common::{colour, power::Input};
use glam::{DQuat, DVec3, I64Vec3};

use crate::constructs::Construct;
use crate::driving::MAX_VEHICLE_BRICKS;
use crate::saving::{Parked, taken_out};
use crate::{Server, TICK_HZ};

/// How often it's worked out (ticks), near or away: 10 s are a hundredth of
/// a day.
const EVERY: u64 = 10 * TICK_HZ as u64;
/// How many are in a tick at most, of those near and of those away, and how
/// many machines are put together (0.18 ms each for the ready buggy; tending 30 of
/// them, all in all, 0.2 µs a tick).
const LOOKED_AT: usize = 16;
const MADE: usize = 4;
/// How many are run on that never come to rest.
const BLINKING: usize = 32;
/// How many put away with a lamp that throws a beam are read again in a tick,
/// after the world's opened.
const READ: usize = 2;
/// A construct's beams, at most.
const BEAMS: usize = 6;

/// How long `ticks` are, in days.
fn days(ticks: u64) -> f64 {
    ticks as f64 / TICK_HZ as f64 / protocol::DAY_SECONDS
}

/// The machinery of something nobody drives, as it was `then`, or, if that's
/// not known, new.
fn machine(
    reg: &ShapeRegistry,
    (bricks, cables): (&[Brick], &[Cable]),
    fills: &HashMap<I64Vec3, f32>,
    then: Option<Parked>,
) -> Machine {
    let mut m = Machine::new(reg, bricks, cables, fills);
    m.crew(false);
    if let Some(then) = then {
        m.reopen(&then.open);
        let lit: HashMap<[i64; 3], i8> = then.pipes.into_iter().collect();
        m.carry(|p| lit.get(&p.to_array()).copied().unwrap_or(0));
    }
    m
}

/// One that's been put away and has lamps that throw a beam when they're lit.
struct Lone {
    machine: Machine,
    /// The tick it's been worked out to.
    at: u64,
    /// Those lamps, where they were built, and their beams, where it is.
    beams: Vec<(I64Vec3, Beam)>,
    lit: Vec<I64Vec3>,
}

impl Lone {
    /// The beams of the lamps that are lit.
    fn thrown(&self) -> Vec<Beam> {
        let lit = self.beams.iter().filter(|(p, _)| self.lit.contains(p));
        let mut all = beam::merged(lit.map(|l| l.1));
        all.truncate(BEAMS);
        all
    }
}

/// Those there are of them.
#[derive(Default)]
pub(crate) struct Lones {
    all: BTreeMap<u32, Lone>,
    /// Which was looked at last.
    last: u32,
    /// Those there were as the world was opened, that are yet to be read.
    pub unread: Vec<u32>,
}

impl Lones {
    pub fn forget(&mut self, id: u32) {
        self.all.remove(&id);
        self.unread.retain(|i| *i != id);
    }
}

/// The lamps among `bricks`, a construct's, that throw a beam when they're
/// lit, and those beams, with its `centre` at `at` and it turned by `rot`.
fn beams(
    reg: &ShapeRegistry,
    bricks: &[Brick],
    centre: I64Vec3,
    (at, rot): (DVec3, DQuat),
) -> Vec<(I64Vec3, Beam)> {
    let lamps = || bricks.iter().filter(|b| b.kind.colour == colour::LAMP);
    if lamps().next().is_none() {
        return Vec::new();
    }
    let mut world = World::new();
    for b in bricks {
        // (They fitted when they were built.)
        let _ = world.place(reg, *b);
    }
    let thrown = lamps().filter_map(|l| Some((l.pos, beam::thrown(reg, &world, l)?.0)));
    let placed = thrown.map(|(p, b)| {
        let there = Beam {
            at: (at + rot * (b.at() - centre.as_dvec3())).to_array(),
            along: (rot * b.along(0.0)).as_vec3().normalize().to_array(),
            turn: None,
            ..b
        };
        (p, there)
    });
    placed.filter(|(_, b)| b.sane()).collect()
}

impl Construct {
    /// Whether its machinery goes on with nobody driving it.
    fn goes_on(&self) -> bool {
        self.still.wired && self.crumb.is_none() && self.bricks.len() <= MAX_VEHICLE_BRICKS
    }

    /// How its machinery is, to be saved.
    pub(crate) fn parked_now(&self) -> Option<Parked> {
        match &self.machine {
            Some(m) if self.goes_on() => Some(Parked {
                at: self.rested,
                pipes: (m.lit().into_iter())
                    .map(|(p, l)| (p.to_array(), l))
                    .collect(),
                open: (m.open().into_iter())
                    .map(|(p, o)| (p.to_array(), o))
                    .collect(),
            }),
            _ => self.parked.clone(),
        }
    }

    /// Its machinery, put together if it isn't yet.
    pub(crate) fn assemble(&mut self, reg: &ShapeRegistry, now: u64) -> &mut Machine {
        let new = || {
            let then = self.parked.take();
            self.rested = then.as_ref().map_or(now, |p| p.at.min(now));
            machine(reg, (&self.bricks, &self.cables), &self.fills, then)
        };
        self.machine.get_or_insert_with(new)
    }

    /// Nobody drives it, up to tick `now`, when it's `day`.
    pub(crate) fn rest(&mut self, now: u64, day: f64) {
        if let Some(m) = &mut self.machine {
            self.stirs = !m.rest(days(now.saturating_sub(self.rested)), day);
            self.rested = now;
        }
    }
}

impl Server {
    /// Each tick: some of those nobody drives.
    pub(crate) fn tend_parked(&mut self) {
        let (now, day) = (self.ticks, self.day());
        let (mut made, mut looked) = (0, 0);
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            if c.ride.is_some() || !c.goes_on() {
                continue;
            }
            if c.machine.is_none() {
                if made == MADE {
                    continue;
                }
                made += 1;
                c.assemble(&self.reg, now);
            } else if looked == LOOKED_AT || now.saturating_sub(c.rested) < EVERY {
                continue;
            }
            looked += 1;
            c.rest(now, day);
            self.light_up(k);
            self.look_up_aboard(k);
        }
        self.tend_lones(now, day);
        self.read_lones();
    }

    /// A gate delay on for those nobody drives whose logic isn't at rest, if
    /// anybody is near.
    pub(crate) fn blink(&mut self) {
        let (now, day) = (self.ticks, self.day());
        let mut left = BLINKING;
        for k in 0..self.constructs.len() {
            let c = &mut self.constructs[k];
            if left == 0 {
                break;
            }
            if !c.stirs || c.ride.is_some() || self.physics.is_held(c.body) {
                continue;
            }
            left -= 1;
            let Some(m) = &mut c.machine else {
                continue;
            };
            c.stirs = m.step(&Input::default(), day);
            c.rested = now;
            if c.stirs {
                self.light_up(k);
            }
        }
    }

    /// Construct `c` is about to be put away: have its lamps' beams seen from
    /// afar, now and for as long as they're lit.
    pub(crate) fn leave_beams(&mut self, c: &mut Construct) {
        if !c.goes_on() {
            return;
        }
        let beams = beams(&self.reg, &c.bricks, c.centre, self.physics.pose(c.body));
        if beams.is_empty() {
            return;
        }
        c.assemble(&self.reg, self.ticks);
        c.rest(self.ticks, self.day());
        // (It's saved as it is at this tick, batteries and all.)
        c.parked = c.parked_now();
        if let Some(machine) = c.machine.take() {
            c.fills.extend(machine.fills());
            let lit = machine.lamps();
            let at = c.rested;
            self.leave(
                c.id,
                Lone {
                    machine,
                    at,
                    beams,
                    lit,
                },
            );
        }
    }

    fn leave(&mut self, id: u32, lone: Lone) {
        self.beams.shine(id, lone.thrown());
        self.beams.lones.all.insert(id, lone);
    }

    /// Those away, some a tick.
    fn tend_lones(&mut self, now: u64, day: f64) {
        let lones = &mut self.beams.lones;
        let most = lones.all.len().div_ceil(EVERY as usize).min(LOOKED_AT);
        let mut other = Vec::new();
        for _ in 0..most {
            let after = lones.all.range(lones.last.saturating_add(1)..).next();
            let next = after.or_else(|| lones.all.iter().next()).map(|l| *l.0);
            let Some(id) = next else {
                break;
            };
            lones.last = id;
            let lone = lones.all.get_mut(&id).expect("just seen");
            lone.machine.rest(days(now.saturating_sub(lone.at)), day);
            lone.at = now;
            let lit = lone.machine.lamps();
            if lit != lone.lit {
                lone.lit = lit;
                other.push((id, lone.thrown()));
            }
        }
        for (id, beams) in other {
            self.beams.shine(id, beams);
        }
    }

    /// Have some of those known again that were away as the world was opened.
    fn read_lones(&mut self) {
        for _ in 0..READ {
            let Some(id) = self.beams.lones.unread.pop() else {
                break;
            };
            let there = self.away.all().find(|it| it.id == id);
            // (What can't be read is seen to as somebody comes near it.)
            let Some(Ok(s)) = there.map(|it| it.read(&self.reg)) else {
                continue;
            };
            let bricks: Vec<Brick> = (s.bricks.iter())
                .filter_map(|w| taken_out(w, &self.reg))
                .collect();
            let fills = (s.fills.iter())
                .map(|&(p, f)| (I64Vec3::from_array(p), f))
                .collect();
            let pose = (
                DVec3::from_array(s.at),
                DQuat::from_array(s.rot).normalize(),
            );
            let centre = I64Vec3::from_array(s.centre);
            let at = s
                .parked
                .as_ref()
                .map_or(self.ticks, |p| p.at.min(self.ticks));
            let mut machine = machine(&self.reg, (&bricks, &s.cables), &fills, s.parked);
            machine.rest(days(self.ticks - at), self.day());
            let lone = Lone {
                lit: machine.lamps(),
                machine,
                at: self.ticks,
                beams: beams(&self.reg, &bricks, centre, pose),
            };
            self.leave(id, lone);
        }
    }
}
