//! Sounds: short recordings (`crates/client/sounds`, made by
//! `tools/sounds.py`), several takes of each, so that repeats don't sound
//! mechanical; each is played a little higher or lower too. Only the menus'
//! ticks are synthesised.
//!
//! What goes on and on (rain, crickets, the sea) is some twenty seconds in
//! stereo that join up end to start ([`Ambience`]), played round and round,
//! only louder or softer as things go.
//!
//! They're Ogg Vorbis, unpacked when first wanted, a little a frame, and
//! kept. Natively they're mixed into a cpal output stream; in the browser
//! WebAudio does that. With no audio device the game carries on silently.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::io::Cursor;

use glam::DVec3;
use lewton::inside_ogg::OggStreamReader;
use web_time::{Duration, Instant};

use crate::tools::Struck;

/// What's walked on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    Brick,
    Grass,
    Sand,
    Snow,
    Wood,
}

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
    Step(Ground),
    /// A stroke, or a step in the shallows.
    Swim,
    /// Landing from a fall.
    Land,
    /// Falling or wading into water.
    Splash,
    /// An ice pick biting into a wall, scraping down it, and glancing off
    /// one it can't bite.
    Pick(Struck),
    Scrape,
    Glance,
    /// A sticky glove patted on a wall, and coming off it.
    Pat,
    Peel,
    /// Clothes, as one crouches or lies down or gets up.
    Rustle,
    /// A pick through the air.
    Swing,
    /// A grappling hook thrown, and catching, and its rope pulled in.
    Throw,
    Catch,
    Reel,
    /// A glider spreading, and folding.
    Wing,
    Fold,
    /// A chat line arriving.
    Chat,
    /// Picking a shape, colour or turn.
    Tick,
    /// Thunder, `near` 1 close by (a crack, then rolling) to 0 far away
    /// (a low rumble).
    Thunder {
        near: f32,
    },
    /// Lightning's from cloud to cloud, crackling across the sky.
    SkyThunder,
    /// A volcano's, and the ground shaking by it.
    Eruption,
    Quake,
    /// A wolf's, far over the hills.
    Howl,
    /// A bear's, low: that's near enough.
    Growl,
    /// One charging.
    BearRoar,
    LionRoar,
    TigerRoar,
    /// A panther's, or any big cat's that has none of its own: low, and like
    /// sawing.
    BigCat,
    Cougar,
    Cheetah,
    SnowLeopard,
    /// A big animal's blow.
    PawHit,
    /// An angry one's.
    Stag,
    Hedgehog,
    SkunkStamp,
    SkunkSpray,
    RabbitThump,
    /// A fox's: three hoarse yaps, [`BARK_EVERY`] apart.
    Bark,
    Quack,
    Duckling,
    Songbird,
    Parrot,
    Deer,
    Raccoon,
    Cat,
    Squirrel,
    Bee,
    /// Seen near by, and heard from afar, too (`soundscape`).
    Crow,
    Coyote,
    // Flocks passing over.
    Goose,
    Gull,
    /// One's long laughing call, its alarm, and what it says to itself.
    GullLong,
    GullAlarm,
    GullMutter,
    /// One diving into the sea, and taking off.
    GullDive,
    GullFlap,
    Starlings,
    // Heard from afar, never seen (see `soundscape`).
    Owl,
    Woodpecker,
    Frog,
    Eagle,
    JungleCall,
    Cricket,
    Dog,
    ShipHorn,
    Drip,
    Rockfall,
    Ice,
    Groan,
    Chime,
}

/// Seconds from one of a fox's yaps to the next.
pub const BARK_EVERY: f64 = 0.3;

/// The files of a sound's takes. (Statics, so that each is there once: they're
/// known by where they are.)
macro_rules! takes {
    ($name:literal: $($k:literal)*) => {
        {
            static TAKES: &[File] =
                &[$(include_bytes!(concat!("../sounds/", $name, "_", $k, ".ogg"))),*];
            TAKES
        }
    };
}

/// A sound file.
type File = &'static [u8];

