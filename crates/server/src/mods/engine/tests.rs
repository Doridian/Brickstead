//! What a module can't do, and that one that's made to wait goes on as it was.

use std::time::Instant;

use super::*;

/// A module with this for what it hears, and a page of memory.
pub(crate) fn module(body: &str) -> Vec<u8> {
    let text = format!(
        r#"(module
  (import "env" "memory" (memory 2))
  (import "{GAME}" "ask" (func $ask (param i64 i64 i64 i64) (result i64)))
  (type $f (func (param i32) (result i32)))
  (table $t 9000 funcref)
  (elem (i32.const 0) $deep)
  (elem $e funcref (ref.func $deep) (ref.func $deep) (ref.func $deep))
  (data $d "{}")
  (global $g (mut i32) (i32.const 1))
  (func $deep (param i32) (result i32)
    (i32.add (local.get 0) (call $deep (i32.add (local.get 0) (i32.const 1)))))
  (func (export "brickstead_hear") (param $n i32) (result i64)
    (local $a i32) (local $b i32) (local $c i32) (local $i i32) (local $j i32)
    (local $x f64)
    {body}))"#,
        "x".repeat(5000)
    );
    wat::parse_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

fn machine(body: &str) -> Machine {
    Machine::new(&module(body), &["ask"], &Pool::default()).unwrap()
}

fn answer(ask: &Ask) -> i64 {
    ask.1.iter().fold(ask.0 as i64, |h, a| h * 31 + a)
}

/// The whole call, so much fuel at a time; what came of it, all the fuel it
/// took, and how often it was asked something.
fn run(m: &mut Machine, n: u32, portion: u64, most: u64) -> (Step, u64, u32) {
    m.begin(n);
    let (mut used, mut fuel, mut asked) = (0, 0, 0);
    loop {
        fuel += portion;
        loop {
            let (step, left) = m.go_on(fuel);
            used += fuel - left;
            fuel = left;
            match step {
                Step::Asks(ask) => {
                    asked += 1;
                    m.answer(answer(&ask));
                }
                Step::Spent if used < most => break,
                end => return (end, used, asked),
            }
        }
    }
}

fn dies(body: &str) -> String {
    match run(&mut machine(body), 0, PORTION, 100 * PORTION).0 {
        Step::Dies(why) => why,
        other => panic!("{other:?}"),
    }
}

pub(crate) struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self, n: usize) -> usize {
        self.0 = brickstead_worldgen::noise::mix(self.0.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (self.0 % n.max(1) as u64) as usize
    }
}

/// A program by chance, which ends: numbers go round between $a, $b and the
/// memory, with all in it that takes fuel by the byte, or that stops a call.
fn chance(d: &mut Dice, deep: usize) -> String {
    let mut out = String::new();
    for _ in 0..3 + d.next(6) {
        let v = ["$a", "$b"];
        let (a, b) = (v[d.next(2)], v[d.next(2)]);
        let at = |v: &str| format!("(i32.and (local.get {v}) (i32.const 0xffff))");
        let n = d.next(60_000);
        out += &match d.next(12) {
            0 | 1 => format!(
                "(local.set {a} (i32.add (i32.mul (local.get {a}) (local.get {b})) (i32.const {n})))"
            ),
            2 => format!("(i32.store {} (local.get {b}))", at(a)),
            3 => format!("(local.set {b} (i32.load {}))", at(a)),
            4 => format!("(memory.copy {} {} (i32.const {n}))", at(a), at(b)),
            5 => format!("(memory.fill {} (local.get {b}) (i32.const {n}))", at(a)),
            6 => format!(
                "(memory.init $d {} (i32.const {}) (i32.const {}))",
                at(a),
                n % 99,
                n % 4999
            ),
            7 => format!(
                "(local.set {a} (i32.add (local.get {a}) (memory.grow (i32.const {}))))",
                n % 2
            ),
            8 => format!(
                "(local.set {b} (i32.wrap_i64 (call $ask (i64.extend_i32_s (local.get {a})) \
                 (i64.const {n}) (i64.const 0) (i64.const -1))))"
            ),
            9 => format!(
                "(table.fill $t (i32.const {}) (ref.null func) (i32.const {}))",
                n % 4000,
                n % 5000
            ),
            10 if n % 30 == 0 => {
                let odd = [
                    "unreachable",
                    "(drop (i32.div_u (i32.const 1) (i32.const 0)))",
                ];
                format!(
                    "(if (i32.eqz (i32.and (local.get {a}) (i32.const 7))) (then {}))",
                    odd[n % 2]
                )
            }
            _ if deep > 0 => {
                let (k, c) = (1 + n % 12, ["$i", "$j"][deep - 1]);
                format!(
                    "(local.set {c} (i32.const {k})) (loop {} (br_if 0 (local.tee {c} \
                     (i32.sub (local.get {c}) (i32.const 1)))))",
                    chance(d, deep - 1)
                )
            }
            _ => String::new(),
        };
        out.push('\n');
    }
    out
}

