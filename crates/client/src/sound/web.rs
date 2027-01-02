//! Mixed by WebAudio.

use std::collections::{HashMap, VecDeque};

use glam::DVec3;
use wasm_bindgen::JsValue;
use web_sys::{
    AudioBuffer, AudioContext, AudioContextState, AudioNode, BiquadFilterNode, DelayNode, GainNode,
    WaveShaperNode,
};
use web_time::{Duration, Instant};

use super::ears::{Ears, LATER};
use super::{AMBIENCES, Ambience, Clip, EASE, Key, MAX_VOICES, Mix, Voice, pressed};

/// How much of a clip is copied at a time (moments): well under a
/// millisecond's worth.
const PIECE: usize = 32 * 1024;
/// How long the context may take to start or go on, once told to.
const STARTING: Duration = Duration::from_secs(1);
/// How sharp the filters are, in decibels: a half, which is what the native
/// mixer's two simple ones in a row make. (0 would ring.)
const Q: f32 = -6.02;
/// How loud a sum `press` still tells from a louder one, and at how many
/// places it knows what comes of it (between them it's a straight line, as it
/// is anyway for all that isn't loud).
const LOUDEST: f32 = 8.0;
const PRESSED_AT: usize = (1 << 14) + 1;

/// A clip on its way into a buffer of the browser's.
struct Loading {
    key: Key,
    clip: Clip,
    buffer: AudioBuffer,
    /// Moments copied so far.
    done: usize,
}

impl Loading {
    /// Copy another piece; whether that was the last.
    fn piece(&mut self) -> Result<bool, JsValue> {
        let channels = self.clip.channels;
        let from = &self.clip.samples[self.done * channels..];
        let from = &from[..from.len().min(PIECE * channels)];
        for c in 0..channels {
            let samples: Vec<f32> = (from.iter().skip(c).step_by(channels))
                .map(|&s| s as f32 / 32768.0)
                .collect();
            // (Copied first: ours are in memory shared between
            // threads, which this doesn't take.)
            let samples = js_sys::Float32Array::from(&samples[..]);
            (self.buffer).copy_to_channel_with_f32_array_and_start_in_channel(
                &samples,
                c as i32,
                self.done as u32,
            )?;
        }
        self.done += from.len() / channels;
        Ok(self.done * channels >= self.clip.samples.len())
    }
}

/// A sound that's somewhere, as each ear hears it (`Heard`).
struct Placed {
    from: DVec3,
    ears: [(DelayNode, BiquadFilterNode, GainNode); 2],
    /// When it's over, by the context's clock.
    ends: f64,
}

impl Placed {
    /// One that comes from `source` and goes to `to`.
    fn new(
        ctx: &AudioContext,
        source: &GainNode,
        to: &AudioNode,
        from: DVec3,
        ends: f64,
    ) -> Result<Self, JsValue> {
        let both = ctx.create_channel_merger_with_number_of_inputs(2)?;
        both.connect_with_audio_node(to)?;
        let ear = |side: u32| -> Result<_, JsValue> {
            let later = ctx.create_delay_with_max_delay_time(2.0 * LATER as f64)?;
            let dull = ctx.create_biquad_filter()?;
            dull.set_type(web_sys::BiquadFilterType::Lowpass);
            dull.q().set_value(Q);
            let gain = ctx.create_gain()?;
            source.connect_with_audio_node(&later)?;
            later.connect_with_audio_node(&dull)?;
            dull.connect_with_audio_node(&gain)?;
            gain.connect_with_audio_node_and_output_and_input(&both, 0, side)?;
            Ok((later, dull, gain))
        };
        Ok(Self {
            from,
            ears: [ear(0)?, ear(1)?],
            ends,
        })
    }

    /// Have `ears` hear it: at once, or gliding there from `now`.
    fn hear(&self, ears: &Ears, now: Option<f64>) {
        for ((later, dull, gain), heard) in self.ears.iter().zip(ears.hear(Some(self.from))) {
            let all = [
                (later.delay_time(), heard.later),
                (dull.frequency(), heard.hz),
                (gain.gain(), heard.gain),
            ];
            for (what, to) in all {
                match now {
                    Some(now) => drop(what.set_target_at_time(to, now, 0.017)),
                    None => what.set_value(to),
                }
            }
        }
    }
}

