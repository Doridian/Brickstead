//! The authoritative game server (§7). The same code runs as the dedicated
//! server and, in-process, behind singleplayer.
//!
//! For each client it streams the columns around the client's position,
//! nearest first: `Pristine` for sections exactly as generated (it never
//! generates terrain just to stream it), `Full` for modified ones. It
//! applies edits to its own copy of the world, tells every client that
//! has the section, and saves modified sections to region files.

use std::collections::{HashMap, HashSet};

use glam::{DVec3, I64Vec3, IVec2, IVec3};
use superbrick_common::compress;
use superbrick_common::encode::{self, SectionMeta};
use superbrick_common::lattice::{MAX_BRICK_EXTENT, SECTION_SIZE, SectionPos, WorldBox, split};
use superbrick_common::protocol::{
    self, ClientEnd, ClientMsg, EditOp, PlayerState, SectionData, ServerEnd, ServerMsg,
};
use superbrick_common::region::{Backend, RegionError, RegionStore};
use superbrick_common::section::Section;
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::world::World;
use superbrick_common::worldgen::{GEN_VERSION, WorldGen};

/// Server tick rate.
#[cfg(not(target_arch = "wasm32"))]
pub mod net;

/// How high above the ground players spawn, in lattice units (5 bricks).
pub const SPAWN_HEIGHT: i64 = 60;

pub const TICK_HZ: u32 = 30;

/// Player positions go out at most this often, in ticks (10 Hz).
const PLAYERS_INTERVAL: u64 = 3;
/// Columns are streamed within this radius (sections, horizontal). Clients
/// mesh one less, since a section needs all its neighbours.
pub const STREAM_RADIUS: i32 = 6;
/// Columns are forgotten beyond this radius.
pub const FORGET_RADIUS: i32 = STREAM_RADIUS + 1;
/// Sections sent per client per tick.
const SECTIONS_PER_TICK: usize = 1024;
/// Modified sections are saved at least this often, in ticks.
const SAVE_INTERVAL: u64 = 5 * TICK_HZ as u64;

/// Where saved sections live.
pub trait Saves: Send {
    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError>;
    /// Save (position, compressed blob, section version) atomically per
    /// region.
    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError>;
    /// The highest saved section of column (x, z) above `y`.
    fn top_above(&mut self, x: i32, z: i32, y: i32) -> Result<Option<i32>, RegionError>;
}

impl<B: Backend + Send> Saves for RegionStore<B>
where
    B::Storage: Send,
{
    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError> {
        RegionStore::load(self, pos)
    }

    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError> {
        RegionStore::save(self, sections.iter().map(|(p, b, v)| (*p, &b[..], *v)))
    }

    fn top_above(&mut self, x: i32, z: i32, y: i32) -> Result<Option<i32>, RegionError> {
        RegionStore::top_above(self, x, z, y)
    }
}

struct Client {
    end: ServerEnd,
    id: u32,
    /// Eye position, once the client has said.
    pos: Option<DVec3>,
    /// The players list last sent.
    players: Vec<PlayerState>,
    /// Column the client is in, once it has said where it is.
    centre: Option<IVec2>,
    /// Columns sent (completely or in part), with the lowest section sent.
    sent: HashMap<IVec2, i32>,
    /// Columns still to send, nearest first.
    pending: Vec<IVec2>,
    /// Set when sending failed: the client is gone.
    gone: bool,
}

impl Client {
    fn send(&mut self, msg: ServerMsg) {
        if self.end.send(msg).is_err() {
            self.gone = true;
        }
    }
}

pub struct Server {
    seed: u64,
    reg: ShapeRegistry,
    wg: WorldGen,
    saves: Option<Box<dyn Saves>>,
    clients: Vec<Client>,
    /// Column bounds cache, (lo, hi) in sections.
    columns: HashMap<IVec2, (i32, i32)>,
    /// Highest non-empty section of each column, counting edits, cached.
    tops: HashMap<IVec2, i32>,
    /// The server's copy of the sections edits have needed so far.
    world: World,
    /// Sections in `world` (it only stores non-empty ones).
    loaded: HashSet<SectionPos>,
    /// Sections that differ from what the generator makes.
    modified: HashSet<SectionPos>,
    /// Modified sections not saved since their last change.
    unsaved: HashSet<SectionPos>,
    ticks: u64,
    next_id: u32,
}

