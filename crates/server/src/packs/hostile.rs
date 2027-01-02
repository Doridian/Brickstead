//! What players who mean harm, and packs that do, can't do to a server. Fuzzing
//! is ignored.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use brickstead_common::pack::{self, model, sound};
use brickstead_common::protocol::{
    Bounded, ClientMsg, HandLight, Holding, RifleSkin, ServerMsg, to_wire,
};
use brickstead_common::shape::ShapeRegistry;
use glam::DVec3;

use crate::TICK_HZ;

use super::tests::{EYE, armed, blasters, clear_way, copied, edit, thing};
use super::*;

fn given(thing: u8) -> Holding {
    Holding::Given {
        thing,
        aiming: false,
    }
}

const RIFLE: Holding = Holding::Rifle {
    skin: RifleSkin::Superbrick,
    aiming: false,
    reloading: false,
};

/// The cannon without its heat.
fn cool_cannon(name: &str) -> Server {
    let dir = copied(name);
    edit(
        &dir,
        "heat = { shot = 0.22, cools = 0.2, again = 0.2, sound = \"steam\" }",
        "",
    );
    let packs = Packs::read(&dir);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(packs.wrong, Vec::<String>::new());
    Server::with_packs(1, None, packs)
}

#[test]
fn a_thing_fires_no_faster_for_holding_another_in_between() {
    let mut s = cool_cannon("pace");
    let cannon = thing(&s, "blasters:cannon");
    let _a = armed(&mut s, EYE, cannon);
    clear_way(&mut s);
    let pace = s.packs.now.things[cannon as usize]
        .fires
        .as_ref()
        .unwrap()
        .pace;
    let secs = 10;
    let mut fired = 0;
    for t in 0..secs * TICK_HZ as u64 {
        s.ticks += 1;
        // The rifle fills what both are counted by, and the cannon empties it.
        let what: &[Holding] = match t % 5 {
            0 => &[RIFLE, given(cannon)],
            _ => &[],
        };
        for &holding in what {
            s.handle(0, ClientMsg::Hold(holding, HandLight::None));
            let before = s.shots_flying();
            s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
            fired += s.shots_flying() - before;
        }
        s.resolve_shots();
        s.clients.iter_mut().for_each(|c| c.out.clear());
    }
    let fair = (pace * secs as f32) as usize + 2;
    println!("{fired} shots in {secs} s, {fair} at {pace} a second");
    assert!(fired <= fair, "{fired} shots where {fair} are fair");
}

#[test]
fn two_who_fire_all_they_can_dont_keep_the_others_from_firing() {
    let dir = copied("full");
    edit(
        &dir,
        "heat = { shot = 0.22, cools = 0.2, again = 0.2, sound = \"steam\" }",
        "",
    );
    edit(&dir, "pace = 1.5", "pace = 12");
    edit(&dir, "speed = 160", "speed = 80");
    let packs = Packs::read(&dir);
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(packs.wrong, Vec::<String>::new());
    let mut s = Server::with_packs(1, None, packs);
    let cannon = thing(&s, "blasters:cannon");
    // (They aim at the sky.)
    let high = EYE + DVec3::Y * 4000.0;
    let _ends = [0.0, 1.0, 2.0].map(|k| armed(&mut s, high + DVec3::X * 50.0 * k, cannon));
    s.load_around(brickstead_common::lattice::WorldBox {
        min: high.as_i64vec3() - 60,
        max: high.as_i64vec3() + glam::I64Vec3::new(160, 4100, 60),
    });
    for _ in 0..6 * TICK_HZ {
        s.ticks += 1;
        for i in [0, 1] {
            s.handle(i, ClientMsg::Shoot(DVec3::Y));
        }
        s.resolve_shots();
        s.clients.iter_mut().for_each(|c| c.out.clear());
    }
    let most = s.shots_flying();
    // A third, in time with them, with an honest rifle.
    s.handle(2, ClientMsg::Hold(RIFLE, HandLight::None));
    let mut went = 0;
    for _ in 0..3 * TICK_HZ {
        s.ticks += 1;
        for i in [0, 1, 2] {
            s.handle(i, ClientMsg::Shoot(DVec3::Y));
        }
        s.resolve_shots();
        for c in &mut s.clients {
            let of = c.out.drain(..);
            went += of
                .filter(|m| {
                    matches!(
                        m,
                        ServerMsg::Shot {
                            who: None,
                            of: None,
                            ..
                        }
                    )
                })
                .count();
        }
    }
    println!("{most} in the air; the third's rifle went off {went} times in 3 s");
    assert!(went > 20, "the third's rifle went off {went} times in 3 s");
}

