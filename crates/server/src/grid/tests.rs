//! Tests of `grid.rs`.

use super::*;
use brickstead_common::colour;
use brickstead_common::orientation::Orientation;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{BrickKind, Colour};
use brickstead_common::world::{Brick, World};

fn place(world: &mut World, reg: &ShapeRegistry, name: &str, c: Colour, p: [i64; 3]) -> SectionPos {
    world
        .place(
            reg,
            Brick {
                kind: BrickKind {
                    shape: reg.by_name(name).unwrap(),
                    colour: c,
                },
                pos: I64Vec3::from_array(p),
                orient: Orientation::IDENTITY,
                flags: BrickFlags::default(),
                state: 0,
            },
        )
        .unwrap()
        .section
}

/// A long powered line of lamps across many sections, and far away a
/// little circuit: changing the circuit works out only its own group,
/// and what's lit is the same as working everything out afresh.
#[test]
fn changes_stay_local() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut touched = Set::default();
    for k in 0..200 {
        let z = -80 * k;
        touched.insert(place(
            &mut world,
            &reg,
            "plate_1x8",
            colour::COPPER,
            [0, 0, z],
        ));
        if k % 40 == 0 {
            touched.insert(place(
                &mut world,
                &reg,
                "round_brick_1x1",
                colour::LAMP,
                [0, 4, z],
            ));
        }
    }
    for z in [-15920, -15840, -15760] {
        touched.insert(place(
            &mut world,
            &reg,
            "battery_2x2",
            colour::BLACK,
            [0, 4, z],
        ));
    }
    let far = [5000, 0, 5000];
    touched.insert(place(&mut world, &reg, "plate_4x4", colour::COPPER, far));
    touched.insert(place(
        &mut world,
        &reg,
        "battery_1x1",
        colour::BLACK,
        [5000, 4, 5000],
    ));
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for &s in &touched {
        grid.set(&reg, s, world.section(s));
    }
    grid.update(0.0, true);
    let line = grid.lit_lamps().len();
    assert_eq!(line, 5);
    let before = grid.regrouped;
    let s = place(&mut world, &reg, "switch_on", colour::RED, [5020, 4, 5000]);
    let pipe = [5030, 4, 5000];
    let s2 = place(&mut world, &reg, "pipe_1x4", colour::WHITE, pipe);
    grid.set(&reg, s, world.section(s));
    grid.set(&reg, s2, world.section(s2));
    let mut changes = Changes::default();
    for _ in 0..3 {
        let c = grid.update(0.0, true);
        changes.pipes.extend(c.pipes);
    }
    assert!(
        grid.regrouped - before < 10,
        "{} parts regrouped",
        grid.regrouped - before
    );
    assert_eq!(changes.pipes, vec![(I64Vec3::from_array(pipe), 100)]);
    assert_eq!(grid.lit_lamps().len(), line);
    // The same as afresh.
    let mut fresh = Grid::new(&reg, Map::default(), Map::default());
    for &s in touched.iter().chain([&s, &s2]) {
        fresh.set(&reg, s, world.section(s));
    }
    for _ in 0..3 {
        fresh.update(0.0, true);
    }
    assert_eq!(fresh.lit_lamps(), grid.lit_lamps());
    assert_eq!(fresh.lit_pipes(), grid.lit_pipes());
    // Cutting the line in the middle darkens the far half.
    let mid = SectionPos::containing(I64Vec3::new(0, 0, -6400));
    let cut: Vec<_> = world
        .section(mid)
        .unwrap()
        .iter()
        .filter(|(_, b)| b.pos.get().z == 0)
        .map(|(slot, _)| slot)
        .collect();
    for slot in cut {
        world.remove(
            &reg,
            brickstead_common::world::BrickRef { section: mid, slot },
        );
    }
    grid.set(&reg, mid, world.section(mid));
    grid.update(0.0, true);
    assert!(grid.lit_lamps().len() < line && !grid.lit_lamps().is_empty());
}