/// What sounds go into to come out of `ctx` `pressed`, all together.
fn press(ctx: &AudioContext) -> Result<GainNode, JsValue> {
    // (A shaper takes what's from -1 to 1.)
    let (all, shaper): (_, WaveShaperNode) = (ctx.create_gain()?, ctx.create_wave_shaper()?);
    all.gain().set_value(1.0 / LOUDEST);
    let half = (PRESSED_AT / 2) as f32;
    let at = |k: usize| pressed((k as f32 - half) / half * LOUDEST);
    let curve: Vec<f32> = (0..PRESSED_AT).map(at).collect();
    // (Copied first, as in `Loading::piece`.)
    shaper.set_curve_opt_f32_array(Some(&js_sys::Float32Array::from(&curve[..])));
    all.connect_with_audio_node(&shaper)?;
    shaper.connect_with_audio_node(&ctx.destination())?;
    Ok(all)
}

/// Browsers only let audio start after a click or key press, so the
/// context is made at the first `wake`.
#[derive(Default)]
pub struct Output {
    ctx: Option<AudioContext>,
    /// When it was last told to start or go on.
    woken: Option<Instant>,
    /// All there is goes through this, to come out `pressed`.
    all: Option<GainNode>,
    /// What's outdoors goes through this.
    muffle: Option<BiquadFilterNode>,
    /// What it's to let through, if that's been said.
    through: Option<f32>,
    clips: HashMap<Key, AudioBuffer>,
    /// Long ones, copied some each frame.
    loading: VecDeque<Loading>,
    /// What's playing that's somewhere.
    placed: Vec<Placed>,
    /// When each that's playing is over, by the context's clock.
    ends: Vec<f64>,
    /// The ambiences going round, and how loud each is.
    rounds: [Option<(web_sys::AudioBufferSourceNode, web_sys::GainNode)>; AMBIENCES],
}

impl Output {
    pub fn open() -> Option<Self> {
        Some(Self::default())
    }

    /// Whether sounds can be loaded.
    pub fn ready(&self) -> bool {
        self.ctx.is_some()
    }

    /// Whether a sound played now is heard now. (While the context's
    /// paused they'd gather, and all go off when it goes on.)
    pub fn hears(&self) -> bool {
        let running = |c: &AudioContext| c.state() == AudioContextState::Running;
        self.ctx.as_ref().is_some_and(running) || self.woken.is_some_and(|t| t.elapsed() < STARTING)
    }

    pub fn wake(&mut self) {
        use AudioContextState::{Closed, Running};
        match &self.ctx {
            None => match AudioContext::new() {
                Ok(c) => {
                    self.all = press(&c).inspect_err(|e| log::warn!("audio: {e:?}")).ok();
                    self.muffle = self.filter(&c).ok();
                    self.ctx = Some(c);
                    self.woken = Some(Instant::now());
                }
                Err(e) => log::warn!("audio: {e:?}"),
            },
            // (Not only when suspended: Safari has "interrupted", too.)
            Some(c) if !matches!(c.state(), Running | Closed) => {
                let _ = c.resume();
                self.woken = Some(Instant::now());
            }
            Some(_) => {}
        }
    }

    pub fn hide(&mut self, hidden: bool) {
        match &self.ctx {
            Some(c) if hidden => {
                let _ = c.suspend();
                self.woken = None;
            }
            Some(_) => self.wake(),
            None => {}
        }
    }

    fn filter(&self, ctx: &AudioContext) -> Result<BiquadFilterNode, JsValue> {
        let f = ctx.create_biquad_filter()?;
        f.set_type(web_sys::BiquadFilterType::Lowpass);
        f.frequency()
            .set_value(self.through.unwrap_or(super::cutoff(0.0)));
        f.q().set_value(Q);
        f.connect_with_audio_node(&self.to(ctx, false))?;
        Ok(f)
    }

    /// Where a sound goes from its own controls.
    fn to(&self, ctx: &AudioContext, outside: bool) -> web_sys::AudioNode {
        match (&self.muffle, &self.all) {
            (Some(f), _) if outside => f.clone().into(),
            (_, Some(all)) => all.clone().into(),
            _ => ctx.destination().into(),
        }
    }

    /// Let only what's lower than `hz` through from outdoors.
    pub fn muffle(&mut self, hz: f32) {
        self.through = Some(hz);
        if let (Some(ctx), Some(f)) = (&self.ctx, &self.muffle) {
            // (Gliding there over a few frames, not in steps.)
            let _ = f
                .frequency()
                .set_target_at_time(hz, ctx.current_time(), 0.03);
        }
    }

    pub fn has(&self, key: Key) -> bool {
        self.clips.contains_key(&key)
    }

    pub fn forget(&mut self, key: Key) {
        self.clips.remove(&key);
        self.loading.retain(|l| l.key != key);
    }