#[test]
fn a_sound_with_too_many_takes_is_refused_before_theyre_read() {
    let dir = copied("takes");
    let many = "\"sounds/steam_2.ogg\", ".repeat(2000);
    edit(
        &dir,
        "[sounds]",
        &format!("[sounds]\nlots = {{ takes = [{many}], heard = 30 }}"),
    );
    let since = Instant::now();
    let packs = Packs::read(&dir);
    let took = since.elapsed();
    std::fs::remove_dir_all(dir).unwrap();
    println!("{took:?} for 2000 takes; wrong: {:?}", packs.wrong);
    assert!(!packs.wrong.is_empty(), "it was taken, after {took:?}");
}

#[test]
fn things_past_the_most_there_may_be_are_refused_before_theyre_made() {
    let dir = copied("things");
    let at = dir.join("blasters/pack.toml");
    let text = std::fs::read_to_string(&at).unwrap();
    let more: String = (0..1000)
        .map(|k| format!("[held.t{k}]\ntitle = \"T\"\nmodel = \"cannon.model.toml\"\nhands = 2\n"))
        .collect();
    std::fs::write(&at, text + &more).unwrap();
    let since = Instant::now();
    let packs = Packs::read(&dir);
    let took = since.elapsed();
    std::fs::remove_dir_all(dir).unwrap();
    println!("{took:?}; wrong: {:?}", packs.wrong);
    assert!(!packs.wrong.is_empty());
    assert!(took < Duration::from_millis(500), "{took:?}");
}

/// What's said of a pack with `bad` for a sound's file.
fn said_of(name: &str, bad: &str) -> String {
    let dir = copied(name);
    edit(&dir, "sounds/pew_1.ogg", bad);
    let packs = Packs::read(&dir);
    std::fs::remove_dir_all(dir).unwrap();
    packs.wrong.join("; ")
}

#[test]
fn what_a_pack_has_wrong_is_said_without_a_terminals_codes() {
    let line = said_of("codes", "sounds/\\u001b]0;owned\\u0007.ogg");
    println!("{line:?}");
    assert!(!line.chars().any(char::is_control));
}

#[test]
fn what_a_pack_has_wrong_is_short_enough_to_be_sent() {
    let line = said_of("long", &"x".repeat(100_000));
    let wire = to_wire(&ServerMsg::Chat(line));
    println!("{} bytes", wire.len());
    assert!(wire.len() <= ServerMsg::most(wire[0]));
}

/// A great many folders, each wrong at length: what ops are told still fits.
#[test]
fn what_all_packs_have_wrong_is_short_enough_to_be_sent() {
    let dir = copied("many");
    for k in 0..300 {
        std::fs::create_dir(dir.join(format!("x{k}\u{1b}{}", "y".repeat(200)))).unwrap();
    }
    let packs = Packs::read(&dir);
    std::fs::remove_dir_all(dir).unwrap();
    assert!(packs.wrong.len() <= 17, "{}", packs.wrong.len());
    let mut s = Server::with_packs(1, None, packs);
    let line = s.tell_packs(&[]);
    assert!(!line.chars().any(char::is_control));
    let wire = to_wire(&ServerMsg::Chat(line));
    assert!(wire.len() <= ServerMsg::most(wire[0]));
}

