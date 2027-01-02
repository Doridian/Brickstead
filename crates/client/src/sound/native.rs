//! Mixed into a cpal stream.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use glam::DVec3;
use web_time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::ears::{Ears, Heard, LATER, OPEN};
use super::{AMBIENCES, Ambience, Clip, EASE, Key, MAX_VOICES, Mix, Voice};

/// How fast an ear comes to hear a sound as it's to (a share of the way in a
/// second): so that turning round doesn't crackle.
const TURNS: f32 = 60.0;

/// A clip on its way through the speakers.
pub(super) struct Running {
    clip: Arc<Clip>,
    /// How far through, in the clip's own moments, and how many of
    /// them go by in one of the device's. (Less than 0: not yet.)
    at: f64,
    step: f64,
    volume: f32,
    from: Option<DVec3>,
    ears: [Ear; 2],
    /// The device's moments in a second.
    rate: f32,
    outside: bool,
}

/// How the left or the right one hears it.
struct Ear {
    gain: f32,
    /// How many of the clip's moments later.
    later: f32,
    /// How much of the way to the sound what's heard goes in a moment, twice
    /// over, and where it is.
    through: f32,
    past: [f32; 2],
    /// What the first three are on their way to.
    to: [f32; 3],
}

impl Running {
    pub(super) fn new(clip: Arc<Clip>, rate: f32, voice: Voice, ears: &Ears) -> Self {
        let step = (clip.rate / rate) as f64;
        let ears = ears.hear(voice.from).map(|heard| {
            let to = Self::aim(&clip, rate, heard);
            Ear {
                gain: to[0],
                later: to[1],
                through: to[2],
                past: [0.0; 2],
                to,
            }
        });
        Self {
            at: -(voice.delay * clip.rate) as f64,
            step: step * voice.pitch as f64,
            volume: voice.volume,
            from: voice.from,
            ears,
            rate,
            outside: voice.outside,
            clip,
        }
    }

    fn aim(clip: &Clip, rate: f32, heard: Heard) -> [f32; 3] {
        let through = if heard.hz < OPEN {
            1.0 - (-std::f32::consts::TAU * heard.hz / rate).exp()
        } else {
            1.0
        };
        [heard.gain, heard.later * clip.rate, through]
    }

    /// The player's moved or turned.
    pub(super) fn hear_from(&mut self, ears: &Ears) {
        if self.from.is_some() {
            for (ear, heard) in self.ears.iter_mut().zip(ears.hear(self.from)) {
                ear.to = Self::aim(&self.clip, self.rate, heard);
            }
        }
    }

    fn moments(&self) -> usize {
        self.clip.samples.len() / self.clip.channels
    }

    pub(super) fn done(&self) -> bool {
        // (The later ear's to hear the end, too.)
        self.at >= self.moments() as f64 + (LATER * self.clip.rate) as f64
    }

    /// The next moment, left and right; round and round if it's to.
    pub(super) fn next(&mut self, round: bool) -> [f32; 2] {
        let at = self.at;
        self.at += self.step;
        let n = self.moments();
        if at < 0.0 || n == 0 {
            return [0.0; 2];
        }
        if round && self.at >= n as f64 {
            self.at -= n as f64;
        }
        let channels = self.clip.channels;
        let sample = |i: usize, c: usize| {
            let i = if round { i % n } else { i };
            let s = self.clip.samples.get(i * channels + c.min(channels - 1));
            s.map_or(0.0, |&s| s as f32 / 32768.0)
        };
        let (ease, volume) = ((TURNS / self.rate).min(1.0), self.volume);
        let mut c = 0;
        self.ears.each_mut().map(|ear| {
            let [gain, later, through] = ear.to;
            ear.gain += (gain - ear.gain) * ease;
            ear.later += (later - ear.later) * ease;
            ear.through += (through - ear.through) * ease;
            let at = at - ear.later as f64;
            let mut v = 0.0;
            if at >= 0.0 {
                let (i, k) = (at as usize, at.fract() as f32);
                v = sample(i, c) * (1.0 - k) + sample(i + 1, c) * k;
            }
            for past in &mut ear.past {
                *past += (v - *past) * ear.through;
                v = *past;
            }
            c += 1;
            v * ear.gain * volume
        })
    }
}