    /// Take `clip`: a short one at once, a long one by `load_more`.
    pub fn load(&mut self, key: Key, clip: Clip) {
        let Some(ctx) = &self.ctx else {
            return;
        };
        let moments = clip.samples.len() / clip.channels;
        match ctx.create_buffer(clip.channels as u32, moments as u32, clip.rate) {
            Ok(buffer) => {
                let loading = Loading {
                    key,
                    clip,
                    buffer,
                    done: 0,
                };
                self.load_piece(loading);
            }
            Err(e) => log::warn!("audio: {e:?}"),
        }
    }

    fn load_piece(&mut self, mut loading: Loading) {
        match loading.piece() {
            Ok(true) => {
                self.clips.insert(loading.key, loading.buffer);
            }
            Ok(false) => self.loading.push_front(loading),
            Err(e) => log::warn!("audio: {e:?}"),
        }
    }

    /// Go on with the long ones `until` then, a piece at least.
    pub fn load_more(&mut self, until: Instant) {
        while let Some(loading) = self.loading.pop_front() {
            self.load_piece(loading);
            if Instant::now() >= until {
                break;
            }
        }
    }

    /// The player's ears are `ears`, for what's playing as well.
    pub fn hear_from(&mut self, ears: &Ears) {
        let Some(ctx) = &self.ctx else {
            return;
        };
        let now = ctx.current_time();
        self.placed.retain(|p| p.ends > now);
        for p in &self.placed {
            p.hear(ears, Some(now));
        }
    }

    pub fn play(&mut self, key: Key, voice: Voice, ears: &Ears) {
        let (Some(ctx), Some(buffer)) = (&self.ctx, self.clips.get(&key)) else {
            return;
        };
        let now = ctx.current_time();
        self.ends.retain(|&e| e > now);
        if self.ends.len() >= MAX_VOICES {
            return;
        }
        let ends = now + voice.delay as f64 + buffer.duration() / voice.pitch.max(0.1) as f64;
        let play = || -> Result<Option<Placed>, JsValue> {
            let source = ctx.create_buffer_source()?;
            source.set_buffer(Some(buffer));
            source.playback_rate().set_value(voice.pitch);
            let to = self.to(ctx, voice.outside);
            let gain = ctx.create_gain()?;
            gain.gain().set_value(voice.volume);
            source.connect_with_audio_node(&gain)?;
            let placed = match voice.from {
                Some(from) => {
                    let placed = Placed::new(ctx, &gain, &to, from, ends)?;
                    placed.hear(ears, None);
                    Some(placed)
                }
                None => {
                    gain.connect_with_audio_node(&to)?;
                    None
                }
            };
            source.start_with_when(ctx.current_time() + voice.delay as f64)?;
            Ok(placed)
        };
        match play() {
            Ok(placed) => {
                self.placed.extend(placed);
                self.ends.push(ends);
            }
            Err(e) => log::warn!("audio: {e:?}"),
        }
    }

    /// Have ambience `i` go round.
    pub fn start(&mut self, i: usize, key: Key) {
        let (Some(ctx), Some(buffer)) = (&self.ctx, self.clips.get(&key)) else {
            return;
        };
        let start = || -> Result<_, JsValue> {
            let source = ctx.create_buffer_source()?;
            source.set_buffer(Some(buffer));
            source.set_loop(true);
            let gain = ctx.create_gain()?;
            gain.gain().set_value(0.0);
            source.connect_with_audio_node(&gain)?;
            gain.connect_with_audio_node(&self.to(ctx, Ambience::ALL[i].outside()))?;
            source.start()?;
            Ok((source, gain))
        };
        match start() {
            Ok(round) => self.rounds[i] = Some(round),
            Err(e) => log::warn!("audio: {e:?}"),
        }
    }

    /// Have it end, and forget it.
    pub fn stop(&mut self, i: usize, key: Key) {
        if let Some((source, gain)) = self.rounds[i].take() {
            // (Stopped, too: one that's only disconnected goes round
            // unheard forever, and its 7 MB are never given back.)
            #[allow(deprecated)]
            let _ = source.stop();
            let _ = source.disconnect();
            let _ = gain.disconnect();
        }
        self.clips.remove(&key);
    }

    pub fn set_ambience(&mut self, volumes: Mix) {
        let Some(ctx) = &self.ctx else {
            return;
        };
        for (round, v) in self.rounds.iter().zip(volumes) {
            if let Some((_, gain)) = round {
                // (A third of the way there: most of it by `EASE`.)
                let _ = gain
                    .gain()
                    .set_target_at_time(v, ctx.current_time(), EASE as f64 / 3.0);
            }
        }
    }
}