impl Sound {
    /// Its takes, of which one's played.
    fn takes(self) -> &'static [File] {
        match self {
            Sound::Place { .. } => takes!("place": 1 2 3 4 5 6),
            Sound::Break { .. } => takes!("break": 1 2 3 4 5),
            Sound::Step(Ground::Brick) => takes!("step_brick": 1 2 3 4 5 6),
            Sound::Step(Ground::Grass) => takes!("step_grass": 1 2 3 4 5 6),
            Sound::Step(Ground::Sand) => takes!("step_sand": 1 2 3 4 5 6),
            Sound::Step(Ground::Snow) => takes!("step_snow": 1 2 3 4 5 6),
            Sound::Step(Ground::Wood) => takes!("step_wood": 1 2 3 4 5),
            Sound::Swim => takes!("swim": 1 2 3 4 5),
            Sound::Land => takes!("land": 1 2 3 4),
            Sound::Splash => takes!("splash": 1 2 3 4),
            Sound::Pick(Struck::Ice) => takes!("pick_ice": 1 2 3 4 5),
            Sound::Pick(Struck::Rock) => takes!("pick_rock": 1 2 3 4 5),
            Sound::Pick(Struck::Snow) => takes!("pick_snow": 1 2 3 4),
            Sound::Pick(Struck::Soil) => takes!("pick_soil": 1 2 3 4),
            Sound::Pick(Struck::Wood) => takes!("pick_wood": 1 2 3 4),
            Sound::Pick(Struck::Brick) => takes!("claw_brick": 1 2 3 4),
            Sound::Pat => takes!("glove_pat": 1 2 3 4),
            Sound::Peel => takes!("glove_peel": 1 2 3 4),
            Sound::Rustle => takes!("rustle": 1 2 3 4),
            Sound::Scrape => takes!("pick_scrape": 1 2 3),
            Sound::Glance => takes!("pick_glance": 1 2 3 4),
            Sound::Swing => Sound::Swim.takes(),
            Sound::Throw => takes!("hook_throw": 1 2 3),
            Sound::Catch => takes!("hook_catch": 1 2 3 4),
            Sound::Reel => takes!("rope_creak": 1 2 3 4),
            Sound::Wing => takes!("wing_open": 1 2 3),
            Sound::Fold => takes!("wing_fold": 1 2 3),
            Sound::Chat | Sound::Tick => &[],
            Sound::Thunder { near } if near > 0.85 => takes!("thunder_near": 1 2 3 4),
            Sound::Thunder { near } if near > 0.3 => takes!("thunder_mid": 1 2 3 4),
            Sound::Thunder { .. } => takes!("thunder_far": 1 2 3 4),
            Sound::SkyThunder => takes!("thunder_sky": 1 2 3 4),
            Sound::Eruption => takes!("eruption": 1 2 3 4),
            Sound::Quake => takes!("quake": 1 2 3),
            Sound::Howl => takes!("howl": 1 2 3 4),
            Sound::Growl => takes!("growl": 1 2 3 4),
            Sound::BearRoar => takes!("bear_roar": 1 2 3 4),
            Sound::LionRoar => takes!("lion_roar": 1 2 3),
            Sound::TigerRoar => takes!("tiger_roar": 1 2 3),
            Sound::BigCat => takes!("big_cat": 1 2 3 4),
            Sound::Cougar => takes!("cougar": 1 2 3),
            Sound::Cheetah => takes!("cheetah": 1 2 3 4),
            Sound::SnowLeopard => takes!("snow_leopard": 1 2 3),
            Sound::PawHit => takes!("paw_hit": 1 2 3 4),
            Sound::Stag => takes!("stag": 1 2 3),
            Sound::Hedgehog => takes!("hedgehog": 1 2 3 4),
            Sound::SkunkStamp => takes!("skunk_stamp": 1 2 3),
            Sound::SkunkSpray => takes!("skunk_spray": 1 2 3),
            Sound::RabbitThump => takes!("rabbit_thump": 1 2 3),
            Sound::Bark => takes!("yap": 1 2 3 4 5),
            Sound::Quack => takes!("quack": 1 2 3 4 5),
            Sound::Duckling => takes!("duckling": 1 2 3 4),
            Sound::Songbird => takes!("songbird": 1 2 3 4 5 6 7 8 9 10),
            Sound::Parrot => takes!("parrot": 1 2 3 4 5),
            Sound::Deer => takes!("deer": 1 2 3 4),
            Sound::Raccoon => takes!("raccoon": 1 2 3 4),
            Sound::Cat => takes!("cat": 1 2 3 4 5),
            Sound::Squirrel => takes!("squirrel": 1 2 3 4),
            Sound::Bee => takes!("bee": 1 2 3 4),
            Sound::Goose => takes!("goose": 1 2 3 4 5 6),
            Sound::Gull => takes!("gull": 1 2 3 4 5 6),
            Sound::GullLong => takes!("gull_long": 1 2 3),
            Sound::GullAlarm => takes!("gull_alarm": 1 2 3 4),
            Sound::GullMutter => takes!("gull_mutter": 1 2 3 4),
            Sound::GullDive => takes!("gull_dive": 1 2 3),
            Sound::GullFlap => takes!("gull_flap": 1 2 3),
            Sound::Starlings => takes!("starlings": 1 2 3 4),
            Sound::Owl => takes!("owl": 1 2 3 4),
            Sound::Woodpecker => takes!("woodpecker": 1 2 3 4),
            Sound::Crow => takes!("crow": 1 2 3 4),
            Sound::Frog => takes!("frog": 1 2 3 4 5),
            Sound::Eagle => takes!("eagle": 1 2 3),
            Sound::JungleCall => takes!("jungle_call": 1 2 3 4 5),
            Sound::Coyote => takes!("coyote": 1 2 3),
            Sound::Cricket => takes!("cricket": 1 2 3 4 5 6),
            Sound::Dog => takes!("dog": 1 2 3),
            Sound::ShipHorn => takes!("ship_horn": 1 2 3),
            Sound::Drip => takes!("drip": 1 2 3 4 5),
            Sound::Rockfall => takes!("rockfall": 1 2 3 4),
            Sound::Ice => takes!("ice": 1 2 3 4),
            Sound::Groan => takes!("groan": 1 2 3 4 5),
            Sound::Chime => takes!("chime": 1 2 3 4 5),
        }
    }

    /// How loud it is by itself (the files are all as loud as they go), and
    /// how much its pitch varies either way.
    fn level(self) -> (f32, f32) {
        match self {
            Sound::Place { .. } => (0.5, 0.05),
            Sound::Break { .. } => (0.45, 0.06),
            Sound::Step(_) => (0.16, 0.09),
            Sound::Swim => (0.2, 0.08),
            Sound::Land => (0.4, 0.05),
            Sound::Splash => (0.5, 0.06),
            Sound::Pick(_) => (0.35, 0.1),
            Sound::Scrape | Sound::Glance => (0.3, 0.12),
            Sound::Pat => (0.35, 0.1),
            Sound::Peel => (0.25, 0.12),
            Sound::Rustle => (0.2, 0.1),
            Sound::Swing => (0.15, 0.1),
            Sound::Throw => (0.35, 0.08),
            Sound::Catch => (0.5, 0.05),
            Sound::Reel => (0.2, 0.12),
            Sound::Wing | Sound::Fold => (0.45, 0.06),
            Sound::Chat | Sound::Tick => (1.0, 0.0),
            Sound::Thunder { .. } | Sound::Eruption | Sound::Quake => (1.0, 0.08),
            Sound::SkyThunder => (0.8, 0.1),
            Sound::Howl | Sound::Growl | Sound::BigCat => (0.5, 0.05),
            Sound::BearRoar | Sound::LionRoar | Sound::TigerRoar | Sound::PawHit => (0.7, 0.06),
            Sound::Hedgehog | Sound::RabbitThump | Sound::Cheetah => (0.25, 0.08),
            Sound::Bark | Sound::Goose | Sound::Gull => (0.45, 0.06),
            Sound::GullLong | Sound::GullAlarm => (0.4, 0.08),
            Sound::GullMutter | Sound::GullFlap => (0.25, 0.1),
            Sound::GullDive => (0.35, 0.1),
            Sound::Bee => (0.2, 0.08),
            Sound::Cricket => (0.12, 0.1),
            Sound::Duckling | Sound::Squirrel | Sound::Raccoon | Sound::Deer => (0.25, 0.06),
            _ => (0.35, 0.05),
        }
    }

    /// How far off (units) it's half as loud: howls carry; most are only
    /// heard near by.
    fn reach(self) -> f64 {
        match self {
            Sound::Howl | Sound::LionRoar => 2500.0,
            Sound::Cougar | Sound::TigerRoar => 1500.0,
            Sound::Hedgehog => 150.0,
            Sound::Coyote => 2000.0,
            Sound::Goose => 1600.0,
            Sound::Crow => 900.0,
            Sound::Bark | Sound::Gull | Sound::GullLong | Sound::GullAlarm | Sound::Starlings => {
                1200.0
            }
            Sound::Bee => 120.0,
            _ => 500.0,
        }
    }

    /// Whether it's of the world round about, not something done: as loud
    /// as the player has nature.
    fn wild(self) -> bool {
        !matches!(
            self,
            Sound::Place { .. }
                | Sound::Break { .. }
                | Sound::Step(_)
                | Sound::Swim
                | Sound::Land
                | Sound::Splash
                | Sound::Pick(_)
                | Sound::Scrape
                | Sound::Glance
                | Sound::Pat
                | Sound::Peel
                | Sound::Rustle
                | Sound::Swing
                | Sound::Throw
                | Sound::Catch
                | Sound::Reel
                | Sound::Wing
                | Sound::Fold
                | Sound::Chat
                | Sound::Tick
        )
    }
}

