//! What every power network of the grid's holds, makes and draws, side by
//! side: it's gone through at every step for all the land that's been looked
//! at, and nearly all of it is batteries nothing much happens to. A group
//! only hears of it when its power goes on or off, or a gauge moves.

use brickstead_common::power::Flow;

use super::{Group, GroupId};

pub(super) struct Store {
    flow: Flow,
    /// What's on in it draws so much.
    demand: f32,
    gauge: u8,
    /// Whose it is, and which of its `Group::stores`.
    group: GroupId,
    nth: usize,
}

#[derive(Default)]
pub(super) struct Stores(Vec<Store>);

impl Stores {
    /// Take in the networks of `group`, which is to be `id`. (Those without
    /// a panel or battery never have power.)
    pub fn put(&mut self, group: &mut Group, id: GroupId) {
        for (net, flow) in group.flows.iter().enumerate() {
            if flow.panels <= 0.0 && flow.capacity <= 0.0 {
                continue;
            }
            self.0.push(Store {
                flow: *flow,
                demand: 0.0,
                gauge: flow.gauge(),
                group: id,
                nth: group.stores.len(),
            });
            group.stores.push((net, self.0.len() - 1));
        }
        self.draw(group);
    }

    /// Hand `group`, which isn't among `groups` any more, what its networks
    /// hold.
    pub fn take(&mut self, group: &mut Group, groups: &mut [Option<Group>]) {
        let mut own = std::mem::take(&mut group.stores);
        // (From the last on, so that what takes its place is never its own.)
        own.sort_unstable_by_key(|s| std::cmp::Reverse(s.1));
        for (net, at) in own {
            group.flows[net] = self.0.swap_remove(at).flow;
            let Some(moved) = self.0.get(at) else {
                continue;
            };
            let owner = groups[moved.group as usize].as_mut();
            owner.expect("its group lives").stores[moved.nth].1 = at;
        }
    }

    /// `group`'s signals changed: see what its networks draw.
    pub fn draw(&mut self, group: &Group) {
        if group.stores.is_empty() {
            return;
        }
        let demand = group.draws.now(group.flows.len(), &group.signals);
        for &(net, at) in &group.stores {
            self.0[at].demand = demand[net];
        }
    }

    /// Have all of them run on for `stretches` of time. Returns the groups
    /// that show it, and whether power went on or off there.
    pub fn pass(
        &mut self,
        stretches: &[(f32, f32)],
        groups: &mut [Option<Group>],
    ) -> Vec<(GroupId, bool)> {
        let mut out = Vec::new();
        for s in &mut self.0 {
            let was = s.flow;
            s.flow.pass(stretches, s.demand);
            if s.flow == was {
                continue;
            }
            let gauge = s.flow.gauge();
            if (s.flow.on, gauge) == (was.on, s.gauge) {
                continue;
            }
            s.gauge = gauge;
            let group = groups[s.group as usize].as_mut().expect("its group lives");
            group.flows[group.stores[s.nth].0] = s.flow;
            out.push((s.group, s.flow.on != was.on));
        }
        out
    }

    /// How full the batteries of part `i`'s network in `group` are, 0 to 1.
    pub fn fill(&self, group: &Group, i: usize) -> f32 {
        let net = group.of[i];
        // (They're in order.)
        let own = group.stores.binary_search_by_key(&net, |s| s.0);
        own.map_or(0.0, |k| self.0[group.stores[k].1].flow.fill())
    }
}
