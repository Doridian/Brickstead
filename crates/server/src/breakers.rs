//! The breakers of the backrooms' lamps (`circuit.rs` in common). A circuit's
//! lamps are out while its box is switched off or gone, and one that's hit
//! while it's on goes off with a bang. Lamps can be far from their box, and
//! clients too, so they're told of all circuits that are dead, wherever.
//!
//! It goes by what's done to a box, not by whether there's one: a storey
//! saved before there were any has its lamps on, and none.

use brickstead_common::circuit::{BREAKERS, Circuit};
use brickstead_common::lattice::SectionPos;
use brickstead_common::protocol::ServerMsg;
use brickstead_common::quick::Set;
use brickstead_common::shape::{ShapeId, ShapeRegistry};
use brickstead_common::world::Brick;
use brickstead_common::{colour, compress};
use brickstead_worldgen::realms::rooms;
use glam::I64Vec3;

use crate::Server;
use crate::ground::Lamp;
use crate::saving::{BREAKERS_FILE, Saves, read_with};

const MAGIC: &[u8] = b"BSK1";

pub(crate) struct Breakers {
    /// The box, switched on and off.
    shapes: [Option<ShapeId>; 2],
    dead: Set<Circuit>,
    /// Boxes something was done to since they were last seen to, and whether
    /// they were on before.
    touched: Vec<(I64Vec3, bool)>,
    unsaved: bool,
}

impl Breakers {
    pub fn load(saves: &mut Option<Box<dyn Saves>>, reg: &ShapeRegistry) -> Self {
        let read = |data: &[u8]| {
            let rest = data.strip_prefix(MAGIC).ok_or("it's of another version")?;
            let raw = compress::decompress(rest).map_err(|e| e.to_string())?;
            bitcode::decode::<Vec<Circuit>>(&raw).map_err(|e| e.to_string())
        };
        let dead = read_with(saves, BREAKERS_FILE, |s| s.load_breakers(), read);
        Self {
            shapes: BREAKERS.map(|name| reg.by_name(name)),
            dead: dead.unwrap_or_default().into_iter().collect(),
            touched: Vec::new(),
            unsaved: false,
        }
    }

    pub fn save(&mut self, saves: &mut dyn Saves) {
        if !self.unsaved {
            return;
        }
        let mut dead: Vec<Circuit> = self.dead.iter().copied().collect();
        dead.sort_unstable();
        let mut data = MAGIC.to_vec();
        data.extend(compress::compress(&bitcode::encode(&dead)));
        match saves.save_breakers(&data) {
            Ok(()) => self.unsaved = false,
            Err(err) => log::error!("saving breakers: {err}"),
        }
    }

    /// All there is to tell someone who has joined.
    pub fn all(&self) -> ServerMsg {
        ServerMsg::Circuits {
            dead: self.dead.iter().copied().collect(),
            back: Vec::new(),
            blown: Vec::new(),
        }
    }

    /// `b` has come or is about to go.
    pub fn note(&mut self, b: &Brick, came: bool) {
        if let Some(k) = (self.shapes.iter()).position(|s| *s == Some(b.kind.shape)) {
            self.touched.push((b.pos, k == 0 && !came));
        }
    }

    /// Whether the circuit a lamp at `p` is on is dead.
    pub fn is_dead(&self, seed: u64, p: I64Vec3) -> bool {
        let pos = SectionPos::containing(p);
        // (There are few, and which one a lamp's on takes finding out.)
        self.dead.iter().any(|c| c.may_reach(pos))
            && rooms::circuit(seed, p).is_some_and(|c| self.dead.contains(&c))
    }

    /// Whether `lamp`, which `lit` says has power if it needs any, shines.
    pub fn shines(&self, seed: u64, lamp: &Lamp, lit: &Set<I64Vec3>) -> bool {
        if lamp.powered {
            lit.contains(&lamp.at)
        } else {
            lamp.colour != colour::TUBE || !self.is_dead(seed, lamp.at)
        }
    }
}

impl Server {
    /// See to the boxes something was done to, and tell everyone what went
    /// dark, or is lit again, and what blew up.
    pub(crate) fn tend_breakers(&mut self) {
        if self.breakers.touched.is_empty() {
            return;
        }
        let mut touched = std::mem::take(&mut self.breakers.touched);
        // (One that was on at all since then was.)
        touched.sort_unstable_by_key(|(at, was_on)| (at.to_array(), !was_on));
        touched.dedup_by_key(|t| t.0);
        let (mut dead, mut back, mut blown) = (Vec::new(), Vec::new(), Vec::new());
        for (at, was_on) in touched {
            let there = self.breaker_at(at);
            if was_on && there.is_none() {
                blown.push(at.to_array());
            }
            for c in rooms::wired_to(self.seed, at) {
                if there == Some(true) {
                    if self.breakers.dead.remove(&c) {
                        back.push(c);
                    }
                } else if self.breakers.dead.insert(c) {
                    dead.push(c);
                }
            }
        }
        self.breakers.unsaved |= !(dead.is_empty() && back.is_empty());
        if dead.is_empty() && back.is_empty() && blown.is_empty() {
            return;
        }
        let msg = ServerMsg::Circuits { dead, back, blown };
        for c in &mut self.clients {
            if c.player.is_some() && !c.gone {
                c.send(msg.clone());
            }
        }
    }

    /// Whether the box with its corner at `at` is on, if there's one.
    fn breaker_at(&self, at: I64Vec3) -> Option<bool> {
        let section = self.world.section(SectionPos::containing(at))?;
        let local = (at - SectionPos::containing(at).origin()).as_ivec3();
        section.iter().find_map(|(_, b)| {
            let k = (self.breakers.shapes.iter()).position(|s| *s == Some(b.kind.shape))?;
            (b.pos.get() == local).then_some(k == 0)
        })
    }
}