/// What bolts of many at once cost a tick.
#[test]
#[ignore = "a measurement"]
fn what_everybodys_bolts_cost() {
    let mut s = cool_cannon("cost");
    let cannon = thing(&s, "blasters:cannon");
    let high = EYE + DVec3::Y * 4000.0;
    let _ends: Vec<_> = (0..40)
        .map(|k| armed(&mut s, high + DVec3::X * 50.0 * k as f64, cannon))
        .collect();
    s.load_around(brickstead_common::lattice::WorldBox {
        min: high.as_i64vec3() - 60,
        max: high.as_i64vec3() + glam::I64Vec3::new(2100, 4100, 60),
    });
    let (mut worst, mut most) = (Duration::ZERO, 0);
    for _ in 0..8 * TICK_HZ {
        s.ticks += 1;
        for i in 0..40 {
            for _ in 0..3 {
                s.clients[i].fire = Default::default();
                s.handle(i, ClientMsg::Shoot(DVec3::Y));
            }
        }
        let since = Instant::now();
        s.resolve_shots();
        (worst, most) = (worst.max(since.elapsed()), most.max(s.shots_flying()));
        s.clients.iter_mut().for_each(|c| c.out.clear());
    }
    println!("{most} bolts in the air: {worst:?} at worst");
}

#[test]
fn paths_and_links_lead_nowhere_out_of_the_pack() {
    let out = std::env::temp_dir().join(format!("packs-secret-{}", std::process::id()));
    std::fs::write(
        &out,
        std::fs::read(blasters().join("blasters/sounds/pew_1.ogg")).unwrap(),
    )
    .unwrap();
    let absolute = out.to_str().unwrap().to_string();
    for bad in [
        "../../secret.ogg",
        absolute.as_str(),
        "./sounds/pew_1.ogg",
        "sounds",
        "link.ogg",
    ] {
        let dir = copied("paths");
        std::os::unix::fs::symlink(&out, dir.join("blasters/link.ogg")).unwrap();
        edit(&dir, "sounds/pew_1.ogg", bad);
        let packs = Packs::read(&dir);
        std::fs::remove_dir_all(dir).unwrap();
        println!("{:?}", packs.wrong);
        assert!(packs.things.is_empty() && packs.wrong.len() == 1, "{bad}");
    }
    std::fs::remove_file(out).unwrap();
}

/// What's asked for over and over goes out as slowly as if once.
#[test]
fn files_asked_for_very_often_go_no_faster() {
    let packs = Packs::read(&blasters());
    let of = *packs.files.keys().next().unwrap();
    let mut s = Server::with_packs(1, None, packs);
    let end = armed(&mut s, EYE, 0);
    let (mut pieces, n) = (0, 300);
    for _ in 0..n {
        for _ in 0..100 {
            s.handle(0, ClientMsg::Want(of));
        }
        s.ticks += 1;
        s.send_packs();
        s.clients.iter_mut().for_each(|c| c.flush());
        let got = crate::tests::drain(&end);
        pieces += got
            .iter()
            .filter(|m| matches!(m, ServerMsg::Piece { .. }))
            .count();
    }
    println!("{pieces} pieces in {n} ticks");
    assert!(pieces <= n / BETWEEN as usize);
}

struct Dice(u64);