/// What's playing.
#[derive(Default)]
pub(super) struct Playing {
    pub(super) voices: Vec<Running>,
    /// When the device last asked for a buffer's worth. What's played starts
    /// with the next one, up to 21 ms on.
    asked: Option<Instant>,
    rounds: [Option<Running>; AMBIENCES],
    volume: Mix,
    wanted: Mix,
    /// How much of the way to what's outdoors its muffled sound goes in
    /// a moment (0, as at first, for not muffled), and where it is:
    /// twice over, left and right.
    pub(super) through: f32,
    muffled: [[f32; 2]; 2],
}

impl Playing {
    /// The next moment, left and right. `ease`: how far a volume may
    /// move in it.
    pub(super) fn next(&mut self, ease: f32) -> [f32; 2] {
        // What's indoors, and outdoors.
        let mut out = [[0.0; 2]; 2];
        let mut add = |outside: bool, v: f32, [l, r]: [f32; 2]| {
            let to: &mut [f32; 2] = &mut out[outside as usize];
            *to = [to[0] + v * l, to[1] + v * r];
        };
        for v in &mut self.voices {
            add(v.outside, 1.0, v.next(false));
        }
        for (i, round) in self.rounds.iter_mut().enumerate() {
            let Some(round) = round else {
                continue;
            };
            let v = &mut self.volume[i];
            *v += (self.wanted[i] - *v).clamp(-ease, ease);
            if *v > 0.0 {
                add(round.outside, *v, round.next(true));
            }
        }
        let [near, mut far] = out;
        if self.through > 0.0 {
            for past in &mut self.muffled {
                for (past, far) in past.iter_mut().zip(&mut far) {
                    *past += (*far - *past) * self.through;
                    *far = *past;
                }
            }
        }
        [near[0] + far[0], near[1] + far[1]].map(pressed)
    }
}

/// `v` as it is up to 0.8, and pressed together from there to 1, so that
/// much at once is only loud and doesn't rattle.
fn pressed(v: f32) -> f32 {
    const FREE: f32 = 0.8;
    let over = (v.abs() - FREE).max(0.0) / (1.0 - FREE);
    v.clamp(-FREE, FREE) + v.signum() * (1.0 - FREE) * over.tanh()
}

type Voices = Arc<Mutex<Playing>>;

/// Frames per audio buffer asked for.
const BUFFER_FRAMES: u32 = 1024;

pub struct Output {
    voices: Voices,
    clips: HashMap<Key, Arc<Clip>>,
    rate: f32,
    _stream: cpal::Stream,
}

