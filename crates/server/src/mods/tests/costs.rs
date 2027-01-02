//! What it costs the server to do what mods wish for, and to read modules made
//! to be costly. For release builds:
//! cargo test --release -p brickstead-server -- --ignored --nocapture costs

use brickstead_common::hub::one_line;

use super::*;
use crate::behind::Behind;
use crate::mods::engine::{Machine, Pool};

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

fn brick(s: &Server, name: &str, at: I64Vec3) -> Brick {
    Brick {
        kind: brickstead_common::shape::BrickKind {
            shape: s.reg.by_name(name).unwrap(),
            colour: colour::RED,
        },
        pos: at,
        orient: brickstead_common::orientation::Orientation::IDENTITY,
        flags: Default::default(),
        state: 0,
    }
}

/// A building of `high` floors of 20 by 20 plates, crossed so that it's one,
/// on one leg of ten bricks high, or two. Its legs' lowest bricks.
fn building(s: &mut Server, at: I64Vec3, high: i64, legs: usize) -> (Vec<Brick>, usize) {
    s.load_around(WorldBox {
        min: at - 200,
        max: at + 1200,
    });
    let mut lowest = Vec::new();
    let mut n = 0;
    for leg in 0..legs as i64 {
        for k in 0..10 {
            let b = brick(s, "brick_2x2", at + I64Vec3::new(leg * 380, k * 12, 0));
            let b = match k {
                0 => Brick {
                    flags: brickstead_common::section::BrickFlags::NATURAL,
                    ..b
                },
                _ => b,
            };
            s.world.place(&s.reg, b).unwrap();
            if k == 1 {
                lowest.push(b);
            }
            n += 1;
        }
    }
    for k in 0..high {
        for x in 0..20 {
            for z in 0..20 {
                // (Every other floor by half a plate, so that all hold on.)
                let by = (k % 2) * 10;
                let to = I64Vec3::new(x * 20 - by, 120 + k * 4, z * 20 - by);
                let b = brick(s, "plate_2x2", at + to);
                s.world.place(&s.reg, b).unwrap();
                n += 1;
            }
        }
    }
    (lowest, n)
}

#[test]
#[ignore = "a measurement"]
fn what_one_wish_takes() {
    for (high, legs) in [(1, 1), (5, 1), (25, 1), (5, 2), (25, 2), (50, 2)] {
        let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
        let base = floor(&mut s).pos + I64Vec3::new(0, 100, 0);
        let (low, n) = building(&mut s, base, high, legs);
        let (_i, end) = comes(&mut s, EYE);
        for _ in 0..30 {
            s.tick();
            drain(&end);
        }
        let mut it = s.mods.all.remove(0);
        let leg = block(&low[0]);
        let (mut took, mut put) = (Vec::new(), Vec::new());
        for _ in 0..if legs > 1 { 20 } else { 1 } {
            (it.bricks, it.waiting) = (200, VecDeque::new());
            it.wishes.push_back(Wish::Take { tag: 1, block: leg });
            let began = Instant::now();
            s.grant(&mut it);
            took.push(ms(began));
            assert!(it.waiting.is_empty(), "{:?}", it.waiting);
            if legs > 1 {
                it.wishes.push_back(Wish::Place { tag: 1, block: leg });
                let began = Instant::now();
                s.grant(&mut it);
                put.push(ms(began));
            }
        }
        let mut ticks = Vec::new();
        for _ in 0..90 {
            let began = Instant::now();
            s.tick();
            ticks.push(ms(began));
            drain(&end);
        }
        for all in [&mut took, &mut put, &mut ticks] {
            all.sort_by(f64::total_cmp);
        }
        println!(
            "{n} bricks on {legs}: to take one {:.2} ms, at worst {:.2}; to place it {:.2}; \
             ticks after: middle {:.2}, longest {:.2}",
            took[took.len() / 2],
            took[took.len() - 1],
            put.last().unwrap_or(&0.0),
            ticks[45],
            ticks[89]
        );
    }
}