/// A panel feeds a lamp through a relay: the lamp is lit only while
/// the switch beside the relay's light pipe is on.
#[test]
fn relays_switch_power() {
    let reg = ShapeRegistry::builtin();
    let build = |switch: &str| {
        let mut world = World::new();
        let mut touched = Set::default();
        // Panel side, relay, lamp side, in a row along x.
        touched.insert(place(
            &mut world,
            &reg,
            "plate_2x2",
            colour::COPPER,
            [0, 0, 0],
        ));
        touched.insert(place(
            &mut world,
            &reg,
            "solar_panel_2x2",
            colour::BLACK,
            [0, 4, 0],
        ));
        touched.insert(place(&mut world, &reg, "relay", colour::BLACK, [20, 0, 0]));
        touched.insert(place(
            &mut world,
            &reg,
            "plate_2x2",
            colour::COPPER,
            [40, 0, 0],
        ));
        touched.insert(place(
            &mut world,
            &reg,
            "round_brick_1x1",
            colour::LAMP,
            [40, 4, 0],
        ));
        // The switch, powered from the panel side, and its pipe along
        // the relay.
        touched.insert(place(&mut world, &reg, switch, colour::RED, [10, 0, 20]));
        touched.insert(place(
            &mut world,
            &reg,
            "pipe_1x2",
            colour::WHITE,
            [20, 0, 20],
        ));
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        for _ in 0..6 {
            grid.update(0.5, true);
        }
        grid.lit_lamps().clone()
    };
    let lamp = I64Vec3::new(40, 4, 0);
    assert!(
        !build("switch_off").contains(&lamp),
        "lit with the relay open"
    );
    assert!(
        build("switch_on").contains(&lamp),
        "dark with the relay closed"
    );
}

/// A light relay passes the light at its back on out of its front
/// while a switch beside it is on, and players are told how it looks:
/// its shutter open, the light through it.
#[test]
fn light_relays_pass_light_and_show_it() {
    use brickstead_common::shape::{Cue, Signal};
    let reg = ShapeRegistry::builtin();
    let build = |control: &str| {
        let mut world = World::new();
        let mut touched = Set::default();
        let mut put = |name: &str, c: Colour, p: [i64; 3]| {
            touched.insert(place(&mut world, &reg, name, c, p));
        };
        put("plate_6x6", colour::COPPER, [0, 0, -20]);
        put("solar_panel_2x2", colour::BLACK, [0, 4, -20]);
        put("relay_optic", colour::TEAL, [20, 4, 20]);
        // Its back, lit by a switch.
        put("pipe_1x2", colour::WHITE, [20, 4, 0]);
        put("switch_on", colour::RED, [20, 4, -20]);
        // Its left, and the switch working it.
        put("pipe_1x2", colour::WHITE, [10, 4, 20]);
        put(control, colour::RED, [0, 4, 20]);
        // Its front.
        put("pipe_1x2", colour::WHITE, [20, 4, 40]);
        let mut grid = Grid::new(&reg, Map::default(), Map::default());
        for &s in &touched {
            grid.set(&reg, s, world.section(s));
        }
        let mut looks = Vec::new();
        for _ in 0..8 {
            looks.extend(grid.update(0.5, true).looks);
        }
        let relay = I64Vec3::new(20, 4, 20);
        let told = looks.iter().rev().find(|l| l.0 == relay).map(|l| l.1);
        assert_eq!(told, grid.looks().get(&relay).copied(), "players were told");
        let front = grid.lit_pipes().get(&I64Vec3::new(20, 4, 40)).copied();
        (front, grid.looks()[&relay])
    };
    let (front, look) = build("switch_off");
    assert_eq!(front, None, "shut");
    assert!(look.cue(Cue::Power) && !look.cue(Cue::Active) && look.level(Signal::A) == 100);
    let (front, look) = build("switch_on");
    assert_eq!(front, Some(100), "open");
    assert!(look.cue(Cue::Active) && look.level(Signal::Out) == 100);
}