impl Output {
    pub fn open() -> Option<Self> {
        let device = cpal::default_host().default_output_device()?;
        let config = device
            .default_output_config()
            .map_err(|e| log::warn!("audio config: {e}"))
            .ok()?;
        let format = config.sample_format();
        // A roomier buffer than ALSA's default (about 20 ms), so busy
        // frames (terrain loading) don't starve it.
        let buffer = match *config.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                cpal::BufferSize::Fixed(BUFFER_FRAMES.clamp(min, max))
            }
            cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Default,
        };
        log::info!(
            "audio: {} Hz, {} channels, {format:?}",
            config.sample_rate(),
            config.channels()
        );
        let mut config: cpal::StreamConfig = config.into();
        config.buffer_size = buffer;
        let channels = config.channels as usize;
        let voices = Voices::default();
        let ease = 1.0 / (EASE * config.sample_rate as f32);
        let mix = {
            let voices = voices.clone();
            // Calls back with each frame's channel and its sample.
            move |frames: usize, out: &mut dyn FnMut(usize, f32)| {
                let mut playing = voices.lock().unwrap();
                playing.asked = Some(Instant::now());
                for f in 0..frames {
                    let [l, r] = playing.next(ease);
                    for c in 0..channels {
                        // (Any past the first two get both.)
                        let v = match (channels, c) {
                            (1, _) | (_, 2..) => 0.5 * (l + r),
                            (_, 0) => l,
                            _ => r,
                        };
                        out(f * channels + c, v);
                    }
                }
                playing.voices.retain(|v| !v.done());
            }
        };
        // A glitch now and then isn't worth a line in the log.
        let err = |e: cpal::Error| match e.kind() {
            cpal::ErrorKind::Xrun => log::debug!("audio: {e}"),
            _ => log::warn!("audio: {e}"),
        };
        let stream = match format {
            cpal::SampleFormat::I16 => device.build_output_stream(
                config,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    mix(data.len() / channels, &mut |i, v| {
                        data[i] = (v * i16::MAX as f32) as i16;
                    })
                },
                err,
                None,
            ),
            _ => device.build_output_stream(
                config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    mix(data.len() / channels, &mut |i, v| data[i] = v)
                },
                err,
                None,
            ),
        }
        .map_err(|e| log::warn!("audio stream: {e}"))
        .ok()?;
        stream
            .play()
            .map_err(|e| log::warn!("audio play: {e}"))
            .ok()?;
        Some(Self {
            voices,
            clips: HashMap::new(),
            rate: config.sample_rate as f32,
            _stream: stream,
        })
    }

    pub fn ready(&self) -> bool {
        true
    }

    pub fn hears(&self) -> bool {
        true
    }

    pub fn has(&self, key: Key) -> bool {
        self.clips.contains_key(&key)
    }

    pub fn load(&mut self, key: Key, clip: Clip) {
        self.clips.insert(key, Arc::new(clip));
    }

    pub fn load_more(&mut self, _until: Instant) {}

    pub fn forget(&mut self, key: Key) {
        self.clips.remove(&key);
    }

    /// The player's ears are `ears`, for what's playing as well.
    pub fn hear_from(&mut self, ears: &Ears) {
        for v in &mut self.voices.lock().unwrap().voices {
            v.hear_from(ears);
        }
    }

    pub fn play(&mut self, key: Key, voice: Voice, ears: &Ears) {
        let Some(clip) = self.clips.get(&key) else {
            return;
        };
        let mut playing = self.voices.lock().unwrap();
        let mut voice = voice;
        if let Some(asked) = playing.asked.filter(|_| voice.steady) {
            // As far into the next buffer as this is into the one before.
            let into = asked.elapsed().as_secs_f32();
            voice.delay += into.min(BUFFER_FRAMES as f32 / self.rate);
        }
        if playing.voices.len() < MAX_VOICES {
            let running = Running::new(clip.clone(), self.rate, voice, ears);
            playing.voices.push(running);
        }
    }

    /// Have ambience `i` go round.
    pub fn start(&mut self, i: usize, key: Key) {
        let Some(clip) = self.clips.get(&key) else {
            return;
        };
        let voice = Voice {
            volume: 1.0,
            pitch: 1.0,
            from: None,
            delay: 0.0,
            steady: false,
            outside: Ambience::ALL[i].outside(),
        };
        let nowhere = Ears {
            at: DVec3::ZERO,
            yaw: 0.0,
        };
        let running = Running::new(clip.clone(), self.rate, voice, &nowhere);
        let mut playing = self.voices.lock().unwrap();
        playing.rounds[i] = Some(running);
        playing.volume[i] = 0.0;
    }

    /// Have it end, and forget it.
    pub fn stop(&mut self, i: usize, key: Key) {
        // (Let go of here, not where the sound's mixed: that mustn't
        // be held up.)
        let ended = self.voices.lock().unwrap().rounds[i].take();
        drop(ended);
        self.clips.remove(&key);
    }

    pub fn set_ambience(&mut self, volumes: Mix) {
        self.voices.lock().unwrap().wanted = volumes;
    }

    /// Let only what's lower than `hz` through from outdoors.
    pub fn muffle(&mut self, hz: f32) {
        let through = 1.0 - (-std::f32::consts::TAU * hz / self.rate).exp();
        self.voices.lock().unwrap().through = through;
    }
}