const WHOLE: u64 = 1 << 40;

#[test]
fn a_call_that_waits_goes_on_as_if_nothing_had_been() {
    let mut d = Dice(7);
    let (mut died, mut asked) = (0, 0);
    for k in 0..300 {
        let body = format!(
            "(local.set $a (local.get $n)) {} (i64.or (i64.extend_i32_u (local.get $a)) \
             (i64.shl (i64.extend_i32_u (local.get $b)) (i64.const 32)))",
            chance(&mut d, 2)
        );
        let (code, n) = (module(&body), k as u32);
        let new = || Machine::new(&code, &["ask"], &Pool::default()).unwrap();
        let mut one = new();
        one.begin(n);
        // (In one go, as far as what it asks.)
        let mut whole = (0, 0);
        let end = loop {
            let (step, left) = one.go_on(PORTION * 1000);
            whole.0 += PORTION * 1000 - left;
            match step {
                Step::Asks(ask) => {
                    whole.1 += 1;
                    one.answer(answer(&ask));
                }
                end => break end,
            }
        };
        assert_ne!(end, Step::Spent);
        died += matches!(end, Step::Dies(_)) as u32;
        asked += whole.1;
        for portion in [if whole.0 < 50_000 { 1 } else { 997 }, 4001, PORTION] {
            let mut it = new();
            let (step, used, asked) = run(&mut it, n, portion, WHOLE);
            assert_eq!(
                (&step, used, asked),
                (&end, whole.0, whole.1),
                "{portion}: {body}"
            );
            let size = one.memory.data_size(&one.store) as i64;
            assert!(it.read(0, size) == one.read(0, size), "{portion}: {body}");
            assert!(it.read(0, size + 1).is_none());
        }
    }
    println!("{died} of them died, {asked} questions");
    assert!(died > 5 && asked > 500);
}

#[test]
fn one_that_never_ends_waits_and_can_be_let_go_of() {
    let mut m = machine("(loop (br 0)) unreachable");
    m.begin(0);
    for _ in 0..50 {
        assert_eq!(m.go_on(PORTION).0, Step::Spent);
    }
    drop(m);
    assert!(dies("(i64.extend_i32_u (call $deep (i32.const 0)))").contains("stack"));
}