/// A relay whose lamp draws on the network that works its switch
/// can't flicker: what the network affords doesn't hang on the relay.
#[test]
fn relays_dont_flicker() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut touched = Set::default();
    let mut put = |name: &str, c: Colour, p: [i64; 3]| {
        touched.insert(place(&mut world, &reg, name, c, p));
    };
    put("plate_4x4", colour::COPPER, [0, 0, 0]);
    put("solar_panel_2x2", colour::BLACK, [0, 4, 0]);
    put("battery_1x1", colour::BLACK, [20, 4, 0]);
    put("round_brick_1x1", colour::LAMP, [30, 4, 0]);
    put("switch_on", colour::RED, [30, 4, 20]);
    put("relay", colour::BLACK, [40, 0, 20]);
    put("pipe_1x2", colour::WHITE, [40, 4, 20]);
    put("plate_2x2", colour::COPPER, [60, 0, 20]);
    put("round_brick_1x1", colour::LAMP, [60, 4, 20]);
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for &s in &touched {
        grid.set(&reg, s, world.section(s));
    }
    let far = I64Vec3::new(60, 4, 20);
    let mut ever = false;
    for k in 0..SLOTS {
        let day = k as f64 / SLOTS as f64;
        for _ in 0..10 {
            grid.update(day, true);
        }
        let settled = grid.lit_lamps().clone();
        for _ in 0..10 {
            let c = grid.update(day, true);
            assert!(c.is_empty(), "slot {k}: still changing: {c:?}");
        }
        assert_eq!(grid.lit_lamps(), &settled);
        ever |= settled.contains(&far);
    }
    assert!(ever, "the lamp past the relay is never lit");
}

/// A battery's gauge follows its charge over the day: charged up by
/// the afternoon sun, lower before dawn after a night of keeping lamps
/// lit; told only when it changes.
#[test]
fn batteries_say_how_full_they_are() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut touched = Set::default();
    let mut put = |name: &str, c: Colour, p: [i64; 3]| {
        touched.insert(place(&mut world, &reg, name, c, p));
    };
    put("plate_4x4", colour::COPPER, [0, -4, 0]);
    put("solar_panel_2x2", colour::BLACK, [0, 0, 0]);
    put("battery_1x1", colour::BLACK, [20, 0, 0]);
    put("round_brick_1x1", colour::LAMP, [30, 0, 30]);
    put("round_brick_1x1", colour::LAMP, [20, 0, 30]);
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for &s in &touched {
        grid.set(&reg, s, world.section(s));
    }
    let at = I64Vec3::new(20, 0, 0);
    let c = grid.update(0.7, true);
    let evening = grid.levels()[&at];
    assert_eq!(c.batteries, vec![(at, evening)]);
    assert!(grid.update(0.7, true).batteries.is_empty(), "unchanged");
    grid.update(0.22, true);
    let dawn = grid.levels()[&at];
    assert!(dawn < evening, "drained overnight: {evening} -> {dawn}");
}

