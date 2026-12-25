use glam::{I64Vec3, IVec3};

use super::place::Way;
use super::*;
use crate::colour::{BLUE, GLASS, LIGHT_GREY, RED, WHITE, YELLOW};
use crate::orientation::{Dir, Orientation};
use crate::protocol::WireBrick;
use crate::shape::{Colour, ConnectorKind, DOORS};

const HOUSE: &str = include_str!("tests/house.ldr");
const CAR: &str = include_str!("tests/car.mpd");

fn reg() -> ShapeRegistry {
    ShapeRegistry::builtin()
}

fn from(text: &str) -> Result<(Plan, Report), Error> {
    read("test.ldr", text.as_bytes(), &reg())
}

fn one(reg: &ShapeRegistry, name: &str, colour: Colour, orient: Orientation) -> WireBrick {
    WireBrick {
        shape: reg.by_name(name).unwrap().0,
        colour: colour.0,
        pos: [0; 3],
        orient: orient.index(),
        state: 0,
    }
}

fn plan(bricks: Vec<WireBrick>) -> Plan {
    Plan {
        name: "test".into(),
        bricks,
        ..Plan::default()
    }
}

fn names(reg: &ShapeRegistry, p: &Plan) -> Vec<String> {
    let name = |b: &WireBrick| {
        reg.get(b.brick(reg).unwrap().kind.shape)
            .unwrap()
            .name
            .clone()
    };
    p.bricks.iter().map(name).collect()
}

#[test]
fn every_row_has_a_piece_and_no_part_is_in_two() {
    let reg = reg();
    let mut seen = std::collections::HashSet::new();
    for row in parts::rows() {
        assert!(reg.by_name(row.shape).is_some(), "{}", row.shape);
        assert!(seen.insert(row.shape), "{}", row.shape);
        for n in row.same.iter().chain([&row.number]) {
            let n = parts::number(n).unwrap();
            assert!(seen.insert(n), "{n}");
        }
    }
}

#[test]
fn every_piece_comes_back_the_way_it_was_written() {
    let reg = reg();
    let shapes = parts::rows().map(|r| r.shape).chain(DOORS);
    for shape in shapes {
        for o in Orientation::all() {
            let own = reg
                .get(reg.by_name(shape).unwrap())
                .unwrap()
                .paint
                .is_some();
            let was = plan(vec![one(&reg, shape, RED, o)]);
            let (text, left) = write(&was, &reg);
            assert!(left.is_empty());
            let (is, report) = read("a/test.ldr", text.as_bytes(), &reg).unwrap();
            assert_eq!(
                report,
                Report {
                    came: 1,
                    ..Report::default()
                },
                "{text}"
            );
            assert!(own || is == was, "{shape} {o:?}\n{text}\n{is:?}\n{was:?}");
        }
    }
}

/// Where parts' studs and corners are, as measured: enough of each kind that
/// a piece the wrong way round, or off by a bit, would show.
#[test]
fn parts_go_where_theirs_are() {
    let reg = reg();
    // The part, the lowest and highest corners of its box and a stud it has
    // that a turned one hasn't, all from its origin and in its own units.
    type P = [i64; 3];
    let known: [(&str, P, P, P); 17] = [
        ("3001", [-40, 0, -20], [40, 24, 20], [30, 0, 10]),
        ("3020", [-40, 0, -20], [40, 8, 20], [30, 0, 10]),
        ("2420", [-10, 0, -10], [30, 8, 30], [0, 0, 20]),
        ("3039", [-20, 0, -30], [20, 24, 10], [10, 0, 0]),
        ("3040b", [-10, 0, -30], [10, 24, 10], [0, 0, 0]),
        ("3665", [-10, 0, -30], [10, 24, 10], [0, 0, 0]),
        ("4286", [-10, 0, -50], [10, 24, 10], [0, 0, 0]),
        ("60481", [-10, 0, -30], [10, 48, 10], [0, 0, 0]),
        ("88292", [-10, 0, -10], [10, 48, 50], [0, 0, 40]),
        ("4490", [-30, 0, -10], [30, 24, 10], [20, 0, 0]),
        ("43722", [-20, 0, -30], [20, 8, 30], [10, 0, -20]),
        ("43723", [-20, 0, -30], [20, 8, 30], [-10, 0, -20]),
        ("30565", [-40, 0, -40], [40, 8, 40], [-30, 0, -30]),
        ("3063b", [-10, 0, -30], [30, 24, 10], [0, 0, -20]),
        ("87087", [-10, 0, -10], [10, 24, 10], [0, 10, -10]),
        ("99781", [-20, 0, -14], [20, 20, 10], [10, 10, -14]),
        ("99207", [-20, -32, -14], [20, 8, 10], [10, -22, -14]),
    ];
    for (part, lo, hi, stud) in known {
        // With a brick of a stud at a corner far off, to know where it is.
        let text = format!(
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 {part}.dat\n\
             1 4 190 176 190 1 0 0 0 1 0 0 0 1 3005.dat\n"
        );
        let (p, report) = from(&text).unwrap();
        assert_eq!((report.came, p.bricks.len()), (2, 2), "{part}");
        let [b, corner] = [p.bricks[0], p.bricks[1]].map(|b| b.brick(&reg).unwrap());
        // The brick's own middle, from which theirs is told.
        let zero = corner.pos + I64Vec3::new(5, 12, 5) - I64Vec3::new(95, -88, -95);
        let shape = reg.get(b.kind.shape).unwrap();
        let ours = shape.placed_bounds(b.orient).to_world(b.pos);
        let to = |p: [i64; 3]| zero + I64Vec3::new(p[0], -p[1], -p[2]) / 2;
        let (a, c) = (to(lo), to(hi));
        assert_eq!((ours.min, ours.max), (a.min(c), a.max(c)), "{part}");
        let studs: Vec<_> = (crate::connect::connectors(&reg, &b).into_iter())
            .filter(|c| c.kind == ConnectorKind::Stud)
            .map(|c| c.pos)
            .collect();
        assert!(studs.contains(&to(stud)), "{part}: {studs:?}, {}", to(stud));
    }
}