/// Whole ticks, with a mod that builds all it may of these.
#[test]
#[ignore = "a measurement"]
fn what_a_builder_takes_of_whole_ticks() {
    let only = std::env::var("ONLY").unwrap_or_default();
    let all = [
        "nothing",
        "plates",
        "one brick",
        "bombs fall",
        "houses fall",
        "springs",
        "jets",
    ];
    for what in all.into_iter().filter(|w| w.contains(&only)) {
        let mut s = running(with(vec![code("a", plain("(i64.const 0)"), &ALL)]), None);
        let base = floor(&mut s).pos + I64Vec3::new(0, 100, 0);
        let (_low, _) = building(&mut s, base, 1, 2);
        let at = base.as_dvec3() + DVec3::new(200.0, 200.0, 200.0);
        let end = crate::tests::join(&mut s, at);
        for _ in 0..600 {
            s.tick();
            drain(&end);
        }
        assert_eq!(s.clients.len(), 1);
        println!(
            "land there: {}",
            s.has_land(WorldBox {
                min: base,
                max: base + 300
            })
        );
        let top = base + I64Vec3::new(0, 124, 0);
        let mut times = Vec::new();
        let (mut sent, mut refused, mut why) = (0usize, 0, String::new());
        let long = std::env::var("TICKS").ok().and_then(|t| t.parse().ok());
        for t in 0..long.unwrap_or(300i64) {
            let it = &mut s.mods.all[0];
            it.waiting.clear();
            let plate = |k: i64, up: i64| Block {
                shape: s.reg.by_name("plate_1x1").unwrap().0,
                colour: colour::RED.0,
                orient: 0,
                state: 0,
                pos: (top + I64Vec3::new(k % 20 * 10, up * 4, k / 20 * 10)).to_array(),
            };
            match what {
                "plates" => it.wishes.extend((0..200).map(|k| Wish::Place {
                    tag: 0,
                    block: plate(k, t),
                })),
                "one brick" => it.wishes.extend((0..200).map(|k| match k % 2 {
                    0 => Wish::Place {
                        tag: 0,
                        block: plate(0, 0),
                    },
                    _ => Wish::Take {
                        tag: 0,
                        block: plate(0, 0),
                    },
                })),
                // A pole of four, and its foot taken: each falls as a thing of
                // its own.
                "bombs fall" => it.wishes.extend((0..40).flat_map(|k| {
                    let at = (k * 2 + t * 7) % 20 + (k + t * 3) % 20 * 20;
                    (0..4)
                        .map(move |u| (at, u, true))
                        .chain([(at, 0, false)])
                        .map(|(at, u, place)| match place {
                            true => Wish::Place {
                                tag: 0,
                                block: plate(at, u),
                            },
                            false => Wish::Take {
                                tag: 0,
                                block: plate(at, u),
                            },
                        })
                })),
                // A house of 1200 in six ticks, and then its foot's taken.
                "houses fall" => {
                    let (turn, n) = (t / 8, t % 8);
                    let spot = top + I64Vec3::new(20 + turn % 5 * 50, 0, 20 + turn / 5 % 5 * 50);
                    let of = |name: &str, by: I64Vec3| Block {
                        shape: s.reg.by_name(name).unwrap().0,
                        pos: (spot + by).to_array(),
                        ..plate(0, 0)
                    };
                    let foot = of("plate_1x1", I64Vec3::ZERO);
                    match n {
                        0 => it.wishes.push_back(Wish::Place {
                            tag: 0,
                            block: foot,
                        }),
                        1..7 => it.wishes.extend((0..200).map(|k| {
                            let up = (n - 1) * 25 + k / 8 + 1;
                            let by = match up % 2 {
                                0 => I64Vec3::new(k % 2 * 20, up * 4, k % 8 / 2 * 10),
                                _ => I64Vec3::new(k % 8 / 2 * 10, up * 4, k % 2 * 20),
                            };
                            let name = "plate_1x2";
                            Wish::Place {
                                tag: 0,
                                block: Block {
                                    orient: if up % 2 == 0 { 1 } else { 0 },
                                    ..of(name, by)
                                },
                            }
                        })),
                        _ => it.wishes.push_back(Wish::Take {
                            tag: 0,
                            block: foot,
                        }),
                    }
                }
                // (What gives water, or pushes, wherever there's room.)
                "springs" | "jets" => {
                    let name = if what == "springs" {
                        "spring"
                    } else {
                        "jet_engine"
                    };
                    let shape = s.reg.by_name(name).unwrap().0;
                    it.wishes.extend((0..100).map(|k| Wish::Place {
                        tag: 0,
                        block: Block {
                            shape,
                            pos: (top + I64Vec3::new(k % 10 * 40, 0, k / 10 * 40)).to_array(),
                            ..plate(0, 0)
                        },
                    }));
                }
                _ => {}
            }
            let began = Instant::now();
            s.tick();
            times.push(ms(began));
            let now = std::mem::take(&mut s.mods.all[0].waiting);
            refused += now.len();
            if let Some((_, e)) = now.front() {
                why = format!("{e:?}");
            }
            sent += drain(&end).len();
        }
        let left = s.mods.all[0].wishes.len();
        let did = &s.mods.all[0].did;
        times.sort_by(f64::total_cmp);
        println!(
            "{what}: ticks middle {:.2} ms, 99% {:.2}, longest {:.2}; {sent} messages, {} \
             constructs, {left} wishes left, {did:?}",
            times[times.len() / 2],
            times[times.len() * 99 / 100],
            times[times.len() - 1],
            s.constructs.len()
        );
        println!("  refused {refused}: {why}");
    }
}

