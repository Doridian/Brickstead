//! Mods in a world: the two examples, and those that mean harm.

mod costs;
mod measures;
mod review;

use std::time::Duration;

use brickstead_common::colour;
use brickstead_common::lattice::WorldBox;
use brickstead_common::protocol::ClientEnd;
use brickstead_common::rules::Mode;
use brickstead_mod::wire::{Record, Thing, read_all};
use glam::{DVec3, I64Vec3};
use web_time::Instant;

use super::engine::tests::Dice;
use super::*;
use crate::packs::Packs;
use crate::tests::{drain, put, temp_saves};

const ALL: [Right; 6] = [
    Right::Players,
    Right::Build,
    Right::Items,
    Right::Move,
    Right::Chat,
    Right::Show,
];

fn code(pack: &str, wasm: Vec<u8>, rights: &[Right]) -> Code {
    Code {
        pack: pack.into(),
        version: "1.0".into(),
        of: hash(&wasm),
        wasm: wasm.into(),
        rights: rights.to_vec(),
    }
}

/// The packs in the tree, with the mods as they're checked in.
fn examples() -> Packs {
    let all = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs");
    let packs = Packs::read(std::path::Path::new(all));
    assert_eq!(packs.wrong, Vec::<String>::new());
    packs
}

fn with(mods: Vec<Code>) -> Packs {
    let mut packs = Packs::default();
    packs.mods = mods;
    packs
}

/// A server on which all its mods may run, and do.
fn running(packs: Packs, saves: Option<Box<dyn Saves>>) -> Server {
    let mut s = Server::with_packs(1, saves, packs);
    for k in 0..s.mods.all.len() {
        let pack = s.mods.all[k].code.pack.clone();
        s.tell_mods("a test", &["allow", &pack]);
    }
    until(&mut s, |s| {
        s.mods.all.iter().all(|m| matches!(m.is, Is::Runs(_)))
    });
    s
}

/// Nothing but the mods' share of some ticks.
fn ticks(s: &mut Server, n: u32) {
    for _ in 0..n {
        s.ticks += 1;
        s.run_mods();
        s.clients.iter_mut().for_each(|c| c.flush());
    }
}

