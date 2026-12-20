//! Sound effects, synthesised on the spot: no sound files. Each sound is
//! a handful of damped sine "pings" and filtered noise bursts, rendered to
//! a short mono buffer when it's played (a few thousand samples, cheap),
//! with a little random pitch so repeats don't sound mechanical.
//!
//! Natively the buffers are mixed into a cpal output stream; in the
//! browser each is played as a WebAudio buffer. With no audio device the
//! game carries on silently.

use std::f32::consts::TAU;

/// The game's sounds. `size` (0 small to 1 big) lowers a brick's pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// A brick snapping into place.
    Place { size: f32 },
    /// A brick coming off, with its bits rattling down.
    Break { size: f32 },
    /// A footstep on bricks.
    Step,
    /// Landing from a fall.
    Land,
    /// Falling or wading into water.
    Splash,
    /// A chat line arriving.
    Chat,
    /// Picking a shape, colour or turn.
    Tick,
    /// Thunder, `near` 1 close by (a crack, then rolling) to 0 far away
    /// (a low rumble).
    Thunder { near: f32 },
    /// A few seconds of rain, swelling in and out so that one started
    /// every `RAIN_EVERY` seconds overlaps into steady rain.
    Rain,
}

/// Seconds between `Sound::Rain`s for steady rain.
pub const RAIN_EVERY: f32 = 2.0;

/// Overall loudness.
const MASTER: f32 = 0.5;
/// At most this many sounds play at once (natively); more are dropped.
#[cfg(not(target_arch = "wasm32"))]
const MAX_VOICES: usize = 24;

/// Render `sound` at `rate` samples per second.
pub fn synth(sound: Sound, rate: f32, rng: &mut Rng) -> Vec<f32> {
    let mut s = Synth {
        rate,
        out: Vec::new(),
    };
    // A little random pitch on everything.
    let wobble = 1.0 + 0.08 * (rng.next() - 0.5);
    match sound {
        Sound::Place { size } => {
            let pitch = wobble * (1.0 - 0.4 * size.clamp(0.0, 1.0));
            // The press: a sharp tick, a hollow knock, and the studs
            // snapping home a moment later.
            s.noise(rng, 0.0, 0.004, 0.0015, 0.35, 0.9);
            s.ping(0.0, 2300.0 * pitch, 0.018, 0.30);
            s.ping(0.0, 3700.0 * pitch, 0.010, 0.12);
            s.ping(0.0, 420.0 * pitch, 0.030, 0.25);
            s.noise(rng, 0.014, 0.003, 0.001, 0.25, 0.9);
            s.ping(0.014, 2600.0 * pitch, 0.012, 0.22);
        }
        Sound::Break { size } => {
            let pitch = wobble * (1.0 - 0.4 * size.clamp(0.0, 1.0));
            // The pop as it lets go, then bits clattering about.
            s.noise(rng, 0.0, 0.008, 0.003, 0.35, 0.7);
            s.ping(0.0, 1500.0 * pitch, 0.020, 0.30);
            s.ping(0.0, 260.0 * pitch, 0.035, 0.22);
            let mut at = 0.03;
            for i in 0..6 {
                at += 0.02 + 0.05 * rng.next();
                let f = (2200.0 + 2500.0 * rng.next()) * pitch;
                let amp = 0.16 * (1.0 - i as f32 / 7.0);
                s.ping(at, f, 0.006, amp);
                s.noise(rng, at, 0.002, 0.001, amp * 0.6, 0.9);
            }
        }
        Sound::Step => {
            s.noise(rng, 0.0, 0.05, 0.015, 0.30, 0.06);
            s.ping(0.0, 160.0 * wobble, 0.030, 0.18);
            s.ping(0.0, 1900.0 * wobble, 0.005, 0.04);
        }
        Sound::Land => {
            s.noise(rng, 0.0, 0.09, 0.03, 0.45, 0.05);
            s.ping(0.0, 110.0 * wobble, 0.060, 0.35);
            s.ping(0.0, 1500.0 * wobble, 0.008, 0.06);
        }
        Sound::Splash => {
            s.swell(rng, 0.0, 0.5, 0.015, 0.15, 0.30, 0.25);
            for _ in 0..5 {
                let at = 0.05 + 0.3 * rng.next();
                s.chirp(at, 500.0 + 500.0 * rng.next(), 2.2, 0.025, 0.07);
            }
        }
        Sound::Chat => {
            s.tone(0.0, 880.0, 0.07, 0.12);
            s.tone(0.07, 1320.0, 0.09, 0.10);
        }
        Sound::Tick => {
            s.ping(0.0, 3200.0 * wobble, 0.004, 0.12);
        }
        Sound::Thunder { near } => {
            let near = near.clamp(0.0, 1.0);
            if near > 0.5 {
                // The crack of a close strike.
                s.noise(rng, 0.0, 0.05, 0.08, 0.35 * near, 0.6);
            }
            // Rolls of rumble, duller the further it is.
            let bright = 0.004 + 0.03 * near;
            let rolls = 3 + (rng.next() * 3.0) as usize;
            for k in 0..rolls {
                let at = 0.05 + k as f32 * (0.5 + 0.7 * rng.next());
                let amp = (0.25 + 0.25 * near) * (1.0 - k as f32 / (rolls as f32 + 1.0));
                let attack = 0.15 + 0.2 * rng.next();
                s.swell(rng, at, 2.5, attack, 0.8, amp, bright);
            }
        }
        Sound::Rain => {
            let len = RAIN_EVERY * 2.0;
            let mut low = 0.0;
            let mut hiss = 0.0;
            let n = s.at(len);
            s.add(0, n, |t| {
                let r = rng.next() * 2.0 - 1.0;
                low += 0.08 * (r - low);
                hiss += 0.6 * (r - hiss);
                // Rises and falls over its life: overlapping ones sum
                // steadily.
                let env = (std::f32::consts::PI * t / len).sin().powi(2);
                env * (0.5 * low + 0.12 * (hiss - low))
            });
            // Drops pattering on things.
            for _ in 0..40 {
                let at = len * rng.next();
                s.ping(
                    at,
                    2500.0 + 3000.0 * rng.next(),
                    0.003,
                    0.02 + 0.03 * rng.next(),
                );
            }
        }
    }
    s.out
}

