//! What of a world is saved, and how: where it goes ([`Saves`]), the forms
//! of its files, and reading and writing them.

use brickstead_common::cable::{Cable, Mooring};
use brickstead_common::lattice::SectionPos;
use brickstead_common::protocol::{Kept, PlayerId, WireBrick};
use brickstead_common::region::{Backend, RegionError, RegionStore};
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{ShapeId, ShapeRegistry};
use brickstead_common::weather::Weather;
use brickstead_common::world::Brick;
use glam::I64Vec3;

use crate::Server;
use crate::away::{Away, FILES};
use crate::sections::pack;
use crate::upkeep;

/// Where saved sections live.
pub trait Saves: Send {
    /// What's saved from here on belongs together, till it's `whole`: who
    /// has a brick in their bag, and the section it's gone from.
    fn begin(&mut self) {}
    fn whole(&mut self) {}
    /// Whether all that was saved before is where it belongs, or would be put
    /// there together with what's saved from here on.
    fn is_written(&mut self) -> bool {
        true
    }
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
    /// All sections saved in the region files at (x, z).
    fn saved_in(&mut self, x: i32, z: i32) -> Result<Vec<SectionPos>, RegionError>;
    /// Put `data` that can't be read aside under `name`, unless something
    /// is there already.
    fn set_aside(&mut self, name: &str, data: &[u8]) -> std::io::Result<()>;
    /// The saved players (as [`Server::save`] wrote them), if any.
    fn load_players(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_players(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The saved constructs (as [`Server::save`] wrote them), if any.
    fn load_constructs(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_constructs(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// File `k` of the constructs far from everyone (`away.rs`), if there is
    /// one.
    fn load_away(&mut self, k: u32) -> std::io::Result<Option<Vec<u8>>>;
    fn save_away(&mut self, k: u32, data: &[u8]) -> std::io::Result<()>;
    /// The saved logic signals (as [`Server::save`] wrote them), if any.
    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The beams that lamps throw (`beams.rs`), if any.
    fn load_beams(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_beams(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// The backrooms' circuits that are dead (`breakers.rs`), if any.
    fn load_breakers(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_breakers(&mut self, data: &[u8]) -> std::io::Result<()>;
    /// Volcanoes' lava that's still hot (`erupting.rs`), if any.
    fn load_hot(&mut self) -> std::io::Result<Option<Vec<u8>>>;
    fn save_hot(&mut self, data: &[u8]) -> std::io::Result<()>;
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
    /// A file of the mods' (`mods.rs`), if it's there.
    fn load_named(&mut self, file: &str) -> std::io::Result<Option<Vec<u8>>>;
    fn save_named(&mut self, file: &str, data: &[u8]) -> std::io::Result<()>;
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

/// File the beams lamps throw are saved in, in a world's folder.
pub(crate) const BEAMS_FILE: &str = "beams.bin";

/// File the backrooms' dead circuits are saved in, in a world's folder.
pub(crate) const BREAKERS_FILE: &str = "breakers.bin";

/// File volcanoes' hot lava is saved in, in a world's folder.
pub(crate) const HOT_FILE: &str = "hot.bin";

/// File the world's clock is saved in, in a world's folder.
pub(crate) const CLOCK_FILE: &str = "clock.bin";

/// File the players are saved in, in a world's folder.
pub(crate) const PLAYERS_FILE: &str = "players.bin";
/// File the constructs are saved in, in a world's folder.
pub(crate) const CONSTRUCTS_FILE: &str = "constructs.bin";

/// File `k` of those far from everyone.
pub(crate) fn away_file(k: u32) -> String {
    format!("away.{k}.bin")
}

impl<B: Backend + Send> Saves for RegionStore<B>
where
    B::Storage: Send,
{
    fn is_written(&mut self) -> bool {
        self.backend_mut().is_written()
    }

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

    fn saved_in(&mut self, x: i32, z: i32) -> Result<Vec<SectionPos>, RegionError> {
        RegionStore::saved_in(self, x, z)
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

    fn load_away(&mut self, k: u32) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(&away_file(k))
    }

    fn save_away(&mut self, k: u32, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(&away_file(k), data)
    }

    fn load_signals(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(SIGNALS_FILE)
    }

    fn save_signals(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(SIGNALS_FILE, data)
    }

    fn load_beams(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(BEAMS_FILE)
    }

    fn save_beams(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(BEAMS_FILE, data)
    }

    fn load_breakers(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(BREAKERS_FILE)
    }

    fn save_breakers(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(BREAKERS_FILE, data)
    }

    fn load_hot(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(HOT_FILE)
    }

    fn save_hot(&mut self, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(HOT_FILE, data)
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

    fn load_named(&mut self, file: &str) -> std::io::Result<Option<Vec<u8>>> {
        self.backend_mut().read_file(file)
    }

    fn save_named(&mut self, file: &str, data: &[u8]) -> std::io::Result<()> {
        self.backend_mut().write_file(file, data)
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
pub(crate) const CONSTRUCTS_MAGIC: &[u8] = b"SBC3";
/// That of 0.2.7 to 0.4.5, of [`OldStored`].
pub(crate) const CONSTRUCTS_MAGIC_2: &[u8] = b"SBC2";
/// Up to 0.2.6 ([`FirstConstructs`]).
pub(crate) const FIRST_CONSTRUCTS_MAGIC: &[u8] = b"SBC1";
pub(crate) const AWAY_MAGIC: &[u8] = b"SBA2";
pub(crate) const AWAY_MAGIC_1: &[u8] = b"SBA1";
pub(crate) const HOT_MAGIC: &[u8] = b"SBH1";
pub(crate) const SIGNALS_MAGIC: &[u8] = b"SBS2";
/// As it was without plumbing ([`SignalsBefore`]).
pub(crate) const SIGNALS_BEFORE: &[u8] = b"SBS1";
pub(crate) const LIVES_MAGIC: &[u8] = b"SBL2";
/// From before there were goals.
pub(crate) const LIVES_MAGIC_1: &[u8] = b"SBL1";

/// Read one of those files with `load`, which starts with `magic`. If it
/// can't be read it's put aside, as another's saved in its place.
pub(crate) fn read_saved<T: bitcode::DecodeOwned>(
    saves: &mut Option<Box<dyn Saves>>,
    name: &str,
    magic: &[u8],
    load: fn(&mut dyn Saves) -> std::io::Result<Option<Vec<u8>>>,
) -> Option<T> {
    read_with(saves, name, load, |data| match data.strip_prefix(magic) {
        Some(rest) => bitcode::decode(rest).map_err(|e| e.to_string()),
        None => Err("it's of another version".into()),
    })
}

/// The same for a file that's only known by its name.
pub(crate) fn read_saved_as<T: bitcode::DecodeOwned>(
    saves: &mut Option<Box<dyn Saves>>,
    name: &str,
    magic: &[u8],
) -> Option<T> {
    let read = |data: &[u8]| match data.strip_prefix(magic) {
        Some(rest) => bitcode::decode(rest).map_err(|e| e.to_string()),
        None => Err("it's of another version".into()),
    };
    read_with(saves, name, |s| s.load_named(name), read)
}

/// The same for one of several forms, made out by `read`.
pub(crate) fn read_with<T>(
    saves: &mut Option<Box<dyn Saves>>,
    name: &str,
    load: impl Fn(&mut dyn Saves) -> std::io::Result<Option<Vec<u8>>>,
    read: impl Fn(&[u8]) -> Result<T, String>,
) -> Option<T> {
    let saves = saves.as_mut()?;
    let data = match load(saves.as_mut()) {
        Ok(data) => data?,
        Err(err) => {
            log::error!("reading {name}: {err}");
            return None;
        }
    };
    read(&data)
        .map_err(|err| {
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
/// an index into the names saved with it), the point its pose turns
/// around, its pose, and the cables strung between its bricks.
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
    /// How its machinery was, if it has any that goes on with nobody aboard.
    pub parked: Option<Parked>,
}

/// How a construct's machinery was at a tick (`parked.rs`): the rest follows
/// from its bricks.
#[derive(Clone, Debug, Default, PartialEq, bitcode::Encode, bitcode::Decode)]
pub(crate) struct Parked {
    pub at: u64,
    /// Its pipes and fibres carrying a signal, at what level (percent).
    pub pipes: Vec<([i64; 3], i8)>,
    /// How much of each of its panels sees the sky, 0 to 1.
    pub open: Vec<([i64; 3], f32)>,
}

/// In a construct's brick that's put by: it's of a mod's
/// (`BrickFlags::GIVEN`). It's in its turn, of which there are only 24.
const GIVEN: u8 = 32;

/// A brick as it's put by with its construct.
pub(crate) fn put_by(b: &Brick) -> WireBrick {
    let mut w = WireBrick::new(b);
    if b.flags.contains(BrickFlags::GIVEN) {
        w.orient |= GIVEN;
    }
    w
}

/// One that was put by, if it's still a brick.
pub(crate) fn taken_out(w: &WireBrick, reg: &ShapeRegistry) -> Option<Brick> {
    let plain = WireBrick {
        orient: w.orient & !GIVEN,
        ..*w
    };
    let mut b = plain.brick(reg)?;
    if w.orient & GIVEN != 0 {
        b.flags = BrickFlags::GIVEN;
    }
    Some(b)
}

/// [`SavedConstruct`] up to 0.4.5.
#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct OldConstruct {
    pub id: u32,
    pub bricks: Vec<WireBrick>,
    pub centre: [i64; 3],
    pub at: [f64; 3],
    pub rot: [f64; 4],
    pub rotor: Option<SavedRotor>,
    pub cables: Vec<Cable>,
    pub fills: Vec<([i64; 3], f32)>,
    pub ropes: Vec<Mooring>,
}

impl From<OldConstruct> for SavedConstruct {
    fn from(o: OldConstruct) -> Self {
        Self {
            id: o.id,
            bricks: o.bricks,
            centre: o.centre,
            at: o.at,
            rot: o.rot,
            rotor: o.rotor,
            cables: o.cables,
            fills: o.fills,
            ropes: o.ropes,
            parked: None,
        }
    }
}

#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct OldAlone {
    pub shapes: Vec<String>,
    pub it: OldConstruct,
}

/// A construct with the names of the shapes in it, so it survives shapes
/// added to the registry however long it isn't looked at.
#[derive(bitcode::Encode, bitcode::Decode)]
struct Alone {
    shapes: Vec<String>,
    it: SavedConstruct,
}

/// A construct put by: what's to be known of it while it's not in the world,
/// and all of it packed ([`Alone`]).
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub(crate) struct Stored {
    pub id: u32,
    pub at: [f64; 3],
    /// How far it reaches from there (units).
    pub reach: f64,
    /// The tick a player last did something with it, or it came to be.
    pub tended: u64,
    /// Whether it's only debris (`upkeep.rs`).
    pub debris: bool,
    /// It turns on a turntable, seen or not.
    pub turns: bool,
    /// Counts up with each that's put away, so of two copies the newer's
    /// known.
    pub stamp: u64,
    /// Whether what's packed is an [`OldAlone`].
    old: bool,
    data: Vec<u8>,
}

/// [`Stored`] up to 0.4.5.
#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct OldStored {
    pub id: u32,
    pub at: [f64; 3],
    pub reach: f64,
    pub tended: u64,
    pub debris: bool,
    pub turns: bool,
    pub stamp: u64,
    pub data: Vec<u8>,
}

impl From<OldStored> for Stored {
    fn from(o: OldStored) -> Self {
        Self {
            id: o.id,
            at: o.at,
            reach: o.reach,
            tended: o.tended,
            debris: o.debris,
            turns: o.turns,
            stamp: o.stamp,
            // (Unpacked once somebody comes near it: there may be thousands.)
            old: true,
            data: o.data,
        }
    }
}

#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct OldConstructs {
    pub list: Vec<OldStored>,
    pub left: Vec<(u32, u64)>,
    pub taken: Vec<(i64, i64)>,
}

/// `constructs.bin` after its header: those that were near someone, and
/// what isn't any one's. The others are in files of their own, each a list of
/// [`Stored`].
#[derive(Default, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedConstructs {
    pub list: Vec<Stored>,
    /// What's still in the files of those away and isn't any more: its id, and
    /// the stamp of the last copy that doesn't count.
    pub left: Vec<(u32, u64)>,
    /// Which boats at jetties players have taken (`berths.rs`).
    pub taken: Vec<(i64, i64)>,
}

/// The same up to 0.2.6, with the names of all shapes there were.
#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct FirstConstructs {
    pub shapes: Vec<String>,
    pub list: Vec<OldConstruct>,
    pub taken: Vec<(i64, i64)>,
}

impl Stored {
    /// `it`, its shapes as `reg` numbers them, last seen to at `tended`.
    pub fn new(mut it: SavedConstruct, tended: u64, reg: &ShapeRegistry) -> Self {
        let mut shapes: Vec<u16> = Vec::new();
        let debris = upkeep::is_debris(&it.bricks, &it.ropes, |b| reg.get(ShapeId(b.shape)));
        let mut reach = 0.0f64;
        for b in &mut it.bricks {
            let shape = reg.get(ShapeId(b.shape));
            if let (Some(shape), Some(b)) = (shape, taken_out(b, reg)) {
                let bounds = shape.placed_bounds(b.orient).to_world(b.pos);
                let mid = I64Vec3::from_array(it.centre);
                let far = (mid - bounds.min).max(bounds.max - mid);
                reach = reach.max(far.as_dvec3().length());
            }
            let known = shapes.iter().position(|s| *s == b.shape);
            b.shape = known.unwrap_or_else(|| {
                shapes.push(b.shape);
                shapes.len() - 1
            }) as u16;
        }
        let name = |s: u16| {
            reg.get(ShapeId(s))
                .map_or_else(String::new, |s| s.name.clone())
        };
        let shapes = shapes.into_iter().map(name).collect();
        Self {
            id: it.id,
            at: it.at,
            reach,
            tended,
            debris,
            turns: it.rotor.is_some(),
            stamp: 0,
            old: false,
            data: bitcode::encode(&Alone { shapes, it }),
        }
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.data.len()
    }

    /// Keep it, as it can't be read.
    pub fn put_aside(&self, saves: &mut dyn Saves) -> std::io::Result<()> {
        saves.set_aside(&format!("unreadable.construct.{}.bin", self.id), &self.data)
    }

    /// All of it, its shapes as `reg` numbers them.
    pub fn read(&self, reg: &ShapeRegistry) -> Result<SavedConstruct, bitcode::Error> {
        let (shapes, it) = if self.old {
            let OldAlone { shapes, it } = bitcode::decode(&self.data)?;
            (shapes, it.into())
        } else {
            let Alone { shapes, it } = bitcode::decode(&self.data)?;
            (shapes, it)
        };
        let mut list = [it];
        migrate(&mut list, &shapes, reg);
        let [it] = list;
        Ok(it)
    }
}

/// The constructs that are saved in files of their own, `constructs.bin`
/// being as given.
pub(crate) fn read_away(saves: &mut Option<Box<dyn Saves>>, others: &SavedConstructs) -> Away {
    let mut all = Vec::new();
    for k in 0..FILES {
        let read = |data: &[u8]| {
            if let Some(rest) = data.strip_prefix(AWAY_MAGIC) {
                return bitcode::decode::<Vec<Stored>>(rest).map_err(|e| e.to_string());
            }
            let rest = data.strip_prefix(AWAY_MAGIC_1);
            let rest = rest.ok_or("it's of another version")?;
            let old: Vec<OldStored> = bitcode::decode(rest).map_err(|e| e.to_string())?;
            Ok(old.into_iter().map(Stored::from).collect())
        };
        let list = read_with(saves, &away_file(k), |s| s.load_away(k), read);
        all.extend(list.unwrap_or_default().into_iter().map(|it| (k, it)));
    }
    Away::read(all, &others.list, &others.left)
}

/// The constructs saved, those of an older form as if they'd been seen to
/// just `now`: it wasn't noted.
pub(crate) fn read_constructs(
    saves: &mut Option<Box<dyn Saves>>,
    reg: &ShapeRegistry,
    now: u64,
) -> SavedConstructs {
    let read = |data: &[u8]| {
        if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC) {
            return bitcode::decode(rest).map_err(|e| e.to_string());
        }
        if let Some(rest) = data.strip_prefix(CONSTRUCTS_MAGIC_2) {
            let old: OldConstructs = bitcode::decode(rest).map_err(|e| e.to_string())?;
            return Ok(SavedConstructs {
                list: old.list.into_iter().map(Stored::from).collect(),
                left: old.left,
                taken: old.taken,
            });
        }
        let Some(rest) = data.strip_prefix(FIRST_CONSTRUCTS_MAGIC) else {
            return Err("it's of another version".into());
        };
        let first: FirstConstructs = bitcode::decode(rest).map_err(|e| e.to_string())?;
        let mut list: Vec<_> = first.list.into_iter().map(SavedConstruct::from).collect();
        migrate(&mut list, &first.shapes, reg);
        Ok(SavedConstructs {
            list: list
                .into_iter()
                .map(|it| Stored::new(it, now, reg))
                .collect(),
            left: Vec::new(),
            taken: first.taken,
        })
    };
    read_with(saves, CONSTRUCTS_FILE, |s| s.load_constructs(), read).unwrap_or_default()
}

/// A turning structure's turntable as saved: where it is, its axis's
/// middle point and direction, how far it has turned and how fast last.
pub(crate) type SavedRotor = ([i64; 3], [i64; 3], u8, f64, f32);

/// `signals.bin`: the light pipes lit, how full each battery is (0 to 1),
/// and what water is in plumbing (steps, `plumb.rs`).
#[derive(Default, bitcode::Encode, bitcode::Decode)]
pub(crate) struct SavedSignals {
    /// Pipes carrying a signal, at what level (percent).
    pub pipes: Vec<([i64; 3], i8)>,
    pub batteries: Vec<([i64; 3], f32)>,
    pub tanks: Vec<([i64; 3], i64)>,
    /// What's waiting where lines open (`plumbing::Mouth`): by where that is
    /// and which way it faces.
    pub mouths: Vec<([i64; 3], u8, i64)>,
}

/// The form of it before plumbing.
#[derive(bitcode::Encode, bitcode::Decode)]
pub(crate) struct SignalsBefore {
    pub pipes: Vec<([i64; 3], i8)>,
    pub batteries: Vec<([i64; 3], f32)>,
}

pub(crate) fn read_signals(saves: &mut Option<Box<dyn Saves>>) -> SavedSignals {
    let read = |data: &[u8]| {
        if let Some(rest) = data.strip_prefix(SIGNALS_MAGIC) {
            return bitcode::decode(rest).map_err(|e| e.to_string());
        }
        let Some(rest) = data.strip_prefix(SIGNALS_BEFORE) else {
            return Err("it's of another version".into());
        };
        let old: SignalsBefore = bitcode::decode(rest).map_err(|e| e.to_string())?;
        Ok(SavedSignals {
            pipes: old.pipes,
            batteries: old.batteries,
            ..Default::default()
        })
    };
    read_with(saves, SIGNALS_FILE, |s| s.load_signals(), read).unwrap_or_default()
}

/// Give the bricks saved in `list` the shapes `reg` has for the names in
/// `shapes`: what's since been retired comes back as what took its place, and
/// what's gone gets none.
pub(crate) fn migrate(list: &mut [SavedConstruct], shapes: &[String], reg: &ShapeRegistry) {
    use brickstead_common::migrate::{Became, brick};
    for b in list.iter_mut().flat_map(|c| &mut c.bricks) {
        let name = shapes.get(b.shape as usize).map_or("", |s| s.as_str());
        match brick(reg, name, brickstead_common::shape::Colour(b.colour)) {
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
        self.look_at_loose();
        self.all_fall();
        if let Some(saves) = &mut self.saves {
            self.away.forget(saves.is_written());
            saves.begin();
        }
        self.save_all();
        if let Some(saves) = &mut self.saves {
            saves.whole();
        }
    }

    /// Save those away and then the others, in that order (`away.rs`): if
    /// any of those can't be, the others have to wait.
    fn save_constructs(&mut self) {
        let Some(saves) = self.saves.as_mut() else {
            return;
        };
        let unsaved = self.away.unsaved;
        for k in (0..FILES).filter(|k| unsaved >> k & 1 == 1) {
            let list: Vec<Stored> = self.away.in_file(k).cloned().collect();
            let mut data = AWAY_MAGIC.to_vec();
            data.extend(bitcode::encode(&list));
            if let Err(err) = saves.save_away(k, &data) {
                log::error!("saving constructs far away: {err}");
                return;
            }
            self.away.unsaved &= !(1 << k);
        }
        if !self.constructs_unsaved {
            return;
        }
        let near = (self.constructs.iter())
            .filter(|c| c.berth.is_none() && c.crumb.is_none())
            .map(|c| c.stored(&self.physics, &self.reg));
        let mut data = CONSTRUCTS_MAGIC.to_vec();
        data.extend(bitcode::encode(&SavedConstructs {
            list: near.collect(),
            left: self.away.left(),
            taken: self.berths.taken(),
        }));
        match saves.save_constructs(&data) {
            Ok(()) => {
                self.constructs_unsaved = false;
                self.away.told();
            }
            Err(err) => log::error!("saving constructs: {err}"),
        }
    }

    fn save_all(&mut self) {
        self.save_mods();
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
        self.save_constructs();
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
                tanks: (self.grid.saved_tanks().into_iter())
                    .map(|(p, a)| (p.to_array(), a))
                    .collect(),
                mouths: self.plumber.saved(),
            };
            let mut data = SIGNALS_MAGIC.to_vec();
            data.extend(bitcode::encode(&saved));
            match saves.save_signals(&data) {
                Ok(()) => self.signals_unsaved = false,
                Err(err) => log::error!("saving signals: {err}"),
            }
        }
        if let Some(saves) = self.saves.as_mut() {
            self.beams.save(saves.as_mut());
            self.breakers.save(saves.as_mut());
            self.hot.save(saves.as_mut());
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
                log::debug!("saved {} sections", batch.len());
                self.unsaved.clear();
            }
            Err(err) => log::error!("saving: {err}"),
        }
    }
}
