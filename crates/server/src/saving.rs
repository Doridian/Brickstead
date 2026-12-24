//! What of a world is saved, and how: where it goes ([`Saves`]), the forms
//! of its files, and reading and writing them.

use superbrick_common::cable::{Cable, Mooring};
use superbrick_common::lattice::SectionPos;
use superbrick_common::protocol::{Kept, PlayerId, WireBrick};
use superbrick_common::region::{Backend, RegionError, RegionStore};
use superbrick_common::shape::ShapeRegistry;
use superbrick_common::weather::Weather;

use crate::Server;
use crate::sections::pack;

/// Where saved sections live.
pub trait Saves: Send {
    /// What's saved from here on belongs together, till it's `whole`: who
    /// has a brick in their bag, and the section it's gone from.
    fn begin(&mut self) {}
    fn whole(&mut self) {}
    fn load(&mut self, pos: SectionPos) -> Result<Option<Vec<u8>>, RegionError>;
    /// Save (position, compressed blob, section version) atomically per
    /// region.
    fn save(&mut self, sections: &[(SectionPos, Vec<u8>, u64)]) -> Result<(), RegionError>;
    /// The lowest and highest saved sections of column (x, z) from `from`
    /// to `to`.
    fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError>;
    /// Put `data` that can't be read aside under `name`, unless something
    /// is there already.
    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()>;
    /// The saved players (as [`Server::save`] wrote them), if any.
    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved constructs (as [`Server::save`] wrote them), if any.
    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved logic signals (as [`Server::save`] wrote them), if any.
    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved world clock (as [`Server::save`] wrote it), if any.
    fn load_clock(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_clock(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// Players' animals (as [`Server::save`] wrote them), if any.
    fn load_pets(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_pets(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// What players carry and how they are (`survival.rs`), if any.
    fn load_lives(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_lives(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The world's rules (`Rules::to_text`), if any.
    fn load_rules(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_rules(&mut self, data: &[u8]) -> std::io::Result<()>;
}

/// File players' animals are saved in, in a world's folder.
pub(crate) const PETS_FILE: &str = "pets.bin";

/// File a world's rules are in, in its folder: a line each, for people to
/// read too.
pub(crate) const RULES_FILE: &str = "rules.txt";
/// File what players carry in survival is in, in a world's folder.
pub(crate) const LIVES_FILE: &str = "survival.bin";

/// File the lit light pipes are saved in, in a world's folder.
pub(crate) const SIGNALS_FILE: &str = "signals.bin";

/// File the world's clock is saved in, in a world's folder.
pub(crate) const CLOCK_FILE: &str = "clock.bin";

/// File the players are saved in, in a world's folder.
pub(crate) const PLAYERS_FILE: &str = "players.bin";
/// File the constructs are saved in, in a world's folder.
pub(crate) const CONSTRUCTS_FILE: &str = "constructs.bin";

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

    fn saved_range(
        &mut self,
        x: i32,
        z: i32,
        from: i32,
        to: i32,
    ) -> Result<Option<(i32, i32)>, RegionError> {
        RegionStore::saved_range(self, x, z, from, to)
    }

    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()> {
        if self.backend_mut().read_file(name)?.is_none() {
            self.backend_mut().write_file(name, data)?;
        }
        Ok(())
    }

    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(PLAYERS_FILE)
    }

    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(PLAYERS_FILE, data)
    }

    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(CONSTRUCTS_FILE)
    }

    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(CONSTRUCTS_FILE, data)
    }

    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(SIGNALS_FILE)
    }

    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(SIGNALS_FILE, data)
    }

    fn load_clock(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(CLOCK_FILE)
    }

    fn save_clock(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(CLOCK_FILE, data)
    }

    fn load_pets(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(PETS_FILE)
    }

    fn save_pets(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(PETS_FILE, data)
    }

    fn load_lives(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(LIVES_FILE)
    }

    fn save_lives(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(LIVES_FILE, data)
    }

    fn load_rules(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(RULES_FILE)
    }

    fn save_rules(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(RULES_FILE, data)
    }
}

/// Where a player was and which way they faced, kept across visits.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub(crate) struct Seen {
    pub pos: [f64; 3],
    pub yaw: f32,
}

/// A player as saved: where they were, and what else they keep
/// (`Kept`: pitch, walking, fly speed, hotbar), once their client has
/// said.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedPlayer {
    pub id: PlayerId,
    pub seen: Seen,
    pub kept: Option<Kept>,
}

