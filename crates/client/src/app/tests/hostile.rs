//! What a server that means harm can't do to a game, and how long its longest
//! messages hold one up.

mod packs;

use std::time::Duration;

use brickstead_common::cable::Cable;
use brickstead_common::fauna::band::BandNews;
use brickstead_common::fauna::{Info, News, Species};
use brickstead_common::lattice::SectionPos;
use brickstead_common::pack::{Held, PIECE, THINGS};
use brickstead_common::protocol::bounds::UNPACKED;
use brickstead_common::protocol::{
    BeamOf, Bounded, Holding, Moved, PlayerNews, PlayerState, SectionData, ServerEnd, Shining,
    Sighting, from_wire, to_wire,
};
use glam::IVec3;

use super::*;

fn welcome() -> ServerMsg {
    ServerMsg::Welcome {
        seed: 1,
        gen_version: brickstead_worldgen::GEN_VERSION,
        spawn: SPAWN,
        yaw: None,
        kept: None,
        day: 0.5,
    }
}

/// On a server, as far as having loaded.
fn joined(app: &mut App) -> ServerEnd {
    joined_with(app, &[])
}

/// The same, with packs of `things`.
fn joined_with(app: &mut App, things: &[Held]) -> ServerEnd {
    let (end, server) = in_process();
    app.start(Session::blank(Some(end)), None);
    if !things.is_empty() {
        server.send(ServerMsg::Packs(things.to_vec())).unwrap();
    }
    server.send(welcome()).unwrap();
    app.hear_server();
    app.session.skip_loading();
    app.hear_server();
    server
}

/// Have the app hear the so many longest messages of a kind, a frame each,
/// till it leaves: why, if it does. Says how long the longest took, and how much
/// more memory was in use at most (by all the process: it's to be run alone).
fn hears(app: &mut App, kind: &str, n: u32) -> Option<String> {
    let server = joined(app);
    let make = KINDS.iter().find(|k| k.0 == kind).unwrap().1;
    let before = resident();
    let (mut worst, mut most, mut sent) = (Duration::ZERO, 0, 0);
    for k in 1..=n {
        let (msg, len, _) = longest(make, k);
        sent += len;
        if server.send(msg).is_err() {
            break;
        }
        let since = Instant::now();
        app.hear_server();
        worst = worst.max(since.elapsed());
        // (Else it's with the card, which a test hasn't got.)
        app.early = Default::default();
        most = most.max(resident().saturating_sub(before));
        if app.lost {
            break;
        }
    }
    let why = app.session.take_ended();
    println!(
        "{kind}: {} kB, {worst:?}, {} MB, {why:?}",
        sent >> 10,
        most >> 20
    );
    why
}

/// How much memory the process has, in bytes.
fn resident() -> usize {
    let all = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: usize = all.split(' ').nth(1).unwrap().parse().unwrap();
    pages * 4096
}

type Dense = fn(usize, u32) -> ServerMsg;

fn player(id: u32) -> PlayerState {
    PlayerState {
        id,
        pos: DVec3::ZERO,
        yaw: 0.0,
        pitch: 0.0,
        seated: false,
        holding: Holding::Nothing,
        light: Default::default(),
        posture: Default::default(),
        kit: Default::default(),
    }
}

fn plate() -> WireBrick {
    WireBrick {
        shape: 0,
        colour: 0,
        pos: [0; 3],
        orient: 0,
        state: 0,
    }
}

