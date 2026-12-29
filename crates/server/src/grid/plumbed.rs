//! The plumbing in the grid's groups: what's joined, how hard each pump is
//! run, what's in each tank and how it all looks. What moves is
//! `plumbing.rs`'s business.

use std::sync::Arc;

use brickstead_common::lattice::{SECTION_SIZE, SectionPos, WorldBox};
use brickstead_common::plumb::{self, Fixture, Opening, Plumbing, Says};
use brickstead_common::power::{self, Role};
use brickstead_common::shape::PartLook;
use glam::{I64Vec3, IVec3};

use super::{Changes, Grid, Group, GroupId};

/// A group's plumbing.
#[derive(Clone, Debug)]
pub struct Plumbed {
    pub plan: Plumbing,
    /// Each pump of the plan: where it is, how hard it's asked to run (-1 to
    /// 1, against the arrow's way below 0; 0 without power), and if it isn't
    /// at all, why.
    pub drive: Vec<(I64Vec3, f32, Says)>,
    /// Sections it reaches towards. Till all have been looked at, what's
    /// joined isn't known.
    pub awaits: Vec<SectionPos>,
}

/// Water of a tank that's gone, to go where it stood.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spill {
    pub at: WorldBox,
    pub amount: i64,
}

impl Group {
    /// Which of its valves are open.
    fn open(&self) -> Vec<bool> {
        let asked = self.circuit.asked(&self.signals);
        let open = |(i, p): (usize, &power::Part)| match p.role {
            Role::Plumb(Fixture::Valve { open }, _) => {
                Some(open && asked.get(&i).is_none_or(|a| *a > 0.0))
            }
            _ => None,
        };
        self.all.iter().enumerate().filter_map(open).collect()
    }

    /// Work out what's joined, if it has plumbing and its valves aren't as
    /// they were, and how hard its pumps are run.
    pub(super) fn plumb(&mut self) {
        if !self.has_plumbing() {
            return;
        }
        let open = self.open();
        let mut plumbed = match self.plumbed.take() {
            Some(p) if open == self.valves => Arc::unwrap_or_clone(p),
            old => {
                let mut left = open.iter();
                let by_part: Vec<bool> = (self.all.iter())
                    .map(|p| {
                        let valve = matches!(p.role, Role::Plumb(Fixture::Valve { .. }, _));
                        valve && left.next().copied().unwrap_or(false)
                    })
                    .collect();
                Plumbed {
                    plan: plumb::plumbing(&self.all, |i| by_part[i]),
                    drive: Vec::new(),
                    awaits: old.map_or_else(Vec::new, |p| p.awaits.clone()),
                }
            }
        };
        let asked = self.circuit.asked(&self.signals);
        plumbed.drive = (plumbed.plan.pumps.iter())
            .map(|p| {
                let level = asked.get(&p.part).copied().unwrap_or(1.0);
                let (level, why) = match self.powered(p.part) {
                    false => (0.0, Says::NoPower),
                    true if level == 0.0 => (0.0, Says::Off),
                    true => (level, Says::Nothing),
                };
                (self.all[p.part].pos, level, why)
            })
            .collect();
        self.valves = open;
        self.plumbed = Some(Arc::new(plumbed));
    }

    pub(super) fn has_plumbing(&self) -> bool {
        let plumbing = |p: &power::Part| matches!(p.role, Role::Plumb(..));
        self.all.iter().any(plumbing)
    }

    /// Where its plumbing is.
    pub(super) fn plumbing(&self) -> impl Iterator<Item = I64Vec3> {
        let plumbing = |p: &&power::Part| matches!(p.role, Role::Plumb(..));
        self.all.iter().filter(plumbing).map(|p| p.pos)
    }
}

impl Grid {
    /// The plumbing in which something could move, in no order that lasts.
    pub fn plumbed(&self) -> Vec<Arc<Plumbed>> {
        self.plumbed.values().cloned().collect()
    }

    /// Keep group `g`'s plumbing if anything could move in it.
    pub(super) fn keep_plumbed(&mut self, g: GroupId) {
        let group = self.groups[g as usize].as_ref();
        let plumbed = group.and_then(|g| g.plumbed.clone()).filter(|p| {
            let joins = |l: &plumb::Line| l.tanks.len() + l.openings.len() > 1;
            !p.plan.pumps.is_empty() || p.plan.lines.iter().any(joins)
        });
        match plumbed {
            Some(p) => self.plumbed.insert(g, p),
            None => self.plumbed.remove(&g),
        };
    }

    /// Whether all round `p` has been looked at.
    pub fn is_known(&self, p: &Plumbed) -> bool {
        p.awaits.iter().all(|s| self.has(*s))
    }

    /// The sections that what `lo` to `hi` (in units) touches may be in.
    pub(super) fn reached(&self, lo: I64Vec3, hi: I64Vec3) -> Vec<SectionPos> {
        let size = I64Vec3::splat(SECTION_SIZE as i64);
        let lo = (lo - power::CELL - self.reach).div_euclid(size);
        let hi = (hi + power::CELL + self.reach - 1).div_euclid(size);
        (lo.z..=hi.z)
            .flat_map(|z| (lo.y..=hi.y).map(move |y| (y, z)))
            .flat_map(|(y, z)| (lo.x..=hi.x).map(move |x| I64Vec3::new(x, y, z)))
            .map(|p| SectionPos(IVec3::new(p.x as i32, p.y as i32, p.z as i32)))
            .collect()
    }