impl Sound {
    /// Whether it's heard from outdoors: dully, from in a house.
    fn outside(self) -> bool {
        self.wild()
            && !matches!(
                self,
                Sound::Drip | Sound::Rockfall | Sound::Groan | Sound::Quake
            )
    }
}

/// Sounds that go on for as long as they last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambience {
    /// Single drops, near by: on bricks, in puddles.
    Patter,
    /// The rush of heavy rain all round.
    Downpour,
    /// Rain on the roof one's under.
    Roof,
    /// Wind, rising and falling: all that's heard of snow.
    Wind,
    Breeze,
    /// Birds in the woods, by day.
    Woods,
    Crickets,
    Jungle,
    JungleNight,
    Desert,
    Sea,
    Stream,
    Waterfall,
    City,
    Cave,
    /// Far under the ground.
    Depths,
    Lava,
    /// Up among the sky islands.
    Heights,
    Underwater,
}

const AMBIENCES: usize = Ambience::ALL.len();

/// How loud each ambience is.
pub type Mix = [f32; AMBIENCES];

impl Ambience {
    pub const ALL: [Self; 19] = [
        Self::Patter,
        Self::Downpour,
        Self::Roof,
        Self::Wind,
        Self::Breeze,
        Self::Woods,
        Self::Crickets,
        Self::Jungle,
        Self::JungleNight,
        Self::Desert,
        Self::Sea,
        Self::Stream,
        Self::Waterfall,
        Self::City,
        Self::Cave,
        Self::Depths,
        Self::Lava,
        Self::Heights,
        Self::Underwater,
    ];