#[test]
fn a_module_gets_no_more_memory_than_there_is() {
    // Takes as much as it gets; and what it had is still there.
    let mut m = machine(
        "(i32.store (i32.const 100) (i32.const 77))
         (loop (local.set $a (i32.add (local.get $a) (i32.const 1)))
           (br_if 0 (i32.ne (memory.grow (i32.const 20)) (i32.const -1))))
         (i64.add (i64.extend_i32_u (memory.size)) (i64.extend_i32_u (i32.load (i32.const 100))))",
    );
    let (step, ..) = run(&mut m, 0, PORTION, WHOLE);
    let Step::Done(n) = step else {
        panic!("{step:?}")
    };
    let pages = n - 77;
    assert!((1000..=1024).contains(&pages), "{pages} pages");
    assert!(m.read(MEMORY as i64 - 1, 2).is_none());
    assert!(dies("(i64.load (i32.const -8))").contains("memory"));
    let too_much = "(drop (memory.grow (i32.const 60)))
        (memory.fill (i32.const 0) (i32.const 1) (i32.const 4000000)) (i64.const 0)";
    assert!(dies(too_much).contains("at once"));
}

#[test]
fn all_mods_have_so_much_memory_between_them() {
    let pool = Pool::default();
    let takes_all = module(
        "(block $full (loop $more
           (br_if $full (i32.eq (memory.grow (i32.const 20)) (i32.const -1)))
           (br $more)))
         (i64.extend_i32_s (memory.size))",
    );
    let new = || Machine::new(&takes_all, &["ask"], &pool);
    let has = || pool.0.load(Ordering::Relaxed);
    // (It often hasn't the fuel for it at first, and so asks twice.)
    let grow = |m: &mut Machine| match run(m, 0, PORTION, WHOLE).0 {
        Step::Done(pages) => pages as usize,
        other => panic!("{other:?}"),
    };
    let mut all: Vec<Machine> = (0..5).map(|_| new().unwrap()).collect();
    let got: Vec<_> = all.iter_mut().map(grow).collect();
    assert_eq!(got, [1022, 1022, 1022, 1022, 2]);
    assert_eq!(has(), got.iter().sum::<usize>() * PAGE);
    // What's left is taken by little ones, and then there's none to begin with.
    while let Ok(m) = new() {
        all.push(m);
    }
    assert!(has() <= ALL && has() + 2 * PAGE > ALL);
    assert!(new().err().unwrap().contains("256"));
    drop(all);
    assert_eq!(has(), 0);
    assert_eq!(grow(&mut new().unwrap()), 1022);
}

/// For Miri, which sees whether the two `unsafe` hold (docs/development.md).
#[test]
fn the_room_a_mod_had_is_given_back_however_it_ends() {
    let grows = "(drop (memory.grow (i32.const 1))) (i32.store (i32.const 140000) (i32.const 7))";
    let mut done = machine(&format!("{grows} (i64.const 1)"));
    done.begin(0);
    assert_eq!(done.go_on(PORTION).0, Step::Done(1));
    assert!(done.write(140_000, &[9]) && done.read(140_000, 2) == Some(&[9, 0][..]));
    // In the middle of a question, and of nothing in particular.
    let mut asks = machine(&format!(
        "{grows} (call $ask {})",
        "(i64.const 1)".repeat(4)
    ));
    asks.begin(0);
    assert!(matches!(asks.go_on(PORTION).0, Step::Asks(_)));
    let mut waits = machine("(loop (br 0)) unreachable");
    waits.begin(0);
    assert_eq!(waits.go_on(50).0, Step::Spent);
    let moved = std::thread::spawn(move || drop((done, asks, waits)));
    moved.join().unwrap();
    // And by one that's refused once it was lent.
    let none = "(module (import \"env\" \"memory\" (memory 1)))";
    assert!(Machine::new(&wat::parse_str(none).unwrap(), &["ask"], &Pool::default()).is_err());
}

#[test]
fn what_a_module_says_of_its_memory_is_checked() {
    let mut m = machine("(i64.const 0)");
    let size = 2 * PAGE as i64;
    assert_eq!(m.read(size, 0).map(<[u8]>::len), Some(0));
    for (at, n) in [
        (size, 1),
        (size - 1, 2),
        (-1, 1),
        (0, -1),
        (i64::MAX, i64::MAX),
        (1, i64::MAX),
    ] {
        assert!(m.read(at, n).is_none(), "{at} {n}");
    }
    assert!(m.write(size - 2, &[1, 2]) && !m.write(size - 1, &[1, 2]));
    assert!(!m.write(-1, &[1]) && !m.write(i64::MAX, &[1]));
    assert_eq!(m.read(size - 2, 2), Some(&[1, 2][..]));
}