impl Dice {
    fn next(&mut self, n: usize) -> usize {
        self.0 = brickstead_worldgen::noise::mix(self.0.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (self.0 % n.max(1) as u64) as usize
    }
}

fn told(name: &str, or: u64) -> u64 {
    let v = std::env::var(name).ok();
    v.and_then(|v| v.parse().ok()).unwrap_or(or)
}

/// The check sum an Ogg page has.
fn sum(page: &[u8]) -> u32 {
    page.iter().fold(0u32, |c, &b| {
        (0..8).fold(c ^ (b as u32) << 24, |c, _| {
            (c << 1) ^ if c >> 31 != 0 { 0x04c1_1db7 } else { 0 }
        })
    })
}

/// Have all pages' sums be right, or nothing past the first would be read.
fn sum_up(ogg: &mut [u8]) {
    let mut at = 0;
    while at + 27 <= ogg.len() && &ogg[at..at + 4] == b"OggS" {
        let n = ogg[at + 26] as usize;
        let Some(sizes) = ogg.get(at + 27..at + 27 + n) else {
            return;
        };
        let end = at + 27 + n + sizes.iter().map(|&s| s as usize).sum::<usize>();
        if end > ogg.len() {
            return;
        }
        ogg[at + 22..at + 26].fill(0);
        let c = sum(&ogg[at..end]);
        ogg[at + 22..at + 26].copy_from_slice(&c.to_le_bytes());
        at = end;
    }
}

fn spoil(bytes: &mut Vec<u8>, dice: &mut Dice) {
    // (Half of them in what comes first, which says how all else is read.)
    for _ in 0..1 + dice.next(8) {
        let most = if dice.next(2) == 0 { 4500 } else { usize::MAX };
        let i = dice.next(bytes.len().min(most));
        match dice.next(10) {
            0..=4 => bytes[i] ^= 1 << dice.next(8),
            5..=6 => bytes[i] = [0, 255, 127, 128, 1, 63][dice.next(6)],
            7 => bytes[i] = dice.next(256) as u8,
            8 => {
                let n = dice.next(40).min(bytes.len() - i);
                let part = bytes[i..i + n].to_vec();
                let to = dice.next(bytes.len() - n);
                bytes[to..to + n].copy_from_slice(&part);
            }
            _ if bytes.len() > 200 && dice.next(8) == 0 => bytes.truncate(i.max(100)),
            _ => {}
        }
    }
}

/// Numbers and words in TOML, others in their place.
fn spoil_toml(text: &str, dice: &mut Dice) -> String {
    let odd = [
        "nan",
        "inf",
        "-inf",
        "0",
        "-0.0",
        "-1",
        "1e38",
        "1e-45",
        "3.4e39",
        "4294967296",
        "255",
        "256",
        "64",
        "-64",
        "63.95",
        "0.0001",
        "[]",
        "{}",
        "\"\"",
        "\"white\"",
        "true",
        "\"glass_clear\"",
        "9223372036854775807",
        "32",
        "33",
        "[[0, 0], [0, 0]]",
    ];
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for _ in 0..1 + dice.next(4) {
        let i = dice.next(lines.len());
        match dice.next(8) {
            0 => {
                lines.remove(i);
            }
            1 => {
                let line = lines[i].clone();
                let to = dice.next(lines.len());
                lines.insert(to, line);
            }
            _ => {
                let line = lines[i].clone();
                let apart = |c: char| " ,[]{}=".contains(c);
                let words: Vec<(usize, &str)> = line
                    .match_indices(|c| !apart(c))
                    .filter(|(at, _)| *at == 0 || line[..*at].ends_with(apart))
                    .map(|(at, _)| {
                        let end = line[at..].find(apart).map_or(line.len(), |e| at + e);
                        (at, &line[at..end])
                    })
                    .skip(1)
                    .collect();
                if words.is_empty() {
                    continue;
                }
                let (at, word) = words[dice.next(words.len())];
                let new = odd[dice.next(odd.len())];
                lines[i] = format!("{}{new}{}", &line[..at], &line[at + word.len()..]);
            }
        }
    }
    lines.join("\n")
}

fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        match e.path().is_dir() {
            true => out.extend(files(&e.path())),
            false => out.push((e.path(), std::fs::read(e.path()).unwrap())),
        }
    }
    out
}

/// What was taken is as a game would have it, whatever was in the files.
fn is_fine(p: &Packs) {
    assert_eq!(pack::checked(&p.things), Ok(()));
    let reg = ShapeRegistry::with(&p.things);
    assert_eq!(reg.len(), ShapeRegistry::builtin().len() + p.things.len());
    for t in &p.things {
        assert!(model::faces(&p.files[&t.model]).is_some(), "{}", t.name);
        for of in t.files().skip(1) {
            assert!(sound::unpack(&p.files[&of]).is_some());
        }
    }
    let wire = to_wire(&ServerMsg::Packs(p.things.clone()));
    assert!(wire.len() <= ServerMsg::most(wire[0]));
}

