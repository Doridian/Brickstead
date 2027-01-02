//! Sending each client the world round it, nearest first, and what it's
//! still missing as it moves or digs.

use brickstead_common::lattice::{SECTION_SIZE, SectionPos};
use brickstead_common::layer::{self, Layer, Mask, Slab};
use brickstead_common::protocol::{self, SectionData, ServerMsg};
use brickstead_worldgen::GEN_VERSION;
use glam::IVec2;

use crate::players::{Client, Sent};
use crate::{ENCODED_PER_TICK, SECTIONS_PER_TICK, SURVEYED_AHEAD, Server};

/// Whether a changed section was loaded, and its version.
pub(crate) type Which = (bool, Option<u64>);

impl Server {
    pub(crate) fn stream(&mut self, i: usize) {
        if self.clients[i].has_enough_to_take() {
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
        while budget > 0
            && self.encoded < ENCODED_PER_TICK
            && !self.clients[i].gone
            && !self.clients[i].has_enough_to_take()
        {
            if let Some(&col) = self.clients[i].pending.last()
                && !self.is_surveyed(col)
            {
                break;
            }
            let Some(col) = self.clients[i].pending.pop() else {
                break;
            };
            let (layer, at) = col;
            if layer.is_deep() {
                budget = budget.saturating_sub(self.send_storey(i, col).max(1));
                continue;
            }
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
                buried: 0,
            });
            // (None of an empty one.)
            for y in lo.min(top.max(first))..=top {
                let pos = protocol::section_in(at.x, y, at.y);
                self.send_section(i, pos);
            }
            budget = budget.saturating_sub((top - lo + 1).max(1) as usize);
            self.clients[i]
                .sent
                .insert(col, Sent::DownTo(lo.min(top.max(first))));
        }
    }

    /// Send client `i` a storey of the deep: what's to be seen there, or
    /// got at from where they are. The rest is solid rock, which they're
    /// told. How many sections that was.
    fn send_storey(&mut self, i: usize, col: Slab) -> usize {
        let (layer, at) = col;
        let mut bare = self.shown(col) | self.clients[i].round_in(layer, at);
        // What players have changed, and what's next to that: in the storeys
        // (or the ground, or hell) over and under it too.
        let (first, last) = layer.span();
        for y in [first - 1, first, last + 1] {
            for d in (-1..=1).flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z))) {
                if let Some((lo, hi)) = self.built((Layer::of(y), at + d)) {
                    bare |= layer::mask(layer, lo.saturating_sub(1), hi.saturating_add(1));
                }
            }
        }
        self.clients[i].send(ServerMsg::Column {
            x: at.x,
            z: at.y,
            top: last,
            layer,
            buried: layer::WHOLE_STOREY & !bare,
        });
        self.clients[i].sent.insert(col, Sent::Of(0));
        self.lay_bare(i, col, bare);
        bare.count_ones() as usize
    }

    /// Send client `i` those of the sections `bare` they lack, of a storey
    /// they have.
    fn lay_bare(&mut self, i: usize, col: Slab, bare: Mask) {
        let Some(&Sent::Of(has)) = self.clients[i].sent.get(&col) else {
            return;
        };
        let lacks = bare & !has;
        if lacks == 0 {
            return;
        }
        let (first, last) = col.0.span();
        for y in (first..=last).filter(|y| lacks & 1 << (y - first) != 0) {
            self.send_section(i, protocol::section_in(col.1.x, y, col.1.y));
        }
        self.clients[i].sent.insert(col, Sent::Of(has | bare));
    }

    fn send_section(&mut self, i: usize, pos: SectionPos) {
        let data = self.section_data(pos);
        self.clients[i].send(ServerMsg::Section { pos, data });
        self.tell_runs(pos);
        self.grid.want(pos);
    }

    /// After an edit in `section`, make sure clients have everything round
    /// and below it that can now show: digging down exposes the section
    /// underneath, which needs its own lower neighbours to be meshed.
    pub(crate) fn deepen(&mut self, section: SectionPos) {
        let y = section.0.y;
        let (over, layer, under) = (Layer::of(y + 1), Layer::of(y), Layer::of(y - 1));
        let floor = (y - 2).max(layer.span().0);
        for i in 0..self.clients.len() {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let at = IVec2::new(section.0.x + dx, section.0.z + dz);
                    if !layer.is_deep() {
                        self.send_down(i, (layer, at), floor);
                    }
                    if layer.is_deep() && !over.is_deep() {
                        self.send_down(i, (over, at), y + 1);
                    }
                    let mut last = None;
                    for l in [under, layer, over] {
                        if l.is_deep() && last.replace(l) != Some(l) {
                            self.lay_bare(i, (l, at), layer::mask(l, y - 1, y + 1));
                        }
                    }
                }
            }
        }
    }

    /// Send client `i` the rest of a slab it has part of, down to `floor`.
    pub(crate) fn send_down(&mut self, i: usize, col: Slab, floor: i32) {
        let Some(&Sent::DownTo(lo)) = self.clients[i].sent.get(&col) else {
            return;
        };
        for y in (floor..lo).rev() {
            self.send_section(i, protocol::section_in(col.1.x, y, col.1.y));
        }
        if floor < lo {
            self.clients[i].sent.insert(col, Sent::DownTo(floor));
        }
    }

    /// Client `i` has moved to another section: send what of the slabs it
    /// has it now needs, further down or behind the rock round it.
    pub(crate) fn follow_down(&mut self, i: usize) {
        let c = &self.clients[i];
        let mut down = Vec::new();
        let mut bare = Vec::new();
        for (&col, &has) in &c.sent {
            match has {
                Sent::DownTo(lo) => {
                    let to = c.down_to(col).max(col.0.span().0);
                    if to < lo {
                        down.push((col, to));
                    }
                }
                Sent::Of(has) => {
                    let round = c.round_in(col.0, col.1);
                    if round & !has != 0 {
                        bare.push((col, round));
                    }
                }
            }
        }
        for (col, to) in down {
            self.send_down(i, col, to);
        }
        for (col, round) in bare {
            self.lay_bare(i, col, round);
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
    let near = c.near.clone();
    let forget: Vec<_> = c
        .sent
        .keys()
        .copied()
        .filter(|&(layer, col)| !near.contains(&layer) || !within(col, c.radius + 1))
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
    c.pending = (near.into_iter())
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