/// What the save in a tick takes with sixteen mods that keep all they may.
#[test]
#[ignore = "a measurement"]
fn what_saving_notes_takes() {
    let (dir, _) = temp_saves("mods-much");
    let mods = (0..16).map(|k| code(&format!("m{k}"), plain("(i64.const 0)"), &[]));
    let saves = Box::new(Behind::open(&dir).unwrap());
    let mut s = running(with(mods.collect()), Some(saves));
    for _ in 0..3 {
        for it in &mut s.mods.all {
            it.kept.all = (0..4000).map(|k| (format!("{k}"), vec![1; 250])).collect();
            it.unsaved = true;
        }
        let began = Instant::now();
        s.save();
        println!("{:.1} ms for 16 MB of notes", ms(began));
    }
    drop(s);
    let _ = std::fs::remove_dir_all(dir);
}

/// This process's memory, and the most it's had since asked last (MB).
#[cfg(target_os = "linux")]
fn memory() -> (u64, u64) {
    let all = std::fs::read_to_string("/proc/self/status").unwrap();
    let of = |what: &str| {
        let line = all.lines().find(|l| l.starts_with(what)).unwrap();
        let n = line.split_whitespace().nth(1).unwrap();
        n.parse::<u64>().unwrap() / 1024
    };
    let out = (of("VmRSS"), of("VmHWM"));
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    out
}

