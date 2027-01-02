use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use brickstead_common::colour::{RED, WHITE};
use brickstead_common::lattice::WorldBox;
use brickstead_common::pack::{self, model, sound};
use brickstead_common::protocol::{ClientEnd, ClientMsg, HandLight, Holding, Impact};
use brickstead_common::rules::Mode;
use brickstead_common::shape::ShapeRegistry;
use brickstead_worldgen::GEN_VERSION;
use glam::{DVec3, I64Vec3};

use super::*;
use crate::TICK_HZ;
use crate::tests::{drain, put};

pub(super) const EYE: DVec3 = DVec3::new(5., 3005., -200.);

pub(super) fn blasters() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs")
}

/// A folder of its own for the test called `name`, with a copy of the blasters.
pub(super) fn copied(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("packs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let to = dir.join("blasters");
    std::fs::create_dir_all(to.join("sounds")).unwrap();
    for from in ["", "sounds"] {
        for f in std::fs::read_dir(blasters().join("blasters").join(from)).unwrap() {
            let f = f.unwrap();
            if f.file_type().unwrap().is_file() {
                std::fs::copy(f.path(), to.join(from).join(f.file_name())).unwrap();
            }
        }
    }
    dir
}

/// Change `was` into `is` in the copy's manifest.
pub(super) fn edit(dir: &Path, was: &str, is: &str) {
    let at = dir.join("blasters/pack.toml");
    let text = std::fs::read_to_string(&at).unwrap();
    assert!(text.contains(was));
    std::fs::write(at, text.replacen(was, is, 1)).unwrap();
}

fn server() -> Server {
    let packs = Packs::read(&blasters());
    assert_eq!(packs.wrong, Vec::<String>::new());
    Server::with_packs(1, None, packs)
}

pub(super) fn thing(s: &Server, name: &str) -> u8 {
    let is_it = |t: &Held| t.name == name;
    s.packs.now.things.iter().position(is_it).unwrap() as u8
}

/// Somebody at `eye` with `thing` in hand.
pub(super) fn armed(s: &mut Server, eye: DVec3, thing: u8) -> ClientEnd {
    let i = s.clients.len();
    let end = s.connect();
    let c = &mut s.clients[i];
    c.pos = Some(eye);
    c.player = Some([i as u8 + 1; 16]);
    s.handle(
        i,
        ClientMsg::Hold(
            Holding::Given {
                thing,
                aiming: false,
            },
            HandLight::None,
        ),
    );
    end
}

/// Have the land there that bolts from `EYE` go through.
pub(super) fn clear_way(s: &mut Server) {
    let eye = EYE.as_i64vec3();
    s.load_around(WorldBox {
        min: eye - I64Vec3::new(40, 40, 3600),
        max: eye + 40,
    });
}

/// So many ticks of shots, and what's said in them.
fn ticks(s: &mut Server, n: u32, end: &ClientEnd) -> Vec<ServerMsg> {
    for _ in 0..n {
        s.ticks += 1;
        s.resolve_shots();
        s.clients.iter_mut().for_each(|c| c.flush());
    }
    drain(end)
}

#[test]
fn the_blasters_are_read_whole() {
    let p = Packs::read(&blasters());
    assert_eq!(p.wrong, Vec::<String>::new());
    let names: Vec<_> = p.things.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["blasters:cannon", "blasters:pistol"]);
    println!("{}: {} files", p.about[0], p.files.len());
    for t in &p.things {
        let faces = model::faces(&p.files[&t.model]).unwrap();
        println!("{}: {} faces, {} boxes", t.name, faces.len(), t.boxes.len());
        // Its tip is as see-through as what's in hand can be.
        let tip = faces
            .iter()
            .filter(|f| f.colour == t.fires.as_ref().unwrap().bolt.colour);
        assert!(tip.count() > 10);
        for of in t.files().skip(1) {
            let n = sound::unpack(&p.files[&of]).unwrap().len();
            assert!(n > sound::RATE as usize / 10);
        }
    }
    let all: usize = p.files.values().map(|f| f.len()).sum();
    println!("{all} bytes in all");
    for (hash, file) in &p.files {
        assert_eq!(*hash, pack::hash(file));
    }
}

