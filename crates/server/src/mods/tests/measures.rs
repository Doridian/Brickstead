//! What mods take, for a release build.

use super::*;

/// The longest questions there are, in bricks as small as can be.
/// cargo test --release -p brickstead-server -- --ignored --nocapture what_a_question
#[test]
#[ignore = "a measurement"]
fn what_a_question_takes() {
    let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
    let base = floor(&mut s).pos + I64Vec3::new(-300, 40, -300);
    s.load_around(WorldBox {
        min: base - 700,
        max: base + 1000,
    });
    let shape = s.reg.by_name("plate_1x1").unwrap();
    for k in 0..64 * 64 * 5i64 {
        let at = I64Vec3::new(k % 64 * 10, k / 4096 * 4, k / 64 % 64 * 10);
        let b = Brick {
            kind: brickstead_common::shape::BrickKind {
                shape,
                colour: colour::RED,
            },
            pos: base + at,
            orient: brickstead_common::orientation::Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        };
        s.world.place(&s.reg, b).unwrap();
    }
    let mut it = s.mods.all.remove(0);
    if let Is::Runs(m) = &mut it.is {
        assert!(m.write(0, &[0; 48]));
    }
    for (wide, high) in [
        (640, 20),
        (640, 12),
        (640, 4),
        (320, 20),
        (160, 20),
        (640, 1),
        (20, 200),
    ] {
        let max = base + I64Vec3::new(wide, high, wide);
        let corners = [base.to_array(), max.to_array()].concat();
        let bytes: Vec<u8> = corners.iter().flat_map(|c| c.to_le_bytes()).collect();
        if let Is::Runs(m) = &mut it.is {
            assert!(m.write(0, &bytes));
        }
        let mut times = Vec::new();
        let (mut found, mut cost) = (0, 0);
        for _ in 0..2000 {
            let began = Instant::now();
            let which = asks::QUESTIONS
                .iter()
                .position(|q| *q == "bricks_in")
                .unwrap();
            (found, cost) = s.answer_mod(&mut it, run::Ask(which, [0, 100, 64_000, 0]));
            times.push(began.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        let n = found / Block::SIZE as i64;
        println!(
            "{wide} by {high}: {n} bricks, {cost} fuel, {:.0} us, at worst {:.0}",
            times[1000], times[1999]
        );
    }
}

/// How long mods take of a tick, in a release build:
/// cargo test --release -p brickstead-server -- --ignored --nocapture what_mods_take
#[test]
#[ignore = "a measurement"]
fn what_mods_take_of_a_tick() {
    let king = || examples().mods.remove(0);
    let worst = "(loop (br_if 0 (i32.ne (memory.grow (i32.const 20)) (i32.const -1))))
        (loop (memory.fill (i32.const 0) (i32.const 1) (i32.const 1500000)) (br 0)) unreachable";
    let named = |n: usize, c: Code| Code {
        pack: format!("m{n}"),
        ..c
    };
    let bricks = r#"(module (import "env" "memory" (memory 1000))
        (import "brickstead_1" "bricks_in" (func $b (param i64 i64 i64 i64) (result i64)))
        (func (export "brickstead_hear") (param i32) (result i64)
          (i64.store (i32.const 0) (i64.const -320)) (i64.store (i32.const 8) (i64.const -60))
          (i64.store (i32.const 16) (i64.const -320)) (i64.store (i32.const 24) (i64.const 320))
          (i64.store (i32.const 32) (i64.const -41)) (i64.store (i32.const 40) (i64.const 320))
          (loop (drop (call $b (i64.const 0) (i64.const 4096) (i64.const 60000000) (i64.const 0)))
            (br 0)) unreachable))"#;
    let bricks = wat::parse_str(bricks).unwrap();
    let cases: Vec<(&str, Vec<Code>)> = vec![
        ("no mods", vec![]),
        ("king", vec![named(0, king())]),
        ("five kings", (0..5).map(|n| named(n, king())).collect()),
        (
            "one filling its memory",
            vec![code("m0", plain(worst), &ALL)],
        ),
        (
            "one going round",
            vec![code("m0", plain("(loop (br 0)) unreachable"), &ALL)],
        ),
        (
            "one asking for bricks",
            vec![code("m0", bricks.clone(), &ALL)],
        ),
        (
            "five hostile ones",
            vec![
                code("m0", plain(worst), &ALL),
                code("m1", plain("(loop (br 0)) unreachable"), &ALL),
                code("m2", bricks, &ALL),
                code("m3", plain("unreachable"), &ALL),
                code("m4", plain(worst), &ALL),
            ],
        ),
    ];
    println!("us a tick, 40 players:        middle   99%  99.9%  longest");
    for (name, mods) in cases {
        let n = mods.len();
        let mut s = running_or_dead(with(mods));
        s.load_around(WorldBox {
            min: I64Vec3::new(-400, -200, -400),
            max: I64Vec3::new(400, 200, 400),
        });
        let mut ends = Vec::new();
        for k in 0..40 {
            ends.push(comes(&mut s, EYE + DVec3::X * 50.0 * k as f64).1);
        }
        if name.contains("king") {
            for k in 0..n {
                s.command_mod(0, &format!("m{k}"), "start".into());
            }
        }
        let base = floor(&mut s);
        let mut times = Vec::new();
        for t in 0..10_000 {
            // (Everybody builds ten bricks a second.)
            for i in 0..40 {
                if (t + i) % 3 == 0 {
                    s.mods_hear(i, Did::Placed, &base);
                }
            }
            while s.mods.all.iter().any(|m| matches!(m.is, Is::Loading(_))) {
                std::thread::sleep(Duration::from_micros(100));
                s.take_read();
            }
            s.ticks += 1;
            let began = Instant::now();
            s.run_mods();
            times.push(began.elapsed().as_secs_f64() * 1e6);
            s.clients.iter_mut().for_each(|c| c.flush());
            ends.iter().for_each(|e| drop(drain(e)));
            // (It's turned off after three times in ten minutes: here in ten
            // seconds, to see what it takes.)
            for k in (0..n).filter(|_| t % 300 == 0) {
                s.begin_again(k);
            }
        }
        times.sort_by(f64::total_cmp);
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        let (a, b, c, d) = (at(0.5), at(0.99), at(0.999), at(1.0));
        println!("{name:28} {a:6.0} {b:6.0} {c:6.0} {d:6.0}");
    }
}

fn running_or_dead(packs: Packs) -> Server {
    let mut s = Server::with_packs(1, None, packs);
    for k in 0..s.mods.all.len() {
        let pack = s.mods.all[k].code.pack.clone();
        s.tell_mods("a test", &["allow", &pack]);
    }
    s
}