#[test]
fn modules_that_arent_mods_are_refused() {
    let wrong = |text: &str| {
        let code = wat::parse_str(text).unwrap();
        Machine::new(&code, &["ask"], &Pool::default())
            .err()
            .unwrap()
    };
    assert!(wrong("(module)").contains("import-memory"));
    assert!(wrong("(module (memory 1))").contains("import-memory"));
    let memory = "(import \"env\" \"memory\" (memory 1))";
    let hear = "(func (export \"brickstead_hear\") (param i32) (result i64) (i64.const 0))";
    assert!(wrong(&format!("(module {memory})")).contains("brickstead_hear"));
    for more in [
        // What isn't given, or is something else.
        "(import \"wasi_snapshot_preview1\" \"fd_write\" (func (param i32) (result i32)))",
        "(import \"brickstead_1\" \"open\" (func (param i32) (result i32)))",
        "(import \"brickstead_1\" \"ask\" (func (param i32) (result i32)))",
        // What would run before it's asked to.
        "(func $s (loop (br 0))) (start $s)",
    ] {
        let imports = if more.contains("import") { more } else { "" };
        let rest = if imports.is_empty() { more } else { "" };
        let why = wrong(&format!("(module {memory} {imports} {hear} {rest})"));
        println!("{why}");
    }
    let large = "(import \"env\" \"memory\" (memory 2000))";
    wrong(&format!("(module {large} {hear})"));
    assert!(Machine::new(&vec![0; MODULE + 1], &[], &Pool::default()).is_err());
    assert!(Machine::new(b"\0asm", &[], &Pool::default()).is_err());
}

/// Real modules with bytes of theirs changed: most are refused, and the others
/// do as they're let.
#[test]
fn spoilt_modules_are_refused_or_run_within_their_bounds() {
    let mut d = Dice(3);
    let busy = module(&format!("{} (i64.const 0)", chance(&mut d, 2)));
    let at = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packs/king/king.wasm");
    let king = std::fs::read(at).unwrap();
    let secs = std::env::var("SECS").ok().and_then(|s| s.parse().ok());
    let (began, secs) = (Instant::now(), secs.unwrap_or(3));
    let (mut n, mut ran) = (0, 0);
    while began.elapsed().as_secs() < secs {
        n += 1;
        let mut code = if n % 8 == 0 {
            king.clone()
        } else {
            busy.clone()
        };
        for _ in 0..1 + d.next(3) {
            let k = 8 + d.next(code.len() - 8);
            code[k] = match d.next(3) {
                0 => code[k] ^ 1 << d.next(8),
                1 => d.next(256) as u8,
                _ => [0, 255, 127, 128, 0x40][d.next(5)],
            };
        }
        let names = [&["ask"][..], super::super::asks::QUESTIONS].concat();
        if let Ok(mut m) = Machine::new(&code, &names, &Pool::default()) {
            ran += 1;
            run(&mut m, 40, PORTION, 20 * PORTION);
        }
    }
    println!("{n} modules, {ran} of them ran");
    assert!(ran > 10);
}