    /// Whether it's outdoors: heard dully from in a house.
    fn outside(self) -> bool {
        !matches!(
            self,
            Self::Roof
                | Self::Stream
                | Self::Waterfall
                | Self::Cave
                | Self::Depths
                | Self::Lava
                | Self::Underwater
        )
    }

    fn file(self) -> File {
        macro_rules! round {
            ($name:literal) => {{
                static ROUND: File = include_bytes!(concat!("../sounds/", $name, ".ogg"));
                ROUND
            }};
        }
        match self {
            Self::Patter => round!("patter"),
            Self::Downpour => round!("downpour"),
            Self::Roof => round!("roof"),
            Self::Wind => round!("wind"),
            Self::Breeze => round!("breeze"),
            Self::Woods => round!("woods"),
            Self::Crickets => round!("crickets"),
            Self::Jungle => round!("jungle"),
            Self::JungleNight => round!("jungle_night"),
            Self::Desert => round!("desert"),
            Self::Sea => round!("sea"),
            Self::Stream => round!("stream"),
            Self::Waterfall => round!("waterfall"),
            Self::City => round!("city"),
            Self::Cave => round!("cave"),
            Self::Depths => round!("depths"),
            Self::Lava => round!("lava"),
            Self::Heights => round!("heights"),
            Self::Underwater => round!("underwater"),
        }
    }
}

/// How long a change of loudness takes, in seconds.
const EASE: f32 = 0.6;
/// Ambiences not heard for this long are forgotten: they're a few MB each.
const FORGET: Duration = Duration::from_secs(60);
/// How long a frame spends unpacking, at least and at most, and between
/// those what share of its time (so that it's done in time where frames
/// are slow, too).
const UNPACKING: [Duration; 2] = [Duration::from_micros(1200), Duration::from_millis(25)];
const UNPACKING_SHARE: u32 = 14;
/// A sound that couldn't be played for this long isn't any more.
const LATE: Duration = Duration::from_millis(400);

