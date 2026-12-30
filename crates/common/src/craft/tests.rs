//! Tests of `craft`.

use super::*;

/// Every ready vehicle is sound as it stands and turned any way, and goes
/// where it's set.
#[test]
fn ready_vehicles_hold_together_however_they_are_set_down() {
    let reg = ShapeRegistry::builtin();
    for (name, bricks, cables, _) in ready::vehicles(&reg, I64Vec3::new(3000, 40, -70)) {
        let craft = Craft::new(&bricks, &cables);
        assert!(craft.sound(&reg).is_some(), "{name}");
        for turn in (0..4).map(Orientation::yaw) {
            let at = DVec3::new(-12_345.0, 800.0, 77.0);
            let there = craft.set_at(&reg, at, turn).unwrap();
            let (bricks, strung) = there.sound(&reg).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(strung.len(), cables.len());
            let b = around(&reg, &bricks).unwrap();
            let foot = ((b.min + b.max) / 2).with_y(b.min.y).as_dvec3();
            assert!(foot.distance(at) < 16.0, "{name}: {foot}");
        }
    }
}

/// They're listed under their own names.
#[test]
fn ready_vehicles_are_called_what_they_are() {
    let reg = ShapeRegistry::builtin();
    let all = ready::vehicles(&reg, I64Vec3::ZERO);
    let names: Vec<_> = all.iter().map(|v| v.0).collect();
    assert_eq!(names, ready::NAMES);
    assert!(ready::SHOWN.iter().all(|s| reg.by_name(s).is_some()));
}

/// What's joined to one brick of it is all of it, cables too, without the
/// ground it stands on.
#[test]
fn a_vehicle_is_copied_out_of_the_world_whole() {
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, seat) = ready::vehicles(&reg, I64Vec3::ZERO).swap_remove(0);
    let mut world = World::new();
    let ground = ready::piece(
        &reg,
        "plate_8x8",
        crate::colour::GREEN,
        Orientation::IDENTITY,
        I64Vec3::new(0, -4, 0),
    );
    let flags = BrickFlags::NATURAL;
    world.place(&reg, Brick { flags, ..ground }).unwrap();
    for &b in &bricks {
        world.place(&reg, b).unwrap();
    }
    for c in &cables {
        world.add_cable(c).unwrap();
    }
    let copy = Craft::joined(&reg, &world, seat).unwrap();
    assert_eq!(copy.bricks.len(), bricks.len());
    assert_eq!(copy.cables.len(), cables.len());
}

/// Nothing a player makes up gets by: bricks in one another or apart,
/// ones there are none of, and cables from nowhere.
#[test]
fn what_is_made_up_is_not_sound() {
    let reg = ShapeRegistry::builtin();
    let (_, bricks, cables, _) = ready::vehicles(&reg, I64Vec3::ZERO).swap_remove(1);
    let craft = Craft::new(&bricks, &cables);
    let with = |f: &dyn Fn(&mut Craft)| {
        let mut c = craft.clone();
        f(&mut c);
        c.sound(&reg).is_some()
    };
    assert!(with(&|_| {}));
    assert!(!with(&|c| c.bricks.push(c.bricks[0])), "twice there");
    assert!(!with(&|c| c.bricks[0].pos[1] += 1200), "apart");
    assert!(!with(&|c| c.bricks[0].pos[0] = i64::MAX), "nowhere");
    assert!(!with(&|c| c.bricks[0].shape = u16::MAX), "no such shape");
    assert!(!with(&|c| c.bricks[0].orient = 200), "no such turn");
    assert!(!with(&|c| c.bricks.clear()), "nothing");
    let off = |c: &mut Craft| c.cables[0] = c.cables[0].moved(|p| p + I64Vec3::X, |d| d);
    assert!(!with(&off), "a cable from nowhere");
}

/// They're lamps shut in by ordinary bricks, and light the way they go.
#[test]
fn a_hovercraft_and_a_buggy_have_headlamps_that_shine_ahead() {
    let reg = ShapeRegistry::builtin();
    for (name, bricks, ..) in ready::vehicles(&reg, I64Vec3::ZERO).into_iter().take(2) {
        let mut world = crate::world::World::new();
        for b in &bricks {
            world.place(&reg, *b).unwrap();
        }
        let lamps = bricks
            .iter()
            .filter(|b| b.kind.colour == crate::colour::LAMP);
        let ways: Vec<_> = lamps
            .map(|l| crate::beam::thrown(&reg, &world, l).map(|b| b.0.along))
            .collect();
        assert_eq!(ways, [Some([0.0, 0.0, -1.0]); 2], "{name}");
    }
}

/// L turns them on, and pressed again off; let go, they stay as they are, in
/// or out of it.
#[test]
fn a_key_turns_the_headlamps_on_and_off() {
    use crate::power::{Input, Key};
    let reg = ShapeRegistry::builtin();
    for (name, bricks, cables, _) in ready::vehicles(&reg, I64Vec3::ZERO).into_iter().take(2) {
        let full = bricks.iter().map(|b| (b.pos, 1.0)).collect();
        let mut m = crate::machine::Machine::new(&reg, &bricks, &cables, &full);
        let key = Input::keys(Key::L.bit());
        let press = |m: &mut crate::machine::Machine, steps| {
            for input in [key, Input::default()] {
                for _ in 0..steps {
                    m.step(&input, 0.0);
                }
            }
            m.lamps().len()
        };
        assert_eq!(m.lamps().len(), 0, "{name}");
        // (However long it's held.)
        for (steps, lit) in [(1, 2), (9, 0), (4, 2)] {
            // (A tap goes through the gates after the key's let go.)
            press(&mut m, steps);
            (0..4).for_each(|_| _ = m.step(&Input::default(), 0.0));
            assert_eq!(m.lamps().len(), lit, "{name}");
        }
        m.crew(false);
        assert!(m.rest(0.5, 0.5), "{name}: its logic is at rest");
        assert_eq!(m.lamps().len(), 2, "{name}");
        let left = m.fills().iter().map(|f| f.1).fold(1.0, f32::min);
        assert!(left < 0.9, "{name}: {left}");
        assert_eq!(press(&mut m, 5), 0, "{name}: off again, boarded or not");
    }
}