#[test]
fn a_house_comes_in_whole_and_its_door_is_one_piece() {
    let reg = reg();
    let (p, report) = read("dir/House.ldr", HOUSE.as_bytes(), &reg).unwrap();
    assert_eq!(p.name, "House");
    assert_eq!((report.left_out(), report.say()), (0, vec![]));
    let names = names(&reg, &p);
    let count = |n: &str| names.iter().filter(|s| *s == n).count();
    assert_eq!((count(DOORS[0]), count("door_frame_1x4x6")), (1, 0));
    assert_eq!(count("window_1x2x3"), 2);
    // All of it holds together.
    let bricks: Vec<_> = p.bricks.iter().map(|b| b.brick(&reg).unwrap()).collect();
    let mut world = crate::world::World::new();
    for &b in &bricks {
        world.place(&reg, b).unwrap();
    }
    let whole = crate::craft::Craft::joined(&reg, &world, bricks[0]).unwrap();
    assert_eq!(whole.bricks.len(), bricks.len());
    // And again, written and read.
    let (text, left) = write(&p, &reg);
    assert!(left.is_empty());
    let (again, _) = read("House.ldr", text.as_bytes(), &reg).unwrap();
    let sorted = |p: &Plan| {
        let key = |b: &WireBrick| (b.pos, b.shape, b.colour, b.orient);
        let mut all: Vec<_> = p.bricks.iter().map(key).collect();
        all.sort_unstable();
        all
    };
    assert_eq!(sorted(&again), sorted(&p));
}

#[test]
fn models_in_models_come_in_with_their_colours_and_turns() {
    let reg = reg();
    let (p, report) = read("car.mpd", CAR.as_bytes(), &reg).unwrap();
    // Its wheels are on their axles, and one part's at an angle.
    assert!(report.unknown.is_empty());
    assert_eq!(report.askew.len(), 1);
    let of = |c: Colour| p.bricks.iter().filter(|b| b.colour == c.0).count();
    // The two sides are one model, in red and blue, one the other's mirror.
    assert_eq!((of(RED), of(BLUE)), (3, 3));
    let names = names(&reg, &p);
    let wing = |n: &str| names.iter().filter(|s| *s == n).count();
    assert_eq!(
        (wing("plate_wing_2x3_left"), wing("plate_wing_2x3_right")),
        (1, 1)
    );
    assert_eq!(wing(parts::AXLE), 2);
    assert!(!report.say().is_empty());
}

#[test]
fn a_wheel_without_its_axle_is_told_of() {
    let line = |p: &str| format!("1 0 0 0 0 1 0 0 0 1 0 0 0 1 {p}.dat\n");
    let (_, report) = from(&(line("3001") + &line("3641") + &line("3641"))).unwrap();
    assert_eq!(report.unknown["3641"], 2);
    assert_eq!(
        report.say(),
        ["Left out, no piece like it (2): parts 3641 (x2)"]
    );
}