/// Modules that are as much work to read as 2 MB can be.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "a measurement"]
fn what_reading_a_module_takes() {
    let start = r#"(module (import "env" "memory" (memory 1))"#;
    let hear = r#"(func (export "brickstead_hear") (param i32) (result i64) (i64.const 0))"#;
    let module = |more: String| wat::parse_str(format!("{start} {hear} {more})")).unwrap();
    let body = |n: usize, one: &str| module(format!("(func {})", one.repeat(n)));
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("little", module(String::new())),
        ("constants", body(600_000, "(drop (i32.const 1))")),
        ("adding", {
            let one = "(local.set 0 (i32.add (local.get 0) (i32.const 99)))";
            module(format!("(func (param i32) {})", one.repeat(200_000)))
        }),
        ("blocks in blocks", {
            let n = 400_000;
            module(format!(
                "(func {} {})",
                "block ".repeat(n),
                "end ".repeat(n)
            ))
        }),
        ("blocks in blocks, results", {
            let n = 300_000;
            let (a, b) = ("block (result i32) ".repeat(n), "end ".repeat(n));
            module(format!("(func (result i32) {a} i32.const 1 {b})"))
        }),
        ("ifs in ifs", {
            let n = 250_000;
            let a = "i32.const 1 if ".repeat(n);
            module(format!("(func {a} {})", "end ".repeat(n)))
        }),
        ("operands", {
            let n = 500_000;
            let a = "local.get 0 ".repeat(n);
            module(format!("(func (param i32) {a} {})", "drop ".repeat(n)))
        }),
        ("branch tables", {
            let t = format!("local.get 0 br_table {} ", "0 ".repeat(5000));
            let one = format!("block {t} end ");
            module(format!("(func (param i32) {})", one.repeat(380)))
        }),
        ("branch tables far out", {
            let n = 30_000;
            let (a, b) = ("block ".repeat(n), "end ".repeat(n));
            let t = "block local.get 0 br_table 9000 9001 9002 9003 29000 end ".repeat(100_000);
            module(format!("(func (param i32) {a} {t} {b})"))
        }),
        ("many functions", {
            let one = format!("(func (param i32) {})", "(drop (i32.const 1))".repeat(50));
            module(one.repeat(9_990))
        }),
        ("many locals", {
            let one = format!("(func (local {}))", "i64 ".repeat(1000));
            module(one.repeat(1000))
        }),
        ("tables", {
            let t = "(table 100 100 funcref)".repeat(99);
            module(t)
        }),
        ("large tables", "(table 10000 10000 funcref)".repeat(99)).into_module(&module),
        ("calls", {
            let one = "(call $f (i32.const 1) (i32.const 2) (i32.const 3))";
            module(format!(
                "(func $f (param i32 i32 i32)) (func {})",
                one.repeat(200_000)
            ))
        }),
    ];
    for (name, wasm) in cases {
        let (was, _) = memory();
        let began = Instant::now();
        let made = Machine::new(&wasm, asks::QUESTIONS, &Pool::default());
        let took = ms(began);
        let (after, most) = memory();
        println!(
            "{name}: {} kB, {took:.0} ms, {} MB at most, {} MB kept, {}",
            wasm.len() / 1024,
            most.saturating_sub(was),
            after.saturating_sub(was),
            made.map_or_else(|e| one_line(&e, 120), |_| "runs".into()),
        );
    }
}

trait IntoModule {
    fn into_module(self, make: &impl Fn(String) -> Vec<u8>) -> (&'static str, Vec<u8>);
}
impl IntoModule for (&'static str, String) {
    fn into_module(self, make: &impl Fn(String) -> Vec<u8>) -> (&'static str, Vec<u8>) {
        (self.0, make(self.1))
    }
}

/// The examples, with players who write and do anything: none may go wrong.
/// SECS=600 for a real go at it.
#[test]
fn players_cant_upset_the_examples() {
    let secs = std::env::var("SECS").ok().and_then(|s| s.parse().ok());
    let (began, secs) = (Instant::now(), secs.unwrap_or(2));
    let mut s = running(examples(), None);
    s.rules.mode = Mode::Survival;
    let base = floor(&mut s);
    let ends: Vec<_> = (0..4)
        .map(|k| comes(&mut s, EYE + DVec3::X * 15.0 * k as f64))
        .collect();
    settle(&mut s);
    let mut d = Dice(3);
    let odd = [
        "start",
        "stop",
        "",
        "12",
        "100",
        "down",
        "-1",
        "99999999999999999999",
        "\u{1F600}",
        "1e9",
        " ",
        "put red 3",
        "get red 2",
        "put red 4294967295",
        "get blue 1",
    ];
    let mut n = 0u64;
    while began.elapsed().as_secs() < secs {
        n += 1;
        for _ in 0..d.next(30) {
            let i = d.next(4);
            let did = [Did::Placed, Did::Broke, Did::Used][d.next(3)];
            s.mods_hear(i, did, &base);
            if d.next(3) == 0 {
                let words = match d.next(9) {
                    0 => "é".repeat(d.next(300)),
                    _ => odd[d.next(odd.len())].into(),
                };
                let name = ["king", "tower", "vault"][d.next(3)];
                s.command_mod(i, name, words);
            }
        }
        if d.next(20) == 0 {
            let i = d.next(4);
            let mut some = s.as_bag("red", 9).unwrap();
            s.put_in_bag(i, &mut some);
            s.mods_hear_left(s.clients[i].player);
            s.mods_hear_joined(i);
            s.clients[i].pos = Some(EYE + DVec3::new(d.next(900) as f64, d.next(90) as f64, 0.0));
        }
        s.tick();
        ends.iter().for_each(|e| drop(drain(&e.1)));
        for m in &s.mods.all {
            assert!(m.strikes.is_empty(), "{}", m.told());
        }
    }
    println!("{n} ticks");
}
