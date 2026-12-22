//! Sound effects, synthesised on the spot: no sound files. Each sound is
//! a handful of damped sine "pings" and filtered noise bursts, rendered to
//! a short mono buffer when it's played (a few thousand samples, cheap),
//! with a little random pitch so repeats don't sound mechanical.
//!
//! What goes on and on (rain, wind) is a few seconds in stereo that join up
//! end to start ([`Ambience`]), made once and played round and round, only
//! louder or softer as the weather goes.
//!
//! Natively the buffers are mixed into a cpal output stream; in the
//! browser each is played as a WebAudio buffer. With no audio device the
//! game carries on silently.

use std::f32::consts::TAU;

/// The game's sounds. `size` (0 small to 1 big) lowers a brick's pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// A brick snapping into place.
    Place {
        size: f32,
    },
    /// A brick coming off, with its bits rattling down.
    Break {
        size: f32,
    },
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
    Thunder {
        near: f32,
    },
    /// A wolf's, far over the hills.
    Howl,
    /// A bear's, low: that's near enough.
    Growl,
    /// A fox's: three hoarse yaps, [`BARK_EVERY`] apart.
    Bark,
    Quack,
    /// A small bird's few notes; `high` 1 for one, lower for ducklings.
    Chirp {
        high: f32,
    },
    /// A parrot's.
    Squawk,
}

/// Seconds from one of a fox's yaps to the next.
pub const BARK_EVERY: f64 = 0.3;

/// Sounds that go on for as long as they last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambience {
    /// Single drops, near by: on bricks, in puddles.
    Patter,
    /// The rush of heavy rain all round.
    Downpour,
    /// Wind, rising and falling: all that's heard of snow.
    Wind,
}

impl Ambience {
    pub const ALL: [Self; 3] = [Self::Patter, Self::Downpour, Self::Wind];
}

/// How long each goes before it starts over, in seconds: not the same, so
/// that together they don't seem to repeat.
const ROUND: [f32; Ambience::ALL.len()] = [7.0, 5.0, 11.0];
/// How long a change of loudness takes, in seconds.
const EASE: f32 = 0.6;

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
        Sound::Howl => {
            // Up, held a little unsteadily, and down again.
            let f = 330.0 * (wobble * wobble);
            let long = 2.2 + 0.8 * rng.next();
            for (part, amp) in [(1.0, 0.13), (2.0, 0.045), (3.0, 0.015)] {
                s.voice(0.0, long, amp, |k| {
                    let up = (k / 0.18).min(1.0);
                    let down = ((k - 0.72) / 0.28).max(0.0);
                    let waver = 1.0 + 0.012 * (TAU * 5.0 * k * long).sin();
                    f * part * (0.72 + 0.28 * up - 0.2 * down * down) * waver
                });
            }
        }
        Sound::Growl => {
            let f = 62.0 * wobble;
            for (part, amp) in [(1.0, 0.16), (2.0, 0.12), (3.0, 0.08), (5.0, 0.04)] {
                s.voice(0.0, 0.9, amp, |k| {
                    f * part * (1.0 + 0.15 * (TAU * 23.0 * k).sin() - 0.2 * k)
                });
            }
            s.swell(rng, 0.0, 0.9, 0.2, 0.35, 0.14, 0.05);
        }
        Sound::Bark => {
            for i in 0..3 {
                let at = BARK_EVERY as f32 * i as f32;
                let f = 520.0 * wobble * (1.0 + 0.06 * rng.next());
                for part in 1..6 {
                    let amp = 0.085 / (1.0 + (part as f32 - 2.0).abs());
                    s.voice(at, 0.17, amp, |k| {
                        // Up quickly and falling off, and rough with it.
                        let bend = 0.75 + 1.1 * k.min(0.25) - 0.55 * (k - 0.25).max(0.0);
                        f * part as f32 * bend * (1.0 + 0.05 * (TAU * 13.0 * k).sin())
                    });
                }
                s.noise(rng, at, 0.12, 0.05, 0.05, 0.45);
            }
        }
        Sound::Quack => {
            for i in 0..1 + (rng.next() * 3.0) as usize {
                let at = 0.19 * i as f32;
                let f = 270.0 * wobble;
                for part in 1..8 {
                    let amp = 0.055 / (1.0 + (part as f32 - 3.5).abs());
                    s.voice(at, 0.13, amp, |k| f * part as f32 * (1.08 - 0.3 * k));
                }
            }
        }
        Sound::Chirp { high } => {
            for _ in 0..2 + (rng.next() * 4.0) as usize {
                let at = s.out.len() as f32 / rate + 0.03 + 0.06 * rng.next();
                let f = 3300.0 * high * (0.85 + 0.5 * rng.next());
                let ratio = 0.7 + 0.7 * rng.next();
                s.chirp(at, f, ratio, 0.05 + 0.06 * rng.next(), 0.05);
            }
        }
        Sound::Squawk => {
            let f = 640.0 * wobble;
            for part in 1..6 {
                s.voice(0.0, 0.28, 0.05 / part as f32, |k| {
                    f * part as f32 * (1.0 + 0.35 * (3.1 * k).sin() + 0.05 * (TAU * 9.0 * k).sin())
                });
            }
            s.noise(rng, 0.0, 0.2, 0.08, 0.05, 0.5);
        }
    }
    s.out
}

