use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use glam::{DVec3, IVec3};

use super::super::works::{self, Work};
use super::super::*;
use super::*;
use crate::cable::{Cable, Mooring};
use crate::encode::{SectionMeta, encode};
use crate::fauna::band::BandNews;
use crate::fauna::{Info, News, Species};
use crate::lattice::{LocalPos, SECTION_SIZE};
use crate::orientation::Orientation;
use crate::section::{BrickFlags, Section, SectionBrick};
use crate::shape::{BrickKind, Colour, ShapeRegistry};
use crate::survival::bag::Bag;
use crate::water::{CELL, COLS, HEIGHT};

/// Counts what a thread has in use, and the most it's had.
struct Counting;

thread_local! {
    static USED: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

fn count(by: isize) {
    let _ = USED.try_with(|u| {
        let now = u.get().0 + by;
        u.set((now, now.max(u.get().1)));
    });
}

// SAFETY: it's the system's own, and counting takes no memory.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, at: *mut u8, l: Layout) {
        count(-(l.size() as isize));
        unsafe { System.dealloc(at, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// The most bytes in use while `f` runs, over what was before.
fn most_used(f: impl FnOnce()) -> usize {
    let before = USED.get().0;
    USED.set((before, before));
    f();
    (USED.get().1 - before) as usize
}

fn brick() -> WireBrick {
    WireBrick {
        shape: 0,
        colour: 0,
        pos: [0; 3],
        orient: 0,
        state: 0,
    }
}

fn cable() -> Cable {
    Cable {
        a: [0; 3],
        b: [0; 3],
        da: 0,
        db: 0,
        kind: 0,
        colour: 0,
    }
}

fn lit(n: usize) -> ServerMsg {
    ServerMsg::Lit {
        reset: true,
        lamps_on: vec![[0; 3]; n],
        lamps_off: vec![[0; 3]; n],
        pipes: vec![([0; 3], 0); n],
        spins: Vec::new(),
        batteries: vec![([0; 3], 0); n],
        looks: vec![([0; 3], 0); n],
    }
}

fn kept(n: usize) -> Kept {
    Kept {
        pitch: 0.0,
        walking: false,
        speed: 0.0,
        hotbar: Hotbar {
            pages: vec![Vec::new(); n],
            ..Default::default()
        },
    }
}

fn water(n: usize, spans: usize, runs: usize) -> ServerMsg {
    let column = |i: usize| WaterColumn {
        index: i as u16,
        spans: (0..spans as u16)
            .map(|k| (k * 9, k * 9 + 5, k as u8 % 4))
            .collect(),
        runs: (0..runs)
            .map(|k| (k as u8, [(i + k) as i8, (i * k) as i8]))
            .collect(),
    };
    ServerMsg::Water {
        section: SectionPos(IVec3::ZERO),
        from_version: 0,
        columns: (0..n).map(column).collect(),
    }
}

/// `n` of whatever takes the least on the wire for what it takes in memory, in
/// a message of each kind in the list.
type Dense<M> = fn(usize) -> M;
const FROM_SERVER: &[(&str, Dense<ServerMsg>)] = &[
    ("Welcome", |n| ServerMsg::Welcome {
        seed: 0,
        gen_version: 0,
        spawn: DVec3::ZERO,
        yaw: None,
        kept: Some(kept(n)),
        day: 0.0,
    }),
    ("Players", |n| {
        let one = PlayerState {
            id: 0,
            pos: DVec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            seated: false,
            holding: Holding::Nothing,
            light: HandLight::None,
            posture: Default::default(),
            kit: Default::default(),
        };
        ServerMsg::Players(PlayerNews {
            here: vec![Sighting::new(&one); n],
            gone: Vec::new(),
        })
    }),
    ("Section", |n| ServerMsg::Section {
        pos: SectionPos(IVec3::ZERO),
        data: SectionData::Full(vec![0; n]),
    }),
    ("Edits", |n| ServerMsg::Edits {
        section: SectionPos(IVec3::ZERO),
        from_version: 0,
        ops: vec![EditOp::Place(brick()); n],
    }),
    ("Water", |n| {
        let column = WaterColumn {
            index: 0,
            spans: Vec::new(),
            runs: Vec::new(),
        };
        ServerMsg::Water {
            section: SectionPos(IVec3::ZERO),
            from_version: 0,
            columns: vec![column; n],
        }
    }),
    ("ConstructSpawn", |n| ServerMsg::ConstructSpawn {
        id: 0,
        bricks: vec![brick(); n],
        centre: [0; 3],
        cables: vec![cable(); n],
    }),
    ("Moored", |n| ServerMsg::Moored {
        id: 0,
        ropes: vec![
            Mooring {
                rope: cable(),
                length: 0.0
            };
            n
        ],
    }),
    ("ConstructsMove", |n| {
        let moved = Moved::new(0, DVec3::ZERO, glam::DQuat::IDENTITY);
        ServerMsg::ConstructsMove(vec![moved; n])
    }),
    ("Chat", |n| ServerMsg::Chat("a".repeat(n))),
    ("Names", |n| ServerMsg::Names(vec![(0, String::new()); n])),
    ("ConstructLit", |n| ServerMsg::ConstructLit {
        id: 0,
        lamps: vec![[0; 3]; n],
        crewed: false,
        pipes: vec![([0; 3], 0); n],
        batteries: vec![([0; 3], 0); n],
        looks: vec![([0; 3], 0); n],
    }),
    ("Lit", lit),
    ("Waves", |n| {
        ServerMsg::Waves(vec![Push { x: 0, z: 0, dh: 0 }; n])
    }),
    ("Animals", |n| {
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
    ("Bands", |n| {
        ServerMsg::Bands(BandNews {
            come: vec![(0, crate::fauna::band::nobody()); n],
            ..Default::default()
        })
    }),
    ("Bag", |n| {
        ServerMsg::Bag(Bag {
            stuff: (0..n.min(20_000)).map(|k| (k as u16, 0)).collect(),
            parts: Default::default(),
        })
    }),
    ("People", |n| {
        ServerMsg::People(running::People {
            look: running::Look::new(running::Show::Here, "", 0),
            count: 0,
            some: vec![running::Listed::Player(Default::default()); n],
            allowlist: None,
        })
    }),
    ("Done", |n| ServerMsg::Done("a".repeat(n))),
    ("Here", |n| {
        let one = Present {
            id: 0,
            ping: None,
            host: false,
            op: false,
            spectates: false,
        };
        ServerMsg::Here {
            you: 0,
            all: vec![one; n],
        }
    }),
    ("Beams", |n| {
        ServerMsg::Beams(vec![(BeamOf::Lamp([0; 3]), Shining::Dark); n])
    }),
    ("Circuits", |n| ServerMsg::Circuits {
        dead: Vec::new(),
        back: Vec::new(),
        blown: vec![[0; 3]; n],
    }),
    ("Far", |n| ServerMsg::Far {
        section: SectionPos(IVec3::ZERO),
        shown: Some(vec![0; n]),
    }),
    ("Packs", |n| {
        let mut one = crate::pack::tests::blaster("a:b");
        one.recipe.clear();
        one.boxes.clear();
        one.fires = None;
        (one.name, one.title) = Default::default();
        ServerMsg::Packs(vec![one; n])
    }),
    ("Piece", |n| ServerMsg::Piece {
        of: [0; 32],
        at: 0,
        all: 0,
        bytes: vec![0; n],
    }),
    ("PackSounds", |n| {
        ServerMsg::PackSounds(vec![
            crate::pack::Sounds {
                takes: Vec::new(),
                loud: 0.0,
                varies: 0.0,
                heard: 0.0,
            };
            n
        ])
    }),
];
const FROM_CLIENT: &[(&str, Dense<ClientMsg>)] = &[
    ("Chat", |n| ClientMsg::Chat("a".repeat(n))),
    ("Keep", |n| ClientMsg::Keep(kept(n))),
    ("Work", |n| {
        ClientMsg::Work(Work::More {
            job: 0,
            bricks: vec![brick(); n],
        })
    }),
];

fn unpack_to_no_more_than<M: Bounded + std::fmt::Debug>(all: &[(&str, Dense<M>)], most: usize) {
    assert_eq!(all.len(), M::LONG.len());
    for (&(kind, long), (name, dense)) in M::LONG.iter().zip(all) {
        let wire = to_wire(&dense(1));
        assert_eq!(wire[0], kind, "{name}");
        assert!(format!("{:?}", dense(1)).starts_with(name));
        // As many as there's room for.
        let many = 100_000;
        let n = (long as u64 * many / to_wire(&dense(many as usize)).len() as u64) as usize;
        let wire = to_wire(&dense(n * 99 / 100));
        assert!(wire.len() <= long, "{name}: {}", wire.len());
        let used = most_used(|| drop(from_wire::<M>(&wire).unwrap()));
        println!("{name}: {} bytes unpack to {used}", wire.len());
        assert!(used <= most, "{name}: {} bytes to {used}", wire.len());
    }
}

#[test]
fn no_message_from_a_server_unpacks_to_more_than_there_should_be_room_for() {
    unpack_to_no_more_than(FROM_SERVER, UNPACKED);
}

#[test]
fn what_players_say_unpacks_to_a_few_megabytes() {
    unpack_to_no_more_than(FROM_CLIENT, 8 << 20);
}

fn fits<M: Bounded>(msg: &M) -> usize {
    let wire = to_wire(msg);
    let most = M::most(wire[0]);
    println!("kind {}: {} of {most}", wire[0], wire.len());
    assert!(wire.len() <= most, "kind {}: {}", wire[0], wire.len());
    most / wire.len()
}

/// Something hard to pack: far out, and no two alike.
fn odd_brick(k: usize) -> WireBrick {
    let k = k as i64;
    WireBrick {
        shape: (k * 7 % 900) as u16,
        colour: (k * 5 % 80) as u16,
        pos: [
            (1 << 40) + k * 977 % 6400,
            k * 31 % 6400,
            -(1 << 40) - k * 613 % 6400,
        ],
        orient: (k % 24) as u8,
        state: k as u32 * 77_777,
    }
}

fn odd_cable(k: usize) -> Cable {
    Cable {
        a: odd_brick(k).pos,
        b: odd_brick(k + 3).pos,
        da: k as u8 % 6,
        db: k as u8 % 5,
        kind: k as u8 % 3,
        colour: k as u16 % 80,
    }
}

#[test]
fn the_longest_there_can_be_in_a_game_are_let_in() {
    // All of a section's water running, every column of it in layers.
    let cells = HEIGHT as usize / CELL as usize;
    fits(&water(COLS * COLS, 2, 20));
    // As many running cells as are ever said at once (`flow.rs`).
    fits(&water(200_000 / cells, 2, cells));
    // The biggest plan set down loose, and all of it lit.
    let most = crate::plan::MAX_BRICKS;
    fits(&ServerMsg::ConstructSpawn {
        id: 1,
        bricks: (0..most).map(odd_brick).collect(),
        centre: [1 << 40; 3],
        cables: (0..crate::plan::MAX_CABLES).map(odd_cable).collect(),
    });
    fits(&ServerMsg::ConstructLit {
        id: 1,
        lamps: (0..most).map(|k| odd_brick(k).pos).collect(),
        crewed: true,
        pipes: Vec::new(),
        batteries: Vec::new(),
        looks: Vec::new(),
    });
    fits(&ClientMsg::Work(Work::More {
        job: 1,
        bricks: (0..works::PART).map(odd_brick).collect(),
    }));
    fits(&ClientMsg::Work(Work::Cables {
        job: 1,
        cables: (0..works::PART).map(odd_cable).collect(),
    }));
    fits(&ClientMsg::Chat("\u{1f9f1}".repeat(CHAT_MAX)));
    fits(&ServerMsg::Chat("\u{1f9f1}".repeat(CHAT_MAX + 64)));
    let slot = || ("window_2x4x3_panelled_with_a_long_name".to_string(), 77);
    let mut all = kept(0);
    all.hotbar.pages = vec![vec![slot(); 8]; 10];
    fits(&ClientMsg::Keep(all.clone()));
    // (Hashes don't pack.)
    let take = |k: usize| crate::pack::hash(&k.to_le_bytes());
    let sounds = (0..crate::pack::SOUNDS).map(|k| crate::pack::Sounds {
        takes: (0..crate::pack::TAKES).map(|t| take(k * 8 + t)).collect(),
        loud: 1.0 / (k + 2) as f32,
        varies: 0.3 / (k + 1) as f32,
        heard: 900.0 / (k + 1) as f32,
    });
    fits(&ServerMsg::PackSounds(sounds.collect()));
    // 1000 players.
    let ids = 0..1000u32;
    fits(&ServerMsg::Names(
        ids.map(|k| (k, format!("Somebody called {k}"))).collect(),
    ));
}

/// The fullest section there can be, in all shapes and colours of its size.
#[test]
fn the_fullest_section_is_let_in_packed() {
    let reg = ShapeRegistry::builtin();
    let shapes = ["plate_1x1", "tile_1x1"].map(|n| reg.by_name(n).unwrap());
    let size = IVec3::new(10, 4, 10);
    let n = SECTION_SIZE / size;
    let bricks = (0..n.element_product()).map(|k| {
        let mixed = (k as u32).wrapping_mul(0x9e37_79b9) as usize >> 8;
        SectionBrick {
            kind: BrickKind {
                shape: shapes[mixed % 2],
                colour: Colour((mixed / 2 % 40) as u16),
            },
            pos: LocalPos::new(IVec3::new(k % n.x, k / n.x / n.z, k / n.x % n.z) * size),
            orient: Orientation::yaw((mixed / 1000 % 4) as u8),
            flags: BrickFlags::default(),
            state: 0,
        }
    });
    let section = Section::of(&reg, bricks);
    let raw = encode(&section, &reg, SectionMeta::default());
    fits(&ServerMsg::Section {
        pos: SectionPos(IVec3::ZERO),
        data: SectionData::Full(crate::compress::compress(&raw)),
    });
}

#[test]
fn what_there_is_no_end_to_in_a_world_is_told_in_parts() {
    let pos = |k: usize| odd_brick(k).pos;
    let n = 3 * PART + 5;
    let lit = ServerMsg::Lit {
        reset: true,
        lamps_on: (0..n).map(pos).collect(),
        lamps_off: Vec::new(),
        pipes: (0..PART + 1).map(|k| (pos(k), 50)).collect(),
        spins: (0..n).map(|k| (pos(k), k as f32)).collect(),
        batteries: (0..n).map(|k| (pos(k), 3)).collect(),
        looks: (0..n).map(|k| (pos(k), k as u32)).collect(),
    };
    let told = condensed(vec![lit]);
    assert_eq!(told.len(), 4);
    let (mut lamps, mut levels) = (Vec::<[i64; 3]>::new(), 0);
    for (i, msg) in told.iter().enumerate() {
        fits(msg);
        let ServerMsg::Lit {
            reset,
            lamps_on,
            pipes,
            ..
        } = msg
        else {
            panic!("{msg:?}");
        };
        assert_eq!(*reset, i == 0);
        lamps.extend(lamps_on);
        levels += pipes.len();
    }
    assert!(lamps.into_iter().eq((0..n).map(pos)));
    assert_eq!(levels, PART + 1);

    let moved = |k: usize| {
        let turned = glam::DQuat::from_rotation_y(k as f64);
        Moved::new(k as u32, DVec3::splat(k as f64 * 0.1), turned)
    };
    let beam = crate::beam::Beam {
        at: [1e9; 3],
        along: [0.6; 3],
        reach: 4000,
        mirror: true,
        turn: Some(crate::beam::Turn {
            axis: 1,
            speed: 0.5,
        }),
    };
    let circuit = |k: usize| crate::circuit::Circuit {
        storey: -(k as i32),
        floor: 1,
        plot: [k as i32 * 9999, 1 << 30],
        part: 2,
    };
    for msg in [
        ServerMsg::ConstructsMove((0..n).map(moved).collect()),
        ServerMsg::Beams(
            (0..n)
                .map(|k| (BeamOf::Lamp(pos(k)), Shining::Beam(beam)))
                .collect(),
        ),
        ServerMsg::Circuits {
            dead: (0..n).map(circuit).collect(),
            back: Vec::new(),
            blown: Vec::new(),
        },
    ] {
        let told = condensed(vec![msg]);
        assert_eq!(told.len(), 4);
        told.iter().for_each(|m| {
            fits(m);
        });
    }
    // Nothing at all is still said: with `reset` it means something.
    let none = self::lit(0);
    assert_eq!(condensed(vec![none.clone()]), [none]);

    // Twenty thousand edits that follow on from one another.
    let edit = |k: usize| ServerMsg::Edit {
        section: SectionPos(IVec3::ZERO),
        from_version: k as u64,
        op: EditOp::Place(odd_brick(k)),
        seq: None,
    };
    let told = condensed((0..20_000).map(edit).collect());
    assert_eq!(told.len(), 5);
    assert!(
        matches!(&told[1], ServerMsg::Edits { from_version, .. } if *from_version == PART as u64)
    );
    told.iter().for_each(|m| {
        fits(m);
    });
}

#[test]
fn a_message_too_long_for_its_kind_is_refused_before_its_read() {
    for (len, kind, ok) in [
        (ServerMsg::OTHERS, 16, true),
        (ServerMsg::OTHERS + 1, 16, false),
        (ServerMsg::most(3) + 1, 3, false),
        (usize::MAX >> 33, 255, false),
    ] {
        let mut buf = (len as u32).to_le_bytes().to_vec();
        assert!(take_frames::<ServerMsg>(&mut buf).is_empty());
        buf.push(kind);
        let got = take_frames::<ServerMsg>(&mut buf);
        assert_eq!(got.is_empty(), ok, "{len} bytes of kind {kind}");
    }
}

/// Of every kind that has lists: else some of them could fill a game's memory
/// before it stops reading.
#[test]
fn how_much_room_messages_take_is_known_well_enough() {
    let small: &[(&str, Dense<ServerMsg>)] = &[
        ("Goals", |n| ServerMsg::Goals(vec![(0, 0); n])),
        ("Dropped", |n| ServerMsg::Dropped(vec![DVec3::ZERO; n])),
        ("Dedicated", |n| {
            ServerMsg::Dedicated(vec![String::new(); n])
        }),
        ("Blows", |n| {
            ServerMsg::Blows(crate::fauna::Blows {
                fell: Vec::new(),
                gave: vec![crate::fauna::Given::nothing(); n],
            })
        }),
    ];
    for (name, dense) in FROM_SERVER.iter().chain(small) {
        let wire = to_wire(&dense(10_000));
        let before = USED.get().0;
        let msg = from_wire::<ServerMsg>(&wire).unwrap();
        let has = (USED.get().0 - before) as usize + size_of::<ServerMsg>();
        let room = msg.room();
        println!("{name}: {has} bytes, said to be {room}");
        assert!(
            (has / 2..2 * has).contains(&room),
            "{name}: {has}, not {room}"
        );
    }
    let water = self::water(500, 3, 20);
    let wire = to_wire(&water);
    let before = USED.get().0;
    let msg = from_wire::<ServerMsg>(&wire).unwrap();
    let has = (USED.get().0 - before) as usize;
    assert!(msg.room() >= has && msg.room() < has + 1000);
}

#[test]
fn frames_are_left_where_they_are_while_theres_no_room() {
    let msgs: Vec<ServerMsg> = (0..10).map(|k| ServerMsg::Chat(format!("{k}"))).collect();
    let mut buf: Vec<u8> = msgs.iter().flat_map(frame).collect();
    let (tx, rx) = {
        let (client, server) = in_process();
        (server, client)
    };
    let most = Most {
        messages: 4,
        room: usize::MAX,
    };
    let to = tx.sender();
    let mut got = Vec::new();
    for left in [6, 2, 0] {
        take_frames_while::<ServerMsg>(
            &mut buf,
            || !to.is_full(most),
            |m| to.send(m.unwrap()).unwrap(),
        );
        assert_eq!(take_frames::<ServerMsg>(&mut buf.clone()).len(), left);
        while let Ok(Some(m)) = rx.try_recv() {
            got.push(m);
        }
    }
    assert_eq!(got, msgs);
    // By how much room they take as well.
    let most = Most {
        messages: usize::MAX,
        room: 1 << 20,
    };
    assert!(!to.is_full(most));
    to.send(lit(10_000)).unwrap();
    assert!(to.is_full(most));
    rx.try_recv().unwrap();
    assert!(!to.is_full(most));
}