/// So many as it takes, but not forever.
fn until(s: &mut Server, done: impl Fn(&Server) -> bool) {
    let began = Instant::now();
    while !done(s) {
        assert!(began.elapsed().as_secs() < 60, "it never came to that");
        ticks(s, 1);
        if s.mods.all.iter().any(|m| matches!(m.is, Is::Loading(_))) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Till mods have done all there's to do.
fn settle(s: &mut Server) {
    let busy = |m: &Mod| match &m.is {
        Is::Runs(it) => !it.is_idle() || !m.waiting.is_empty() || !m.wishes.is_empty(),
        Is::Loading(_) => true,
        _ => false,
    };
    until(s, |s| {
        s.mods.heard.is_empty() && !s.mods.all.iter().any(busy)
    });
}

/// Somebody with their eyes at `at`.
fn comes(s: &mut Server, at: DVec3) -> (usize, ClientEnd) {
    let i = s.clients.len();
    let end = s.connect();
    let c = &mut s.clients[i];
    (c.pos, c.player, c.name) = (Some(at), Some([i as u8 + 1; 16]), format!("P{i}"));
    s.mods_hear_joined(i);
    (i, end)
}

fn lines(end: &ClientEnd) -> Vec<String> {
    let said = drain(end).into_iter().filter_map(|m| match m {
        ServerMsg::Chat(line) => Some(line),
        _ => None,
    });
    said.collect()
}

/// Write `text` in the chat as client `i`. What they're told for it.
fn writes(s: &mut Server, i: usize, end: &ClientEnd, text: &str) -> Vec<String> {
    // (As if they'd waited.)
    s.clients[i].chatted = None;
    s.handle(i, brickstead_common::protocol::ClientMsg::Chat(text.into()));
    settle(s);
    s.clients.iter_mut().for_each(|c| c.flush());
    lines(end)
}

fn bytes_of(all: &[Wish]) -> Vec<u8> {
    let mut out = Vec::new();
    all.iter().for_each(|w| w.put(&mut out));
    out
}

/// A module that wishes for these, in the first call only.
fn wishing(wishes: &[Wish]) -> Vec<u8> {
    let all = bytes_of(wishes);
    let text: String = all.iter().map(|b| format!("\\{b:02x}")).collect();
    let n = all.len();
    let text = format!(
        r#"(module (import "env" "memory" (memory 9)) (global $g (mut i32) (i32.const 1))
        (data (i32.const 1000) "{text}")
        (func (export "brickstead_hear") (param i32) (result i64)
          (if (result i64) (global.get $g)
            (then (global.set $g (i32.const 0)) (i64.const {}))
            (else (i64.const 0)))))"#,
        1000u64 << 32 | n as u64
    );
    wat::parse_str(text).unwrap()
}

/// A floor far up at `EYE`'s feet, with its land.
fn floor(s: &mut Server) -> Brick {
    put(s, "plate_4x4", colour::RED, [0, 0, 0])
}

const EYE: DVec3 = DVec3::new(15.0, 3060.0, -285.0);

#[test]
fn a_mod_does_nothing_till_an_op_lets_it() {
    let (dir, saves) = temp_saves("mods-allowed");
    let mut s = Server::with_packs(1, Some(saves()), examples());
    let (i, end) = comes(&mut s, EYE);
    ticks(&mut s, 5);
    assert!(s.mods.all.iter().all(|m| matches!(m.is, Is::Asking)));
    assert!(s.tell_mods("x", &["king"]).contains("see who plays"));
    let said = writes(&mut s, i, &end, "/king start");
    assert!(!said.iter().any(|l| l.contains("Hill:")), "{said:?}");
    s.tell_mods("x", &["allow", "king"]);
    settle(&mut s);
    let said = writes(&mut s, i, &end, "/king start");
    assert!(said.iter().any(|l| l.contains("P0 stands")), "{said:?}");
    // It's known the next time; but not if the mod wants to do more.
    drop(s);
    let mut s = Server::with_packs(1, Some(saves()), examples());
    settle(&mut s);
    let runs = |s: &Server| s.mods.all.iter().any(|m| matches!(m.is, Is::Runs(_)));
    assert!(runs(&s));
    s.packs.now.mods[0].rights = ALL.to_vec();
    s.renew_mods();
    assert!(!runs(&s));
    // And not once it's been stopped.
    s.tell_mods("x", &["allow", "king"]);
    settle(&mut s);
    assert!(runs(&s));
    s.tell_mods("x", &["stop", "king"]);
    drop(s);
    let s = Server::with_packs(1, Some(saves()), examples());
    assert!(s.mods.all.iter().all(|m| matches!(m.is, Is::Asking)));
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn somebody_gets_to_be_king_of_the_hill_and_stays_it() {
    let (dir, saves) = temp_saves("mods-king");
    let mut s = running(examples(), Some(saves()));
    let (a, a_end) = comes(&mut s, EYE);
    let (b, b_end) = comes(&mut s, EYE + DVec3::X * 20.0);
    s.clients[a].name = "Ann".into();
    writes(&mut s, a, &a_end, "/king start");
    // (Both are there: nobody gets a point.)
    for _ in 0..100 {
        ticks(&mut s, 1);
        settle(&mut s);
    }
    let said = lines(&b_end);
    assert!(
        said.iter()
            .any(|l| l.starts_with("[mod king] King of the Hill"))
    );
    assert!(!said.iter().any(|l| l.contains("has the hill")), "{said:?}");
    s.clients[b].pos = Some(EYE + DVec3::X * 900.0);
    for _ in 0..62 * TICK_HZ {
        ticks(&mut s, 1);
        settle(&mut s);
    }
    let said = lines(&b_end);
    for what in [
        "Ann has the hill",
        "Ann 57 of 60",
        "Ann is King of the Hill, for the 1. time",
    ] {
        assert!(said.iter().any(|l| l.contains(what)), "{what}: {said:?}");
    }
    drop(s);
    let mut s = Server::with_packs(1, Some(saves()), examples());
    settle(&mut s);
    let (a, a_end) = comes(&mut s, EYE);
    let said = writes(&mut s, a, &a_end, "/king");
    assert!(said.iter().any(|l| l.contains("won 1 times")), "{said:?}");
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_tower_is_built_and_taken_down_again() {
    let mut s = running(examples(), None);
    let base = floor(&mut s);
    // (It's put four studs from whoever asks.)
    let eye = base.pos.as_dvec3() + DVec3::new(-35.0, 55.0, 5.0);
    let (i, end) = comes(&mut s, eye);
    let said = writes(&mut s, i, &end, "/tower 12");
    assert!(said.iter().any(|l| l.contains("coming up")), "{said:?}");
    let high = |s: &Server| {
        let all = WorldBox {
            min: base.pos,
            max: base.pos + I64Vec3::new(40, 400, 40),
        };
        let mut n = 0;
        s.world.query(&s.reg, all, |_, _| n += 1);
        n - 1
    };
    ticks(&mut s, 60);
    settle(&mut s);
    assert_eq!(high(&s), 12);
    writes(&mut s, i, &end, "/tower down");
    ticks(&mut s, 60);
    settle(&mut s);
    assert_eq!(high(&s), 0);
}

fn nowhere() -> [[f64; 3]; 6] {
    let inf = f64::INFINITY;
    [
        [f64::NAN; 3],
        [inf, 0.0, 0.0],
        [0.0, -inf, 0.0],
        [1e300; 3],
        [(1i64 << 36) as f64 + 5.0, 0.0, 0.0],
        [i64::MIN as f64; 3],
    ]
}

#[test]
fn what_makes_no_sense_to_wish_for_isnt_done() {
    let packs = {
        let mut p = examples();
        p.mods = vec![code("blasters", wishing(&[]), &ALL)];
        p
    };
    let mut s = running(packs, None);
    let base = floor(&mut s);
    let (i, end) = comes(&mut s, EYE);
    settle(&mut s);
    drain(&end);
    let mut it = s.mods.all.remove(0);
    let id = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    let good = Block {
        pos: [base.pos.x, base.pos.y + 4, base.pos.z],
        ..block(&base)
    };
    let mut wishes = Vec::new();
    for to in nowhere() {
        let pos = to.map(|v| v as i64);
        let (block, name) = (Block { pos, ..good }, String::new());
        wishes.extend([
            Wish::Move { player: id, to },
            Wish::Place { tag: 1, block },
            Wish::Take { tag: 1, block },
            Wish::Sound { name, at: to },
            Wish::Bolt {
                thing: "pistol".into(),
                from: to,
                dir: [0.0, 0.0, 1.0],
            },
            Wish::Bolt {
                thing: "pistol".into(),
                from: EYE.to_array(),
                dir: to,
            },
        ]);
    }
    for odd in [
        Block {
            shape: u16::MAX,
            ..good
        },
        Block {
            colour: u16::MAX,
            ..good
        },
        Block { orient: 24, ..good },
        Block {
            orient: 255,
            ..good
        },
        // In what's there, on nothing, and where there's no land.
        block(&base),
        Block {
            pos: [base.pos.x, base.pos.y + 90, base.pos.z],
            ..good
        },
        Block {
            pos: [900_000, 0, 0],
            ..good
        },
    ] {
        wishes.push(Wish::Place { tag: 2, block: odd });
    }
    wishes.push(Wish::Take {
        tag: 3,
        block: good,
    });
    for player in [0, id ^ 1, u64::MAX] {
        wishes.push(Wish::Move {
            player,
            to: EYE.to_array(),
        });
        wishes.push(Wish::Tell {
            player,
            line: "x".into(),
        });
        wishes.push(Wish::Give {
            tag: 9,
            player,
            what: "red".into(),
            count: 9,
        });
    }
    // (In a creative world there are no bags.)
    wishes.push(Wish::Give {
        tag: 9,
        player: id,
        what: "red".into(),
        count: u32::MAX,
    });
    wishes.push(Wish::Save {
        key: "k".repeat(65),
        value: vec![1],
    });
    wishes.push(Wish::Save {
        key: "k".into(),
        value: vec![1; PIECE + 1],
    });
    for w in wishes {
        (it.talk, it.shows, it.bricks) = (60, 40, 200);
        it.wishes.push_back(w);
        s.grant(&mut it);
    }
    assert_eq!(it.did, Deeds::default());
    assert!(it.kept.all.is_empty() && it.size == 0);
    s.clients[i].flush();
    let told = drain(&end);
    assert!(told.is_empty(), "{told:?}");
    // And what does make sense is done.
    for w in [
        Wish::Place {
            tag: 2,
            block: good,
        },
        Wish::Move {
            player: id,
            to: (EYE + 3.0).to_array(),
        },
        Wish::Bolt {
            thing: "pistol".into(),
            from: EYE.to_array(),
            dir: [0.0, 0.0, 1.0],
        },
    ] {
        it.wishes.push_back(w);
        s.grant(&mut it);
    }
    assert_eq!((it.did.placed, it.did.moved), (1, 1));
    s.clients[i].flush();
    let told = drain(&end);
    assert!(told.iter().any(|m| matches!(m, ServerMsg::Fired { .. })));
    assert!(told.iter().any(|m| matches!(m, ServerMsg::Place(_))));
}

#[test]
fn a_mod_does_only_what_it_has_the_right_to() {
    let mut s = running(with(vec![code("a", wishing(&[]), &[])]), None);
    s.rules.mode = Mode::Survival;
    let base = floor(&mut s);
    let (i, end) = comes(&mut s, EYE);
    settle(&mut s);
    drain(&end);
    let mut it = s.mods.all.remove(0);
    let id = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    let good = Block {
        pos: [base.pos.x, base.pos.y + 4, base.pos.z],
        ..block(&base)
    };
    let all = || {
        [
            Wish::Place {
                tag: 1,
                block: good,
            },
            Wish::Give {
                tag: 9,
                player: id,
                what: "red".into(),
                count: 9,
            },
            Wish::Collect {
                tag: 9,
                player: id,
                what: "red".into(),
                count: 4,
            },
            Wish::Move {
                player: id,
                to: EYE.to_array(),
            },
            Wish::Say { line: "x".into() },
            Wish::Tell {
                player: id,
                line: "x".into(),
            },
            Wish::Take {
                tag: 1,
                block: good,
            },
        ]
    };
    (it.talk, it.bricks) = (60, 200);
    it.wishes.extend(all());
    while !it.wishes.is_empty() {
        s.grant(&mut it);
    }
    s.clients[i].flush();
    assert_eq!((it.did, drain(&end).len()), (Deeds::default(), 0));
    it.did = Deeds::default();
    it.code.rights = ALL.to_vec();
    it.wishes.extend(all());
    while !it.wishes.is_empty() {
        s.grant(&mut it);
    }
    let did = Deeds {
        placed: 1,
        taken: 1,
        given: 1,
        collected: 1,
        moved: 1,
    };
    assert_eq!(it.did, did);
    assert_eq!(s.life(i).unwrap().bag.has(colour::RED), 5);
    s.clients[i].flush();
    assert_eq!(lines(&end), ["[mod a] x", "[mod a] x"]);
}

#[test]
fn a_mod_cant_flood_the_chat_or_pass_for_somebody() {
    let say = Wish::Say {
        line: format!("hi\n<Ann> {}", "x".repeat(5000)),
    };
    let wasm = wishing(&vec![say; 90]);
    let mut s = Server::with_packs(1, None, with(vec![code("a", wasm, &ALL)]));
    let (_, end) = comes(&mut s, EYE);
    s.tell_mods("x", &["allow", "a"]);
    settle(&mut s);
    ticks(&mut s, 90);
    let all = lines(&end);
    let said: Vec<_> = all.iter().filter(|l| l.starts_with("[mod a] ")).collect();
    assert!((1..8).contains(&said.len()), "{}", said.len());
    for line in said {
        assert!(!line.contains('\n') && line.len() <= 508, "{}", line.len());
    }
}

/// One that dies of every command, having saved something and wished for more.
fn dies_of_commands() -> Vec<u8> {
    // (A command's kind is 9; a start's is 1, and is answered with a note.)
    let note = bytes_of(&[Wish::Save {
        key: "k".into(),
        value: vec![7],
    }]);
    let text: String = note.iter().map(|b| format!("\\{b:02x}")).collect();
    wat::parse_str(format!(
        r#"(module (import "env" "memory" (memory 2))
        (import "brickstead_1" "events" (func $e (param i64 i64 i64 i64) (result i64)))
        (data (i32.const 64) "{text}")
        (func (export "brickstead_hear") (param i32) (result i64)
          (drop (call $e (i64.const 1000) (i64.const 60000) (i64.const 0) (i64.const 0)))
          (if (i32.eq (i32.load8_u (i32.const 1000)) (i32.const 9)) (then (unreachable)))
          (i64.const {})))"#,
        64u64 << 32 | note.len() as u64
    ))
    .unwrap()
}

#[test]
fn who_makes_a_mod_go_wrong_isnt_heard_and_others_are() {
    let mut s = running(with(vec![code("a", dies_of_commands(), &ALL)]), None);
    let (i, end) = comes(&mut s, EYE);
    let (j, other) = comes(&mut s, EYE);
    settle(&mut s);
    assert_eq!(s.mods.all[0].kept.all["k"], [7]);
    let said = writes(&mut s, i, &end, "/a x");
    assert!(said.iter().any(|l| l.contains("begins anew")), "{said:?}");
    // It's had what it saved all the while, and runs again.
    assert!(matches!(s.mods.all[0].is, Is::Runs(_)));
    assert_eq!(s.mods.all[0].kept.all["k"], [7]);
    assert!(s.mods.all[0].muted.is_empty());
    // Told of one thing at a time it's clear whose doing it is.
    writes(&mut s, i, &end, "/a x");
    let said = writes(&mut s, i, &end, "/a x");
    assert!(
        said.iter().any(|l| l.contains("won't hear you")),
        "{said:?}"
    );
    assert_eq!(s.mods.all[0].muted.len(), 1);
    // And whoever isn't heard can't have it turned off.
    for _ in 0..20 {
        writes(&mut s, i, &end, "/a x");
    }
    assert!(matches!(s.mods.all[0].is, Is::Runs(_)));
    writes(&mut s, j, &other, "/a x");
    assert!(matches!(s.mods.all[0].is, Is::Runs(_)));
    assert_eq!(s.mods.all[0].muted.len(), 2);
}

#[test]
fn a_mod_that_keeps_going_wrong_pauses_longer_and_longer() {
    for body in [
        "unreachable",
        "(i64.const -1)",
        // Wishes past the end of its memory, and some that can't be read.
        "(i64.const 0xffffffff00000010)",
        "(i32.store (i32.const 0) (i32.const -1)) (i64.const 7)",
        "(i64.extend_i32_u (call $deep (i32.const 0)))",
    ] {
        let wasm = plain(body);
        let mut s = Server::with_packs(1, None, with(vec![code("a", wasm, &ALL)]));
        s.tell_mods("x", &["allow", "a"]);
        let mut long = Vec::new();
        for _ in 0..8 {
            until(&mut s, |s| matches!(s.mods.all[0].is, Is::Waits(_)));
            long.push((s.mods.all[0].paused.0 - s.ticks) / TICK_HZ as u64);
            assert!(s.mods.all[0].told().len() < 400);
            s.ticks = s.mods.all[0].paused.0;
            // (A long pause forgets what was before it.)
            s.mods.all[0].strikes.iter_mut().for_each(|k| k.0 = s.ticks);
            ticks(&mut s, 1);
            assert!(!matches!(s.mods.all[0].is, Is::Waits(_)));
        }
        println!("{}", s.mods.all[0].told());
        assert_eq!(long, [10, 20, 40, 80, 160, 320, 600, 600]);
    }
}

fn plain(body: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module (import "env" "memory" (memory 2))
        (func $deep (param i32) (result i32)
          (i32.add (local.get 0) (call $deep (i32.add (local.get 0) (i32.const 1)))))
        (func (export "brickstead_hear") (param i32) (result i64) {body}))"#
    ))
    .unwrap()
}