/// How each file of the world's own starts: which file it is, and the
/// version of its form. The number goes up when that changes, and the forms
/// before it are still read.
pub(crate) const PLAYERS_MAGIC: &[u8] = b"SBP1";
pub(crate) const CLOCK_MAGIC: &[u8] = b"SBT1";
pub(crate) const CONSTRUCTS_MAGIC: &[u8] = b"SBC1";
pub(crate) const SIGNALS_MAGIC: &[u8] = b"SBS1";
pub(crate) const LIVES_MAGIC: &[u8] = b"SBL1";

/// Read one of those files with `load`, which starts with `magic`. If it
/// can't be read it's put aside, as another's saved in its place.
pub(crate) fn read_saved<T: bitcode::DecodeOwned>(
    saves: &mut Option<Box<dyn Saves>>,
    name: &str,
    magic: &[u8],
    load: fn(&mut dyn Saves) -> std::io::Result<Option<Vec<u8>>>,
) -> Option<T> {
    let saves = saves.as_mut()?;
    let data = match load(saves.as_mut()) {
        Ok(data) => data?,
        Err(err) => {
            log::error!("reading {name}: {err}");
            return None;
        }
    };
    let read = match data.strip_prefix(magic) {
        Some(rest) => bitcode::decode(rest).map_err(|e| e.to_string()),
        None => Err("it's of another version".into()),
    };
    read.map_err(|err| {
        log::error!("reading {name}: {err}");
        if let Err(err) = saves.set_aside(&format!("unreadable.{name}"), &data) {
            log::error!("keeping {name}: {err}");
        }
    })
    .ok()
}

/// The world's clock as saved: how long it has run (ticks, which the
/// weather follows), `/time`'s shift of the day, and weather forced by
/// `/weather`, with ticks left of it.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedClock {
    pub ticks: u64,
    pub day_shift: f64,
    pub forced: Option<(Weather, u64)>,
}

/// A construct as saved: its bricks where they came loose (each's shape
/// an index into the file's [`SavedConstructs::shapes`]), the point its
/// pose turns around, its pose, and the cables strung between its
/// bricks.
#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedConstruct {
    pub id: u32,
    pub bricks: Vec<WireBrick>,
    pub centre: [i64; 3],
    pub at: [f64; 3],
    pub rot: [f64; 4],
    /// Its turntable, if it's turning on one.
    pub rotor: Option<SavedRotor>,
    pub cables: Vec<Cable>,
    /// How full its batteries are, 0 to 1, by brick position.
    pub fills: Vec<([i64; 3], f32)>,
    /// The ropes tying it to the world.
    pub ropes: Vec<Mooring>,
}

/// `constructs.bin` after its header: shapes by name, so it survives
/// shapes added to the registry.
#[derive(Default, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedConstructs {
    pub shapes: Vec<String>,
    pub list: Vec<SavedConstruct>,
    /// Which boats at jetties players have taken (`berths.rs`).
    pub taken: Vec<(i64, i64)>,
}

/// A turning structure's turntable as saved: where it is, its axis's
/// middle point and direction, how far it has turned and how fast last.
pub(crate) type SavedRotor = ([i64; 3], [i64; 3], u8, f64, f32);

/// `signals.bin`: the light pipes lit, and how full each battery is (0
/// to 1).
#[derive(Default, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedSignals {
    /// Pipes carrying a signal, at what level (percent).
    pub pipes: Vec<([i64; 3], i8)>,
    pub batteries: Vec<([i64; 3], f32)>,
}

/// Give the bricks saved in `list` the shapes `reg` has for the names in
/// `shapes`: what's since been retired comes back as what took its place, and
/// what's gone gets none.
pub(crate) fn migrate(list: &mut [SavedConstruct], shapes: &[String], reg: &ShapeRegistry) {
    use superbrick_common::migrate::{Became, brick};
    for b in list.iter_mut().flat_map(|c| &mut c.bricks) {
        let name = shapes.get(b.shape as usize).map_or("", |s| s.as_str());
        match brick(reg, name, superbrick_common::shape::Colour(b.colour)) {
            Some(Became::Brick {
                shape,
                colour,
                state,
            }) => {
                b.shape = shape.0;
                b.colour = colour.0;
                if b.state == 0 {
                    b.state = state;
                }
            }
            _ => b.shape = u16::MAX,
        }
    }
}

impl Server {
    /// Write modified sections, and where players are, to the saves.
    pub fn save(&mut self) {
        // (Saved, it would hang in the air for good.)
        self.all_fall();
        if let Some(saves) = &mut self.saves {
            saves.begin();
        }
        self.save_all();
        if let Some(saves) = &mut self.saves {
            saves.whole();
        }
    }