/// `n` of what there can be much of, the so manieth message of the kind.
const KINDS: &[(&str, Dense)] = &[
    ("Players", |n, k| {
        let of = |i| Sighting::new(&player(k * 1_000_000 + i as u32));
        ServerMsg::Players(PlayerNews {
            here: (0..n).map(of).collect(),
            gone: Vec::new(),
        })
    }),
    ("Names", |n, k| {
        let of = |i| (k * 1_000_000 + i as u32, String::new());
        ServerMsg::Names((0..n).map(of).collect())
    }),
    ("Section", |n, k| ServerMsg::Section {
        pos: SectionPos(IVec3::new(k as i32 * 3, 2, 900)),
        data: SectionData::Full(vec![0; n]),
    }),
    ("Edits", |n, k| ServerMsg::Edits {
        section: SectionPos(IVec3::new(k as i32, 2, 900)),
        from_version: 0,
        ops: vec![EditOp::Place(plate()); n],
    }),
    ("Spawn", |n, k| ServerMsg::ConstructSpawn {
        id: k,
        bricks: vec![plate(); n],
        centre: [0; 3],
        cables: Vec::new(),
    }),
    ("Spawn wide", |n, k| ServerMsg::ConstructSpawn {
        id: k,
        bricks: (0..n)
            .map(|i| WireBrick {
                pos: [i as i64 * 400, 0, 0],
                ..plate()
            })
            .collect(),
        centre: [0; 3],
        cables: Vec::new(),
    }),
    ("Spawn cables", |n, k| {
        let cable = Cable {
            a: [0; 3],
            b: [0; 3],
            da: 0,
            db: 0,
            kind: 0,
            colour: 0,
        };
        ServerMsg::ConstructSpawn {
            id: k,
            bricks: Vec::new(),
            centre: [0; 3],
            cables: vec![cable; n],
        }
    }),
    ("Moves", |n, _| {
        ServerMsg::ConstructsMove(vec![Moved::new(0, DVec3::ZERO, glam::DQuat::IDENTITY); n])
    }),
    ("Lit", |n, k| ServerMsg::Lit {
        reset: false,
        lamps_on: (0..n).map(|i| [i as i64 * 7, k as i64, 0]).collect(),
        lamps_off: Vec::new(),
        pipes: Vec::new(),
        spins: Vec::new(),
        batteries: Vec::new(),
        looks: Vec::new(),
    }),
    ("Beams", |n, k| {
        let of = |i| (BeamOf::Lamp([i as i64, k as i64, 0]), Shining::Dark);
        ServerMsg::Beams((0..n).map(of).collect())
    }),
    ("Beams shining", |n, k| {
        let beam = brickstead_common::beam::Beam {
            at: [0.0; 3],
            along: [1.0, 0.0, 0.0],
            reach: 4000,
            mirror: false,
            turn: None,
        };
        let of = |i| (BeamOf::Lamp([i as i64, k as i64, 0]), Shining::Beam(beam));
        ServerMsg::Beams((0..n).map(of).collect())
    }),
    ("Circuits", |n, k| {
        let of = |i| brickstead_common::circuit::Circuit {
            storey: -(k as i32),
            floor: 1,
            plot: [i as i32, 0],
            part: 0,
        };
        ServerMsg::Circuits {
            dead: (0..n).map(of).collect(),
            back: Vec::new(),
            blown: Vec::new(),
        }
    }),
    ("Animals", |n, _| {
        let info = Info {
            id: 0,
            species: Species::ALL[0],
            variant: 0,
            young: false,
            bond: Default::default(),
            grade: 0,
            name: None,
        };
        ServerMsg::Animals(News::come(vec![info; n]))
    }),
    ("Bands", |n, _| {
        ServerMsg::Bands(BandNews {
            gone: vec![0; n],
            ..Default::default()
        })
    }),
    ("Far", |n, k| ServerMsg::Far {
        section: SectionPos(IVec3::new(k as i32, 2, 900)),
        shown: Some(vec![0; n]),
    }),
    ("Welcome", |_, _| welcome()),
    ("Packs", |n, _| {
        let mut all = crate::packs::tests::blasters().things;
        all.truncate(1);
        let one = all[0].clone();
        all = (0..n.min(THINGS))
            .map(|k| Held {
                name: format!("a:t{k}"),
                ..one.clone()
            })
            .collect();
        ServerMsg::Packs(all)
    }),
];

/// As long as it may be, as it comes off the wire; and how long that took.
fn longest(make: Dense, k: u32) -> (ServerMsg, usize, Duration) {
    let most = ServerMsg::most(to_wire(&make(1, k))[0]);
    let few = 20_000;
    let n = (few * most / to_wire(&make(few, k)).len().max(1)).min(6_000_000);
    let mut wire = to_wire(&make(n * 95 / 100, k));
    if wire.len() > most {
        wire = to_wire(&make(n / 2, k));
    }
    assert!(wire.len() <= most);
    let since = Instant::now();
    let msg = from_wire(&wire).unwrap();
    (msg, wire.len(), since.elapsed())
}

/// One kind a run, as what's given back isn't seen in how much there is:
/// KIND=Bands cargo test --profile fast ... a_message -- --ignored --nocapture
#[test]
#[ignore = "a measurement"]
fn how_long_a_message_holds_the_game_up_and_what_stays_of_it() {
    let only = std::env::var("KIND").ok();
    for (name, _) in KINDS {
        if only.as_ref().is_none_or(|o| o == name) {
            hears(&mut app(), name, 10);
        }
    }
}