#[test]
fn a_call_that_never_ends_is_given_up_and_others_go_on_meanwhile() {
    let packs = with(vec![
        code("a", plain("(loop (br 0)) unreachable"), &ALL),
        code("b", wishing(&[Wish::Wake { id: 1, after: 1 }]), &ALL),
    ]);
    let mut s = running(packs, None);
    ticks(&mut s, 20);
    let b = &s.mods.all[1];
    assert!(b.waiting.is_empty() && b.wakes.is_empty(), "b waits");
    until(&mut s, |s| !s.mods.all[0].strikes.is_empty());
}

#[test]
fn what_a_mod_keeps_is_bounded_and_counted_right() {
    let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &[])]), None);
    let mut it = s.mods.all.remove(0);
    let mut d = Dice(5);
    for _ in 0..30_000 {
        let n = [0, 1, d.next(300), PIECE][d.next(4)];
        s.keep(&mut it, format!("{}", d.next(9000)), vec![1; n]);
        assert!(it.size <= KEPT && it.kept.all.len() <= PIECES);
    }
    assert_eq!(it.size, it.kept.size());
    assert!(it.size > KEPT / 2);
}

#[test]
fn what_a_mod_asks_for_waits_within_bounds() {
    let many: Vec<Wish> = (0..4000).map(|id| Wish::Wake { id, after: 0 }).collect();
    let mut s = running(with(vec![code("a", wishing(&many), &ALL)]), None);
    ticks(&mut s, 10);
    let it = &s.mods.all[0];
    assert!(it.wakes.len() <= 256 && it.waiting.len() <= WAITING);
    // Nor do players who do much, or a mod that's behind.
    let mut s = running(
        with(vec![code("a", plain("(loop (br 0)) unreachable"), &ALL)]),
        None,
    );
    let (i, _end) = comes(&mut s, EYE);
    for k in 0..3 * WAITING {
        s.mods_hear_left(s.clients[i].player);
        s.command_mod(i, "a", "x".repeat(k % 99));
        if k % 50 == 0 {
            ticks(&mut s, 1);
        }
    }
    assert!(s.mods.all[0].waiting.len() <= WAITING_AT_MOST + 1);
    assert!(s.mods.heard.len() <= WAITING_AT_MOST);
}