/// A round of `what` at `rate`: left and right, which start again where they
/// end without it being heard.
pub fn ambience(what: Ambience, rate: f32, rng: &mut Rng) -> [Vec<f32>; 2] {
    let secs = ROUND[what as usize];
    let mut round = Round {
        rate,
        sides: std::array::from_fn(|_| vec![0.0; (secs * rate) as usize]),
    };
    match what {
        Ambience::Patter => {
            for _ in 0..(110.0 * secs) as usize {
                round.drop(rng, 0.075, 0.72);
            }
        }
        Ambience::Downpour => {
            // Too many drops to tell apart, and closer ones that just
            // stand out, for some grain.
            round.noise(rng, 0.26, |t, r| {
                let slow = (TAU * t / secs).sin() * 0.06 + (TAU * 3.0 * t / secs).sin() * 0.05;
                (r.band(500.0, 6500.0) + 0.35 * r.band(90.0, 420.0)) * (1.0 + slow)
            });
            for _ in 0..(500.0 * secs) as usize {
                round.drop(rng, 0.02, 0.85);
            }
        }
        Ambience::Wind => {
            // Whole turns in a round, so it joins up.
            let turn = TAU / secs;
            round.noise(rng, 0.42, |t, r| {
                let gust = 0.62
                    + 0.21 * (turn * t).sin()
                    + 0.11 * (2.0 * turn * t + 1.3).sin()
                    + 0.06 * (5.0 * turn * t + 0.4).sin();
                // Higher and fuller as it picks up, with a breath of air
                // over it.
                let pitch = 170.0 + 260.0 * gust;
                r.band(0.6 * pitch, 1.5 * pitch) * gust
                    + 0.05 * r.band(1200.0, 3200.0) * gust * gust
            });
        }
    }
    round.sides
}

/// Noise shaped by simple filters, the state of which it keeps.
struct Rough<'a> {
    rng: &'a mut Rng,
    rate: f32,
    /// This sample's noise, and the filters: each band's two low passes,
    /// twice over for steeper sides.
    now: f32,
    low: [[f32; 4]; 3],
    used: usize,
}

impl Rough<'_> {
    fn next(&mut self) {
        self.now = self.rng.next() * 2.0 - 1.0;
        self.used = 0;
    }

    /// The noise between `from` and `to` Hz, about as loud whichever they
    /// are.
    fn band(&mut self, from: f32, to: f32) -> f32 {
        let k = |f: f32| 1.0 - (-TAU * f / self.rate).exp();
        let (a, b) = (k(to), k(from));
        let s = &mut self.low[self.used];
        self.used += 1;
        s[0] += a * (self.now - s[0]);
        s[1] += a * (s[0] - s[1]);
        s[2] += b * (s[1] - s[2]);
        s[3] += b * (s[2] - s[3]);
        (s[1] - s[3]) * (0.25 * self.rate / (to - from)).sqrt()
    }
}

/// A round of an ambience being made: what goes past its end goes on at its
/// start.
struct Round {
    rate: f32,
    sides: [Vec<f32>; 2],
}

/// How long (seconds) steady noise takes to pass from its end over into its
/// start.
const JOIN: f32 = 0.5;

impl Round {
    /// Noise as `f` makes it at each time, different on either side.
    fn noise(&mut self, rng: &mut Rng, amp: f32, mut f: impl FnMut(f32, &mut Rough) -> f32) {
        let join = (JOIN * self.rate) as usize;
        for side in &mut self.sides {
            let n = side.len();
            let mut r = Rough {
                rng,
                rate: self.rate,
                now: 0.0,
                low: [[0.0; 4]; 3],
                used: 0,
            };
            for i in 0..n + join {
                r.next();
                let v = amp * f(i as f32 / self.rate, &mut r);
                // Equally loud throughout: the two halves of the join have
                // nothing to do with each other, so their squares add up.
                let k = std::f32::consts::FRAC_PI_2;
                let share = if i < join {
                    (k * i as f32 / join as f32).sin()
                } else if i >= n {
                    (k * (i - n) as f32 / join as f32).cos()
                } else {
                    1.0
                };
                side[i % n] += v * share;
            }
        }
    }