/// Its window's hidden, so what's said is heard and nothing of it is drawn.
#[test]
fn what_waits_to_be_drawn_has_an_end_in_bytes() {
    let mut app = app();
    assert_eq!(hears(&mut app, "Bands", 20), None, "it's let be");
    let room: usize = app.session.take_bands().iter().map(|b| b.room()).sum();
    assert!(room < UNPACKED / 10, "{} MB", room >> 20);
}

#[test]
fn a_server_with_more_constructs_than_there_can_be_is_left_and_the_player_told() {
    for (kind, n) in [("Spawn cables", 12), ("Spawn wide", 12)] {
        let why = hears(&mut app(), kind, n).expect("it's left");
        assert!(why.contains("more than this game has room for"), "{why}");
    }
}

/// A train, a crane or a bridge: long, and wired from end to end.
#[test]
fn a_construct_as_long_as_any_plan_comes_to_be_shown() {
    let mut app = app();
    let server = joined(&mut app);
    let bricks = (0..20_000)
        .map(|i| WireBrick {
            pos: [i % 320 * 20, 500 + i / 320 * 8, 0],
            ..plate()
        })
        .collect();
    let spawn = ServerMsg::ConstructSpawn {
        id: 1,
        bricks,
        centre: [3200, 700, 0],
        cables: Vec::new(),
    };
    server.send(spawn).unwrap();
    let since = Instant::now();
    let shown = |e: &TerrainEvent| matches!(e, TerrainEvent::Construct(1, _, meshes, ..) if !meshes.is_empty());
    while !app.early.iter().any(shown) {
        app.hear_server();
        assert!(!app.lost, "{:?}", app.session.take_ended());
        assert!(since.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Each world has a generator, and threads of its own.
#[test]
fn a_server_that_welcomes_over_and_over_gets_one_world() {
    let mut app = app();
    let server = joined(&mut app);
    let again = ServerMsg::Welcome {
        seed: 2,
        gen_version: brickstead_worldgen::GEN_VERSION,
        spawn: SPAWN,
        yaw: None,
        kept: None,
        day: 0.5,
    };
    server.send(again).unwrap();
    app.hear_server();
    assert_eq!(app.session.terrain().unwrap().seed(), 1);
}

/// What's said too fast to be heard is heard in the next frames, all of it and
/// in order, and none of them takes long.
#[test]
fn much_said_at_once_is_heard_over_some_frames() {
    let mut app = app();
    let server = joined(&mut app);
    let (_, many) = KINDS.iter().find(|k| k.0 == "Lit").unwrap();
    for k in 0..400 {
        server.send(many(4000, k)).unwrap();
    }
    server.send(ServerMsg::Chat("over".into())).unwrap();
    let mut frames = 0;
    while app.session.take_chat().is_empty() {
        app.hear_server();
        frames += 1;
        assert!(frames < 100_000);
    }
    println!("{frames} frames");
    assert!(frames > 3, "{frames}");
}

struct Dice(u64);

impl Dice {
    fn next(&mut self, n: usize) -> usize {
        self.0 = brickstead_worldgen::noise::mix(self.0.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (self.0 % n.max(1) as u64) as usize
    }
}

fn mutate(wire: &mut Vec<u8>, dice: &mut Dice) {
    for _ in 0..1 + dice.next(6) {
        // (What it starts with is what kind it is.)
        let i = 1 + dice.next(wire.len().saturating_sub(1));
        match dice.next(6) {
            0 if i < wire.len() => wire[i] ^= 1 << dice.next(8),
            1 if i < wire.len() => wire[i] = [0, 255, 127, 128, 1][dice.next(5)],
            2 if i < wire.len() => {
                wire.remove(i);
            }
            3 if i < wire.len() => wire.insert(i, dice.next(256) as u8),
            // A number that isn't one, or is very large.
            4 if i + 8 <= wire.len() => {
                let odd = [f64::NAN, f64::INFINITY, 1e300, -1e19, 1e-310][dice.next(5)];
                wire[i..i + 8].copy_from_slice(&odd.to_le_bytes());
            }
            5 if i + 4 <= wire.len() => {
                let odd = [f32::NAN, f32::INFINITY, 1e38, -1e38, 1e-40][dice.next(5)];
                wire[i..i + 4].copy_from_slice(&odd.to_le_bytes());
            }
            _ => {}
        }
    }
}

/// A real server's messages, spoilt: SECS=600 SEED=1 cargo test ...
#[test]
#[ignore = "takes as long as it's told to"]
fn a_server_talking_rubbish_breaks_nothing() {
    let told = |name: &str, or: u64| {
        let v = std::env::var(name).ok();
        v.and_then(|v| v.parse().ok()).unwrap_or(or)
    };
    let (secs, seed) = (told("SECS", 20), told("SEED", 1));
    let packs = crate::packs::tests::blasters();
    let (things, files) = (packs.things.clone(), packs.files.clone());
    let mut server = brickstead_server::Server::with_packs(1, None, packs);
    let end = server.connect();
    let hello = ClientMsg::Hello {
        gen_version: brickstead_worldgen::GEN_VERSION,
        player: [5; 16],
    };
    end.send(hello).unwrap();
    end.send(ClientMsg::Position(SPAWN)).unwrap();
    let mut real: Vec<Vec<u8>> = Vec::new();
    for _ in 0..900 {
        server.tick();
        while let Ok(Some(m)) = end.try_recv() {
            let wire = to_wire(&m);
            let alike = real.iter().filter(|w| w[0] == wire[0]).count();
            if alike < 40 {
                real.push(wire);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    for (of, file) in &files {
        let piece = ServerMsg::Piece {
            of: *of,
            at: 0,
            all: file.len() as u32,
            bytes: file[..file.len().min(PIECE)].to_vec(),
        };
        real.push(to_wire(&piece));
    }
    for (_, make) in KINDS {
        real.push(to_wire(&make(3, 1)));
    }
    for m in [
        ServerMsg::Fired {
            who: 2,
            thing: 1,
            from: SPAWN,
            dir: DVec3::X,
        },
        ServerMsg::Spent(1),
        ServerMsg::PackSounds(vec![packs::a_sound(); 3]),
        ServerMsg::Sound {
            which: 1,
            at: SPAWN,
        },
        ServerMsg::Place(SPAWN),
        ServerMsg::Shove([1.0, 2.0, 3.0]),
        ServerMsg::Dropped(vec![SPAWN; 3]),
        ServerMsg::Shot {
            who: Some(2),
            from: SPAWN,
            to: SPAWN + DVec3::X,
            hit: brickstead_common::protocol::Impact::Foe,
            of: Some(1),
        },
    ] {
        real.push(to_wire(&m));
    }
    let kinds: std::collections::BTreeSet<u8> = real.iter().map(|w| w[0]).collect();
    println!("{} messages of kinds {kinds:?}", real.len());
    let (since, mut dice) = (Instant::now(), Dice(seed));
    let (mut rounds, mut heard, mut slow) = (0u64, 0u64, Duration::ZERO);
    let mut broke: std::collections::BTreeMap<String, String> = Default::default();
    let hook = std::panic::take_hook();
    let last = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let keep = last.clone();
    std::panic::set_hook(Box::new(move |p| {
        let at = p.location().map(|l| l.to_string()).unwrap_or_default();
        let said = format!("{at}: {}", p.payload_as_str().unwrap_or("?"));
        // (It may be in what isn't caught: leaving a world, say.)
        if *keep.lock().unwrap() != said {
            eprintln!("{said}\n{}", std::backtrace::Backtrace::force_capture());
        }
        *keep.lock().unwrap() = said;
    }));
    // (One for all the games, as in truth: each leaves the gamepads' threads.)
    let mut app = app();
    while since.elapsed() < Duration::from_secs(secs) {
        rounds += 1;
        app.lost = false;
        let server = joined_with(&mut app, &things);
        for _ in 0..40 {
            let mut wire = real[dice.next(real.len())].clone();
            mutate(&mut wire, &mut dice);
            if wire.len() > ServerMsg::most(wire[0]) {
                continue;
            }
            let Ok(msg) = from_wire::<ServerMsg>(&wire) else {
                continue;
            };
            heard += 1;
            let what: String = format!("{msg:?}").chars().take(300).collect();
            if server.send(msg).is_err() {
                break;
            }
            let t = Instant::now();
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                app.hear_server();
                app.show_fights(0.02);
                app.frame();
            }));
            if t.elapsed() > slow.max(Duration::from_millis(500)) {
                slow = t.elapsed();
                println!("{slow:?} for {what}");
            }
            if ran.is_err() {
                let at = last.lock().unwrap().clone();
                let at: String = at.chars().take(200).collect();
                if !broke.contains_key(&at) {
                    println!("PANIC {at}\n   by {what}");
                }
                broke.entry(at).or_insert(what);
                app = self::app();
                break;
            }
            if app.lost {
                break;
            }
        }
    }
    std::panic::set_hook(hook);
    println!(
        "{rounds} games, {heard} messages heard, {} ways to break",
        broke.len()
    );
    assert!(broke.is_empty(), "{:#?}", broke.keys());
}