    fn save_all(&mut self) {
        if let Some(saves) = self.saves.as_mut() {
            let clock = SavedClock {
                ticks: self.ticks,
                day_shift: self.day_shift,
                forced: self
                    .forced
                    // (What's in one place is over by then.)
                    .filter(|(w, _)| !w.kind.is_local())
                    .map(|(w, until)| (w.kind, until.saturating_sub(self.ticks))),
            };
            let mut data = CLOCK_MAGIC.to_vec();
            data.extend(bitcode::encode(&clock));
            if let Err(err) = saves.save_clock(&data) {
                log::error!("saving the clock: {err}");
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && let Some(data) = self.fauna.to_save()
        {
            match saves.save_pets(&data) {
                Ok(()) => self.fauna.has_saved(data),
                Err(err) => log::error!("saving pets: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.seen_unsaved
        {
            let list: Vec<SavedPlayer> = self
                .seen
                .iter()
                .map(|(&id, &seen)| SavedPlayer {
                    id,
                    seen,
                    kept: self.kept.get(&id).cloned(),
                })
                .collect();
            let mut data = PLAYERS_MAGIC.to_vec();
            data.extend(bitcode::encode(&list));
            match saves.save_players(&data) {
                Ok(()) => self.seen_unsaved = false,
                Err(err) => log::error!("saving players: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.lives.unsaved
        {
            match saves.save_lives(&self.lives.to_save()) {
                Ok(()) => self.lives.unsaved = false,
                Err(err) => log::error!("saving what players carry: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.constructs_unsaved
        {
            let list: Vec<SavedConstruct> = self
                .constructs
                .iter()
                .filter(|c| c.berth.is_none() && c.crumb.is_none())
                .map(|c| {
                    let (at, rot) = self.physics.pose(c.body);
                    SavedConstruct {
                        id: c.id,
                        bricks: c.bricks.iter().map(WireBrick::new).collect(),
                        centre: c.centre.to_array(),
                        at: at.to_array(),
                        rot: rot.to_array(),
                        rotor: c.rotor.map(|r| {
                            (
                                r.hub.to_array(),
                                r.pivot.to_array(),
                                r.axis,
                                r.angle,
                                r.last,
                            )
                        }),
                        cables: c.cables.clone(),
                        fills: c
                            .fills_now()
                            .into_iter()
                            .map(|(p, f)| (p.to_array(), f))
                            .collect(),
                        ropes: c.ropes.clone(),
                    }
                })
                .collect();
            let shapes = (0..self.reg.len())
                .map(|i| {
                    self.reg
                        .get(superbrick_common::shape::ShapeId(i as u16))
                        .map_or_else(String::new, |s| s.name.clone())
                })
                .collect();
            let mut data = CONSTRUCTS_MAGIC.to_vec();
            data.extend(bitcode::encode(&SavedConstructs {
                shapes,
                list,
                taken: self.berths.taken(),
            }));
            match saves.save_constructs(&data) {
                Ok(()) => self.constructs_unsaved = false,
                Err(err) => log::error!("saving constructs: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut()
            && self.signals_unsaved
        {
            let saved = SavedSignals {
                pipes: self
                    .grid
                    .saved_pipes()
                    .iter()
                    .map(|&(p, l)| (p.to_array(), l))
                    .collect(),
                batteries: self
                    .grid
                    .saved_fills()
                    .into_iter()
                    .map(|(p, f)| (p.to_array(), f))
                    .collect(),
            };
            let mut data = SIGNALS_MAGIC.to_vec();
            data.extend(bitcode::encode(&saved));
            match saves.save_signals(&data) {
                Ok(()) => self.signals_unsaved = false,
                Err(err) => log::error!("saving signals: {err}"),
            }
        }
        if self.unsaved.is_empty() || self.saves.is_none() {
            return;
        }
        // Packed by the crew: each takes a millisecond or so.
        let sections: Vec<_> = (self.unsaved.iter())
            .map(|&p| (p, self.world.section_arc(p).cloned(), self.meta(p)))
            .collect();
        let reg = self.physics.reg.clone();
        let batch = self.physics.crew.map(sections, move |(p, section, meta)| {
            let version = section.as_ref().map_or(0, |s| s.version());
            (p, pack(&reg, section.as_deref(), meta), version)
        });
        let saves = self.saves.as_mut().expect("checked above");
        match saves.save(&batch) {
            Ok(()) => {
                log::info!("saved {} sections", batch.len());
                self.unsaved.clear();
            }
            Err(err) => log::error!("saving: {err}"),
        }
    }
}
