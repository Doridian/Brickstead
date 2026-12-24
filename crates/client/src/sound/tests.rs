use std::sync::mpsc::channel;

use superbrick_common::threads::Mutex;

use super::unpack::{Asked, Unpacking, Wanted, unpack_all};
use super::*;

fn unpacked(file: File) -> Clip {
    let mut u = Unpacking::new(file.bytes.into()).expect("a sound file");
    while u.step() {}
    u.done()
}

fn rms(s: &[i16]) -> f32 {
    let sum: f64 = s.iter().map(|&v| (v as f64 / 32768.0).powi(2)).sum();
    (sum / s.len() as f64).sqrt() as f32
}

const SOUNDS: [Sound; 70] = [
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
    Sound::CoyoteYip,
    Sound::Cricket,
    Sound::Dog,
    Sound::ShipHorn,
    Sound::Drip,
    Sound::Rockfall,
    Sound::Groan,
    Sound::Chime,
    Sound::HoundGrowl,
    Sound::HoundLeap,
    Sound::IronHit,
    Sound::FallsApart,
    Sound::Kindle,
    Sound::EmberBurst,
    Sound::Wrecker,
    Sound::Creak,
    Sound::Slam,
    Sound::Cackle,
    Sound::Cast,
    Sound::Blink,
    Sound::StarBurst,
    Sound::Whinny,
    Sound::Snort,
    Sound::Fairy,
    Sound::Moth,
    Sound::Whale,
    Sound::Bat,
];

#[test]
fn every_sound_starts_at_once_and_ends_quietly() {
    for sound in SOUNDS {
        assert!(sound.takes().len() > 2, "{sound:?} would get old");
        for (k, &file) in sound.takes().iter().enumerate() {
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

/// What's waited for is unpacked before a long one asked for earlier.
#[test]
fn a_footstep_does_not_wait_for_the_rain() {
    let (rain, step) = (
        Ambience::Downpour.file(),
        Sound::Step(Ground::Grass).takes()[0],
    );
    let wanted = |file: File, soon| Wanted {
        file,
        soon,
        bytes: Some(file.bytes.into()),
    };
    let asked = Mutex::new(Asked {
        files: vec![wanted(rain, false), wanted(step, true)],
        going: true,
    });
    let (send, done) = channel();
    unpack_all(&asked, &send);
    let order: Vec<Key> = done.try_iter().map(|d| d.0).collect();
    assert_eq!(order, [key(step), key(rain)]);
    assert!(!asked.lock().unwrap().going);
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
