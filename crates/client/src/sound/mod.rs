//! Sounds: short recordings (`crates/client/sounds`, made by
//! `tools/sounds.py`), several takes of each, so that repeats don't sound
//! mechanical; each is played a little higher or lower too. Only the menus'
//! ticks are synthesised.
//!
//! What goes on and on (rain, crickets, the sea) is some twenty seconds in
//! stereo that join up end to start ([`Ambience`]), played round and round,
//! only louder or softer as things go.
//!
//! They're Ogg Vorbis, unpacked on another thread when first wanted, and
//! kept. Natively they're mixed into a cpal output stream; in the browser
//! WebAudio does that, on a thread of its own, however busy the page is.
//! With no audio device the game carries on silently.

mod kinds;
#[cfg_attr(target_arch = "wasm32", path = "web.rs")]
#[cfg_attr(not(target_arch = "wasm32"), path = "native.rs")]
mod output;
mod unpack;

use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;

use glam::DVec3;
use web_time::{Duration, Instant};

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
/// At most this many sounds play at once (natively); more are dropped.
#[cfg(not(target_arch = "wasm32"))]
const MAX_VOICES: usize = 32;

/// The chat's and the menus' sounds, at [`UI_RATE`].
fn synth(sound: Sound) -> Vec<i16> {
    let mut out = Vec::new();
    let mut add = |start: f32, len: f32, f: &dyn Fn(f32) -> f32| {
        let (start, len) = ((start * UI_RATE) as usize, (len * UI_RATE) as usize);
        out.resize(out.len().max(start + len), 0.0f32);
        for i in 0..len {
            out[start + i] += f(i as f32 / UI_RATE);
        }
    };
    if sound == Sound::Chat {
        // Two plain tones with soft ends.
        for (start, freq, len, amp) in [(0.0, 880.0, 0.07, 0.12), (0.07, 1320.0, 0.09, 0.10)] {
            add(start, len, &|t| {
                amp * (std::f32::consts::PI * t / len).sin() * (TAU * freq * t).sin()
            });
        }
    } else {
        add(0.0, 0.028, &|t| {
            0.12 * (-t / 0.004).exp() * (TAU * 3200.0 * t).sin()
        });
    }
    out.into_iter().map(|v| (v * 32767.0) as i16).collect()
}

const UI_RATE: f32 = 44_100.0;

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
    /// From -1, all to the left, to 1.
    pan: f32,
    /// Seconds from now.
    delay: f32,
    /// Heard from outdoors (`Audio::muffle`).
    outside: bool,
}

impl Voice {
    /// How loud it is left and right: as loud as ever on the side it's
    /// on, and softer on the other.
    fn sides(&self) -> [f32; 2] {
        [-self.pan, self.pan].map(|pan| self.volume * (1.0 + pan).clamp(0.0, 1.0))
    }
}

/// The highest pitch (Hz) that comes through from outdoors when one's `much`
/// (0 to 1) shut in: walls let through the low ones.
fn cutoff(much: f32) -> f32 {
    const OPEN: f32 = 18_000.0;
    const SHUT: f32 = 420.0;
    OPEN * (SHUT / OPEN).powf(much.clamp(0.0, 1.0))
}

/// What a clip is known by: where its file's name is, or its sound for the
/// menus'.
type Key = usize;

fn key(file: File) -> Key {
    file.name.as_ptr() as usize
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
    /// Where the player's ears are, and which way is right.
    ear: (DVec3, DVec3),
    /// What's being unpacked, and what's to be played once it is.
    unpacker: Unpacker,
    unpacking: HashSet<Key>,
    waiting: Vec<(Key, Voice, Instant)>,
    /// The last take played of each sound (by its first).
    last: HashMap<Key, usize>,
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
            ear: (DVec3::ZERO, DVec3::X),
            unpacker: Unpacker::new(),
            unpacking: HashSet::new(),
            waiting: Vec::new(),
            last: HashMap::new(),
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

    /// Where the player hears from: their eyes, turned by `yaw`.
    pub fn hear_from(&mut self, at: DVec3, yaw: f64) {
        self.ear = (at, DVec3::new(yaw.cos(), 0.0, -yaw.sin()));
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
                out.play(k, voice);
                return false;
            }
            asked.elapsed() < LATE
        });
    }

    /// Play `sound` at `volume` (1 is normal).
    pub fn play(&mut self, sound: Sound, volume: f32) {
        self.play_panned(sound, volume, 0.0);
    }

    /// Which side `at` is on, from -1 to 1.
    fn side(&self, at: DVec3) -> f32 {
        let (ear, right) = self.ear;
        let off = at - ear;
        // (Right by the ear it's on neither.)
        0.8 * (off.dot(right) / off.length().max(60.0)) as f32
    }

    /// Play `sound` at `volume`, however far off, from the side `at` is on.
    pub fn play_towards(&mut self, sound: Sound, volume: f32, at: DVec3) {
        self.play_panned(sound, volume, self.side(at));
    }

    /// Play `sound`, made at `at`.
    pub fn play_at(&mut self, sound: Sound, at: DVec3) {
        let far = at.distance(self.ear.0);
        let volume = 1.0 / (1.0 + (far / sound.reach()).powi(2));
        if volume > 0.04 {
            self.play_towards(sound, volume as f32, at);
        }
    }

    /// Play `sound` from the left (`pan` -1) to the right (1).
    pub fn play_panned(&mut self, sound: Sound, volume: f32, pan: f32) {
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
            pan,
            delay: 0.0,
            outside: sound.outside(),
        };
        let takes = sound.takes();
        let Some(&first) = takes.first() else {
            // One of the menus'.
            let k = 1 + (sound == Sound::Chat) as Key;
            if !out.has(k) {
                let clip = Clip {
                    channels: 1,
                    rate: UI_RATE,
                    samples: synth(sound),
                };
                out.load(k, clip);
            }
            out.play(k, voice);
            return;
        };
        let size = match sound {
            Sound::Place { size } | Sound::Break { size } => 1.15 - 0.4 * size.clamp(0.0, 1.0),
            _ => 1.0,
        };
        let yaps = if sound == Sound::Bark { 3 } else { 1 };
        for k in 0..yaps {
            // Any but the last one.
            let last = self.last.entry(key(first)).or_insert(0);
            let on = 1 + (self.rng.next() * (takes.len() - 1) as f32) as usize;
            *last = (*last + on) % takes.len();
            let file = takes[*last];
            voice.pitch = size * (1.0 + varies * (2.0 * self.rng.next() - 1.0));
            voice.delay = (k as f64 * BARK_EVERY) as f32;
            if let Some(out) = self.out.as_mut().filter(|o| o.has(key(file))) {
                out.play(key(file), voice);
                continue;
            }
            self.waiting.push((key(file), voice, Instant::now()));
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
