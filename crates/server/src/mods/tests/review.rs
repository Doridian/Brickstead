//! What a review of mods found could be done by a stranger's mod, or by a
//! player who means harm, and can't.

use brickstead_common::protocol::{EditOp, WireBrick};
use brickstead_common::survival::bag::ROOM;

use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// A shop with a button, as anybody would write it: whoever uses it gets five
/// blue for five red, if they have them.
fn shop() -> Vec<u8> {
    let trade = bytes_of(&[Wish::Trade {
        tag: 1,
        player: 0,
        take: vec![Thing::new("red", 5)],
        give: vec![Thing::new("blue", 5)],
        key: String::new(),
        value: Vec::new(),
    }]);
    let n = trade.len();
    // (For each event that's a use, kind 8, the trade with its player put in.)
    wat::parse_str(format!(
        r#"(module (import "env" "memory" (memory 4))
        (import "brickstead_1" "events" (func $e (param i64 i64 i64 i64) (result i64)))
        (data (i32.const 200) "{}")
        (func (export "brickstead_hear") (param i32) (result i64)
          (local $p i32) (local $end i32) (local $out i32)
          (local.set $p (i32.const 1000)) (local.set $out (i32.const 100000))
          (local.set $end (i32.add (i32.const 1000) (i32.wrap_i64
            (call $e (i64.const 1000) (i64.const 90000) (i64.const 0) (i64.const 0)))))
          (block $done (loop $next
            (br_if $done (i32.ge_u (local.get $p) (local.get $end)))
            (if (i32.eq (i32.load16_u (local.get $p)) (i32.const 8)) (then
              (memory.copy (local.get $out) (i32.const 200) (i32.const {n}))
              (i64.store (i32.add (local.get $out) (i32.const 10))
                         (i64.load (i32.add (local.get $p) (i32.const 6))))
              (local.set $out (i32.add (local.get $out) (i32.const {n})))))
            (local.set $p (i32.add (i32.add (local.get $p) (i32.const 6))
                                   (i32.load (i32.add (local.get $p) (i32.const 2)))))
            (br $next)))
          (i64.or (i64.const {}) (i64.extend_i32_u
            (i32.sub (local.get $out) (i32.const 100000))))))"#,
        hex(&trade),
        100_000u64 << 32
    ))
    .unwrap()
}

fn has(s: &mut Server, i: usize, what: &str) -> u32 {
    s.life(i).unwrap().bag.has(colour::by_name(what).unwrap())
}

#[test]
fn who_uses_a_shop_often_in_a_tick_pays_for_each_time() {
    let mut s = running(with(vec![code("a", shop(), &ALL)]), None);
    s.rules.mode = Mode::Survival;
    let button = floor(&mut s);
    let (i, _end) = comes(&mut s, EYE);
    settle(&mut s);
    let mut some = s.as_bag("red", 12).unwrap();
    s.put_in_bag(i, &mut some);
    for _ in 0..40 {
        s.mods_hear(i, Did::Used, &button);
    }
    settle(&mut s);
    assert_eq!((has(&mut s, i, "red"), has(&mut s, i, "blue")), (2, 10));
}

#[test]
fn a_trade_is_done_whole_or_not_at_all_and_the_mod_hears_which() {
    let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
    s.rules.mode = Mode::Survival;
    floor(&mut s);
    let (i, _end) = comes(&mut s, EYE);
    settle(&mut s);
    let mut it = s.mods.all.remove(0);
    let player = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    let mut all = s.as_bag("red", ROOM).unwrap();
    s.put_in_bag(i, &mut all);
    let (red, blue) = (|n| Thing::new("red", n), |n| Thing::new("blue", n));
    let brick = Thing::new("brick_2x4", 1);
    let many = vec![Thing::new("red", 1); 40];
    // Each with whether it's done.
    let trades = [
        // (A brick takes more room than what's paid for it leaves.)
        (vec![red(5)], vec![brick.clone()], false),
        (vec![red(5)], vec![blue(6)], false),
        (vec![], vec![blue(1)], false),
        (vec![red(ROOM + 1)], vec![], false),
        (vec![red(ROOM), red(1)], vec![], false),
        (vec![blue(1)], vec![], false),
        (vec![red(5)], vec![Thing::new("no such thing", 1)], false),
        (vec![red(5)], vec![blue(u32::MAX)], false),
        (many, vec![], false),
        (vec![red(5)], vec![blue(2), blue(3)], true),
        (vec![red(40)], vec![brick, blue(1)], true),
    ];
    let mut reds = ROOM;
    for (k, (take, give, done)) in trades.into_iter().enumerate() {
        let tag = k as u32;
        it.wishes.push_back(Wish::Trade {
            tag,
            player,
            take: take.clone(),
            give,
            key: "k".into(),
            value: vec![k as u8 + 1],
        });
        s.grant(&mut it);
        let said = it.waiting.pop_front().unwrap().1;
        reds -= if done { take[0].count } else { 0 };
        assert_eq!(has(&mut s, i, "red"), reds, "{k}: {said:?}");
        let kept = it.kept.all.get("k").is_some_and(|v| *v == [k as u8 + 1]);
        assert_eq!((said == Event::Traded { tag }, kept), (done, done), "{k}");
    }
    assert_eq!(has(&mut s, i, "blue"), 6);
    assert_eq!(s.life(i).unwrap().bag.count("brick_2x4"), 1);
    // What can't be kept isn't traded either.
    it.wishes.push_back(Wish::Trade {
        tag: 99,
        player,
        take: vec![red(5)],
        give: Vec::new(),
        key: "k".into(),
        value: vec![1; PIECE + 1],
    });
    // And what there's no room for, or isn't there, is said of the others.
    it.wishes.push_back(Wish::Give {
        tag: 99,
        player,
        what: "red".into(),
        count: ROOM,
    });
    it.wishes.push_back(Wish::Collect {
        tag: 99,
        player,
        what: "red".into(),
        count: ROOM,
    });
    while !it.wishes.is_empty() {
        s.grant(&mut it);
    }
    let refused = |w: &(_, Event)| matches!(w.1, Event::Refused { tag: 99, .. });
    assert!(it.waiting.len() == 3 && it.waiting.iter().all(refused));
    assert_eq!(has(&mut s, i, "red"), reds);
}