#[test]
fn what_we_have_no_piece_like_is_made_of_plain_ones_or_left_out() {
    let reg = reg();
    let at = |part: &str, x: i32| format!("1 0 {x} 0 0 1 0 0 0 1 0 0 0 1 {part}.dat\n");
    let text = at("3811", 0) + &at("30144", 1000) + &at("3701", 2000) + &at("973pb01c02", 0);
    let (p, report) = from(&text).unwrap();
    assert_eq!(report.plain.values().sum::<u32>(), 3);
    assert_eq!(report.unknown["973pb01c02"], 1);
    let of = |n: &str| names(&reg, &p).iter().filter(|s| *s == n).count();
    assert_eq!(
        (of("plate_16x16"), of("brick_2x4"), of("brick_1x4")),
        (4, 3, 0)
    );
    let studs = |n: usize| -> usize {
        let b = p.bricks[n].brick(&reg).unwrap();
        let of = &reg.get(b.kind.shape).unwrap().connectors;
        of.iter().filter(|c| c.kind == ConnectorKind::Stud).count()
    };
    // The technic one: whatever it's of, four studs.
    let last = p.bricks.len();
    let first = 7;
    assert_eq!((first..last).map(studs).sum::<usize>(), 4);
}

#[test]
fn every_plain_box_is_filled_without_a_gap() {
    let reg = reg();
    for (number, [x, y, z]) in parts::plains() {
        for o in Orientation::all().step_by(5) {
            let [a, b, c] = [IVec3::X, IVec3::Y, IVec3::Z]
                .map(|v| o.apply(v * IVec3::new(1, -1, -1)) * IVec3::new(1, -1, -1));
            let row = |k: usize| format!("{} {} {}", a[k], b[k], c[k]);
            let text = format!("1 1 0 0 0 {} {} {} {number}.dat", row(0), row(1), row(2));
            let (p, _) = from(&text).unwrap();
            let volume: i64 = (p.bricks.iter().map(|b| b.brick(&reg).unwrap()))
                .map(|b| {
                    let s = reg.get(b.kind.shape).unwrap().bounds.size().as_i64vec3();
                    s.x * s.y * s.z
                })
                .sum();
            assert_eq!(volume, x as i64 * y as i64 * z as i64 * 400, "{number}");
        }
    }
}

#[test]
fn a_model_off_the_grid_all_over_is_put_on_it() {
    let row = |x: f64, y: f64| format!("1 14 {x} {y} 0.3 1 0 0.001 0 1 0 0 0 1 3001.dat\n");
    let (p, report) = from(&(row(0.7, 0.33) + &row(80.7, 0.33) + &row(41.1, -23.9))).unwrap();
    assert_eq!((report.came, report.left_out()), (3, 0));
    let mut at: Vec<_> = p.bricks.iter().map(|b| b.pos).collect();
    at.sort_unstable();
    assert_eq!(at, [[0, 0, 0], [20, 12, 0], [40, 0, 0]]);
    assert!(p.bricks.iter().all(|b| b.colour == YELLOW.0));
}

#[test]
fn a_part_twice_in_one_place_is_there_once() {
    let line = "1 15 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n";
    let (p, report) = from(&line.repeat(2)).unwrap();
    assert_eq!((p.bricks.len(), report.inside["3001"]), (1, 1));
    assert_eq!(p.bricks[0].colour, WHITE.0);
}

#[test]
fn a_model_in_itself_or_too_much_is_refused() {
    let sub = |name: &str, to: &str, n: usize| {
        let line = format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {to}\n");
        format!("0 FILE {name}\n{}", line.repeat(n))
    };
    let own = sub("a.ldr", "b.ldr", 1) + &sub("b.ldr", "A.LDR", 1);
    assert_eq!(from(&own).unwrap_err(), Error::Loop);
    // Ten times ten times ten …: more than there are atoms.
    let mut many = String::new();
    for k in 0..30 {
        many += &sub(&format!("{k}"), &format!("{}", k + 1), 10);
    }
    many += &sub("30", "3001.dat", 10);
    assert_eq!(from(&many).unwrap_err(), Error::TooBig);
    let mut deep = String::new();
    for k in 0..100 {
        deep += &sub(&format!("{k}"), &format!("{}", k + 1), 1);
    }
    assert_eq!(from(&deep).unwrap_err(), Error::TooBig);
    let far = "1 0 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 0 90000 0 0 1 0 0 0 1 0 0 0 1 3001.dat";
    assert_eq!(from(far).unwrap_err(), Error::TooBig);
}