/// What takes longest for its fuel, each over and over: portions' times.
/// cargo test --release ... -- --ignored --nocapture what_a_portion_takes
#[test]
#[ignore = "a measurement"]
fn what_a_portion_takes() {
    let far = "(i32.and (local.tee $a (i32.add (i32.mul (local.get $a) (i32.const 1103515245)) \
               (i32.const 12345))) (i32.const 0x1ffff80))";
    let all = "(loop (br_if 0 (i32.ne (memory.grow (i32.const 20)) (i32.const -1))))";
    let most = PORTION as i64 * BYTES_PER_FUEL as i64 - 4096;
    let (half, pages) = (MEMORY / 2, most / PAGE as i64);
    let read = format!("(i32.load {far})").repeat(8);
    let read = read
        .replace("(i32.load", "(drop (i32.load")
        .replace("0x1ffff80))", "0x1ffff80)))");
    let cases = [
        (
            "counting",
            "",
            "(local.set $a (i32.add (local.get $a) (i32.const 1)))".into(),
        ),
        ("nothing at all", "", String::new()),
        (
            "filling",
            all,
            format!("(memory.fill {far} (i32.const 1) (i32.const {most}))"),
        ),
        (
            "copying",
            all,
            format!("(memory.copy {far} (i32.const {half}) (i32.const {most}))"),
        ),
        (
            "copying a little",
            all,
            format!("(memory.copy {far} {far} (i32.const 63))"),
        ),
        (
            "filling nothing",
            "",
            "(memory.fill (i32.const 0) (i32.const 0) (i32.const 0))".into(),
        ),
        ("reading all over", all, read),
        (
            "writing all over",
            all,
            format!("(i32.store {far} (i32.const 1))"),
        ),
        (
            "growing by a page",
            "",
            "(drop (memory.grow (i32.const 1)))".into(),
        ),
        (
            "growing by much",
            "",
            format!("(drop (memory.grow (i32.const {pages})))"),
        ),
        (
            "filling a table",
            "",
            "(table.fill $t (i32.const 0) (ref.null func) (i32.const 9000))".into(),
        ),
        (
            "a table, a little",
            "",
            "(table.init $t $e (i32.const 0) (i32.const 0) (i32.const 3))".into(),
        ),
        (
            "growing a table",
            "",
            "(drop (table.grow $t (ref.null func) (i32.const 100)))".into(),
        ),
        (
            "roots",
            "",
            "(local.set $x (f64.sqrt (f64.add (local.get $x) (f64.const 2))))".into(),
        ),
        (
            "dividing",
            "",
            "(local.set $a (i32.div_u (i32.const -1) (i32.const 3)))".into(),
        ),
        (
            "rounding",
            "",
            "(local.set $x (f64.nearest (f64.add (local.get $x) (f64.const 0.3))))".into(),
        ),
        (
            "asking",
            "",
            "(drop (call $ask (i64.const 1) (i64.const 1) (i64.const 1) (i64.const 1)))".into(),
        ),
    ];
    println!("us a portion of {PORTION}:        middle   99%  99.9%  longest");
    for (name, first, body) in cases {
        let body = format!("{first} (loop {} (br 0)) unreachable", body.repeat(4));
        let (mut times, mut died) = (Vec::new(), None);
        // (Growing is soon over: again with a new one.)
        while times.len() < 3000 && died.is_none() {
            let mut m = machine(&body);
            m.begin(0);
            for _ in 0..if name.starts_with("growing") {
                40
            } else {
                3000
            } {
                let (began, mut fuel) = (Instant::now(), PORTION);
                loop {
                    let (step, left) = m.go_on(fuel);
                    fuel = left;
                    match step {
                        // (As `run.rs` has it.)
                        Step::Asks(_) if fuel > 500 => {
                            fuel -= 500;
                            m.answer(0);
                        }
                        Step::Dies(why) => {
                            died = Some(why);
                            break;
                        }
                        _ => break,
                    }
                }
                times.push(began.elapsed().as_secs_f64() * 1e6);
                if died.is_some() {
                    break;
                }
            }
        }
        times.sort_by(f64::total_cmp);
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        let (a, b, c, d) = (at(0.5), at(0.99), at(0.999), at(1.0));
        println!(
            "{name:28} {a:6.0} {b:6.0} {c:6.0} {d:6.0}  {}",
            died.unwrap_or_default()
        );
    }
}