/// Overall loudness.
const MASTER: f32 = 0.5;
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

/// A sound unpacked: its channels one after another in each moment.
struct Clip {
    channels: usize,
    rate: f32,
    samples: Vec<i16>,
}

/// How much more of a round there is at each end of its file (moments).
const SPARE: usize = 2048;

/// One being unpacked.
struct Unpacking {
    reader: OggStreamReader<Cursor<File>>,
    clip: Clip,
}

impl Unpacking {
    fn new(file: File) -> Option<Self> {
        let reader = OggStreamReader::new(Cursor::new(file))
            .map_err(|e| log::warn!("sound: {e}"))
            .ok()?;
        let clip = Clip {
            channels: reader.ident_hdr.audio_channels as usize,
            rate: reader.ident_hdr.audio_sample_rate as f32,
            samples: Vec::new(),
        };
        Some(Self { reader, clip })
    }

    /// What came of it. Rounds have a bit more of themselves at both ends,
    /// as Vorbis is rough there: that's cut off, going over from what
    /// follows the end into the start, which aren't quite the same.
    fn done(self) -> Clip {
        let mut clip = self.clip;
        if clip.channels == 2 && clip.samples.len() > 4 * SPARE {
            let on = clip.samples.split_off(clip.samples.len() - 2 * SPARE);
            clip.samples.drain(..2 * SPARE);
            for (i, (s, on)) in clip.samples.iter_mut().zip(on).enumerate() {
                let k = (i / 2) as f32 / SPARE as f32;
                *s = (on as f32 * (1.0 - k) + *s as f32 * k) as i16;
            }
        }
        clip
    }