impl Server {
    pub fn new(seed: u64, saves: Option<Box<dyn Saves>>) -> Self {
        let reg = ShapeRegistry::builtin();
        Self {
            seed,
            wg: WorldGen::new(seed, &reg),
            reg,
            saves,
            clients: Vec::new(),
            columns: HashMap::new(),
            tops: HashMap::new(),
            world: World::new(),
            loaded: HashSet::new(),
            modified: HashSet::new(),
            unsaved: HashSet::new(),
            ticks: 0,
            next_id: 0,
        }
    }

    /// Connect an in-process client.
    pub fn connect(&mut self) -> ClientEnd {
        let (client, server) = protocol::in_process();
        self.next_id += 1;
        self.clients.push(Client {
            end: server,
            id: self.next_id,
            pos: None,
            players: Vec::new(),
            centre: None,
            sent: HashMap::new(),
            pending: Vec::new(),
            gone: false,
        });
        client
    }

    /// Where players start: above the ground at the origin.
    pub fn spawn(&self) -> DVec3 {
        let ground = self.wg.surface_height(0, 0);
        DVec3::new(0.0, (ground + SPAWN_HEIGHT) as f64, 0.0)
    }

    pub fn has_clients(&self) -> bool {
        !self.clients.is_empty()
    }

    pub fn tick(&mut self) {
        self.ticks += 1;
        // Messages first, so streaming below already sees this tick's edits
        // and no client gets both new data and the edit that made it.
        for i in 0..self.clients.len() {
            loop {
                match self.clients[i].end.try_recv() {
                    Ok(Some(msg)) => self.handle(i, msg),
                    Ok(None) => break,
                    Err(protocol::Disconnected) => {
                        self.clients[i].gone = true;
                        break;
                    }
                }
            }
        }
        for i in 0..self.clients.len() {
            self.stream(i);
        }
        self.clients.retain(|c| !c.gone);
        if self.ticks.is_multiple_of(PLAYERS_INTERVAL) {
            self.send_players();
        }
        if self.ticks.is_multiple_of(SAVE_INTERVAL) {
            self.save();
            self.unload_far();
        }
    }

    fn handle(&mut self, i: usize, msg: ClientMsg) {
        match msg {
            ClientMsg::Hello { gen_version } => {
                if gen_version != GEN_VERSION {
                    // Pristine sections can't be regenerated by this
                    // client; sending full sections instead comes later.
                    log::warn!("client has generator v{gen_version}, server v{GEN_VERSION}");
                }
                let (seed, spawn) = (self.seed, self.spawn());
                self.clients[i].send(ServerMsg::Welcome {
                    seed,
                    gen_version: GEN_VERSION,
                    spawn,
                });
            }
            ClientMsg::Position(p) => {
                let s = SectionPos::containing(p.floor().as_i64vec3()).0;
                let centre = IVec2::new(s.x, s.z);
                let c = &mut self.clients[i];
                c.pos = Some(p);
                if c.centre != Some(centre) {
                    c.centre = Some(centre);
                    retarget(c, centre);
                }
            }
            ClientMsg::Resend { x, z } => {
                let c = &mut self.clients[i];
                let col = IVec2::new(x, z);
                if c.sent.remove(&col).is_some() {
                    // Next in line.
                    c.pending.push(col);
                }
            }
            ClientMsg::Edit(seq, op) => {
                let applied = self.apply(op);
                log::debug!(
                    "edit {op:?}: {}",
                    if applied.is_some() {
                        "applied"
                    } else {
                        "refused"
                    }
                );
                let Some((section, from_version)) = applied else {
                    self.clients[i].send(ServerMsg::Rejected { seq });
                    return;
                };
                let col = IVec2::new(section.0.x, section.0.z);
                for (j, c) in self.clients.iter_mut().enumerate() {
                    let mine = j == i;
                    if mine || c.sent.contains_key(&col) {
                        c.send(ServerMsg::Edit {
                            section,
                            from_version,
                            op,
                            seq: mine.then_some(seq),
                        });
                    }
                }
                self.deepen(section);
            }
        }
    }

    /// Apply an edit if it is valid. Returns the section it changed and
    /// that section's version before the change.
    fn apply(&mut self, op: EditOp) -> Option<(SectionPos, u64)> {
        let r = match op {
            EditOp::Place(w) => {
                let brick = w.brick(&self.reg)?;
                let shape = self.reg.get(brick.kind.shape)?;
                let bounds = shape.placed_bounds(brick.orient);
                let b = WorldBox {
                    min: brick.pos,
                    max: brick.pos + bounds.max.as_i64vec3(),
                };
                self.load_around(b);
                self.world.place(&self.reg, brick).ok()?
            }
            EditOp::Remove(w) => {
                let key = w.key(&self.reg)?;
                let (owner, _) = split(key.pos);
                self.load(owner);
                let r = self.world.find(&self.reg, key)?;
                self.world.remove(&self.reg, r)?;
                r
            }
        };
        let version = self.world.section(r.section).map_or(0, |s| s.version());
        self.modified.insert(r.section);
        self.unsaved.insert(r.section);
        let col = IVec2::new(r.section.0.x, r.section.0.z);
        if let Some(top) = self.tops.get_mut(&col) {
            *top = (*top).max(r.section.0.y);
        }
        Some((r.section, version - 1))
    }

