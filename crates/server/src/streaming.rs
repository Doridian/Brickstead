//! Sending each client the world round it, nearest first, and what it's
//! still missing as it moves or digs.

use glam::IVec2;
use superbrick_common::lattice::{SECTION_SIZE, SectionPos};
use superbrick_common::layer::{Layer, Slab};
use superbrick_common::protocol::{self, SectionData, ServerMsg};
use superbrick_worldgen::GEN_VERSION;

use crate::players::{BEHIND, Client};
use crate::{ENCODED_PER_TICK, SECTIONS_PER_TICK, SURVEYED_AHEAD, Server};

/// Whether a changed section was loaded, and its version.
pub(crate) type Which = (bool, Option<u64>);

impl Server {
    pub(crate) fn stream(&mut self, i: usize) {
        let c = &self.clients[i];
        if c.proven.is_some() && c.end.unsent() > BEHIND {
            return;
        }
        let mut budget = SECTIONS_PER_TICK;
        // The nearest ones' heights are found first, many at once.
        let next: Vec<Slab> = (self.clients[i].pending.iter().rev())
            .take(SURVEYED_AHEAD)
            .copied()
            .collect();
        for col in next {
            self.is_surveyed(col);
        }
        while budget > 0 && self.encoded < ENCODED_PER_TICK && !self.clients[i].gone {
            if let Some(&col) = self.clients[i].pending.last()
                && !self.is_surveyed(col)
            {
                break;
            }
            let Some(col) = self.clients[i].pending.pop() else {
                break;
            };
            let (layer, at) = col;
            let first = layer.span().0;
            // Down to one below the lowest surface section of this column
            // and its neighbours, so every surface section a client meshes
            // has all its neighbours, also where the ground steps down.
            // As far down as players have dug, too, and as this one is.
            let lo = (-1..=1)
                .flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z)))
                .map(|d| {
                    let col = (layer, at + d);
                    let built = self.built(col).map_or(i32::MAX, |b| b.0);
                    self.bounds(col).0.min(built)
                })
                .min()
                .expect("nine columns")
                .saturating_sub(1)
                .min(self.clients[i].down_to(col))
                .max(first);
            let built = self.built(col).map_or(i32::MIN, |b| b.1);
            let top = self.bounds(col).1.max(built);
            self.clients[i].send(ServerMsg::Column {
                x: at.x,
                z: at.y,
                top,
                layer,
            });
            // (None of an empty one.)
            for y in lo.min(top.max(first))..=top {
                let pos = protocol::section_in(at.x, y, at.y);
                let data = self.section_data(pos);
                self.clients[i].send(ServerMsg::Section { pos, data });
                self.grid.want(pos);
            }
            budget = budget.saturating_sub((top - lo + 1).max(1) as usize);
            self.clients[i].sent.insert(col, lo.min(top.max(first)));
        }
    }

    /// After an edit in `section`, make sure clients have everything below
    /// it that can now show: digging down exposes the section underneath,
    /// which needs its own lower neighbours to be meshed.
    pub(crate) fn deepen(&mut self, section: SectionPos) {
        let layer = Layer::of(section.0.y);
        let floor = (section.0.y - 2).max(layer.span().0);
        for i in 0..self.clients.len() {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let at = IVec2::new(section.0.x + dx, section.0.z + dz);
                    self.send_down(i, (layer, at), floor);
                }
            }
        }
    }

    /// Send client `i` the rest of a slab it has part of, down to `floor`.
    pub(crate) fn send_down(&mut self, i: usize, col: Slab, floor: i32) {
        let Some(&lo) = self.clients[i].sent.get(&col) else {
            return;
        };
        for y in (floor..lo).rev() {
            let pos = protocol::section_in(col.1.x, y, col.1.y);
            let data = self.section_data(pos);
            self.clients[i].send(ServerMsg::Section { pos, data });
            self.grid.want(pos);
        }
        if floor < lo {
            self.clients[i].sent.insert(col, floor);
        }
    }

    /// Client `i` has moved to another section: send what of the slabs it
    /// has it now needs, further down.
    pub(crate) fn follow_down(&mut self, i: usize) {
        let c = &self.clients[i];
        let more: Vec<(Slab, i32)> = (c.sent.iter())
            .map(|(&col, &lo)| (col, lo, c.down_to(col).max(col.0.span().0)))
            .filter(|&(_, lo, to)| to < lo)
            .map(|(col, _, to)| (col, to))
            .collect();
        for (col, to) in more {
            self.send_down(i, col, to);
        }
    }

    pub(crate) fn section_data(&mut self, pos: SectionPos) -> SectionData {
        // Modified sections not loaded have been saved; read them below.
        let ours = self.modified.contains(&pos) && self.loaded.contains(&pos);
        let version = self.world.section(pos).map(|s| s.version());
        // (Many who join at once each want the same.)
        if let Some((of, blob)) = self.blobs.get(&pos)
            && *of == (ours, version)
        {
            return SectionData::Full(blob.clone());
        }
        let blob = if ours {
            Some(self.blob(pos))
        } else {
            // (Decoded too, as players would find a hole where they can't
            // read it.)
            self.read_section(pos).map(|(blob, _)| blob)
        };
        let Some(blob) = blob else {
            return SectionData::Pristine {
                gen_version: GEN_VERSION,
            };
        };
        self.encoded += 1;
        self.blobs.insert(pos, ((ours, version), blob.clone()));
        SectionData::Full(blob)
    }
}

/// Client `c` is now at height `y` in column `centre`: have it forget
/// what's too far off, and line up what it's come near.
pub(crate) fn retarget(c: &mut Client, centre: IVec2, y: f64) {
    // (In i64: someone may have gone any way at once.)
    let within =
        |p: IVec2, r: i32| (p - centre).as_i64vec2().length_squared() <= i64::from(r).pow(2);
    let near = c.near;
    let forget: Vec<_> = c
        .sent
        .keys()
        .copied()
        .filter(|&(layer, col)| !near[layer as usize] || !within(col, c.radius + 1))
        .collect();
    for col in forget {
        c.sent.remove(&col);
        c.send(ServerMsg::ForgetColumn {
            x: col.1.x,
            z: col.1.y,
            layer: col.0,
        });
    }
    let r = c.radius;
    c.pending = Layer::ALL
        .into_iter()
        .filter(|&l| near[l as usize])
        .flat_map(|l| (-r..=r).flat_map(move |z| (-r..=r).map(move |x| (l, IVec2::new(x, z)))))
        .map(|(l, d)| (l, centre + d))
        .filter(|col| within(col.1, r) && !c.sent.contains_key(col))
        .collect();
    // Farthest first, so the nearest pops off the end.
    c.pending.sort_by_key(|&(layer, col)| {
        let up = (layer.distance(y) / SECTION_SIZE as f64) as i32;
        std::cmp::Reverse((col - centre).length_squared() + up * up)
    });
}
