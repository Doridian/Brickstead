//! Reads packs as people write them: a folder each, with `pack.toml`, models
//! and sounds (docs/packs.md). What comes of it is checked as a client will
//! (`brickstead_common::pack`).

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Component, Path};

use anyhow::{Context, anyhow, bail, ensure};
use brickstead_common::colour;
use brickstead_common::hub::one_line;
use brickstead_common::lattice::UNITS_PER_STUD;
use brickstead_common::pack::{
    self, BYTES, Bolt, Fires, Hash, Heats, Held, Hits, SOUNDS, Shows, Sounds, TAKES, THINGS, TITLE,
    sound,
};
use lewton::inside_ogg::OggStreamReader;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{Packs, model};
use crate::mods::{Code, MODULE, Right};

/// Most packs in a world.
const PACKS: usize = 16;
/// Largest file that's read.
const LARGEST: u64 = 1 << 20;
/// Most characters told of what's wrong with one.
const WHY: usize = 300;
const STUD: f32 = UNITS_PER_STUD as f32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format: u32,
    #[serde(default)]
    version: String,
    title: String,
    #[serde(default)]
    about: String,
    #[serde(default)]
    sounds: BTreeMap<String, SoundSaid>,
    #[serde(default)]
    held: BTreeMap<String, HeldSaid>,
    #[serde(rename = "mod")]
    code: Option<ModSaid>,
}

/// Code of the pack's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModSaid {
    /// Which version of docs/mods.md it goes by.
    api: u32,
    server: String,
    #[serde(default)]
    rights: Vec<String>,
}

