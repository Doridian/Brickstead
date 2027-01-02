//! What a server that means harm can't do to a game with its packs, and what
//! its messages cost. Measuring and fuzzing are ignored.

use std::time::Duration;

use brickstead_common::cable::Cable;
use brickstead_common::fauna::band::BandNews;
use brickstead_common::fauna::{Info, News, Species};
use brickstead_common::lattice::SectionPos;
use brickstead_common::pack::{Held, PIECE, THINGS, model};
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

/// Into a server with packs of `things`, as far as having loaded.
fn joined(app: &mut App, things: &[Held]) -> ServerEnd {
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

fn wanted(server: &ServerEnd) -> Vec<brickstead_common::pack::Hash> {
    let of = |m| match m {
        ClientMsg::Want(h) => Some(h),
        _ => None,
    };
    said(server).into_iter().filter_map(of).collect()
}

#[test]
fn a_server_that_sends_rubbish_for_a_file_doesnt_keep_the_next_from_sending_it() {
    let mut app = app();
    let things = crate::packs::tests::blasters().things;
    let bad = joined(&mut app, &things);
    let asked = wanted(&bad);
    assert_eq!(asked, [things[0].model]);
    let rubbish = ServerMsg::Piece {
        of: asked[0],
        at: 0,
        all: 3,
        bytes: vec![1, 2, 3],
    };
    bad.send(rubbish).unwrap();
    app.hear_server();
    // Another, honest, with the same pack.
    let good = joined(&mut app, &things);
    let asked = wanted(&good);
    assert!(
        asked.contains(&things[0].model),
        "the honest server is never asked for the model the other spoilt"
    );
}

#[test]
fn nothing_of_one_servers_packs_is_left_on_the_next() {
    let mut app = app();
    let things = crate::packs::tests::blasters().things;
    let first = joined(&mut app, &things);
    assert_eq!(app.packs.things.len(), things.len());
    drop(first);
    // (None came: the game was told of nothing.)
    app.packs.files = Default::default();
    let second = joined(&mut app, &[]);
    let asked = wanted(&second);
    assert!(app.packs.things.is_empty(), "the first one's things");
    assert!(asked.is_empty(), "told the second what the first had");
}

#[test]
fn a_name_as_long_as_a_message_isnt_shown_to_the_player() {
    let mut app = app();
    let mut things = crate::packs::tests::blasters().things;
    things[0].name = "\u{1}".repeat(100_000);
    let msg = ServerMsg::Packs(things);
    let wire = to_wire(&msg);
    assert!(wire.len() <= ServerMsg::most(wire[0]));
    let (end, server) = in_process();
    app.start(Session::blank(Some(end)), None);
    server.send(from_wire(&wire).unwrap()).unwrap();
    app.hear_server();
    let why = app.session.take_ended().unwrap();
    assert!(why.len() < 1000, "{} bytes to show", why.len());
}

/// Packs that are others each frame are taken now and then, and the same ones
/// not at all.
#[test]
fn packs_that_change_all_the_time_are_taken_once_a_second() {
    let mut app = app();
    let mut things = crate::packs::tests::blasters().things;
    let server = joined(&mut app, &things);
    let title = |app: &App| app.packs.things[0].title.clone();
    for k in 0..100 {
        things[0].title = format!("Pistol {k}");
        server.send(ServerMsg::Packs(things.clone())).unwrap();
        app.hear_server();
    }
    assert_eq!(title(&app), crate::packs::tests::blasters().things[0].title);
    std::thread::sleep(Duration::from_millis(1050));
    app.hear_server();
    assert_eq!(title(&app), "Pistol 99");
    let known = app.packs.things[0].clone();
    std::thread::sleep(Duration::from_millis(1050));
    server.send(ServerMsg::Packs(things)).unwrap();
    app.hear_server();
    let kept = std::sync::Arc::ptr_eq(&known, &app.packs.things[0]);
    assert!(kept, "the same ones were taken again");
}

#[test]
fn a_face_has_a_side_it_faces() {
    // Its first three corners in a line, and the fourth beside it: there's
    // something to see, and the shader makes its normal of the first three.
    let at = |x: u32, y: u32| x | y << 10;
    let face = model::Face {
        corners: [at(0, 0), at(100, 0), at(200, 0), at(100, 300)],
        colour: RED.0,
    };
    let taken = model::faces(&model::file(&[face])).is_some();
    assert!(!taken, "a face whose normal is NaN");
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
    use brickstead_common::protocol::Weigh;
    let only = std::env::var("KIND").ok();
    for (name, make) in KINDS {
        if only.as_ref().is_some_and(|o| o != name) {
            continue;
        }
        let mut app = app();
        let server = joined(&mut app, &[]);
        let before = resident();
        let (mut worst, mut sent, mut room) = (Duration::ZERO, 0, 0);
        let (mut read, all) = (Duration::ZERO, Instant::now());
        let mut n = 0;
        for k in 1..=10 {
            let (msg, len, took) = longest(*make, k);
            (sent, read, room) = (sent + len, read.max(took), room.max(msg.room()));
            if server.send(msg).is_err() {
                break;
            }
            let since = Instant::now();
            app.hear_server();
            worst = worst.max(since.elapsed());
            // (Else it's with the card, which a test hasn't got.)
            app.early = Default::default();
            n = k;
            if all.elapsed() > Duration::from_secs(20) || resident() > 3 << 30 {
                break;
            }
        }
        println!(
            "{name}: {n} of {} kB ({} MB each once read, in {read:?}) hold it up {worst:?} at \
             worst, and {} MB more are in use",
            (sent / n.max(1) as usize) >> 10,
            room >> 20,
            resident().saturating_sub(before) >> 20
        );
    }
}

/// What the main thread does for packs that are said to have changed, every
/// frame: the meshes of as much as there can be.
#[test]
#[ignore = "a measurement"]
fn what_packs_that_change_every_frame_cost() {
    let mut all = Vec::new();
    for k in 0..model::FACES as u32 {
        let at = |x: u32, y: u32| x | y << 10 | (k % 1024) << 20;
        all.push(model::Face {
            corners: [at(0, 0), at(1023, 0), at(1023, 1023), at(0, 1023)],
            colour: RED.0,
        });
    }
    let file = model::file(&all);
    let since = Instant::now();
    for _ in 0..THINGS {
        assert_eq!(crate::packs::model_of(&file).free.len(), model::FACES);
    }
    println!(
        "{} models of {} faces: {:?}",
        THINGS,
        model::FACES,
        since.elapsed()
    );
    println!("{} pieces of a file", file.len().div_ceil(PIECE));
}

/// How many threads the process has.
fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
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
    let files: Vec<_> = packs.files.clone().into_iter().collect();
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
    let base = app().packs.things.len();
    assert_eq!(base, 0);
    let things = crate::packs::tests::blasters().things;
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
        if rounds.is_multiple_of(500) {
            println!("{rounds} games, {} threads", threads());
        }
        app.lost = false;
        let server = joined(&mut app, &things);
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