/// A battery stores what's spare and spends it: a running motor draws
/// it down through the night until it's flat and stops; it keeps its
/// charge when its network is worked out again; a panel added charges
/// it in the day, and the motor runs again.
#[test]
fn batteries_store_and_spend() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let put = |world: &mut World, name: &str, c: Colour, p: [i64; 3]| {
        place(world, &reg, name, c, p);
    };
    let sync = |grid: &mut Grid, world: &World| {
        let all: Vec<SectionPos> = world.sections().map(|(p, _)| p).collect();
        for s in all {
            grid.set(&reg, s, world.section(s));
        }
    };
    put(&mut world, "plate_6x6", colour::COPPER, [0, -4, 0]);
    put(&mut world, "wire_connector", colour::BLACK, [20, 0, 0]);
    put(&mut world, "motor", colour::BLACK, [0, 0, 0]);
    put(&mut world, "battery_2x2", colour::BLACK, [40, 0, 0]);
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    sync(&mut grid, &world);
    let at = I64Vec3::new(40, 0, 0);
    let motor = I64Vec3::ZERO;
    // From midnight, a gate step at a time: it comes charged, and the
    // motor runs on it...
    let steps_per_day = (crate::TICK_HZ as f64 * brickstead_common::protocol::DAY_SECONDS
        / GATE_TICKS as f64) as usize;
    let mut day = 0.0;
    let run = |grid: &mut Grid, days: f64, day: &mut f64| {
        for _ in 0..(days * steps_per_day as f64) as usize {
            *day = (*day + 1.0 / steps_per_day as f64) % 1.0;
            grid.update(*day, true);
        }
    };
    run(&mut grid, 0.01, &mut day);
    assert_eq!(grid.levels()[&at], power::GAUGE, "new, it comes charged");
    assert!(grid.spinning().contains_key(&motor));
    let fill = |grid: &Grid| grid.saved_fills().iter().find(|f| f.0 == at).unwrap().1;
    let full = fill(&grid);
    run(&mut grid, 0.1, &mut day);
    let drawn = fill(&grid);
    assert!(drawn < full, "drawn down: {full} -> {drawn}");
    // ...worked out again (something built on it), it keeps its charge...
    put(&mut world, "plate_1x1", colour::BLACK, [50, 0, 50]);
    sync(&mut grid, &world);
    grid.update(day, false);
    assert!(
        (fill(&grid) - drawn).abs() < 1e-6,
        "kept: {drawn} -> {}",
        fill(&grid)
    );
    // ...and with nothing making power, it runs flat and the motor stops.
    run(&mut grid, 2.0, &mut day);
    assert_eq!(fill(&grid), 0.0);
    assert_eq!(grid.levels()[&at], 0);
    assert!(!grid.spinning().contains_key(&motor), "flat: stopped");
    // A panel, and by the afternoon it runs, and the battery fills.
    put(&mut world, "solar_panel_2x2", colour::BLACK, [20, 0, 20]);
    sync(&mut grid, &world);
    let to_noon = (0.6 - day).rem_euclid(1.0);
    run(&mut grid, to_noon, &mut day);
    assert!(grid.spinning().contains_key(&motor), "the sun runs it");
    assert!(fill(&grid) > 0.0, "and charges it: {}", fill(&grid));
}

/// A panel powers a motor at noon; the motor turns an axle, a gear on
/// it, and a large gear beside a third as fast the other way. At
/// midnight, with no battery, they stop.
#[test]
fn motors_turn_gears() {
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut touched = Set::default();
    let mut put = |name: &str, c: Colour, p: [i64; 3]| {
        touched.insert(place(&mut world, &reg, name, c, p));
    };
    put("plate_4x4", colour::COPPER, [0, -4, 0]);
    put("wire_connector", colour::BLACK, [20, 0, 0]);
    put("solar_panel_2x2", colour::BLACK, [20, 0, 20]);
    put("motor", colour::BLACK, [0, 0, 0]);
    put("axle_2", colour::BLACK, [0, 0, -40]);
    put("gear_small", colour::BLACK, [0, 0, -60]);
    put("gear_large", colour::BLACK, [20, -20, -60]);
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for &s in &touched {
        grid.set(&reg, s, world.section(s));
    }
    let c = grid.update(0.5, true);
    let w = |p: [i64; 3]| grid.spinning().get(&I64Vec3::from_array(p)).copied();
    let small = w([0, 0, -60]).expect("the small gear turns");
    let large = w([20, -20, -60]).expect("the large gear turns");
    assert!((large + small / 3.0).abs() < 1e-4);
    assert_eq!(w([0, 0, -40]), Some(small));
    // The motor too (though it isn't drawn turning).
    assert_eq!(c.spins.len(), 4, "{:?}", c.spins);
    let c = grid.update(0.0, true);
    assert!(grid.spinning().is_empty());
    assert_eq!(c.spins.len(), 4);
    assert!(c.spins.iter().all(|s| s.1 == 0.0));
}