/// Adds sounds into a buffer that grows as needed.
struct Synth {
    rate: f32,
    out: Vec<f32>,
}

impl Synth {
    /// Seconds to a sample index.
    fn at(&self, t: f32) -> usize {
        (t * self.rate) as usize
    }

    fn add(&mut self, start: usize, len: usize, mut f: impl FnMut(f32) -> f32) {
        if self.out.len() < start + len {
            self.out.resize(start + len, 0.0);
        }
        for i in 0..len {
            self.out[start + i] += f(i as f32 / self.rate);
        }
    }

    /// A sine at `freq` struck at `start` and dying away with time
    /// constant `decay` (seconds).
    fn ping(&mut self, start: f32, freq: f32, decay: f32, amp: f32) {
        let len = self.at(decay * 7.0);
        self.add(self.at(start), len, |t| {
            amp * (-t / decay).exp() * (TAU * freq * t).sin()
        });
    }

    /// A sine rising by `ratio` over its life, as a bubble does.
    fn chirp(&mut self, start: f32, freq: f32, ratio: f32, len: f32, amp: f32) {
        let n = self.at(len);
        let mut phase = 0.0;
        let rate = self.rate;
        self.add(self.at(start), n, |t| {
            let k = t / len;
            phase += TAU * freq * ratio.powf(k) / rate;
            amp * (std::f32::consts::PI * k).sin() * phase.sin()
        });
    }

    /// A plain tone with soft ends.
    fn tone(&mut self, start: f32, freq: f32, len: f32, amp: f32) {
        let n = self.at(len);
        self.add(self.at(start), n, |t| {
            amp * (std::f32::consts::PI * t / len).sin() * (TAU * freq * t).sin()
        });
    }

    /// A burst of noise lasting `len`, dying away with `decay`, smoothed
    /// by `bright` (1 leaves it hissy, near 0 makes it a dull thud).
    fn noise(&mut self, rng: &mut Rng, start: f32, len: f32, decay: f32, amp: f32, bright: f32) {
        let mut low = 0.0;
        let n = self.at(len + decay * 4.0);
        self.add(self.at(start), n, |t| {
            low += bright * (rng.next() * 2.0 - 1.0 - low);
            amp * low * (-t / decay).exp() / bright.sqrt()
        });
    }

