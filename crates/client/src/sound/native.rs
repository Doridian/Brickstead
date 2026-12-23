//! Mixed into a cpal stream.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use web_time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::{AMBIENCES, Ambience, Clip, EASE, Key, MAX_VOICES, Mix, Voice};

/// A clip on its way through the speakers.
pub(super) struct Running {
    clip: Arc<Clip>,
    /// How far through, in the clip's own moments, and how many of
    /// them go by in one of the device's. (Less than 0: not yet.)
    at: f64,
    step: f64,
    /// Left and right.
    gains: [f32; 2],
    outside: bool,
}

impl Running {
    pub(super) fn new(clip: Arc<Clip>, rate: f32, voice: Voice) -> Self {
        let step = (clip.rate / rate) as f64;
        Self {
            at: -(voice.delay * clip.rate) as f64,
            step: step * voice.pitch as f64,
            gains: voice.sides(),
            outside: voice.outside,
            clip,
        }
    }

    fn moments(&self) -> usize {
        self.clip.samples.len() / self.clip.channels
    }

    pub(super) fn done(&self) -> bool {
        self.at >= self.moments() as f64
    }

    /// The next moment, left and right; round and round if it's to.
    pub(super) fn next(&mut self, round: bool) -> [f32; 2] {
        let at = self.at;
        self.at += self.step;
        let n = self.moments();
        if at < 0.0 || n == 0 || (!round && at >= n as f64) {
            return [0.0; 2];
        }
        if round && self.at >= n as f64 {
            self.at -= n as f64;
        }
        let (i, k) = (at as usize, at.fract() as f32);
        let channels = self.clip.channels;
        let sample = |i: usize, c: usize| {
            let i = if round { i % n } else { i };
            let s = self.clip.samples.get(i * channels + c.min(channels - 1));
            s.map_or(0.0, |&s| s as f32 / 32768.0)
        };
        let mix = |c| sample(i, c) * (1.0 - k) + sample(i + 1, c) * k;
        [mix(0) * self.gains[0], mix(1) * self.gains[1]]
    }
}

/// What's playing.
#[derive(Default)]
pub(super) struct Playing {
    pub(super) voices: Vec<Running>,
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
        [near[0] + far[0], near[1] + far[1]].map(|v| v.clamp(-1.0, 1.0))
    }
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

    pub fn play(&mut self, key: Key, voice: Voice) {
        let Some(clip) = self.clips.get(&key) else {
            return;
        };
        let running = Running::new(clip.clone(), self.rate, voice);
        let voices = &mut self.voices.lock().unwrap().voices;
        if voices.len() < MAX_VOICES {
            voices.push(running);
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
            pan: 0.0,
            delay: 0.0,
            outside: Ambience::ALL[i].outside(),
        };
        let running = Running::new(clip.clone(), self.rate, voice);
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