    /// A drop landing somewhere, `amp` loud give or take a lot; `dull` (0
    /// to 1) of them only patter, the rest ring what they hit.
    fn drop(&mut self, rng: &mut Rng, amp: f32, dull: f32) {
        let mut s = Synth {
            rate: self.rate,
            out: Vec::new(),
        };
        // Most are small or far off; a few are close.
        let amp = (amp * (rng.next() + 0.02).powf(-0.55)).min(amp * 5.0);
        let kind = rng.next();
        if kind < dull {
            // A tick of spray.
            let decay = 0.0008 + 0.0022 * rng.next();
            let bright = 0.25 + 0.55 * rng.next();
            s.noise(rng, 0.0, 0.004, decay, amp, bright);
        } else if kind < dull + 0.8 * (1.0 - dull) {
            // A tap on something hollow.
            let f = 700.0 + 1900.0 * rng.next() * rng.next();
            s.ping(0.0, f, 0.003 + 0.004 * rng.next(), 0.7 * amp);
            s.noise(rng, 0.0, 0.002, 0.001, 0.8 * amp, 0.5);
        } else {
            // A plink in a puddle: the bubble it leaves.
            let f = 600.0 + 900.0 * rng.next();
            s.noise(rng, 0.0, 0.002, 0.001, 0.4 * amp, 0.4);
            s.chirp(
                0.004,
                f,
                1.5 + 0.5 * rng.next(),
                0.012 + 0.02 * rng.next(),
                0.8 * amp,
            );
        }
        // Somewhere from left to right, and heard a moment later on the
        // far side.
        let pan = rng.next();
        let n = self.sides[0].len();
        let at = (rng.next() * n as f32) as usize;
        let late = ((pan - 0.5) * 0.0006 * self.rate) as isize;
        for (side, (gain, late)) in self.sides.iter_mut().zip([
            ((1.0 - pan).sqrt(), late.max(0) as usize),
            (pan.sqrt(), (-late).max(0) as usize),
        ]) {
            for (i, v) in s.out.iter().enumerate() {
                side[(at + late + i) % n] += gain * v;
            }
        }
    }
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

    /// A sine over `len` whose pitch goes as `freq` has it (from 0 to 1 of
    /// the way), with soft ends.
    fn voice(&mut self, start: f32, len: f32, amp: f32, freq: impl Fn(f32) -> f32) {
        let n = self.at(len);
        let rate = self.rate;
        let mut phase = 0.0;
        self.add(self.at(start), n, |t| {
            let k = t / len;
            phase += TAU * freq(k) / rate;
            let ends = (k / 0.12).min((1.0 - k) / 0.25).clamp(0.0, 1.0);
            amp * ends * phase.sin()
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
    /// Loudness of everything, and of the weather among it (1 is normal).
    pub volume: f32,
    pub weather: f32,
    /// How loud each ambience is to be, and whether it's been made.
    wanted: [f32; Ambience::ALL.len()],
    made: [bool; Ambience::ALL.len()],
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
            volume: 1.0,
            weather: 1.0,
            wanted: Default::default(),
            made: Default::default(),
        }
    }

    /// Have each ambience go on at these volumes (1 is normal), easing over
    /// to them. Called each frame.
    pub fn ambience(&mut self, volumes: [f32; Ambience::ALL.len()]) {
        let loud = if self.muted {
            0.0
        } else {
            self.volume * self.weather
        };
        let Some(out) = &mut self.out else {
            return;
        };
        let Some(rate) = out.rate() else {
            return;
        };
        let volumes = volumes.map(|v| v * loud * MASTER);
        for (i, what) in Ambience::ALL.into_iter().enumerate() {
            if volumes[i] > 0.0 && !self.made[i] {
                // One a frame, in the browser, where it holds things up.
                self.made[i] = true;
                out.make(i, what, rate);
                break;
            }
        }
        if volumes != self.wanted {
            self.wanted = volumes;
            out.set_ambience(volumes);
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
        let weather = matches!(sound, Sound::Thunder { .. });
        let gain = volume * MASTER * self.volume * if weather { self.weather } else { 1.0 };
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

    use super::{Ambience, EASE, MAX_VOICES, Rng, ambience};

    const AMBIENCES: usize = Ambience::ALL.len();

    /// What's playing.
    #[derive(Default)]
    struct Playing {
        /// Sounds: samples and how far through.
        voices: Vec<(Vec<f32>, usize)>,
        /// Ambiences made so far: left and right, how far round, and how
        /// loud they are and are to be.
        rounds: [([Vec<f32>; 2], usize); AMBIENCES],
        volume: [f32; AMBIENCES],
        wanted: [f32; AMBIENCES],
    }

    impl Playing {
        /// The next moment, left and right. `ease`: how far a volume may
        /// move in it.
        fn next(&mut self, ease: f32) -> [f32; 2] {
            let mut sum = 0.0;
            for (samples, at) in &mut self.voices {
                if let Some(s) = samples.get(*at) {
                    sum += s;
                    *at += 1;
                }
            }
            let mut out = [sum; 2];
            for (i, (sides, at)) in self.rounds.iter_mut().enumerate() {
                if sides[0].is_empty() {
                    continue;
                }
                let v = &mut self.volume[i];
                *v += (self.wanted[i] - *v).clamp(-ease, ease);
                if *v > 0.0 {
                    out[0] += *v * sides[0][*at];
                    out[1] += *v * sides[1][*at];
                    *at = (*at + 1) % sides[0].len();
                }
            }
            out.map(|v| v.clamp(-1.0, 1.0))
        }
    }

    type Voices = Arc<Mutex<Playing>>;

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
                    playing.voices.retain(|(samples, at)| *at < samples.len());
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
                rate: config.sample_rate as f32,
                _stream: stream,
            })
        }