/// SECS=600 SEED=1 cargo test ... -- --ignored --nocapture packs_that_are_spoilt
#[test]
#[ignore = "takes as long as it's told to"]
fn packs_that_are_spoilt_are_left_out_and_break_nothing() {
    let (secs, seed) = (told("SECS", 20), told("SEED", 1));
    let mut dice = Dice(seed);
    let dir = copied(&format!("fuzz-{seed}"));
    let all = files(&dir);
    let since = Instant::now();
    let (mut n, mut fine, mut worst) = (0u64, 0u64, Duration::ZERO);
    let mut broke = std::collections::BTreeMap::new();
    while since.elapsed() < Duration::from_secs(secs) {
        n += 1;
        let (path, was) = &all[dice.next(all.len())];
        let is_toml = path.extension().is_some_and(|e| e == "toml");
        let bytes = if is_toml {
            spoil_toml(std::str::from_utf8(was).unwrap(), &mut dice).into_bytes()
        } else {
            let mut b = was.clone();
            spoil(&mut b, &mut dice);
            sum_up(&mut b);
            b
        };
        std::fs::write(path, &bytes).unwrap();
        let t = Instant::now();
        let ran = std::panic::catch_unwind(|| {
            let p = Packs::read(&dir);
            is_fine(&p);
            !p.things.is_empty()
        });
        if t.elapsed() > worst {
            worst = t.elapsed();
            println!("{worst:?} for {}", path.display());
            if worst > Duration::from_secs(2) {
                std::fs::write(dir.with_extension(format!("slow-{n}")), &bytes).unwrap();
            }
        }
        match ran {
            Ok(f) => fine += f as u64,
            Err(e) => {
                let why = (e.downcast_ref::<String>().cloned())
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                let to = dir.with_extension(format!("broke-{n}"));
                broke.entry(why).or_insert_with(|| {
                    std::fs::write(&to, &bytes).unwrap();
                    (path.file_name().unwrap().to_owned(), to)
                });
            }
        }
        std::fs::write(path, was).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
    println!("{n} packs read, {fine} of them taken, {worst:?} at worst");
    assert!(broke.is_empty(), "{broke:#?}");
}

/// The list of things and the files as they're sent, spoilt on the wire.
#[test]
#[ignore = "takes as long as it's told to"]
fn forms_that_are_spoilt_on_the_wire_are_refused_or_fine() {
    let (secs, seed) = (told("SECS", 20), told("SEED", 1));
    let (mut dice, since) = (Dice(seed), Instant::now());
    let packs = Packs::read(&blasters());
    let list = to_wire(&packs.things);
    let models: Vec<Vec<u8>> = packs
        .things
        .iter()
        .map(|t| packs.files[&t.model].to_vec())
        .collect();
    let (mut n, mut read, mut fine, mut made) = (0u64, 0u64, 0u64, 0u64);
    while since.elapsed() < Duration::from_secs(secs) {
        for _ in 0..1000 {
            n += 1;
            let mut wire = list.clone();
            spoil(&mut wire, &mut dice);
            if let Ok(things) = brickstead_common::protocol::from_wire::<Vec<Held>>(&wire) {
                read += 1;
                if pack::checked(&things).is_ok() {
                    fine += 1;
                    let reg = ShapeRegistry::with(&things);
                    assert!(things.iter().all(|t| reg.by_name(&t.name).is_some()));
                }
            }
            let mut file = models[dice.next(models.len())].clone();
            spoil(&mut file, &mut dice);
            made += model::faces(&file).is_some() as u64;
            let _ = sound::unpack(&file);
        }
    }
    println!("{n} lists: {read} read, {fine} fine; {made} of as many models fine");
}

#[test]
fn only_ops_have_the_packs_read_again() {
    let mut s = Server::with_packs(1, None, Packs::read(&blasters()));
    let (again, asked) = std::sync::mpsc::channel();
    s.packs.again = Some(again);
    let who = |n: u8| brickstead_common::auth::Player {
        id: [n; 16],
        name: format!("Guest{n}"),
    };
    let _ends = [1, 2].map(|n| s.join(who(n), [10, 0, 0, n].into()).unwrap());
    s.access.set_op(&who(1), true);
    s.command(1, "packs reload");
    assert!(asked.try_recv().is_err(), "a guest");
    s.command(0, "packs reload");
    assert!(asked.try_recv().is_ok(), "an op");
}