    /// Whether opening `o` is no more: what was there has been looked at, and
    /// there's nothing, or it's joined to something.
    pub fn is_gone(&self, o: &Opening) -> bool {
        // (Just inside it.)
        let p = o.at - o.dir.vec().as_i64vec3().max(I64Vec3::ZERO);
        if !self.reached(p, p + 1).iter().all(|s| self.has(*s)) {
            return false;
        }
        let part = self.cells.get(&p.div_euclid(power::CELL));
        let slot = part.and_then(|id| self.slots[*id as usize].as_ref());
        let Some(g) = slot.map(|s| s.group) else {
            return true;
        };
        let plumbed = g.and_then(|g| self.groups[g as usize].as_ref()?.plumbed.as_ref());
        plumbed.is_some_and(|p| {
            let mut lines = p.plan.lines.iter();
            self.is_known(p) && !lines.any(|l| l.openings.contains(o))
        })
    }

    /// How much is in the tank at `p`.
    pub fn tank(&self, p: I64Vec3) -> i64 {
        self.tanks.get(&p).copied().unwrap_or(0)
    }

    /// The tank at `p`, which is a `tank`, holds `amount`.
    pub fn set_tank(&mut self, p: I64Vec3, tank: Fixture, amount: i64) {
        self.tanks.insert(p, amount);
        self.look_is(p, plumb::tank_look(tank, amount));
    }

    /// The pump at `p` is up to what `says` says.
    pub fn say(&mut self, p: I64Vec3, says: Says) {
        if self.says.insert(p, says) != Some(says) {
            let look = self.looks.get(&p).copied().unwrap_or_default();
            self.look_is(p, said(look, says));
        }
    }

    pub fn says(&self, p: I64Vec3) -> Says {
        self.says.get(&p).copied().unwrap_or_default()
    }

    fn look_is(&mut self, p: I64Vec3, look: PartLook) {
        let was = match look.0 {
            0 => self.looks.remove(&p),
            _ => self.looks.insert(p, look),
        };
        if was.unwrap_or_default() != look {
            self.relooked.insert(p);
        }
    }

    /// Put how group `g`'s plumbing looks into `looks`, over what its
    /// signals make of it.
    pub(super) fn show_plumbing(&mut self, g: GroupId) {
        let Some(group) = self.groups[g as usize].as_ref() else {
            return;
        };
        let Some(plumbed) = &group.plumbed else {
            return;
        };
        let mut looks = Vec::new();
        for &(i, arms) in &plumbed.plan.arms {
            looks.push((group.all[i].pos, PartLook(arms)));
        }
        for p in &group.all {
            let Role::Plumb(f, _) = p.role else { continue };
            match f {
                Fixture::Tank(_) => looks.push((p.pos, plumb::tank_look(f, self.tank(p.pos)))),
                Fixture::Pump { .. } => {
                    let look = self.looks.get(&p.pos).copied().unwrap_or_default();
                    looks.push((p.pos, said(look, self.says(p.pos))));
                }
                _ => {}
            }
        }
        for (p, look) in looks {
            match look.0 {
                0 => self.looks.remove(&p),
                _ => self.looks.insert(p, look),
            };
        }
    }

    /// What looks otherwise by `set_tank` and `say` since last asked, in
    /// `out` too.
    pub(super) fn tell_relooked(&mut self, out: &mut Changes) {
        for p in std::mem::take(&mut self.relooked) {
            if !out.looks.iter().any(|l| l.0 == p) {
                let look = self.looks.get(&p).copied().unwrap_or_default();
                out.looks.push((p, look));
            }
        }
    }

    /// The tanks in a group just worked out hold what they did, or what
    /// they were put down with.
    pub(super) fn fill_tanks(&mut self, all: &[power::Part]) {
        for p in all {
            let Role::Plumb(f @ Fixture::Tank(_), _) = p.role else {
                continue;
            };
            if let Some(amount) = self.fills.remove(&p.pos) {
                let amount = (amount.round() as i64).clamp(0, f.holds());
                self.tanks.insert(p.pos, amount);
            } else {
                self.tanks.entry(p.pos).or_insert(0);
            }
        }
    }

    /// Part `p` is no more: if it was a tank, what was in it is to go
    /// somewhere, unless it's asked for (`take_fill`).
    pub(super) fn unplumb(&mut self, p: &power::Part) {
        self.says.remove(&p.pos);
        let Role::Plumb(Fixture::Tank(_), _) = p.role else {
            return;
        };
        let put = self.fills.remove(&p.pos).map(|f| f.round() as i64);
        let was = self.tanks.remove(&p.pos);
        if let Some(amount) = put.or(was).filter(|a| *a > 0) {
            let at = WorldBox {
                min: p.lo * power::CELL,
                max: p.hi * power::CELL,
            };
            self.spills.insert(p.pos, Spill { at, amount });
        }
    }

    /// The water of tanks that are gone, to be put into the world.
    pub fn take_spills(&mut self) -> Vec<Spill> {
        let mut all: Vec<_> = self.spills.drain().collect();
        all.sort_unstable_by_key(|s| s.0.to_array());
        all.into_iter().map(|s| s.1).collect()
    }

    /// How much every tank with something in it holds: to save.
    pub fn saved_tanks(&self) -> Vec<(I64Vec3, i64)> {
        let mut out: Vec<_> = (self.tanks.iter().map(|(p, a)| (*p, *a)))
            .filter(|t| t.1 > 0)
            .collect();
        out.sort_unstable_by_key(|t| t.0.to_array());
        out
    }

    /// As they were saved.
    pub fn put_tanks(&mut self, tanks: impl IntoIterator<Item = (I64Vec3, i64)>) {
        self.tanks.extend(tanks);
    }
}

/// How a pump with look `look` looks that's up to `says`.
fn said(look: PartLook, says: Says) -> PartLook {
    says.on(look.active(says == Says::Pumping))
}