/// A copy of King's pack, with `was` in its `pack.toml` made `is`.
fn king_with(name: &str, was: &str, is: &str) -> Packs {
    let (dir, _) = temp_saves("mods-pack");
    let to = dir.join(name);
    std::fs::create_dir_all(&to).unwrap();
    let from = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/king");
    let from = std::path::Path::new(from);
    std::fs::copy(from.join("king.wasm"), to.join("king.wasm")).unwrap();
    std::fs::write(to.join("large.wasm"), vec![0; MODULE + 1]).unwrap();
    let text = std::fs::read_to_string(from.join("pack.toml")).unwrap();
    assert!(text.contains(was));
    std::fs::write(to.join("pack.toml"), text.replace(was, is)).unwrap();
    let packs = Packs::read(&dir);
    let _ = std::fs::remove_dir_all(dir);
    packs
}

#[test]
fn a_pack_with_code_says_rightly_what_it_has_or_is_left_out() {
    let fine = king_with("king", "api", "api");
    assert_eq!((fine.mods.len(), fine.wrong.len()), (1, 0));
    // (Nobody who joins gets the code.)
    assert!(fine.files.is_empty());
    for (name, was, is) in [
        ("king", "api = 1", "api = 2"),
        ("king", "\"chat\"", "\"everything\""),
        ("king", "king.wasm", "../king/king.wasm"),
        ("king", "king.wasm", "/etc/hostname"),
        ("king", "king.wasm", "none.wasm"),
        ("king", "king.wasm", "large.wasm"),
        ("king", "rights", "right"),
        // Its command would hide one of the game's, or look like one.
        ("give", "api", "api"),
        ("op", "api", "api"),
        ("ban", "api", "api"),
        ("server", "api", "api"),
        ("game", "api", "api"),
        ("admin", "api", "api"),
        ("login", "api", "api"),
    ] {
        let packs = king_with(name, was, is);
        assert_eq!((packs.mods.len(), packs.wrong.len()), (0, 1), "{is}");
        println!("{}", packs.wrong[0]);
    }
}