#[test]
fn belts_turn_pulleys() {
    use brickstead_common::cable::{self, CableKind};
    let reg = ShapeRegistry::builtin();
    let mut world = World::new();
    let mut touched = Set::default();
    let mut put = |world: &mut World, name: &str, c: Colour, p: [i64; 3]| {
        touched.insert(place(world, &reg, name, c, p));
    };
    put(&mut world, "plate_4x4", colour::COPPER, [0, -4, 0]);
    put(&mut world, "wire_connector", colour::BLACK, [20, 0, 0]);
    put(&mut world, "solar_panel_2x2", colour::BLACK, [20, 0, 20]);
    put(&mut world, "motor", colour::BLACK, [0, 0, 0]);
    put(&mut world, "axle_1", colour::BLACK, [0, 0, -20]);
    put(&mut world, "pulley_small", colour::BLACK, [0, 0, -30]);
    put(&mut world, "pulley_large", colour::BLACK, [-10, 100, -30]);
    let ends = |p: [i64; 3], name: &str| {
        let b = Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: colour::BLACK,
            },
            pos: I64Vec3::from_array(p),
            orient: Orientation::IDENTITY,
            flags: Default::default(),
            state: 0,
        };
        cable::exits(&reg, &b).unwrap().0
    };
    let belt = cable::string(
        &ends([0, 0, -30], "pulley_small"),
        &ends([-10, 100, -30], "pulley_large"),
        CableKind::Belt,
        colour::DARK_GREY,
        |_, _, _, _| None,
    )
    .unwrap();
    touched.insert(world.add_cable(&belt).unwrap());
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for &s in &touched {
        grid.set(&reg, s, world.section(s));
    }
    grid.update(0.5, true);
    let w = |p: [i64; 3]| grid.spinning().get(&I64Vec3::from_array(p)).copied();
    let small = w([0, 0, -30]).expect("the small pulley turns");
    let large = w([-10, 100, -30]).expect("the belt turns the large one");
    assert!((large - small / 2.0).abs() < 1e-4, "{small} {large}");
}

/// A part that fills `size` cells from `at`.
fn part(role: Role, at: [i64; 3], size: [i64; 3]) -> Part {
    let lo = I64Vec3::from_array(at);
    Part {
        pos: lo * power::CELL,
        lo,
        hi: lo + I64Vec3::from_array(size),
        role,
        link: None,
    }
}

/// A battery with a lamp on it, `k` of them apart.
fn lantern(k: i64, holds: f32) -> Vec<Part> {
    let x = k * 4;
    vec![
        part(Role::Battery(holds), [x, 0, 0], [2, 3, 2]),
        part(Role::Lamp, [x, 3, 0], [2, 3, 2]),
    ]
}

fn at(k: i64) -> SectionPos {
    SectionPos(IVec3::new(k as i32, 0, 0))
}

/// As each goes the last takes its place in the list they're all kept in.
#[test]
fn a_battery_runs_down_as_it_would_alone_whatever_goes_and_comes_beside_it() {
    let reg = ShapeRegistry::builtin();
    let new = || Grid::new(&reg, Map::default(), Map::default());
    let day = |t: i64| t as f64 * 1e-4;
    let holds = |k: i64| 0.05 + k as f32 * 0.01;
    let mut grid = new();
    for k in 0..40 {
        grid.set_parts(at(k), lantern(k, holds(k)));
    }
    for t in 0..300 {
        if t > 0 && t % 7 == 0 {
            // One that's come to stay goes, one that isn't watched comes back.
            let k = t / 7 * 11 % 40;
            if k % 3 != 0 {
                grid.set_parts(at(k), Vec::new());
                grid.set_parts(at(k - 1), lantern(k - 1, holds(k - 1)));
            }
        }
        grid.update(day(t), true);
    }
    let fills: Map<I64Vec3, f32> = grid.saved_fills().into_iter().collect();
    for k in (0..40).step_by(3) {
        let mut alone = new();
        alone.set_parts(at(k), lantern(k, holds(k)));
        for t in 0..300 {
            alone.update(day(t), true);
        }
        let (p, fill) = alone.saved_fills()[0];
        assert_eq!(fills.get(&p), Some(&fill), "battery {k}");
        assert!(fill < 1.0);
        assert_eq!(grid.levels().get(&p), alone.levels().get(&p));
    }
}