#[test]
fn what_is_put_in_the_vault_is_there_after_a_restart() {
    let (dir, saves) = temp_saves("mods-vault");
    let mut s = running(examples(), Some(saves()));
    s.rules.mode = Mode::Survival;
    let (i, end) = comes(&mut s, EYE);
    settle(&mut s);
    let mut some = s.as_bag("red", 50).unwrap();
    s.put_in_bag(i, &mut some);
    for (says, told, left) in [
        ("put red 60", "they haven't got that", 50),
        ("put red 20", "there are 20 red", 30),
        ("put red 20", "there are 40 red", 10),
        ("get red 41", "there are 40 red in", 10),
        ("get red -1", "how many", 10),
        ("put nonsense 1", "there's no nonsense", 10),
        ("get red 5", "there are 35 red", 15),
    ] {
        let said = writes(&mut s, i, &end, &format!("/vault {says}"));
        assert!(said.iter().any(|l| l.contains(told)), "{says}: {said:?}");
        assert_eq!(has(&mut s, i, "red"), left, "{says}");
    }
    drop(s);
    let mut s = Server::with_packs(1, Some(saves()), examples());
    settle(&mut s);
    let (i, end) = comes(&mut s, EYE);
    let said = writes(&mut s, i, &end, "/vault");
    assert!(said.iter().any(|l| l.contains("35 red")), "{said:?}");
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_module_by_the_same_name_has_to_ask_for_itself() {
    let (dir, saves) = temp_saves("mods-other");
    let one = || code("a", plain("(i64.const 0)"), &ALL);
    let other = || code("a", plain("(i64.const 1)"), &[Right::Items]);
    let runs = |s: &Server| !matches!(s.mods.all[0].is, Is::Asking);
    let open = |mods| Server::with_packs(1, Some(saves()), with(mods));
    drop(running(with(vec![one()]), Some(saves())));
    assert!(runs(&open(vec![one()])));
    assert!(!runs(&open(vec![other()])));
    // (That was left as it was: nobody allowed the other.)
    assert!(runs(&open(vec![one()])));
    // Unless it's for whatever's there; but not to do more.
    let mut s = open(vec![Code {
        rights: vec![Right::Items],
        ..one()
    }]);
    s.tell_mods("x", &["allow", "a", "always"]);
    drop(s);
    assert!(runs(&open(vec![other()])));
    assert!(!runs(&open(vec![Code {
        rights: ALL.to_vec(),
        ..other()
    }])));
    // With a mistake in some pack it isn't known what's gone.
    let mut wrong = with(vec![]);
    wrong.wrong.push("a: no".into());
    drop(Server::with_packs(1, Some(saves()), wrong));
    assert!(runs(&open(vec![other()])));
    // And it's forgotten once its pack is.
    drop(open(vec![]));
    assert!(!runs(&open(vec![other()])));
    let _ = std::fs::remove_dir_all(dir);
}

/// The world and notes are as they were before the packs were read anew, or
/// both as they are after it.
#[test]
fn killed_after_a_reload_a_mod_remembers_no_more_than_the_world() {
    let (dir, saves) = temp_saves("mods-ahead");
    let mods = || with(vec![code("a", plain("(i64.const 0)"), &ALL)]);
    let mut s = running(mods(), Some(saves()));
    s.rules.mode = Mode::Survival;
    let (i, _end) = comes(&mut s, EYE);
    settle(&mut s);
    s.save();
    let mut it = s.mods.all.remove(0);
    let id = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    it.wishes.extend([
        Wish::Give {
            tag: 9,
            player: id,
            what: "red".into(),
            count: 9,
        },
        Wish::Save {
            key: "given".into(),
            value: vec![9],
        },
    ]);
    while !it.wishes.is_empty() {
        s.grant(&mut it);
    }
    s.mods.all.push(it);
    let found = || {
        let mut s = Server::with_packs(1, Some(saves()), mods());
        s.rules.mode = Mode::Survival;
        let (i, _end) = comes(&mut s, EYE);
        let noted = s.mods.all[0].kept.all.contains_key("given");
        let red = has(&mut s, i, "red");
        // (It leaves no more of its own there.)
        std::mem::forget(s);
        (noted, red)
    };
    s.packs.now.mods.clear();
    s.renew_mods();
    assert_eq!(found(), (false, 0));
    // The next tick saves all of it.
    s.tick();
    assert!(!s.mods.gone["a"].1);
    drop(s);
    assert_eq!(found(), (true, 9));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_mod_thats_stopped_keeps_no_note_of_what_it_never_gave() {
    let base = Block {
        shape: 0,
        colour: 0,
        orient: 0,
        state: 0,
        pos: [0; 3],
    };
    for (long, all) in [(Duration::from_secs(9), true), (Duration::ZERO, false)] {
        let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
        s.rules.mode = Mode::Survival;
        let (i, _end) = comes(&mut s, EYE);
        settle(&mut s);
        let secret = s.mods.allowed.secret;
        let p = s.clients[i].player.unwrap();
        let it = &mut s.mods.all[0];
        let player = it.id_of(&secret, p);
        let note = |key: &str| Wish::Save {
            key: key.into(),
            value: vec![9],
        };
        it.wishes.push_back(note("before"));
        // (More bricks than it may place in a tick.)
        it.wishes
            .extend((0..300).map(|tag| Wish::Place { tag, block: base }));
        it.wishes.extend([
            Wish::Give {
                tag: 9,
                player,
                what: "red".into(),
                count: 9,
            },
            note("given"),
        ]);
        s.finish_mod(0, long);
        let kept = &s.mods.all[0].kept.all;
        assert!(kept.contains_key("before"));
        assert_eq!(kept.contains_key("given"), all);
        assert_eq!(has(&mut s, i, "red"), if all { 9 } else { 0 });
    }
}

/// One that goes wrong a tick after a command, as one that has been brought
/// out of step would.
fn dies_later() -> Vec<u8> {
    let wake = bytes_of(&[Wish::Wake { id: 1, after: 1 }]);
    wat::parse_str(format!(
        r#"(module (import "env" "memory" (memory 2))
        (import "brickstead_1" "events" (func $e (param i64 i64 i64 i64) (result i64)))
        (data (i32.const 64) "{}")
        (func (export "brickstead_hear") (param i32) (result i64)
          (drop (call $e (i64.const 1000) (i64.const 60000) (i64.const 0) (i64.const 0)))
          (if (i32.eq (i32.load8_u (i32.const 1000)) (i32.const 3)) (then (unreachable)))
          (if (result i64) (i32.eq (i32.load8_u (i32.const 1000)) (i32.const 9))
            (then (i64.const {})) (else (i64.const 0)))))"#,
        hex(&wake),
        64u64 << 32 | wake.len() as u64
    ))
    .unwrap()
}

#[test]
fn a_mod_that_somebody_has_go_wrong_comes_back_by_itself() {
    let mut s = running(with(vec![code("a", dies_later(), &ALL)]), None);
    let (i, end) = comes(&mut s, EYE);
    settle(&mut s);
    for _ in 0..3 {
        writes(&mut s, i, &end, "/a x");
        ticks(&mut s, 3);
        settle(&mut s);
    }
    assert!(matches!(s.mods.all[0].is, Is::Waits(_)));
    let said = writes(&mut s, i, &end, "/a x");
    assert!(said.iter().any(|l| l.contains("again in 10 s")), "{said:?}");
    ticks(&mut s, 9 * TICK_HZ);
    assert!(matches!(s.mods.all[0].is, Is::Waits(_)));
    ticks(&mut s, TICK_HZ);
    settle(&mut s);
    assert!(matches!(s.mods.all[0].is, Is::Runs(_)));
    // Once it's gone well for long the next pause is a short one again.
    s.ticks += LATELY + 1;
    for _ in 0..3 {
        writes(&mut s, i, &end, "/a x");
        ticks(&mut s, 3);
        settle(&mut s);
    }
    assert_eq!(s.mods.all[0].paused.1, 1);
}

#[test]
fn who_a_mod_moves_all_the_time_isnt_safe_for_good() {
    use brickstead_common::survival::health::Harm;
    let only = code("a", plain("(i64.const 0)"), &[Right::Move]);
    let mut s = running(with(vec![only]), None);
    s.rules.mode = Mode::Survival;
    let base = floor(&mut s);
    let (i, _end) = comes(&mut s, EYE);
    let to = base.pos.as_dvec3() + DVec3::Y * 60.0;
    let mut it = s.mods.all.remove(0);
    let id = it.id_of(&s.mods.allowed.secret, s.clients[i].player.unwrap());
    let mut safe = 0;
    for _ in 0..60 * TICK_HZ {
        s.mod_moves(&mut it, id, to);
        s.tick();
        s.life(i).unwrap().health = Default::default();
        let was = s.life(i).unwrap().health.halves;
        s.hurt(i, Harm::Fall, 1);
        safe += u64::from(s.life(i).unwrap().health.halves == was);
    }
    assert!(safe > 0 && safe <= crate::survival::SAFE_AT_MOST, "{safe}");
}

#[test]
fn who_does_much_in_a_tick_keeps_no_mod_from_hearing_of_others() {
    let code = code("a", plain("(loop (br 0)) unreachable"), &ALL);
    let mut s = running(with(vec![code]), None);
    let base = floor(&mut s);
    let (i, _end) = comes(&mut s, EYE);
    let (j, other) = comes(&mut s, EYE);
    ticks(&mut s, 1);
    for _ in 0..3 * WAITING {
        s.mods_hear(i, Did::Placed, &base);
    }
    s.mods_hear_left(s.clients[j].player);
    s.command_mod(j, "a", "x".into());
    ticks(&mut s, 1);
    let waiting = &s.mods.all[0].waiting;
    let left = |h: &&(_, Event)| matches!(h.1, Event::Left { .. });
    let asked = |h: &&(_, Event)| matches!(h.1, Event::Command { .. });
    assert_eq!(waiting.iter().filter(left).count(), 1);
    assert_eq!(waiting.iter().filter(asked).count(), 1);
    // And whose command can't wait is told.
    drain(&other);
    for _ in 0..WAITING_AT_MOST {
        s.command_mod(j, "a", "x".into());
    }
    s.clients[j].flush();
    let said = lines(&other);
    assert!(said.iter().any(|l| l.contains("try again")), "{said:?}");
}

#[test]
fn what_a_mod_says_goes_to_the_log_with_what_else_it_writes_there() {
    let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
    let mut it = s.mods.all.remove(0);
    it.logged = (0, 0);
    for _ in 0..99 {
        it.talk = 60;
        it.wishes.push_back(Wish::Say { line: "x".into() });
        s.grant(&mut it);
    }
    assert_eq!(it.logged.1, 99);
    assert!(it.logged.1 > LOGGED);
}

/// Else a mod that builds would be a mine that never runs out.
#[test]
fn who_takes_apart_what_a_mod_built_gets_nothing_for_it() {
    let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
    s.rules.mode = Mode::Survival;
    let base = floor(&mut s);
    let (i, _end) = comes(&mut s, EYE);
    settle(&mut s);
    let mut it = s.mods.all.remove(0);
    it.bricks = 9;
    let above = Block {
        pos: [base.pos.x, base.pos.y + 4, base.pos.z],
        ..block(&base)
    };
    it.wishes.push_back(Wish::Place {
        tag: 1,
        block: above,
    });
    s.grant(&mut it);
    let there = Brick {
        pos: above.pos.into(),
        ..base
    };
    let brick = |s: &mut Server, b: &Brick| s.brick_there(&WireBrick::new(b)).unwrap();
    let built = brick(&mut s, &there);
    assert!(s.settle_up(i, &built, false));
    assert_eq!(has(&mut s, i, "red"), 0);
    // Nor once it's come loose, been put by and fetched, and been set down.
    let (section, version) = s
        .apply(EditOp::Remove(WireBrick::new(&built)), &mut Vec::new())
        .unwrap();
    assert!(version > 0 && s.world.section(section).is_some());
    s.add_construct(vec![built], Vec::new(), HashMap::new(), None);
    let stored = s.constructs[0].stored(&s.physics, &s.reg);
    let loose = s.constructs.remove(0);
    s.physics.remove_body(loose.body);
    s.fetch(stored);
    assert!(s.land(0));
    let lies = brick(&mut s, &there);
    s.settle_up(i, &lies, false);
    assert_eq!(has(&mut s, i, "red"), 0);
    // What's a player's own is theirs.
    s.settle_up(i, &base, false);
    assert!(has(&mut s, i, "red") > 0);
}