#[test]
fn a_studio_file_is_unpacked_unless_it_is_locked() {
    let reg = reg();
    let line = b"1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\r\n";
    for squeeze in [false, true] {
        let files: [(&str, &[u8]); 2] = [("thumbnail.png", b"no"), ("model.ldr", line)];
        let zip = archive::pack(&files, 0, squeeze);
        assert_eq!(read("x.io", &zip, &reg).unwrap().1.came, 1);
        let locked = archive::pack(&files, 1, squeeze);
        assert_eq!(read("x.io", &locked, &reg).unwrap_err(), Error::Locked);
        assert!(Error::Locked.to_string().contains("export it as LDraw"));
        let other = archive::pack(&files[..1], 0, squeeze);
        assert_eq!(read("x.io", &other, &reg).unwrap_err(), Error::NoModel);
        // (All but the length of the comment after it.)
        for end in 4..zip.len() - 2 {
            assert!(read("x.io", &zip[..end], &reg).is_err());
        }
    }
    // One that unpacks to more than there's room for.
    let big = vec![b' '; MAX_TEXT + 1];
    let zip = archive::pack(&[("model.ldr", &big)], 0, true);
    assert!(zip.len() < 100_000);
    assert_eq!(read("x.io", &zip, &reg).unwrap_err(), Error::TooBig);
}

#[test]
fn garbage_is_no_model() {
    let reg = reg();
    let not = [
        "",
        "hello",
        "\u{0}\u{1}",
        "2 24 0 0 0 1 1 1",
        "PK\u{3}\u{4}",
    ];
    for text in not {
        assert!(from(text).is_err(), "{text:?}");
    }
    let nothing = "0 FILE a\n0 nothing\n";
    assert_eq!(from(nothing).unwrap_err(), Error::Empty);
    let odd = [
        "1 4 0 0 0 1 0 0 0 1 0 0 0 1",
        "1 4 NaN 0 0 1 0 0 0 1 0 0 0 1 3001.dat",
        "1 4 inf 0 0 1 0 0 0 1 0 0 0 1 3001.dat",
        "1 4 1e300 0 0 1 0 0 0 1 0 0 0 1 3001.dat",
        "1 -4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat",
        "1 4 0 0 0 0 0 0 0 0 0 0 0 0 3001.dat",
        "1 4 0 0 0 1 0 0 1 0 0 1 0 0 3001.dat",
        "1 4 0 0 0 1e6 0 0 0 1e6 0 0 0 1e6 3001.dat",
    ];
    for text in odd {
        assert!(from(text).is_err(), "{text:?}");
        // Beside one that's sound, it does no harm.
        let both = format!("{text}\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat");
        assert_eq!(from(&both).unwrap().0.bricks.len(), 1, "{text:?}");
    }
    let _ = reg;
}

/// Bytes changed, cut out and doubled at random: whatever comes of it, it's
/// a plan that's sound or it's refused.
#[test]
fn a_damaged_file_never_does_harm() {
    let reg = reg();
    let files: [(&str, &[u8]); 2] = [("model.ldr", HOUSE.as_bytes()), ("model2.ldr", b"0")];
    let zip = archive::pack(&files, 0, true);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut dice = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    };
    for whole in [HOUSE.as_bytes(), CAR.as_bytes(), &zip] {
        for _ in 0..400 {
            let mut data = whole.to_vec();
            for _ in 0..1 + dice(8) {
                let at = dice(data.len());
                match dice(5) {
                    0 => data[at] = dice(256) as u8,
                    1 => data[at] = b"0123456789.-+eE \n"[dice(17)],
                    2 => drop(data.drain(at..(at + dice(60)).min(data.len()))),
                    3 => {
                        let end = (at + dice(200)).min(data.len());
                        let some = data[at..end].to_vec();
                        let to = dice(data.len());
                        data.splice(to..to, some);
                    }
                    _ => data[at] ^= 1 << dice(8),
                }
                if data.is_empty() {
                    break;
                }
            }
            if let Ok((p, _)) = read("x", &data, &reg) {
                assert!(!p.bricks.is_empty() && p.bricks.len() <= MAX_BRICKS);
                let bricks: Vec<_> = p.bricks.iter().map(|b| b.brick(&reg).unwrap()).collect();
                let size = crate::craft::around(&reg, &bricks).unwrap();
                assert_eq!(size.min, I64Vec3::ZERO);
                assert!(size.max.max_element() <= crate::plan::MAX_SIZE);
            }
        }
    }
}

#[test]
fn what_is_no_brick_is_left_out_and_told() {
    let reg = reg();
    let bricks = vec![
        one(&reg, "motor", RED, Orientation::IDENTITY),
        one(&reg, "brick_1x1", GLASS, Orientation::IDENTITY),
    ];
    let mut p = plan(bricks);
    p.name = "a\nb".into();
    let (text, left) = write(&p, &reg);
    assert_eq!(left["motor"], 1);
    assert_eq!(text.lines().filter(|l| l.starts_with("1 ")).count(), 1);
    assert!(text.starts_with("0 a b\n"));
}