#[test]
fn a_pack_with_a_mistake_is_left_out_and_says_where() {
    let mistakes = [
        (
            "pace = 4.0",
            "pace = 4000.0",
            "pistol: \"blasters:pistol\"|pace has to be",
        ),
        ("pace = 4.0", "pace = oops", "pack.toml, line 25"),
        ("auto = false", "atuo = false", "unknown field `atuo`"),
        ("hands = 1", "hands = 2", "a thing for two hands"),
        (
            "colour = \"crystal_ruby\"",
            "colour = \"rubby\"",
            "no colour \"rubby\"",
        ),
        ("sound = \"pew\"", "sound = \"wep\"", "no sound \"wep\""),
        (
            "sounds/pew_1.ogg",
            "../blasters/sounds/pew_1.ogg",
            "isn't a file of the pack's",
        ),
        (
            "sounds/pew_1.ogg",
            "/etc/hostname",
            "isn't a file of the pack's",
        ),
        ("sounds/pew_1.ogg", "pack.toml", "pack.toml"),
        ("pistol.model.toml", "none.toml", "none.toml"),
        ("format = 1", "format = 2", "its format is 2"),
    ];
    let dir = copied("mistakes");
    std::fs::create_dir_all(dir.join("Bad name")).unwrap();
    let at = dir.join("blasters/pack.toml");
    let fine = std::fs::read_to_string(&at).unwrap();
    for (was, is, says) in mistakes {
        edit(&dir, was, is);
        let p = Packs::read(&dir);
        assert!(p.things.is_empty() && p.files.is_empty());
        println!("{}", p.wrong[1]);
        let all = says.split('|').any(|s| p.wrong[1].contains(s));
        assert!(p.wrong.len() == 2 && all, "{is}: {:?}", p.wrong);
        std::fs::write(&at, &fine).unwrap();
    }
    #[cfg(unix)]
    {
        let pew = dir.join("blasters/sounds/pew_1.ogg");
        std::fs::remove_file(&pew).unwrap();
        std::os::unix::fs::symlink(blasters().join("blasters/sounds/pew_2.ogg"), &pew).unwrap();
        let wrong = Packs::read(&dir).wrong;
        assert!(wrong[1].contains("a link out of the pack"), "{wrong:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Numbers that go by the shapes are the same, and so is the land.
#[test]
fn the_land_is_the_same_with_packs() {
    use brickstead_common::encode::{SectionMeta, encode};
    use brickstead_common::lattice::SectionPos;
    let (own, with) = (ShapeRegistry::builtin(), server().reg.clone());
    assert_eq!(with.len(), own.len() + 2);
    let made = |reg: &ShapeRegistry| {
        let wg = brickstead_worldgen::WorldGen::new(5, reg);
        let section = |x: i32, y: i32| {
            let section = wg.generate(reg, SectionPos(glam::IVec3::new(x, y, 0)));
            encode(&section, reg, SectionMeta::default())
        };
        (0..3)
            .flat_map(|x| [-1, 0].map(|y| section(x, y)))
            .collect::<Vec<_>>()
    };
    assert!(made(&own) == made(&with));
}

#[test]
fn a_bolt_gets_there_when_it_should_and_stops_at_a_wall() {
    let mut s = server();
    let pistol = thing(&s, "blasters:pistol");
    let a = armed(&mut s, EYE, pistol);
    let b = armed(&mut s, EYE + DVec3::X * 50.0, pistol);
    clear_way(&mut s);
    // (200 studs a second: 1000 units in half of one.)
    let wall = put(&mut s, "brick_1x1", RED, [0, 0, -910]);
    assert!(wall.pos.z < 0);
    s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
    let early = ticks(&mut s, 13, &a);
    assert!(!early.iter().any(|m| matches!(m, ServerMsg::Shot { .. })));
    let hit = ticks(&mut s, 3, &a).into_iter().find_map(|m| match m {
        ServerMsg::Shot {
            who, to, hit, of, ..
        } => Some((who, to, hit, of)),
        _ => None,
    });
    let (who, to, hit, of) = hit.unwrap();
    assert_eq!((who, of), (None, Some(pistol)));
    assert!((to.z - -1200.0).abs() < 1.0, "{to}");
    assert!(
        matches!(hit, Impact::Brick { strength: 0.0, .. }),
        "{hit:?}"
    );
    assert!(s.world.find(&s.reg, wall.key()).is_some());
    let seen = drain(&b);
    let fired =
        |m: &ServerMsg| matches!(m, ServerMsg::Fired { who: 1, thing, .. } if *thing == pistol);
    assert_eq!(seen.iter().filter(|m| fired(m)).count(), 1);
    assert!(
        seen.iter()
            .any(|m| matches!(m, ServerMsg::Shot { who: Some(1), .. }))
    );
    assert!(s.shots_flying() == 0);
}

#[test]
fn it_goes_only_as_far_as_it_reaches() {
    let mut s = server();
    let pistol = thing(&s, "blasters:pistol");
    let a = armed(&mut s, EYE, pistol);
    clear_way(&mut s);
    put(&mut s, "brick_1x1", RED, [0, 0, -2930]);
    s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
    let all = ticks(&mut s, 60, &a);
    assert!(!all.iter().any(|m| matches!(m, ServerMsg::Shot { .. })));
    assert_eq!(s.shots_flying(), 0);
}

#[test]
fn harm_is_only_done_where_players_may_fight() {
    for fighting in [false, true] {
        let mut s = server();
        let pistol = thing(&s, "blasters:pistol");
        let a = armed(&mut s, EYE, pistol);
        let _b = armed(&mut s, EYE - DVec3::Z * 300.0, pistol);
        clear_way(&mut s);
        s.rules.mode = Mode::Survival;
        s.rules.fighting = fighting;
        let name = "blasters:pistol".to_string();
        // (Not in their bag, they can't.)
        s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
        assert_eq!(s.shots_flying(), 0);
        s.life(0).unwrap().bag.parts.insert(name, 1);
        let was = s.life(1).unwrap().health.halves;
        s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
        let all = ticks(&mut s, 30, &a);
        let hit = all.iter().any(|m| {
            matches!(
                m,
                ServerMsg::Shot {
                    hit: Impact::Player,
                    ..
                }
            )
        });
        assert_eq!(hit, fighting);
        let lost = was - s.life(1).unwrap().health.halves;
        assert_eq!(lost, if fighting { 3 } else { 0 });
    }
}

#[test]
fn it_overheats_and_a_busy_server_doesnt_refuse_a_fair_shot() {
    let mut s = server();
    let pistol = thing(&s, "blasters:pistol");
    let a = armed(&mut s, EYE, pistol);
    let by = s.packs.now.things[pistol as usize].fires.clone().unwrap();
    let heats = by.heat.unwrap();
    // A player's own game fires whenever it may, sixty times a second, and the
    // server hears it two frames or six at a time.
    for slow in [2, 6] {
        let (mut heat, mut fired, mut spent) = (pack::Heat::default(), 0, 0);
        let mut wait = 0.0;
        for frame in 0..3000 {
            heat.cool(&heats, 1.0 / 60.0);
            wait -= 1.0 / 60.0;
            if wait <= 0.0 && heat.fire(&heats, 1.0) {
                wait += 1.0 / by.pace;
                wait = f32::max(wait, 1.0 / by.pace - 1.0 / 60.0);
                fired += 1;
                s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
            }
            if frame % slow == 0 {
                let told = ticks(&mut s, slow / 2, &a);
                spent += told
                    .iter()
                    .filter(|m| matches!(m, ServerMsg::Spent(_)))
                    .count();
            }
        }
        assert!(fired > 90, "{fired}");
        assert_eq!(spent, 0);
        ticks(&mut s, 300, &a);
    }
    // And one that doesn't count gets told.
    let mut told = Vec::new();
    for _ in 0..50 * TICK_HZ {
        s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
        told.extend(ticks(&mut s, 1, &a));
    }
    assert!(told.contains(&ServerMsg::Spent(pistol)));
}

#[test]
fn a_thing_there_isnt_cant_be_held_or_fired() {
    let mut s = server();
    let a = armed(&mut s, EYE, 200);
    assert_eq!(s.clients[0].holding, Holding::Nothing);
    s.clients[0].holding = Holding::Given {
        thing: 200,
        aiming: false,
    };
    s.handle(0, ClientMsg::Shoot(DVec3::NEG_Z));
    assert!(ticks(&mut s, 3, &a).is_empty() && s.shots_flying() == 0);
}

fn hello(s: &mut Server) -> ClientEnd {
    let a = s.connect();
    a.send(ClientMsg::Hello {
        gen_version: GEN_VERSION,
        player: [9; 16],
    })
    .unwrap();
    a
}

/// Ticks till `found` says what was looked for.
fn until<T>(s: &mut Server, a: &ClientEnd, mut found: impl FnMut(ServerMsg) -> Option<T>) -> T {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(30) {
        s.tick();
        while let Ok(Some(m)) = a.try_recv() {
            if let Some(t) = found(m) {
                return t;
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("it never came");
}

#[test]
fn whoever_joins_is_told_first_and_gets_the_files_by_their_hashes() {
    let mut s = server();
    let a = hello(&mut s);
    s.tick();
    let first = a.try_recv().unwrap().unwrap();
    let ServerMsg::Packs(things) = first else {
        panic!("{first:?}");
    };
    assert_eq!(pack::checked(&things), Ok(()));
    // What isn't there isn't answered, and nor does it stop the next.
    a.send(ClientMsg::Want([1; 32])).unwrap();
    for of in things.iter().flat_map(Held::files) {
        a.send(ClientMsg::Want(of)).unwrap();
        let mut file = Vec::new();
        until(&mut s, &a, |m| match m {
            ServerMsg::Piece {
                of: o,
                at,
                all,
                bytes,
            } => {
                assert!(o == of && at as usize == file.len() && bytes.len() <= PIECE);
                file.extend(bytes);
                (file.len() == all as usize).then_some(())
            }
            _ => None,
        });
        assert_eq!(pack::hash(&file), of);
    }
}

#[test]
fn a_changed_number_counts_for_the_next_shot_and_a_mistake_changes_nothing() {
    let dir = copied("changed");
    let mut s = Server::with_packs(1, None, Packs::read(&dir));
    s.watch_packs(dir.clone(), true);
    let before = s.packs.now.things.clone();
    let a = hello(&mut s);
    let chat = |m| match m {
        ServerMsg::Chat(l) if l.contains("packs") => Some(l),
        _ => None,
    };
    std::thread::sleep(Duration::from_millis(300));
    edit(&dir, "players = 3 ", "players = 9 ");
    let told = until(&mut s, &a, |m| match m {
        ServerMsg::Packs(t) if t != before => Some(t),
        _ => None,
    });
    assert_eq!(told[1].fires.as_ref().unwrap().hits.players, 9);
    assert_eq!(s.packs.now.things, told);
    edit(&dir, "players = 9 ", "players = 9x ");
    let line = until(&mut s, &a, chat);
    let line = match line.contains("stay") {
        true => line,
        false => until(&mut s, &a, chat),
    };
    assert!(
        line.contains("stay as they were") && line.contains("line 42"),
        "{line}"
    );
    assert_eq!(s.packs.now.things, told);
    // Another recipe would be another registry.
    edit(&dir, "players = 9x ", "players = 9 ");
    edit(&dir, "copper = 8", "copper = 9");
    let line = until(&mut s, &a, chat);
    assert!(line.contains("restart"), "{line}");
    a.send(ClientMsg::Chat("/packs".into())).unwrap();
    let line = until(&mut s, &a, |m| match m {
        ServerMsg::Chat(l) if l.contains("pew") => Some(l),
        _ => None,
    });
    assert!(line.contains("Blaster pistol"), "{line}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// On a release build: cargo test --release -p brickstead-server --lib -- --ignored --nocapture what_bolts_cost
/// 40 players firing, on a small home server: 2.2 µs a tick for 40 bolts in
/// the air (rifles, whose shots go all the way at once: 9.4 µs).
#[test]
#[ignore = "a measurement"]
fn what_bolts_cost() {
    use brickstead_common::protocol::RifleSkin;
    let mut s = server();
    let cannon = thing(&s, "blasters:cannon");
    for k in 0..40 {
        let end = armed(&mut s, EYE + DVec3::X * 40.0 * k as f64, cannon);
        std::mem::forget(end);
    }
    for k in 0..200 {
        put(&mut s, "brick_2x4", WHITE, [k * 40, 0, -6000]);
    }
    let mut time = |bolts: bool| {
        let (mut all, mut worst, mut most) = (Duration::ZERO, Duration::ZERO, 0);
        for t in 0..300u64 {
            s.ticks += 1;
            for i in 0..40 {
                let c = &mut s.clients[i];
                c.fire = Default::default();
                c.holding = match bolts {
                    true => Holding::Given {
                        thing: cannon,
                        aiming: true,
                    },
                    false => Holding::Rifle {
                        skin: RifleSkin::Superbrick,
                        aiming: true,
                        reloading: false,
                    },
                };
                if bolts || (i as u64 + t).is_multiple_of(2) {
                    s.handle(
                        i,
                        ClientMsg::Shoot(DVec3::new(0.01 * (t % 9) as f64, 0.0, -1.0)),
                    );
                }
            }
            most = most.max(s.shots_flying());
            let since = Instant::now();
            s.resolve_shots();
            let took = since.elapsed();
            all += took;
            worst = worst.max(took);
            s.clients.iter_mut().for_each(|c| c.out.clear());
        }
        let of = if bolts { "bolts" } else { "rifles" };
        println!(
            "{of}: {:?} a tick, {worst:?} the worst, {most} in the air",
            all / 300
        );
    };
    time(false);
    time(true);
}