    /// Noise that swells in over `attack` and fades with `decay`.
    #[allow(clippy::too_many_arguments)]
    fn swell(
        &mut self,
        rng: &mut Rng,
        start: f32,
        len: f32,
        attack: f32,
        decay: f32,
        amp: f32,
        bright: f32,
    ) {
        let mut low = 0.0;
        let n = self.at(len);
        self.add(self.at(start), n, |t| {
            low += bright * (rng.next() * 2.0 - 1.0 - low);
            let env = (t / attack).min(1.0) * (-(t - attack).max(0.0) / decay).exp();
            amp * low * env / bright.sqrt()
        });
    }
}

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

/// Plays sounds, if there's anywhere to play them.
pub struct Audio {
    out: Option<Output>,
    rng: Rng,
    pub muted: bool,
}

impl Audio {
    pub fn new(muted: bool) -> Self {
        let out = Output::open();
        if out.is_none() {
            log::warn!("no audio output: playing silently");
        }
        Self {
            out,
            rng: Rng::default(),
            muted,
        }
    }

    /// Play `sound` at `volume` (1 is normal).
    pub fn play(&mut self, sound: Sound, volume: f32) {
        if self.muted || volume <= 0.0 {
            return;
        }
        let Some(out) = &mut self.out else {
            return;
        };
        let Some(rate) = out.rate() else {
            return;
        };
        let mut samples = synth(sound, rate, &mut self.rng);
        let gain = volume * MASTER;
        for s in &mut samples {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
        out.play(samples);
    }

    /// Browsers start audio paused until the player does something: call
    /// this from a click or key press.
    pub fn wake(&self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(out) = &self.out {
            out.wake();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod output {
    use std::sync::{Arc, Mutex};

    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    use super::MAX_VOICES;

    /// Sounds playing: samples and how far through.
    type Voices = Arc<Mutex<Vec<(Vec<f32>, usize)>>>;

    /// Frames per audio buffer asked for.
    const BUFFER_FRAMES: u32 = 1024;

    pub struct Output {
        voices: Voices,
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
            let mix = {
                let voices = voices.clone();
                move |frames: usize, out: &mut dyn FnMut(usize, f32)| {
                    let mut voices = voices.lock().unwrap();
                    for f in 0..frames {
                        let mut sum = 0.0;
                        for (samples, at) in voices.iter_mut() {
                            if let Some(s) = samples.get(*at) {
                                sum += s;
                                *at += 1;
                            }
                        }
                        out(f, sum.clamp(-1.0, 1.0));
                    }
                    voices.retain(|(samples, at)| *at < samples.len());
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
                        mix(data.len() / channels, &mut |f, v| {
                            let v = (v * i16::MAX as f32) as i16;
                            data[f * channels..][..channels].fill(v);
                        })
                    },
                    err,
                    None,
                ),
                _ => device.build_output_stream(
                    config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        mix(data.len() / channels, &mut |f, v| {
                            data[f * channels..][..channels].fill(v);
                        })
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
                rate: config.sample_rate as f32,
                _stream: stream,
            })
        }

        pub fn rate(&self) -> Option<f32> {
            Some(self.rate)
        }

        pub fn play(&mut self, samples: Vec<f32>) {
            let mut voices = self.voices.lock().unwrap();
            if voices.len() < MAX_VOICES {
                voices.push((samples, 0));
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod output {
    use std::cell::RefCell;

    /// Browsers only let audio start after a click or key press, so the
    /// context is made at the first `wake`.
    #[derive(Default)]
    pub struct Output {
        ctx: RefCell<Option<web_sys::AudioContext>>,
    }

    impl Output {
        pub fn open() -> Option<Self> {
            Some(Self::default())
        }

        pub fn rate(&self) -> Option<f32> {
            self.ctx.borrow().as_ref().map(|c| c.sample_rate())
        }

        pub fn wake(&self) {
            let mut ctx = self.ctx.borrow_mut();
            match &*ctx {
                None => match web_sys::AudioContext::new() {
                    Ok(c) => *ctx = Some(c),
                    Err(e) => log::warn!("audio: {e:?}"),
                },
                Some(c) if c.state() == web_sys::AudioContextState::Suspended => {
                    let _ = c.resume();
                }
                Some(_) => {}
            }
        }

        pub fn play(&mut self, samples: Vec<f32>) {
            let ctx = self.ctx.borrow();
            let Some(ctx) = ctx.as_ref() else {
                return;
            };
            let play = || -> Result<(), wasm_bindgen::JsValue> {
                let buffer = ctx.create_buffer(1, samples.len() as u32, ctx.sample_rate())?;
                buffer.copy_to_channel(&samples, 0)?;
                let source = ctx.create_buffer_source()?;
                source.set_buffer(Some(&buffer));
                source.connect_with_audio_node(&ctx.destination())?;
                source.start()?;
                Ok(())
            };
            if let Err(e) = play() {
                log::warn!("audio: {e:?}");
            }
        }
    }
}

use output::Output;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_short_loud_enough_and_ends_quietly() {
        let all = [
            Sound::Place { size: 0.0 },
            Sound::Place { size: 1.0 },
            Sound::Break { size: 0.5 },
            Sound::Step,
            Sound::Land,
            Sound::Splash,
            Sound::Chat,
            Sound::Tick,
        ];
        let mut rng = Rng::default();
        for sound in all {
            let s = synth(sound, 48000.0, &mut rng);
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(s.iter().all(|v| v.is_finite()), "{sound:?}");
            assert!((0.03..=1.0).contains(&peak), "{sound:?} peak {peak}");
            assert!(s.len() < 48000 * 3 / 4, "{sound:?} lasts {}", s.len());
            let tail = s[s.len() - 48..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(tail < peak * 0.1, "{sound:?} ends at {tail} of {peak}");
        }
        // The weather's are long, but end quietly too.
        for sound in [
            Sound::Thunder { near: 1.0 },
            Sound::Thunder { near: 0.0 },
            Sound::Rain,
        ] {
            let s = synth(sound, 48000.0, &mut rng);
            let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(s.iter().all(|v| v.is_finite()), "{sound:?}");
            assert!((0.03..=1.0).contains(&peak), "{sound:?} peak {peak}");
            assert!(s.len() < 48000 * 8, "{sound:?} lasts {}", s.len());
            let tail = s[s.len() - 48..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(tail < peak * 0.1, "{sound:?} ends at {tail} of {peak}");
        }
    }

    /// To listen while tuning: `SUPERBRICK_WAVS=dir cargo test -p
    /// superbrick-client write_wavs -- --ignored` writes each sound there.
    #[test]
    #[ignore]
    fn write_wavs() {
        let dir = std::path::PathBuf::from(std::env::var("SUPERBRICK_WAVS").unwrap());
        let sounds = [
            ("place_small", Sound::Place { size: 0.0 }),
            ("place_big", Sound::Place { size: 1.0 }),
            ("break", Sound::Break { size: 0.4 }),
            ("step", Sound::Step),
            ("land", Sound::Land),
            ("splash", Sound::Splash),
            ("chat", Sound::Chat),
            ("tick", Sound::Tick),
            ("thunder_near", Sound::Thunder { near: 1.0 }),
            ("thunder_far", Sound::Thunder { near: 0.0 }),
            ("rain", Sound::Rain),
        ];
        let mut rng = Rng::default();
        for (name, sound) in sounds {
            let pcm: Vec<u8> = synth(sound, 48000.0, &mut rng)
                .iter()
                .flat_map(|v| (((v * MASTER).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                .collect();
            let mut wav = Vec::new();
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            for v in [16u32, 1 | 1 << 16, 48000, 96000, 2 | 16 << 16] {
                wav.extend_from_slice(&v.to_le_bytes());
            }
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
            wav.extend_from_slice(&pcm);
            std::fs::write(dir.join(format!("{name}.wav")), wav).unwrap();
        }
    }

    #[test]
    fn bigger_bricks_sound_lower() {
        // Count zero crossings in the first 10 ms as a rough pitch.
        let crossings = |size| {
            let s = synth(Sound::Place { size }, 48000.0, &mut Rng::default());
            s[..480].windows(2).filter(|w| w[0] * w[1] < 0.0).count()
        };
        assert!(crossings(1.0) < crossings(0.0));
    }
}
