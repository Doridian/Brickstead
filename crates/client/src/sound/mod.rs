//! Sounds: short recordings (`crates/client/sounds`, made by
//! `tools/sounds.py`), several takes of each, so that repeats don't sound
//! mechanical; each is played a little higher or lower too. (Not the chat's
//! and the menus': those are one take, always the same.)
//!
//! What goes on and on (rain, crickets, the sea) is some twenty seconds in
//! stereo that join up end to start ([`Ambience`]), played round and round,
//! only louder or softer as things go.
//!
//! They're Ogg Vorbis, unpacked on another thread when first wanted, and
//! kept. Natively they're mixed into a cpal output stream; in the browser
//! WebAudio does that, on a thread of its own, however busy the page is.
//! With no audio device the game carries on silently.

mod ears;
mod kinds;
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
mod output;
mod unpack;

use std::collections::{HashMap, HashSet, VecDeque};

use brickstead_common::pack::{Hash, Sounds, sound};
use glam::DVec3;
use web_time::{Duration, Instant};

use ears::Ears;
use kinds::{AMBIENCES, File};
pub use kinds::{Ambience, BARK_EVERY, Ground, Mix, Sound};
use output::Output;
use unpack::{Clip, Unpacker};

/// How long a change of loudness takes, in seconds.
const EASE: f32 = 0.6;
/// Ambiences not heard for this long are forgotten: they're a few MB each.
const FORGET: Duration = Duration::from_secs(60);
/// How long a frame may spend handing what's unpacked to the output: in the
/// browser that copies it, some milliseconds for a whole ambience.
const HANDING: Duration = Duration::from_millis(1);
/// A sound that couldn't be played for this long isn't any more.
const LATE: Duration = Duration::from_millis(400);

/// Overall loudness.
const OVERALL: f32 = 0.5;
/// At most this many sounds play at once, and wait to be unpacked; more are
/// dropped.
const MAX_VOICES: usize = 32;

/// A small xorshift generator.
pub struct Rng(u64);

impl Default for Rng {
    fn default() -> Self {
        Self(0x2545_f491_4f6c_dd1d)
    }
}

impl Rng {
    /// A number in 0..1.
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// How to play a sound.
#[derive(Clone, Copy, Debug)]
struct Voice {
    volume: f32,
    /// How much faster than recorded.
    pitch: f32,
    /// Where it's made, if that's anywhere.
    from: Option<DVec3>,
    /// Seconds from now.
    delay: f32,
    /// To begin just as long after it's asked for as any other, for what's
    /// heard as a rhythm, though that's a little later than could be.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(dead_code, reason = "a browser starts them on time")
    )]
    steady: bool,
    /// Heard from outdoors (`Audio::muffle`).
    outside: bool,
}

/// `v` as it is up to 0.8, and pressed together from there to 1, so that
/// much at once is only loud and doesn't rattle.
fn pressed(v: f32) -> f32 {
    const FREE: f32 = 0.8;
    let over = (v.abs() - FREE).max(0.0) / (1.0 - FREE);
    v.clamp(-FREE, FREE) + v.signum() * (1.0 - FREE) * over.tanh()
}

/// The highest pitch (Hz) that comes through from outdoors when one's `much`
/// (0 to 1) shut in: walls let through the low ones.
fn cutoff(much: f32) -> f32 {
    const SHUT: f32 = 420.0;
    ears::OPEN * (SHUT / ears::OPEN).powf(much.clamp(0.0, 1.0))
}

/// What a clip is known by: where its file's name is, or its sound for the
/// menus'.
type Key = usize;

fn key(file: File) -> Key {
    file.name.as_ptr() as usize
}

/// One of `n` takes: any but those that were played just before (`last`), or
/// a pack of wolves howls the same howl twice.
fn another(rng: &mut Rng, last: &mut VecDeque<usize>, n: usize) -> usize {
    last.truncate(n / 2);
    let nth = (rng.next() * (n - last.len()) as f32) as usize;
    let mut fresh = (0..n).filter(|k| !last.contains(k));
    let take = fresh.nth(nth).unwrap_or(0);
    last.push_front(take);
    take
}

/// Plays sounds, if there's anywhere to play them.
pub struct Audio {
    out: Option<Output>,
    rng: Rng,
    pub muted: bool,
    /// Loudness of everything, and of the weather and nature among it (1
    /// is normal).
    pub volume: f32,
    pub weather: f32,
    /// How muffled what's outdoors is, 0 to 1.
    muffled: f32,
    ears: Ears,
    /// What's being unpacked, and what's to be played once it is.
    unpacker: Unpacker,
    unpacking: HashSet<Key>,
    waiting: Vec<(Key, Voice, Instant)>,
    /// The takes last played of each sound (by its first).
    last: HashMap<Key, VecDeque<usize>>,
    /// Packs' sounds, each known by how far down from the top its key is.
    given: Vec<Hash>,
    /// How loud each ambience is to be, whether it's going, and when it
    /// was last heard.
    wanted: Mix,
    going: [bool; AMBIENCES],
    heard: [Option<Instant>; AMBIENCES],
}