    /// A little further; whether there's more.
    fn step(&mut self) -> bool {
        match self.reader.read_dec_packet_itl() {
            Ok(Some(some)) => {
                self.clip.samples.extend(some);
                true
            }
            Ok(None) => false,
            Err(e) => {
                log::warn!("sound: {e}");
                false
            }
        }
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

/// The highest pitch (Hz) that comes through from outdoors when one's `much`
/// (0 to 1) shut in: walls let through the low ones.
fn cutoff(much: f32) -> f32 {
    const OPEN: f32 = 18_000.0;
    const SHUT: f32 = 420.0;
    OPEN * (SHUT / OPEN).powf(much.clamp(0.0, 1.0))
}

/// What a clip is known by: where its file is, or its sound for the
/// menus'.
type Key = usize;

fn key(file: File) -> Key {
    file.as_ptr() as usize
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
    /// What's to be unpacked, first come first served, and what's to be
    /// played once it is.
    unpack: Vec<(File, Option<Unpacking>)>,
    waiting: Vec<(Key, Voice, Instant)>,
    unpacked: Instant,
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
        let out = Output::open();
        if out.is_none() {
            log::warn!("no audio output: playing silently");
        }
        // What's heard first, and mustn't come late.
        let soon = [Sound::Place { size: 0.0 }, Sound::Break { size: 0.0 }];
        let unpack = soon.iter().flat_map(|s| s.takes()).map(|&f| (f, None));
        Self {
            out,
            rng: Rng::default(),
            muted,
            volume: 1.0,
            weather: 1.0,
            muffled: 0.0,
            ear: (DVec3::ZERO, DVec3::X),
            unpack: unpack.collect(),
            waiting: Vec::new(),
            unpacked: Instant::now(),
            last: HashMap::new(),
            wanted: [0.0; AMBIENCES],
            going: [false; AMBIENCES],
            heard: [None; AMBIENCES],
        }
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
        self.unpack();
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
        let volumes = volumes.map(|v| v * loud * MASTER);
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
                } else if !self.unpack.iter().any(|u| key(u.0) == key(file)) {
                    self.unpack.push((file, None));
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

    /// Unpack some of what's to be.
    fn unpack(&mut self) {
        let Some(out) = self.out.as_mut().filter(|o| o.ready()) else {
            return;
        };
        let start = Instant::now();
        let frame = start - std::mem::replace(&mut self.unpacked, start);
        let most = (frame / UNPACKING_SHARE).clamp(UNPACKING[0], UNPACKING[1]);
        // (Those something waits for before the long ones.)
        while start.elapsed() < most && !self.unpack.is_empty() {
            let asked = |f: File| self.waiting.iter().any(|w| w.0 == key(f));
            let i = (self.unpack.iter().position(|u| asked(u.0))).unwrap_or(0);
            let (file, going) = &mut self.unpack[i];
            let file = *file;
            if going.is_none() {
                *going = Unpacking::new(file);
            }
            let more = going.as_mut().is_some_and(|g| g.step());
            if more {
                continue;
            }
            if let (_, Some(done)) = self.unpack.remove(i) {
                out.load(key(file), done.done());
            }
        }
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
        if !out.ready() {
            return;
        }
        let (level, varies) = sound.level();
        let wild = if sound.wild() { self.weather } else { 1.0 };
        let mut voice = Voice {
            volume: volume * level * wild * self.volume * MASTER,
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
            if !self.unpack.iter().any(|u| key(u.0) == key(file)) {
                self.unpack.push((file, None));
            }
        }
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
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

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
            let side = |pan: f32| voice.volume * (1.0 + pan).min(1.0);
            Self {
                at: -(voice.delay * clip.rate) as f64,
                step: step * voice.pitch as f64,
                gains: [side(-voice.pan), side(voice.pan)],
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

        pub fn has(&self, key: Key) -> bool {
            self.clips.contains_key(&key)
        }

        pub fn load(&mut self, key: Key, clip: Clip) {
            self.clips.insert(key, Arc::new(clip));
        }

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
}

#[cfg(target_arch = "wasm32")]
mod output {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use wasm_bindgen::JsValue;

    use super::{AMBIENCES, Ambience, Clip, EASE, Key, Mix, Voice};

    /// Browsers only let audio start after a click or key press, so the
    /// context is made at the first `wake`.
    #[derive(Default)]
    pub struct Output {
        ctx: RefCell<Option<web_sys::AudioContext>>,
        /// What's outdoors goes through this.
        muffle: RefCell<Option<web_sys::BiquadFilterNode>>,
        /// What it's to let through, if that's been said.
        through: Option<f32>,
        clips: HashMap<Key, web_sys::AudioBuffer>,
        /// The ambiences going round, and how loud each is.
        rounds: [Option<(web_sys::AudioBufferSourceNode, web_sys::GainNode)>; AMBIENCES],
    }

    impl Output {
        pub fn open() -> Option<Self> {
            Some(Self::default())
        }

        pub fn ready(&self) -> bool {
            self.ctx.borrow().is_some()
        }

        pub fn wake(&self) {
            let mut ctx = self.ctx.borrow_mut();
            match &*ctx {
                None => match web_sys::AudioContext::new() {
                    Ok(c) => {
                        let make = || -> Result<_, JsValue> {
                            let f = c.create_biquad_filter()?;
                            f.set_type(web_sys::BiquadFilterType::Lowpass);
                            f.frequency()
                                .set_value(self.through.unwrap_or(super::cutoff(0.0)));
                            f.q().set_value(0.0);
                            f.connect_with_audio_node(&c.destination())?;
                            Ok(f)
                        };
                        *self.muffle.borrow_mut() = make().ok();
                        *ctx = Some(c)
                    }
                    Err(e) => log::warn!("audio: {e:?}"),
                },
                Some(c) if c.state() == web_sys::AudioContextState::Suspended => {
                    let _ = c.resume();
                }
                Some(_) => {}
            }
        }

        /// Where a sound goes from its own controls.
        fn to(&self, ctx: &web_sys::AudioContext, outside: bool) -> web_sys::AudioNode {
            match &*self.muffle.borrow() {
                Some(f) if outside => f.clone().into(),
                _ => ctx.destination().into(),
            }
        }

        /// Let only what's lower than `hz` through from outdoors.
        pub fn muffle(&mut self, hz: f32) {
            self.through = Some(hz);
            if let Some(f) = &*self.muffle.borrow() {
                f.frequency().set_value(hz);
            }
        }

        pub fn has(&self, key: Key) -> bool {
            self.clips.contains_key(&key)
        }

        pub fn load(&mut self, key: Key, clip: Clip) {
            let ctx = self.ctx.borrow();
            let Some(ctx) = ctx.as_ref() else {
                return;
            };
            let make = || -> Result<web_sys::AudioBuffer, JsValue> {
                let moments = clip.samples.len() / clip.channels;
                let buffer = ctx.create_buffer(clip.channels as u32, moments as u32, clip.rate)?;
                for c in 0..clip.channels {
                    let samples: Vec<f32> = (clip.samples[c..].iter())
                        .step_by(clip.channels)
                        .map(|&s| s as f32 / 32768.0)
                        .collect();
                    // (Copied first: ours are in memory shared between
                    // threads, which this doesn't take.)
                    let samples = js_sys::Float32Array::from(&samples[..]);
                    buffer.copy_to_channel_with_f32_array(&samples, c as i32)?;
                }
                Ok(buffer)
            };
            match make() {
                Ok(buffer) => {
                    self.clips.insert(key, buffer);
                }
                Err(e) => log::warn!("audio: {e:?}"),
            }
        }

        pub fn play(&mut self, key: Key, voice: Voice) {
            let ctx = self.ctx.borrow();
            let (Some(ctx), Some(buffer)) = (ctx.as_ref(), self.clips.get(&key)) else {
                return;
            };
            let play = || -> Result<(), JsValue> {
                let source = ctx.create_buffer_source()?;
                source.set_buffer(Some(buffer));
                source.playback_rate().set_value(voice.pitch);
                let gain = ctx.create_gain()?;
                // (Panning leaves what's in the middle softer.)
                gain.gain()
                    .set_value(voice.volume * std::f32::consts::SQRT_2);
                let pan = ctx.create_stereo_panner()?;
                pan.pan().set_value(voice.pan.clamp(-1.0, 1.0));
                source.connect_with_audio_node(&gain)?;
                gain.connect_with_audio_node(&pan)?;
                pan.connect_with_audio_node(&self.to(ctx, voice.outside))?;
                source.start_with_when(ctx.current_time() + voice.delay as f64)?;
                Ok(())
            };
            if let Err(e) = play() {
                log::warn!("audio: {e:?}");
            }
        }

        /// Have ambience `i` go round.
        pub fn start(&mut self, i: usize, key: Key) {
            let ctx = self.ctx.borrow();
            let (Some(ctx), Some(buffer)) = (ctx.as_ref(), self.clips.get(&key)) else {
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
                let _ = source.disconnect();
                let _ = gain.disconnect();
            }
            self.clips.remove(&key);
        }

        pub fn set_ambience(&mut self, volumes: Mix) {
            let ctx = self.ctx.borrow();
            let Some(ctx) = ctx.as_ref() else {
                return;
            };
            for (round, v) in self.rounds.iter().zip(volumes) {
                if let Some((_, gain)) = round {
                    // (A third of the way there: most of it by `EASE`.)
                    let _ =
                        gain.gain()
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

    fn unpacked(file: File) -> Clip {
        let mut u = Unpacking::new(file).expect("a sound file");
        while u.step() {}
        u.done()
    }

    fn rms(s: &[i16]) -> f32 {
        let sum: f64 = s.iter().map(|&v| (v as f64 / 32768.0).powi(2)).sum();
        (sum / s.len() as f64).sqrt() as f32
    }

    const SOUNDS: [Sound; 50] = [
        Sound::Place { size: 0.0 },
        Sound::Break { size: 0.0 },
        Sound::Step(Ground::Brick),
        Sound::Step(Ground::Grass),
        Sound::Step(Ground::Sand),
        Sound::Step(Ground::Snow),
        Sound::Step(Ground::Wood),
        Sound::Swim,
        Sound::Land,
        Sound::Splash,
        Sound::Thunder { near: 1.0 },
        Sound::Thunder { near: 0.5 },
        Sound::Thunder { near: 0.0 },
        Sound::SkyThunder,
        Sound::Eruption,
        Sound::Quake,
        Sound::Howl,
        Sound::Growl,
        Sound::Bark,
        Sound::Quack,
        Sound::Duckling,
        Sound::Songbird,
        Sound::Parrot,
        Sound::Deer,
        Sound::Raccoon,
        Sound::Cat,
        Sound::Squirrel,
        Sound::Bee,
        Sound::Goose,
        Sound::Gull,
        Sound::GullLong,
        Sound::GullAlarm,
        Sound::GullMutter,
        Sound::GullDive,
        Sound::GullFlap,
        Sound::Starlings,
        Sound::Owl,
        Sound::Woodpecker,
        Sound::Crow,
        Sound::Frog,
        Sound::Eagle,
        Sound::JungleCall,
        Sound::Coyote,
        Sound::Cricket,
        Sound::Dog,
        Sound::ShipHorn,
        Sound::Drip,
        Sound::Rockfall,
        Sound::Groan,
        Sound::Chime,
    ];

    #[test]
    fn every_sound_starts_at_once_and_ends_quietly() {
        for sound in SOUNDS {
            assert!(sound.takes().len() > 2, "{sound:?} would get old");
            for (k, file) in sound.takes().iter().enumerate() {
                let c = unpacked(file);
                assert_eq!(c.channels, 1);
                let peak = |s: &[i16]| s.iter().fold(0, |m, v| m.max(v.unsigned_abs()));
                let all = peak(&c.samples);
                assert!(all > 20_000, "{sound:?} {k} is faint: {all}");
                let secs = c.samples.len() as f32 / c.rate;
                assert!((0.03..10.0).contains(&secs), "{sound:?} {k}: {secs} s");
                let end = peak(&c.samples[c.samples.len() - 40..]);
                assert!(end < all / 10, "{sound:?} {k} ends at {end}");
            }
        }
    }

    /// They go round without a click or a lull where they join, and aren't
    /// the same on both sides.
    #[test]
    fn ambiences_join_up() {
        for what in Ambience::ALL {
            let c = unpacked(what.file());
            assert_eq!(c.channels, 2, "{what:?}");
            let n = c.samples.len();
            assert!(n as f32 / c.rate / 2.0 > 15.0, "{what:?} is short");
            for side in 0..2 {
                let s: Vec<i16> = c.samples[side..].iter().step_by(2).copied().collect();
                // It goes over the join as it was going.
                let step = |a: i16, b: i16| (b as i32 - a as i32).abs();
                let about = [&s[s.len() - 200..], &s[..200]].concat();
                let most = (about.windows(2).enumerate())
                    .filter(|(i, _)| *i != 199)
                    .map(|(_, w)| step(w[0], w[1]))
                    .max()
                    .unwrap();
                let over = step(s[s.len() - 1], s[0]);
                assert!(over <= most * 3 / 2, "{what:?} clicks: {over} of {most}");
                // A quarter of a second over it isn't silent.
                let q = c.rate as usize / 8;
                let over: Vec<i16> = [&s[s.len() - q..], &s[..q]].concat();
                assert!(rms(&over) > 0.1 * rms(&s), "{what:?} has a lull");
            }
        }
    }

    /// From in a house, high sounds outdoors are all but gone and low ones
    /// aren't; what's in it too is as ever.
    #[test]
    fn walls_keep_high_sounds_out() {
        const RATE: f32 = 48_000.0;
        let loud = |hz: f32, outside: bool, shut: f32| {
            let wave = |i: usize| (i as f32 * hz / RATE * std::f32::consts::TAU).sin();
            let clip = std::sync::Arc::new(Clip {
                channels: 1,
                rate: RATE,
                samples: (0..9600).map(|i| (16384.0 * wave(i)) as i16).collect(),
            });
            let voice = Voice {
                volume: 1.0,
                pitch: 1.0,
                pan: 0.0,
                delay: 0.0,
                outside,
            };
            let mut p = output::Playing::default();
            p.voices.push(output::Running::new(clip, RATE, voice));
            p.through = 1.0 - (-std::f32::consts::TAU * cutoff(shut) / RATE).exp();
            (0..9600).map(|_| p.next(0.0)[0].abs()).fold(0.0, f32::max)
        };
        assert!(loud(4000.0, true, 1.0) < 0.05);
        assert!(loud(100.0, true, 1.0) > 0.4);
        assert!(loud(4000.0, true, 0.0) > 0.4);
        assert!(loud(4000.0, false, 1.0) > 0.45);
    }

    #[test]
    fn sounds_are_heard_from_their_side_and_run_out() {
        let clip = std::sync::Arc::new(Clip {
            channels: 1,
            rate: 100.0,
            samples: vec![16384; 100],
        });
        let voice = Voice {
            volume: 1.0,
            pitch: 2.0,
            pan: 0.5,
            delay: 0.1,
            outside: false,
        };
        let mut r = output::Running::new(clip, 200.0, voice);
        let all: Vec<[f32; 2]> = (0..200).map(|_| r.next(false)).collect();
        assert!(r.done());
        let loud = all.iter().filter(|s| s[1] > 0.0).count();
        // A hundred moments at the device's rate, being twice as fast.
        assert!((98..=101).contains(&loud), "{loud}");
        assert_eq!(all[0], [0.0; 2]);
        assert_eq!(all[60], [0.25, 0.5]);
    }
}