    /// Load every section whose bricks could overlap `b`.
    fn load_around(&mut self, b: WorldBox) {
        let s = SECTION_SIZE as i64;
        let reach = (SECTION_SIZE + MAX_BRICK_EXTENT) as i64;
        let lo = (b.min - reach).div_euclid(I64Vec3::splat(s)) + 1;
        let hi = (b.max - 1).div_euclid(I64Vec3::splat(s));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    self.load(SectionPos(IVec3::new(x as i32, y as i32, z as i32)));
                }
            }
        }
    }

    /// Bring a section into `world`: from the saves, else the generator.
    fn load(&mut self, pos: SectionPos) {
        if !self.loaded.insert(pos) {
            return;
        }
        let section = match self.load_saved(pos) {
            Some(s) => {
                self.modified.insert(pos);
                s
            }
            None => self.wg.generate(&self.reg, pos),
        };
        if !section.is_empty() {
            self.world.insert_section(pos, section);
        }
    }

    fn load_saved(&mut self, pos: SectionPos) -> Option<Section> {
        let blob = match self.saves.as_mut()?.load(pos) {
            Ok(blob) => blob?,
            Err(err) => {
                log::error!("loading section {:?}: {err}", pos.0);
                return None;
            }
        };
        let decoded = compress::decompress(&blob)
            .map_err(|e| e.to_string())
            .and_then(|raw| encode::decode(&raw, &self.reg).map_err(|e| e.to_string()));
        match decoded {
            Ok((section, _)) => Some(section),
            Err(err) => {
                log::error!("decoding saved section {:?}: {err}", pos.0);
                None
            }
        }
    }

    /// The compressed blob of a loaded section.
    fn blob(&self, pos: SectionPos) -> Vec<u8> {
        let empty = Section::new();
        let section = self.world.section(pos).unwrap_or(&empty);
        let meta = SectionMeta {
            gen_version: GEN_VERSION,
            pristine: !self.modified.contains(&pos),
        };
        compress::compress(&encode::encode(section, &self.reg, meta))
    }

    /// Write modified sections to the saves.
    pub fn save(&mut self) {
        if self.unsaved.is_empty() || self.saves.is_none() {
            return;
        }
        let batch: Vec<_> = self
            .unsaved
            .iter()
            .map(|&p| {
                let version = self.world.section(p).map_or(0, |s| s.version());
                (p, self.blob(p), version)
            })
            .collect();
        let saves = self.saves.as_mut().expect("checked above");
        match saves.save(&batch) {
            Ok(()) => {
                log::info!("saved {} sections", batch.len());
                self.unsaved.clear();
            }
            Err(err) => log::error!("saving: {err}"),
        }
    }

    fn stream(&mut self, i: usize) {
        let mut budget = SECTIONS_PER_TICK;
        while budget > 0 && !self.clients[i].gone {
            let Some(col) = self.clients[i].pending.pop() else {
                break;
            };
            let (_, hi) = self.bounds(col);
            // Down to one below the lowest surface section of this column
            // and its neighbours, so every surface section a client meshes
            // has all its neighbours, also where the ground steps down.
            let lo = (-1..=1)
                .flat_map(|z| (-1..=1).map(move |x| IVec2::new(x, z)))
                .map(|d| self.bounds(col + d).0)
                .min()
                .expect("nine columns")
                - 1;
            let top = self.top(col, hi);
            self.clients[i].send(ServerMsg::Column {
                x: col.x,
                z: col.y,
                top,
            });
            for y in lo.min(top)..=top {
                let pos = protocol::section_in(col.x, y, col.y);
                let data = self.section_data(pos);
                self.clients[i].send(ServerMsg::Section { pos, data });
            }
            budget = budget.saturating_sub((top - lo + 1).max(1) as usize);
            self.clients[i].sent.insert(col, lo.min(top));
        }
    }

    /// Tell each client where everyone else is, if that changed.
    fn send_players(&mut self) {
        let all: Vec<PlayerState> = self
            .clients
            .iter()
            .filter_map(|c| {
                Some(PlayerState {
                    id: c.id,
                    pos: c.pos?,
                })
            })
            .collect();
        for c in &mut self.clients {
            let others: Vec<_> = all.iter().filter(|p| p.id != c.id).copied().collect();
            if others != c.players {
                c.players = others.clone();
                c.send(ServerMsg::Players(others));
            }
        }
    }

    /// After an edit in `section`, make sure clients have everything below
    /// it that can now show: digging down exposes the section underneath,
    /// which needs its own lower neighbours to be meshed.
    fn deepen(&mut self, section: SectionPos) {
        let floor = section.0.y - 2;
        for i in 0..self.clients.len() {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let col = IVec2::new(section.0.x + dx, section.0.z + dz);
                    let Some(&lo) = self.clients[i].sent.get(&col) else {
                        continue;
                    };
                    for y in (floor..lo).rev() {
                        let pos = protocol::section_in(col.x, y, col.y);
                        let data = self.section_data(pos);
                        self.clients[i].send(ServerMsg::Section { pos, data });
                    }
                    if floor < lo {
                        self.clients[i].sent.insert(col, floor);
                    }
                }
            }
        }
    }

    /// The highest section of a column worth sending: the generated
    /// surface, or higher where players have built, in this run or one
    /// before (found in the saves' region headers).
    fn top(&mut self, col: IVec2, hi: i32) -> i32 {
        if let Some(&top) = self.tops.get(&col) {
            return top;
        }
        let mut top = self
            .modified
            .iter()
            .filter(|p| p.0.x == col.x && p.0.z == col.y)
            .map(|p| p.0.y)
            .fold(hi, i32::max);
        if let Some(saves) = self.saves.as_mut() {
            match saves.top_above(col.x, col.y, top) {
                Ok(saved) => top = saved.map_or(top, |s| s.max(top)),
                Err(err) => log::error!("finding column ({}, {}) in saves: {err}", col.x, col.y),
            }
        }
        self.tops.insert(col, top);
        top
    }

    /// Drop loaded sections no client is near, once they're safe to lose:
    /// unmodified (the generator makes them again) or saved.
    fn unload_far(&mut self) {
        let can_save = self.saves.is_some();
        let near: HashSet<IVec2> = self
            .clients
            .iter()
            .flat_map(|c| c.sent.keys().copied())
            .collect();
        let far: Vec<SectionPos> = self
            .loaded
            .iter()
            .copied()
            .filter(|p| !near.contains(&IVec2::new(p.0.x, p.0.z)))
            .filter(|p| !self.modified.contains(p) || (can_save && !self.unsaved.contains(p)))
            .collect();
        for pos in &far {
            self.loaded.remove(pos);
            self.world.remove_section(*pos);
        }
        if !far.is_empty() {
            log::debug!("unloaded {} sections", far.len());
        }
    }

    /// Surface section range of a column, cached.
    fn bounds(&mut self, col: IVec2) -> (i32, i32) {
        let wg = &self.wg;
        *self
            .columns
            .entry(col)
            .or_insert_with(|| wg.column_bounds(col.x, col.y))
    }

    fn section_data(&mut self, pos: SectionPos) -> SectionData {
        // Modified sections not loaded have been saved; read them below.
        if self.modified.contains(&pos) && self.loaded.contains(&pos) {
            return SectionData::Full(self.blob(pos));
        }
        let saved = self.saves.as_mut().map(|s| s.load(pos)).transpose();
        match saved {
            Ok(Some(Some(blob))) => SectionData::Full(blob),
            Ok(_) => SectionData::Pristine {
                gen_version: GEN_VERSION,
            },
            Err(err) => {
                log::error!("loading section {:?}: {err}", pos.0);
                SectionData::Pristine {
                    gen_version: GEN_VERSION,
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.save();
    }
}

fn retarget(c: &mut Client, centre: IVec2) {
    let within = |p: IVec2, r: i32| (p - centre).length_squared() <= r * r;
    let forget: Vec<_> = c
        .sent
        .keys()
        .copied()
        .filter(|&col| !within(col, FORGET_RADIUS))
        .collect();
    for col in forget {
        c.sent.remove(&col);
        c.send(ServerMsg::ForgetColumn { x: col.x, z: col.y });
    }
    let r = STREAM_RADIUS;
    c.pending = (-r..=r)
        .flat_map(|z| (-r..=r).map(move |x| centre + IVec2::new(x, z)))
        .filter(|&col| within(col, r) && !c.sent.contains_key(&col))
        .collect();
    // Farthest first, so the nearest pops off the end.
    c.pending
        .sort_by_key(|&col| std::cmp::Reverse((col - centre).length_squared()));
}

#[cfg(test)]
mod tests;
