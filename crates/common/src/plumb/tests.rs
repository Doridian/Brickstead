use super::*;
use crate::cable::{self, Cable, CableKind};
use crate::colour;
use crate::lattice::SectionPos;
use crate::power::{Roles, cable_parts, parts};
use crate::shape::{BrickKind, ShapeRegistry};
use crate::world::{Brick, World};

fn brick(reg: &ShapeRegistry, name: &str, at: [i64; 3], yaw: u8) -> Brick {
    Brick {
        kind: BrickKind {
            shape: reg.by_name(name).unwrap(),
            colour: colour::METAL,
        },
        pos: I64Vec3::from_array(at),
        orient: Orientation::yaw(yaw),
        flags: Default::default(),
        state: 0,
    }
}

fn found(reg: &ShapeRegistry, bricks: &[Brick], hoses: &[Cable]) -> (Vec<Part>, Plumbing) {
    let mut world = World::new();
    for b in bricks {
        world.place(reg, *b).unwrap();
    }
    let mut all = Vec::new();
    let pos = SectionPos(IVec3::ZERO);
    if let Some(s) = world.section(pos) {
        let list = s.iter().map(|(_, b)| b);
        all = parts(reg, &Roles::new(reg), pos.origin(), list);
    }
    all.extend(cable_parts(hoses.iter().copied()));
    let shut = |i: usize| !matches!(all[i].role, Role::Plumb(Fixture::Valve { open: false }, _));
    let p = plumbing(&all, shut);
    (all, p)
}

#[test]
fn every_piece_is_as_big_as_its_shape_and_its_ports_are_on_its_sides() {
    let reg = ShapeRegistry::builtin();
    for (name, f) in all() {
        let shape = reg.get(reg.by_name(name).unwrap()).unwrap();
        assert_eq!(shape.bounds.size(), f.size(), "{name}");
        for p in f.ports() {
            let out = p.at + p.dir.vec();
            assert!(p.at.cmpge(IVec3::ZERO).all() && p.at.cmple(f.size()).all());
            assert!(out.cmplt(IVec3::ZERO).any() || out.cmpgt(f.size()).any());
        }
        assert_eq!(matches!(f, Fixture::Tank(_)), f.holds() > 0);
    }
}

#[test]
fn pipes_join_at_corners_and_tees_and_show_an_arm_there() {
    let reg = ShapeRegistry::builtin();
    // A tee: one in the middle, one to each side and one in front.
    let tee = [
        brick(&reg, "water_pipe_1x1", [100, 12, 100], 0),
        brick(&reg, "water_pipe_1x1", [110, 12, 100], 0),
        brick(&reg, "water_pipe_1x1", [90, 12, 100], 0),
        brick(&reg, "water_pipe_1x4", [100, 12, 110], 0),
    ];
    let (all, p) = found(&reg, &tee, &[]);
    assert_eq!(p.lines.len(), 1);
    assert_eq!(p.lines[0].pipes, 4);
    let arms = |at: I64Vec3| {
        let i = all.iter().position(|q| q.pos == at).unwrap();
        p.arms.iter().find(|a| a.0 == i).map_or(0, |a| a.1)
    };
    assert_eq!(arms(tee[0].pos), 1 | 1 << 1 | 1 << 8);
    assert_eq!(arms(tee[1].pos), 1 << 1);
    // A pipe a plate higher up isn't joined, one standing on it is.
    let apart = [
        brick(&reg, "water_pipe_1x1", [100, 12, 100], 0),
        brick(&reg, "water_pipe_1x1", [110, 16, 100], 0),
        brick(&reg, "water_pipe_1x1", [100, 20, 100], 0),
    ];
    assert_eq!(found(&reg, &apart, &[]).1.lines.len(), 2);
}