#[test]
fn logic_at_rest_isnt_worked_through_till_the_sun_or_its_power_changes() {
    let reg = ShapeRegistry::builtin();
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    // A sensor lights a pipe by day, and its battery runs flat.
    let circuit = |k: i64, holds: f32| {
        let x = k * 20;
        vec![
            part(Role::Battery(holds), [x, 0, 0], [2, 3, 2]),
            part(Role::Sensor, [x, 3, 0], [2, 3, 2]),
            part(Role::Fiber, [x + 2, 3, 0], [2, 3, 2]),
        ]
    };
    let flat_by_night = power::LOGIC * 0.55;
    for k in 0..50 {
        let holds = if k == 0 { flat_by_night } else { 1e6 };
        grid.set_parts(at(k), circuit(k, holds));
    }
    let lit = |grid: &Grid| grid.lit_pipes().len();
    for _ in 0..5 {
        grid.update(0.5, true);
    }
    assert_eq!(lit(&grid), 50);
    let before = grid.stepped;
    for t in 0..100 {
        grid.update(0.5 + f64::from(t) * 1e-5, true);
    }
    assert_eq!(grid.stepped, before, "at rest");
    grid.update(0.99, true);
    grid.update(0.99, true);
    assert_eq!(lit(&grid), 0, "it's night");
    grid.update(0.5, true);
    grid.update(0.5, true);
    assert_eq!(lit(&grid), 49, "one's battery is flat");
    let worked = grid.stepped - before;
    assert!(worked < 50 * 8, "{worked}");
}

/// Otherwise a city that's found makes one long tick.
#[test]
fn much_thats_found_at_once_is_put_together_over_some_ticks() {
    let reg = ShapeRegistry::builtin();
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    for k in 0..2000 {
        grid.set_parts(at(k), lantern(k, 1e3));
    }
    grid.update(0.5, true);
    let first = grid.regrouped;
    assert!((FOUND_PER_TICK..FOUND_PER_TICK + 10).contains(&first));
    let known = (0..2000).filter(|k| grid.has(at(*k))).count();
    assert_eq!(known, grid.lit_lamps().len(), "what's known is lit");
    // What changes doesn't wait, nor does what it touches.
    let mut more = lantern(0, 1e3);
    more.extend(lantern(1, 1e3).into_iter().map(|p| Part {
        pos: p.pos + I64Vec3::Z * 10 * power::CELL,
        lo: p.lo + I64Vec3::Z * 10,
        hi: p.hi + I64Vec3::Z * 10,
        ..p
    }));
    let wire = part(Role::Connector, [1999 * 4, 6, 0], [2, 1, 2]);
    more.push(wire);
    assert!(!grid.has(at(1999)));
    grid.set_parts(at(0), more);
    grid.update(0.5, true);
    assert!(grid.has(at(1999)));
    let new = I64Vec3::new(4, 3, 10) * power::CELL;
    assert!(grid.lit_lamps().contains(&new));
    for _ in 0..4000 / FOUND_PER_TICK {
        grid.update(0.5, true);
    }
    assert_eq!(grid.lit_lamps().len(), 2001);
}

/// The rest of its section is joined to who knows what.
#[test]
fn a_part_that_comes_or_goes_only_has_what_it_touched_worked_out_again() {
    let reg = ShapeRegistry::builtin();
    let mut grid = Grid::new(&reg, Map::default(), Map::default());
    let all: Vec<Part> = (0..100).flat_map(|k| lantern(k, 1e3)).collect();
    grid.set_parts(at(0), all.clone());
    grid.update(0.5, true);
    assert_eq!(grid.lit_lamps().len(), 100);
    let mut less = all.clone();
    let gone = less.remove(0);
    // (As they come out of a section whose last brick took the gap.)
    let last = less.pop().unwrap();
    less.insert(0, last);
    for (parts, lit) in [(less, 99), (all, 100)] {
        let before = grid.regrouped;
        grid.set_parts(at(0), parts);
        let told = grid.update(0.5, true);
        assert!(grid.regrouped - before <= 2);
        assert!(told.lamps.0.len() + told.lamps.1.len() <= 1, "{told:?}");
        assert!(told.batteries.iter().all(|b| b.0 == gone.pos));
        assert!(grid.lit_lamps().len() >= lit);
    }
}