        pub fn rate(&self) -> Option<f32> {
            Some(self.rate)
        }

        pub fn play(&mut self, samples: Vec<f32>) {
            let voices = &mut self.voices.lock().unwrap().voices;
            if voices.len() < MAX_VOICES {
                voices.push((samples, 0));
            }
        }

        /// Make ambience `i`, on a thread of its own: it's heard once
        /// that's done.
        pub fn make(&mut self, i: usize, what: Ambience, rate: f32) {
            let voices = self.voices.clone();
            std::thread::spawn(move || {
                let sides = ambience(what, rate, &mut Rng::default());
                voices.lock().unwrap().rounds[i] = (sides, 0);
            });
        }

        pub fn set_ambience(&mut self, volumes: [f32; AMBIENCES]) {
            self.voices.lock().unwrap().wanted = volumes;
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod output {
    use std::cell::RefCell;

    use super::{Ambience, EASE, Rng, ambience};

    const AMBIENCES: usize = Ambience::ALL.len();
    /// Rounds are made at this rate at most, as it's done between frames.
    const ROUND_RATE: f32 = 24_000.0;

    /// Browsers only let audio start after a click or key press, so the
    /// context is made at the first `wake`.
    #[derive(Default)]
    pub struct Output {
        ctx: RefCell<Option<web_sys::AudioContext>>,
        /// How loud each ambience is, once it's been made.
        gains: [Option<web_sys::GainNode>; AMBIENCES],
        volumes: [f32; AMBIENCES],
    }

    /// Set a channel's samples. (Copied first: ours are in memory shared
    /// between threads, which this doesn't take.)
    fn fill(
        buffer: &web_sys::AudioBuffer,
        channel: i32,
        samples: &[f32],
    ) -> Result<(), wasm_bindgen::JsValue> {
        buffer.copy_to_channel_with_f32_array(&js_sys::Float32Array::from(samples), channel)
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
                fill(&buffer, 0, &samples)?;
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

        pub fn make(&mut self, i: usize, what: Ambience, rate: f32) {
            // (A handle: copying it copies no more than that.)
            let Some(ctx) = self.ctx.borrow().clone() else {
                return;
            };
            let rate = rate.min(ROUND_RATE);
            let sides = ambience(what, rate, &mut Rng::default());
            let start = || -> Result<web_sys::GainNode, wasm_bindgen::JsValue> {
                let buffer = ctx.create_buffer(2, sides[0].len() as u32, rate)?;
                for (c, side) in sides.iter().enumerate() {
                    fill(&buffer, c as i32, side)?;
                }
                let source = ctx.create_buffer_source()?;
                source.set_buffer(Some(&buffer));
                source.set_loop(true);
                let gain = ctx.create_gain()?;
                gain.gain().set_value(0.0);
                source.connect_with_audio_node(&gain)?;
                gain.connect_with_audio_node(&ctx.destination())?;
                source.start()?;
                Ok(gain)
            };
            match start() {
                Ok(gain) => self.gains[i] = Some(gain),
                Err(e) => log::warn!("audio: {e:?}"),
            }
            self.set_ambience(self.volumes);
        }

        pub fn set_ambience(&mut self, volumes: [f32; AMBIENCES]) {
            self.volumes = volumes;
            let ctx = self.ctx.borrow();
            let Some(ctx) = ctx.as_ref() else {
                return;
            };
            for (gain, v) in self.gains.iter().zip(volumes) {
                if let Some(g) = gain {
                    // (A third of the way there: most of it by `EASE`.)
                    let _ = g
                        .gain()
                        .set_target_at_time(v, ctx.current_time(), EASE as f64 / 3.0);
                }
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
        for sound in [Sound::Thunder { near: 1.0 }, Sound::Thunder { near: 0.0 }] {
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
            ("howl", Sound::Howl),
            ("growl", Sound::Growl),
            ("bark", Sound::Bark),
            ("quack", Sound::Quack),
            ("chirp", Sound::Chirp { high: 1.0 }),
            ("squawk", Sound::Squawk),
        ];
        let mut rng = Rng::default();
        let write = |name: &str, channels: u32, samples: &mut dyn Iterator<Item = f32>| {
            let pcm: Vec<u8> = samples
                .flat_map(|v| (((v * MASTER).clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
                .collect();
            let mut wav = Vec::new();
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            for v in [
                16u32,
                1 | (channels << 16),
                48000,
                96000 * channels,
                (2 * channels) | (16 << 16),
            ] {
                wav.extend_from_slice(&v.to_le_bytes());
            }
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
            wav.extend_from_slice(&pcm);
            std::fs::write(dir.join(format!("{name}.wav")), wav).unwrap();
        };
        for (name, sound) in sounds {
            let s = synth(sound, 48000.0, &mut rng);
            write(name, 1, &mut s.into_iter());
        }
        for what in Ambience::ALL {
            // Three times round, to hear the join.
            let [l, r] = ambience(what, 48000.0, &mut rng);
            let both: Vec<f32> = l.into_iter().zip(r).flat_map(|(l, r)| [l, r]).collect();
            let name = format!("{what:?}").to_lowercase();
            write(&name, 2, &mut both.repeat(3).into_iter());
        }
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }

    /// Rain and wind go round without a click or a lull where they join,
    /// and aren't the same on both sides.
    #[test]
    fn ambiences_join_up() {
        let mut rng = Rng::default();
        for what in Ambience::ALL {
            let sides = ambience(what, 24000.0, &mut rng);
            let [l, r] = &sides;
            assert_eq!(l.len(), r.len());
            for s in &sides {
                let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!((0.05..=1.0).contains(&peak), "{what:?} peak {peak}");
                let all = rms(s);
                // Loudness each half second round the join against all of it
                // (wind rises and falls by itself, but not to nothing).
                let n = s.len();
                let part = n / 20;
                for k in 0..20 {
                    let i = (n - part / 2 + k * part) % n;
                    let some: Vec<f32> = (0..part).map(|j| s[(i + j) % n]).collect();
                    let share = rms(&some) / all;
                    // (And a few close drops stand out of the patter.)
                    let (least, most) = match what {
                        Ambience::Wind => (0.2, 1.9),
                        Ambience::Patter => (0.45, 2.4),
                        Ambience::Downpour => (0.85, 1.15),
                    };
                    assert!((least..most).contains(&share), "{what:?}: {share} at {k}");
                }
                let step = s.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
                assert!((s[0] - s[n - 1]).abs() <= step, "{what:?} clicks");
            }
            let same = l.iter().zip(r).map(|(a, b)| a * b).sum::<f32>() / l.len() as f32;
            assert!(same < 0.6 * rms(l) * rms(r), "{what:?} has no width");
        }
    }

    /// How bright a sound is: its crossings of nothing, a second.
    #[test]
    fn snow_doesnt_sound_like_rain() {
        let mut rng = Rng::default();
        let mut crossings = |what| {
            let [l, _] = ambience(what, 24000.0, &mut rng);
            let n = l.windows(2).filter(|w| w[0] * w[1] < 0.0).count();
            n as f32 * 24000.0 / l.len() as f32
        };
        let wind = crossings(Ambience::Wind);
        let rain = crossings(Ambience::Downpour);
        assert!(wind < 1500.0 && rain > 2.5 * wind, "{wind} and {rain}");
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