#[test]
fn a_new_version_of_a_mod_has_what_the_old_one_kept() {
    let (dir, saves) = temp_saves("mods-renewed");
    let note = |value: u8| {
        let (key, value) = ("k".into(), vec![value]);
        wishing(&[Wish::Save { key, value }])
    };
    let mut s = running(with(vec![code("a", note(1), &ALL)]), Some(saves()));
    s.tell_mods("x", &["allow", "a", "always"]);
    settle(&mut s);
    assert_eq!(s.mods.all[0].kept.all["k"], [1]);
    s.packs.now.mods = vec![Code {
        version: "2".into(),
        ..code("a", plain("(i64.const 0)"), &[])
    }];
    s.renew_mods();
    settle(&mut s);
    assert!(matches!(s.mods.all[0].is, Is::Runs(_)));
    assert_eq!(s.mods.all[0].kept.all["k"], [1]);
    assert_eq!(s.mods.all[0].kept.version, "1.0");
    // And so it has when its pack was away for a while.
    s.packs.now.mods.clear();
    s.renew_mods();
    assert!(s.mods.all.is_empty());
    s.packs.now.mods = vec![code("a", note(2), &ALL)];
    s.renew_mods();
    assert_eq!(s.mods.all[0].kept.all["k"], [1]);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn notes_that_cant_be_read_are_put_aside() {
    let (dir, saves) = temp_saves("mods-spoilt");
    let mut to = saves();
    for (file, magic) in [
        (kept_file("a"), KEPT_MAGIC),
        (ALLOWED_FILE.into(), ALLOWED_MAGIC),
    ] {
        to.save_named(&file, &[magic, &[255; 40]].concat()).unwrap();
    }
    drop(to);
    let s = Server::with_packs(1, Some(saves()), with(vec![code("a", vec![], &[])]));
    assert!(matches!(s.mods.all[0].is, Is::Asking));
    assert!(s.mods.all[0].kept.all.is_empty());
    let aside = std::fs::read_dir(&dir).unwrap();
    let aside = aside.filter(|f| {
        let name = f.as_ref().unwrap().file_name();
        name.to_string_lossy().contains("unreadable")
    });
    assert_eq!(aside.count(), 2);
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_mods_know_a_player_by_other_ids_and_each_always_by_the_same() {
    let mods = ["a", "b"].map(|n| code(n, plain("(i64.const 0)"), &ALL));
    let s = running(with(mods.to_vec()), None);
    let secret = s.mods.allowed.secret;
    let mut all = s.mods.all.iter().map(|m| Mod::new(m.code.clone()));
    let (mut a, mut b) = (all.next().unwrap(), all.next().unwrap());
    let id = a.id_of(&secret, [9; 16]);
    assert_ne!(id, b.id_of(&secret, [9; 16]));
    assert_ne!(id, a.id_of(&secret, [8; 16]));
    a.ids.clear();
    assert_eq!(id, a.id_of(&secret, [9; 16]));
    b.ids.clear();
    assert_ne!(id, b.id_of(&[0; 16], [9; 16]));
}

/// Wishes as a stranger may write them, with all rights, and questions with
/// any numbers. SECS=600 for a real go at it.
#[test]
fn no_wish_or_question_upsets_the_server() {
    let mut packs = examples();
    packs.mods = vec![code("blasters", plain("(i64.const 0)"), &ALL)];
    let mut s = running(packs, None);
    s.rules.mode = Mode::Survival;
    let base = floor(&mut s);
    let (i, end) = comes(&mut s, EYE);
    settle(&mut s);
    let mut it = s.mods.all.remove(0);
    let id = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    let at = block(&base);
    let above = Block {
        pos: [at.pos[0], at.pos[1] + 4, at.pos[2]],
        ..at
    };
    let (to, line) = (EYE.to_array(), "line".to_string());
    let good: Vec<Vec<u8>> = [
        Wish::Ticks { on: true },
        Wish::Wake { id: 1, after: 2 },
        Wish::Place {
            tag: 1,
            block: above,
        },
        Wish::Take {
            tag: 1,
            block: above,
        },
        Wish::Give {
            tag: 9,
            player: id,
            what: "red".into(),
            count: 3,
        },
        Wish::Give {
            tag: 9,
            player: id,
            what: "brick_2x4".into(),
            count: 3,
        },
        Wish::Collect {
            tag: 9,
            player: id,
            what: "red".into(),
            count: 2,
        },
        Wish::Trade {
            tag: 9,
            player: id,
            take: vec![Thing::new("red", 1), Thing::new("brick_2x4", 1)],
            give: vec![Thing::new("blue", 1)],
            key: "b".into(),
            value: vec![2; 9],
        },
        Wish::Move { player: id, to },
        Wish::Say { line: line.clone() },
        Wish::Tell { player: id, line },
        Wish::Sound {
            name: "fire".into(),
            at: to,
        },
        Wish::Bolt {
            thing: "pistol".into(),
            from: to,
            dir: [0.0, 1.0, 0.0],
        },
        Wish::Save {
            key: "a".into(),
            value: vec![1],
        },
    ]
    .map(|w| bytes_of(&[w]))
    .to_vec();
    let secs = std::env::var("SECS").ok().and_then(|s| s.parse().ok());
    let (began, secs) = (Instant::now(), secs.unwrap_or(3));
    let (mut d, mut n, mut done) = (Dice(11), 0u64, 0u64);
    while began.elapsed().as_secs() < secs {
        n += 1;
        let mut bytes = good[d.next(good.len())].clone();
        for _ in 0..d.next(4) {
            let k = 6 + d.next(bytes.len() - 6);
            bytes[k] = [0, 255, 127, 128, d.next(256) as u8][d.next(5)];
        }
        (it.talk, it.shows, it.bricks) = (60, 40, 200);
        if let Ok(wishes) = read_all::<Wish>(&bytes, 9) {
            it.wishes.extend(wishes);
            done += 1;
        }
        s.grant(&mut it);
        let mut any = || match d.next(6) {
            0 => d.next(9) as i64 - 4,
            1 => i64::MAX - d.next(99) as i64,
            2 => i64::MIN + d.next(99) as i64,
            3 => id as i64,
            _ => d.next(140_000) as i64,
        };
        let four = [any(), any(), any(), any()];
        let corners = [any(), any(), any(), any(), any(), any()];
        let which = d.next(asks::QUESTIONS.len() + 1);
        if let Is::Runs(m) = &mut it.is {
            let bytes: Vec<u8> = corners.iter().flat_map(|c| c.to_le_bytes()).collect();
            assert!(m.write(0, &bytes));
        }
        s.answer_mod(&mut it, run::Ask(which, four));
        // (Nobody's anywhere that isn't.)
        assert!(s.clients[i].pos.is_some_and(|p| p.is_finite()));
        it.waiting.clear();
        if n.is_multiple_of(200) {
            s.life(i).unwrap().bag = Default::default();
            s.ticks += 1;
            s.clients[i].flush();
            drain(&end);
        }
    }
    println!("{n} turns, {done} wishes that could be read: {:?}", it.did);
    assert!(
        it.did.placed > 0
            && it.did.taken > 0
            && it.did.given > 0
            && it.did.collected > 0
            && it.did.moved > 0
    );
}