#[test]
fn pumps_and_shut_valves_part_lines_whichever_way_they_are_turned() {
    let reg = ShapeRegistry::builtin();
    for yaw in 0..4 {
        // Turned about the middle of a 3 × 3.
        let turned = |at: [i64; 3], size: IVec3| {
            let o = Orientation::yaw(yaw);
            let mid = IVec3::new(15, 0, 15);
            let from = IVec3::new(at[0] as i32, at[1] as i32, at[2] as i32);
            let b = UnitBox::new(from - mid, from + size - mid);
            (o.apply_box(b).min + mid + IVec3::new(200, 0, 200))
                .as_i64vec3()
                .to_array()
        };
        let put = |name: &str, at: [i64; 3]| {
            let size = fixture(name).unwrap().size();
            brick(&reg, name, turned(at, size), yaw)
        };
        for (middle, open, lines) in [
            ("water_pump", false, 2),
            ("water_valve_shut", false, 2),
            ("water_valve_open", true, 1),
        ] {
            let l = fixture(middle).unwrap().size().z as i64;
            let list = [
                put("water_pipe_1x1", [10, 12, -10]),
                put(middle, [10, 12, 0]),
                put("water_tank_2x2", [10, 12, l]),
            ];
            let (_, p) = found(&reg, &list, &[]);
            assert_eq!(p.lines.len(), lines, "{middle} turned {yaw}, open {open}");
            assert!(p.lines.iter().all(|l| l.openings.is_empty()));
            for pump in &p.pumps {
                assert_eq!(p.lines[pump.lines[0]].pipes, 1);
                assert_eq!(p.lines[pump.lines[1]].tanks.len(), 1);
            }
        }
    }
}

#[test]
fn a_hose_joins_what_it_is_plugged_into() {
    let reg = ShapeRegistry::builtin();
    let list = [
        brick(&reg, "water_mouth", [100, 12, 100], 0),
        brick(&reg, "water_tank_2x2", [300, 12, 300], 0),
    ];
    assert_eq!(found(&reg, &list, &[]).1.lines.len(), 2);
    let ends = list.map(|b| cable::exits_of(&reg, &b, CableKind::Hose).unwrap());
    let hose = cable::string(
        &ends[0],
        &ends[1],
        CableKind::Hose,
        colour::DARK_GREEN,
        |_, _, _, _| None,
    )
    .unwrap();
    let (_, p) = found(&reg, &list, &[hose]);
    assert_eq!(p.lines.len(), 1);
    assert_eq!((p.lines[0].tanks.len(), p.lines[0].openings.len()), (1, 1));
    assert_eq!(p.arms.len(), 1, "the mouth's arm goes out to the hose");
}

#[test]
fn what_nothing_is_joined_to_opens_on_the_water_there() {
    let reg = ShapeRegistry::builtin();
    let at = |name, yaw| {
        let (_, p) = found(&reg, &[brick(&reg, name, [100, 12, 100], yaw)], &[]);
        let all = p.lines.iter().flat_map(|l| &l.openings);
        let mut cells: Vec<_> = all.flat_map(|o| o.cells()).collect();
        cells.sort_unstable();
        cells
    };
    assert_eq!(at("water_mouth", 0), [(10, 3, 11), (10, 4, 11)]);
    assert_eq!(at("water_mouth", 2), [(10, 3, 9), (10, 4, 9)]);
    assert_eq!(at("water_mouth_down", 0), [(10, 2, 10)]);
    assert_eq!(
        at("water_pump", 0),
        [(10, 3, 9), (10, 3, 13), (10, 4, 9), (10, 4, 13)]
    );
    assert!(at("water_pipe_1x1", 0).is_empty(), "a pipe's end is shut");
}

#[test]
fn a_tank_looks_as_full_as_it_is() {
    let tank = Fixture::Tank(4);
    let water = UnitBox::new(IVec3::new(1, 8, 1), IVec3::new(39, 68, 39));
    let high = |amount| filled(water, tank_look(tank, amount).0).map_or(0, |b| b.size().y);
    assert_eq!(high(0), 0);
    assert_eq!(high(1), 1);
    assert_eq!(high(tank.holds() / 2), 30);
    assert_eq!(high(tank.holds()), 60);
    for units in 1..=60 {
        assert_eq!(high(tank.holds() * units / 60), units as i32);
    }
    for says in Says::ALL {
        let look = says.on(PartLook::default().active(true));
        assert_eq!(Says::of(look), says);
        assert_eq!(says.on(look), look);
    }
}