#[test]
fn colours_of_its_own_and_unknown_ones_are_told_apart() {
    let line = |c: &str| format!("1 {c} 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n");
    let own = "0 !COLOUR Mine CODE 5000 VALUE #FF0000 EDGE #000000\n";
    let of = |text: String| {
        let (p, report) = from(&text).unwrap();
        (Colour(p.bricks[0].colour), report.colours.len())
    };
    assert_eq!(of(own.to_owned() + &line("5000")), (RED, 0));
    assert_eq!(of(line("5000")), (LIGHT_GREY, 1));
    assert_eq!(of(line("16")), (LIGHT_GREY, 0));
    assert_eq!(of(line("0x20000FF")), (BLUE, 0));
}

#[test]
fn a_mirrored_way_is_no_turn() {
    for o in Orientation::all() {
        let way = Way::of_turn(o);
        assert_eq!(way.apply(IVec3::X), o.apply_dir(Dir::PosX).vec());
    }
}

/// Compares every row with the parts themselves, whose measures aren't ours
/// to have here: `LDRAW_FACTS` is a file of them as JSON, by number: `lo`
/// and `hi` of its box without studs, and `studs`, each a place and which way
/// it points. Run it after changing the table:
/// `LDRAW_FACTS=facts.json cargo test -p superbrick-common ldraw -- --ignored`
#[test]
#[ignore = "needs measures of the LDraw library"]
fn every_row_is_as_the_library_has_it() {
    let reg = reg();
    let path = std::env::var("LDRAW_FACTS").expect("LDRAW_FACTS says where");
    let facts: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let point =
        |v: &serde_json::Value| glam::DVec3::from_array([0, 1, 2].map(|k| v[k].as_f64().unwrap()));
    // Those that aren't just alike, and are near enough: studs a bit lower or
    // left out over an edge, a lip under a frame, a thinner plate, no stud on
    // a cone, a seat with a lower back.
    let near = [
        "4600", "3665a", "3660b", "4287a", "3747b", "3676", "60594", "60596", "6141", "3942c",
        "4079",
    ];
    let mut wrong = Vec::new();
    for row in parts::rows().filter(|r| !near.contains(&r.number)) {
        let part = row.number;
        let Some(f) = facts.get(part) else {
            wrong.push(format!("{part}: no measures"));
            continue;
        };
        let line = |x: i32, n: &str| format!("1 4 {x} 0 0 1 0 0 0 1 0 0 0 1 {n}.dat\n");
        let (p, _) = from(&(line(0, part) + &line(610, "3005"))).unwrap();
        let [b, far] = [p.bricks[0], p.bricks[1]].map(|b| b.brick(&reg).unwrap());
        let zero = (far.pos + I64Vec3::new(5, 12, 5)).as_dvec3() - glam::DVec3::X * 305.0;
        let theirs = |p: I64Vec3| (p.as_dvec3() - zero) * glam::DVec3::new(2.0, -2.0, -2.0);
        let ours = reg
            .get(b.kind.shape)
            .unwrap()
            .placed_bounds(b.orient)
            .to_world(b.pos);
        let (a, c) = (theirs(ours.min), theirs(ours.max));
        let off = (a.min(c) - point(&f["lo"]))
            .abs()
            .max((a.max(c) - point(&f["hi"])).abs());
        if off.max_element() > 2.0 {
            let is = (a.min(c), a.max(c));
            wrong.push(format!("{part} {}: its box is {is:?}", row.shape));
        }
        let key = |p: glam::DVec3, d: glam::DVec3| {
            (
                p.round().as_ivec3().to_array(),
                d.round().as_ivec3().to_array(),
            )
        };
        let mut have: Vec<_> = (crate::connect::connectors(&reg, &b).into_iter())
            .filter(|c| c.kind == ConnectorKind::Stud)
            .map(|c| {
                key(
                    theirs(c.pos),
                    (c.dir.vec() * IVec3::new(1, -1, -1)).as_dvec3(),
                )
            })
            .collect();
        let studs = f["studs"].as_array().unwrap();
        let mut want: Vec<_> = studs
            .iter()
            .map(|s| key(point(&s[0]), point(&s[1])))
            .collect();
        have.sort_unstable();
        want.sort_unstable();
        if have != want {
            wrong.push(format!(
                "{part} {}: studs {have:?}, not {want:?}",
                row.shape
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