impl Audio {
    pub fn new(muted: bool) -> Self {
        // (Tests are silent.)
        let out = (!cfg!(test)).then(Output::open).flatten();
        if out.is_none() {
            log::warn!("no audio output: playing silently");
        }
        let mut audio = Self {
            out,
            rng: Rng::default(),
            muted,
            volume: 1.0,
            weather: 1.0,
            muffled: 0.0,
            ears: Ears {
                at: DVec3::ZERO,
                yaw: 0.0,
            },
            unpacker: Unpacker::new(),
            unpacking: HashSet::new(),
            waiting: Vec::new(),
            last: HashMap::new(),
            given: Vec::new(),
            wanted: [0.0; AMBIENCES],
            going: [false; AMBIENCES],
            heard: [None; AMBIENCES],
        };
        if audio.out.is_some() {
            // What's heard first, and mustn't come late.
            for sound in [Sound::Place { size: 0.0 }, Sound::Break { size: 0.0 }] {
                for &file in sound.takes() {
                    audio.unpacking.insert(key(file));
                    audio.unpacker.ask(file, false);
                }
            }
        }
        audio
    }

    /// Where the player hears from: their eyes, turned by `yaw`. Called each
    /// frame, and goes for what's playing, too.
    pub fn hear_from(&mut self, at: DVec3, yaw: f64) {
        self.ears = Ears { at, yaw };
        if let Some(out) = &mut self.out {
            out.hear_from(&self.ears);
        }
    }

    /// Have what's outdoors sound as from indoors, by how `much` (0 to 1)
    /// the player's shut in. Called each frame.
    pub fn muffle(&mut self, much: f32) {
        if (much - self.muffled).abs() > 0.004 {
            self.muffled = much;
            if let Some(out) = &mut self.out {
                out.muffle(cutoff(much));
            }
        }
    }

    /// Have each ambience go on at these volumes (1 is normal), easing over
    /// to them. Called each frame.
    pub fn ambience(&mut self, volumes: Mix) {
        self.take_unpacked();
        let loud = if self.muted {
            0.0
        } else {
            self.volume * self.weather
        };
        let Some(out) = &mut self.out else {
            return;
        };
        if !out.ready() {
            return;
        }
        let volumes = volumes.map(|v| v * loud * OVERALL);
        let now = Instant::now();
        for (i, what) in Ambience::ALL.into_iter().enumerate() {
            let file = what.file();
            if volumes[i] > 0.0 {
                self.heard[i] = Some(now);
                if self.going[i] {
                    continue;
                }
                if out.has(key(file)) {
                    self.going[i] = true;
                    out.start(i, key(file));
                    out.set_ambience(self.wanted);
                } else if self.unpacking.insert(key(file)) {
                    self.unpacker.ask(file, false);
                }
            } else if self.going[i] && self.heard[i].is_some_and(|t| now - t > FORGET) {
                self.going[i] = false;
                out.stop(i, key(file));
            }
        }
        if volumes != self.wanted {
            self.wanted = volumes;
            out.set_ambience(volumes);
        }
    }

    /// Hand what's been unpacked to the output, and play what waited for it.
    fn take_unpacked(&mut self) {
        let Some(out) = self.out.as_mut().filter(|o| o.ready()) else {
            return;
        };
        let start = Instant::now();
        while start.elapsed() < HANDING
            && let Ok((k, clip)) = self.unpacker.done.try_recv()
        {
            out.load(k, clip);
        }
        out.load_more(start + HANDING);
        self.unpacking.retain(|&k| !out.has(k));
        self.waiting.retain(|&(k, voice, asked)| {
            if out.has(k) {
                // (Late thunder is still thunder.)
                out.play(k, voice, &self.ears);
                return false;
            }
            asked.elapsed() < LATE
        });
    }

    /// Play `sound` at `volume` (1 is normal).
    pub fn play(&mut self, sound: Sound, volume: f32) {
        self.play_from(sound, volume, None, None);
    }

    /// Play `sound` at `volume`, however far off, from the side `at` is on.
    pub fn play_towards(&mut self, sound: Sound, volume: f32, at: DVec3) {
        self.play_from(sound, volume, Some(at), None);
    }

    /// Play `sound`, made at `at`.
    pub fn play_at(&mut self, sound: Sound, at: DVec3) {
        let far = at.distance(self.ears.at);
        let volume = 1.0 / (1.0 + (far / sound.reach()).powi(2));
        if volume > 0.04 {
            self.play_towards(sound, volume as f32, at);
        }
    }