fn full() -> f32 {
    1.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SoundSaid {
    takes: Vec<String>,
    #[serde(default = "full")]
    loud: f32,
    #[serde(default)]
    varies: f32,
    /// Studs.
    heard: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeldSaid {
    title: String,
    model: String,
    hands: u8,
    #[serde(default)]
    recipe: BTreeMap<String, u32>,
    fires: Option<FiresSaid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FiresSaid {
    pace: f32,
    #[serde(default)]
    auto: bool,
    /// Degrees.
    #[serde(default)]
    spread: f32,
    #[serde(default)]
    aimed: f32,
    #[serde(default)]
    kick: f32,
    sound: Option<String>,
    heat: Option<HeatSaid>,
    bolt: BoltSaid,
    hits: HitsSaid,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeatSaid {
    shot: f32,
    cools: f32,
    again: f32,
    sound: Option<String>,
}

/// In studs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoltSaid {
    speed: f32,
    reach: f32,
    long: f32,
    thick: f32,
    colour: String,
    #[serde(default)]
    light: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HitsSaid {
    #[serde(default)]
    players: u8,
    #[serde(default)]
    foes: u8,
    #[serde(default)]
    bricks: f32,
    #[serde(default)]
    pushes: bool,
    shows: ShowsSaid,
    sound: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ShowsSaid {
    None,
    Sparks,
    Burst,
}

pub(super) fn colour_of(name: &str) -> anyhow::Result<u16> {
    let c = colour::by_name(name).filter(|c| pack::is_colour(c.0));
    Ok(c.ok_or_else(|| anyhow!("there's no colour {name:?}"))?.0)
}

/// What's in `file` of the pack in `dir`: one in that folder itself, wherever
/// links go.
fn bytes(dir: &Path, file: &str) -> anyhow::Result<Vec<u8>> {
    bytes_to(dir, file, LARGEST)
}

/// The same, if it's no larger than `most`.
fn bytes_to(dir: &Path, file: &str, most: u64) -> anyhow::Result<Vec<u8>> {
    let plain = |c: Component| matches!(c, Component::Normal(_));
    ensure!(
        !file.is_empty() && Path::new(file).components().all(plain),
        "{file:?} isn't a file of the pack's"
    );
    let path = dir.join(file);
    let real = path.canonicalize().with_context(|| file.to_string())?;
    ensure!(
        real.starts_with(dir.canonicalize()?),
        "{file} is a link out of the pack"
    );
    let size = real.metadata().with_context(|| file.to_string())?;
    ensure!(size.is_file(), "{file} isn't a file");
    ensure!(
        size.len() <= most,
        "{file} is larger than {} kB",
        most >> 10
    );
    std::fs::read(real).with_context(|| file.to_string())
}

/// `file`, which is TOML. (What's wrong with it has the line.)
fn toml_of<T: DeserializeOwned>(dir: &Path, file: &str) -> anyhow::Result<T> {
    let text = String::from_utf8(bytes(dir, file)?).with_context(|| file.to_string())?;
    toml::from_str(&text).map_err(|e| {
        let line = e
            .span()
            .map_or(1, |s| text[..s.start].matches('\n').count() + 1);
        anyhow!("{file}, line {line}: {}", e.message().replace('\n', ", "))
    })
}

/// An Ogg Vorbis file as it's sent.
fn sound_of(ogg: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    let mut reader = OggStreamReader::new(Cursor::new(ogg))?;
    let channels = reader.ident_hdr.audio_channels as usize;
    let rate = reader.ident_hdr.audio_sample_rate as usize;
    ensure!(channels > 0 && (8000..=192_000).contains(&rate), "no sound");
    let mut one: Vec<f32> = Vec::new();
    while let Some(some) = reader.read_dec_packet_itl()? {
        let moments = some.chunks_exact(channels);
        one.extend(moments.map(|m| m.iter().map(|&s| s as f32).sum::<f32>() / channels as f32));
        ensure!(
            one.len() / rate < sound::LONGEST / sound::RATE as usize,
            "longer than {} seconds",
            sound::LONGEST / sound::RATE as usize
        );
    }
    let n = one.len() * sound::RATE as usize / rate;
    let step = rate as f32 / sound::RATE as f32;
    // What's between two moments, over as long as one of ours is.
    let over = (step.ceil() as usize).max(1);
    let at = |t: f32| {
        let (i, k) = (t as usize, t.fract());
        let s = |i: usize| one.get(i).copied().unwrap_or(0.0);
        s(i) * (1.0 - k) + s(i + 1) * k
    };
    let samples: Vec<i16> = (0..n)
        .map(|i| {
            let all = (0..over).map(|j| at((i as f32 + j as f32 / over as f32) * step));
            (all.sum::<f32>() / over as f32) as i16
        })
        .collect();
    let file = sound::pack(&samples);
    ensure!(sound::unpack(&file).is_some(), "there's nothing in it");
    Ok(file)
}

/// A pack being read.
struct Reading<'a> {
    dir: &'a Path,
    out: &'a mut Packs,
    sounds: BTreeMap<String, Sounds>,
}

impl Reading<'_> {
    fn keep(&mut self, file: Vec<u8>) -> Hash {
        let hash = pack::hash(&file);
        self.out.files.insert(hash, file.into());
        hash
    }

    fn sound(&self, name: &Option<String>) -> anyhow::Result<Option<Sounds>> {
        let Some(name) = name else {
            return Ok(None);
        };
        let found = self.sounds.get(name).cloned();
        found
            .ok_or_else(|| anyhow!("there's no sound {name:?}"))
            .map(Some)
    }

    fn fires(&self, f: FiresSaid) -> anyhow::Result<Fires> {
        let heat = match f.heat {
            None => None,
            Some(h) => Some(Heats {
                shot: h.shot,
                cools: h.cools,
                again: h.again,
                sound: self.sound(&h.sound)?,
            }),
        };
        Ok(Fires {
            pace: f.pace,
            auto: f.auto,
            spread: f.spread.to_radians(),
            aimed: f.aimed.to_radians(),
            kick: f.kick.to_radians(),
            sound: self.sound(&f.sound)?,
            heat,
            bolt: Bolt {
                speed: f.bolt.speed * STUD,
                reach: f.bolt.reach * STUD,
                long: f.bolt.long * STUD,
                thick: f.bolt.thick * STUD,
                colour: colour_of(&f.bolt.colour)?,
                light: f.bolt.light * STUD,
            },
            hits: Hits {
                players: f.hits.players,
                foes: f.hits.foes,
                bricks: f.hits.bricks,
                pushes: f.hits.pushes,
                shows: match f.hits.shows {
                    ShowsSaid::None => Shows::Nothing,
                    ShowsSaid::Sparks => Shows::Sparks,
                    ShowsSaid::Burst => Shows::Burst,
                },
                sound: self.sound(&f.hits.sound)?,
            },
        })
    }

    fn held(&mut self, name: String, h: HeldSaid) -> anyhow::Result<Held> {
        let said: model::Said = toml_of(self.dir, &h.model)?;
        let made = said.made().with_context(|| h.model.clone())?;
        ensure!(
            (1..=2).contains(&h.hands) && (h.hands == 2) == made.grips.fore.is_some(),
            "a thing for two hands has a `fore` in its model, and one for one hasn't"
        );
        let recipe = (h.recipe.iter()).map(|(c, n)| Ok((colour_of(c)?, *n)));
        let held = Held {
            name,
            title: h.title,
            recipe: recipe.collect::<anyhow::Result<_>>()?,
            boxes: made.boxes,
            model: self.keep(brickstead_common::pack::model::file(&made.faces)),
            grips: made.grips,
            fires: h.fires.map(|f| self.fires(f)).transpose()?,
        };
        held.check().map_err(|e| anyhow!(e))?;
        Ok(held)
    }
}

/// The code of the pack called `name`. (Whether it makes sense is found as it's
/// put to work, on a thread of its own.)
fn code(dir: &Path, name: &str, version: &str, said: ModSaid) -> anyhow::Result<Code> {
    ensure!(said.api == 1, "its api is {}: this has 1", said.api);
    ensure!(
        !crate::help::is_taken(name),
        "a pack with a mod can't be called {name}: that's a command, or looks like the game's"
    );
    let right = |r: &String| Right::by_name(r).ok_or_else(|| anyhow!("there's no right {r:?}"));
    let mut rights: Vec<Right> = said.rights.iter().map(right).collect::<Result<_, _>>()?;
    rights.sort();
    rights.dedup();
    let wasm = bytes_to(dir, &said.server, MODULE as u64)?;
    Ok(Code {
        pack: name.into(),
        version: version.into(),
        of: pack::hash(&wasm),
        wasm: wasm.into(),
        rights,
    })
}

/// Add the pack in `dir` to `out`.
fn pack(dir: &Path, name: &str, out: &mut Packs) -> anyhow::Result<()> {
    ensure!(
        pack::is_name(name),
        "a pack's folder is called by 1 to 24 of a-z, 0-9 and _"
    );
    let m: Manifest = toml_of(dir, "pack.toml")?;
    ensure!(m.format == 1, "its format is {}: this is for 1", m.format);
    let mut r = Reading {
        dir,
        out,
        sounds: BTreeMap::new(),
    };
    // (All that's read or made is counted first.)
    ensure!(m.sounds.len() <= SOUNDS, "it has more than {SOUNDS} sounds");
    ensure!(m.held.len() <= THINGS, "it has more than {THINGS} things");
    let mut read: BTreeMap<String, Hash> = BTreeMap::new();
    for (name, s) in m.sounds {
        ensure!(
            (1..=TAKES).contains(&s.takes.len()),
            "{name:?} needs 1 to {TAKES} takes"
        );
        let mut takes = Vec::new();
        for t in s.takes {
            let known = read.get(&t).copied();
            let take = match known {
                Some(take) => take,
                None => r.keep(sound_of(bytes(dir, &t)?).with_context(|| t.clone())?),
            };
            takes.push(take);
            read.insert(t, take);
        }
        let sounds = Sounds {
            takes,
            loud: s.loud,
            varies: s.varies,
            heard: s.heard * STUD,
        };
        sounds.check(&format!("{name:?}")).map_err(|e| anyhow!(e))?;
        r.sounds.insert(name, sounds);
    }
    let mut names = Vec::new();
    for (thing, h) in m.held {
        let full = format!("{name}:{thing}");
        let held = r.held(full, h).with_context(|| thing.clone())?;
        names.push(held.title.clone());
        r.out.things.push(held);
    }
    let version = one_line(&m.version, 16);
    if let Some(said) = m.code {
        let code = code(dir, name, &version, said).context("its mod")?;
        for (sound, s) in &r.sounds {
            let named = (format!("{name}:{sound}"), s.clone());
            r.out.sounds.push(named);
        }
        r.out.mods.push(code);
        names.push("a mod".into());
    }
    let (title, about) = (one_line(&m.title, TITLE), one_line(&m.about, 120));
    let about = if about.is_empty() {
        title
    } else {
        format!("{title}: {about}")
    };
    (r.out.about).push(format!(
        "{name} {version} ({about}), with {}",
        names.join(", ")
    ));
    Ok(())
}

impl Packs {
    /// Those in folder `dir`, by name. One with a mistake is left out, whole.
    pub fn read(dir: &Path) -> Self {
        let mut out = Self::default();
        let mut all: Vec<_> = match std::fs::read_dir(dir) {
            Ok(all) => all
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return out,
            Err(e) => {
                let why = format!("{}: {e}", dir.display());
                out.wrong.push(one_line(&why, WHY));
                return out;
            }
        };
        all.sort();
        if all.len() > PACKS {
            let more = all.len() - PACKS;
            (out.wrong).push(format!(
                "there are {more} more than the {PACKS} that may be"
            ));
        }
        for at in all.iter().take(PACKS) {
            let name = at.file_name().unwrap_or_default().to_string_lossy();
            let mut with = out.clone();
            match pack(at, &name, &mut with).and_then(|()| with.fits()) {
                Ok(()) => out = with,
                // (It has words of the pack's, which may be anything.)
                Err(e) => out.wrong.push(one_line(&format!("{name}: {e:#}"), WHY)),
            }
        }
        out
    }

    /// Whether clients will take them.
    fn fits(&mut self) -> anyhow::Result<()> {
        pack::checked(&self.things).map_err(|e| anyhow!(e))?;
        let sounds: Vec<Sounds> = self.sounds.iter().map(|s| s.1.clone()).collect();
        pack::checked_sounds(&sounds).map_err(|e| anyhow!(e))?;
        // (Takes that nothing makes needn't be sent.)
        let used: std::collections::HashSet<Hash> = (self.things.iter().flat_map(Held::files))
            .chain(self.sounds.iter().flat_map(|s| s.1.takes.iter().copied()))
            .collect();
        self.files.retain(|h, _| used.contains(h));
        let bytes: usize = self.files.values().map(|f| f.len()).sum();
        if bytes > BYTES {
            bail!(
                "all packs together come to {} kB, over {}",
                bytes >> 10,
                BYTES >> 10
            );
        }
        Ok(())
    }
}