    /// Play one of a pack's `sounds`, whose files `files` has: made at `at`, or
    /// else by the player.
    pub fn play_given(&mut self, sounds: &Sounds, files: &crate::packs::Files, at: Option<DVec3>) {
        let far = at.map_or(0.0, |at| at.distance(self.ears.at));
        let volume = 1.0 / (1.0 + (far / sounds.heard as f64).powi(2)) as f32;
        if self.muted || volume <= 0.04 || sounds.takes.is_empty() {
            return;
        }
        let Some(out) = self.out.as_mut().filter(|o| o.ready() && o.hears()) else {
            return;
        };
        let of = |known: &mut Vec<Hash>, h: &Hash| {
            let k = known.iter().position(|o| o == h).unwrap_or_else(|| {
                known.push(*h);
                known.len() - 1
            });
            // (Nowhere the game's own have theirs.)
            usize::MAX - k
        };
        let first = of(&mut self.given, &sounds.takes[0]);
        let last = self.last.entry(first).or_default();
        let take = &sounds.takes[another(&mut self.rng, last, sounds.takes.len())];
        let key = of(&mut self.given, take);
        if !out.has(key) {
            let Some(samples) = files.get(take).and_then(|f| sound::unpack(f)) else {
                return;
            };
            let clip = Clip {
                channels: 1,
                rate: sound::RATE as f32,
                samples,
            };
            out.load(key, clip);
        }
        let voice = Voice {
            volume: volume * sounds.loud * self.volume * OVERALL,
            pitch: 1.0 + sounds.varies * (2.0 * self.rng.next() - 1.0),
            from: at,
            delay: 0.0,
            steady: false,
            outside: false,
        };
        match out.has(key) {
            true => out.play(key, voice, &self.ears),
            false => self.waiting.push((key, voice, Instant::now())),
        }
    }

    /// The packs are others: forget what theirs sounded like.
    pub fn forget_given(&mut self) {
        for k in 0..self.given.len() {
            self.last.remove(&(usize::MAX - k));
            if let Some(out) = &mut self.out {
                out.forget(usize::MAX - k);
            }
        }
        self.given.clear();
        self.waiting.retain(|w| w.0 < usize::MAX - (1 << 16));
    }

    /// Play `sound`, one of a quick row of them, `delay` seconds from now.
    pub fn play_in_row(&mut self, sound: Sound, delay: f32) {
        self.play_from(sound, 1.0, None, Some(delay));
    }

    fn play_from(&mut self, sound: Sound, volume: f32, from: Option<DVec3>, row: Option<f32>) {
        if self.muted || volume <= 0.0 {
            return;
        }
        let Some(out) = &mut self.out else {
            return;
        };
        if !out.hears() {
            return;
        }
        let (level, varies) = sound.level();
        let wild = if sound.wild() { self.weather } else { 1.0 };
        let mut voice = Voice {
            volume: volume * level * wild * self.volume * OVERALL,
            pitch: 1.0,
            from,
            delay: 0.0,
            steady: row.is_some(),
            outside: sound.outside(),
        };
        let takes = sound.takes();
        let Some(&first) = takes.first() else {
            return;
        };
        let size = match sound {
            Sound::Place { size } | Sound::Break { size } => 1.15 - 0.4 * size.clamp(0.0, 1.0),
            _ => 1.0,
        };
        let yaps = if sound == Sound::Bark { 3 } else { 1 };
        for k in 0..yaps {
            let last = self.last.entry(key(first)).or_default();
            let file = takes[another(&mut self.rng, last, takes.len())];
            voice.pitch = size * (1.0 + varies * (2.0 * self.rng.next() - 1.0));
            voice.delay = row.unwrap_or((k as f64 * BARK_EVERY) as f32);
            if let Some(out) = self.out.as_mut().filter(|o| o.has(key(file))) {
                out.play(key(file), voice, &self.ears);
                continue;
            }
            if self.waiting.len() < MAX_VOICES {
                self.waiting.push((key(file), voice, Instant::now()));
            }
            if self.unpacking.insert(key(file)) {
                self.unpacker.ask(file, true);
            } else {
                self.unpacker.hurry(file);
            }
        }
    }

    /// Browsers start audio paused until the player does something, and may
    /// pause it again (for a call, say): call this from every click and key
    /// press.
    #[cfg(target_arch = "wasm32")]
    pub fn wake(&mut self) {
        if let Some(out) = &mut self.out {
            out.wake();
        }
    }

    /// The page is out of sight (`hidden`), or back. The game stands still
    /// meanwhile, and would leave the rain going as it last was.
    #[cfg(target_arch = "wasm32")]
    pub fn hide(&mut self, hidden: bool) {
        if let Some(out) = &mut self.out {
            out.hide(hidden);
        }
    }
}

#[cfg(test)]
mod tests;
