//! Tests of plans' files.

use std::collections::HashSet;

use super::*;
use crate::cable::CableKind;
use crate::colour::{BLUE, RED, YELLOW};
use crate::craft::ready;
use crate::orientation::Orientation;
use crate::power::Key;

/// A plan with something of everything: turned pieces, a setting, a cable.
fn small(reg: &ShapeRegistry) -> Plan {
    let piece = |name: &str, colour, turn, at: [i64; 3]| {
        let turn = Orientation::new(turn).unwrap();
        ready::piece(reg, name, colour, turn, I64Vec3::from_array(at))
    };
    let hubs = [
        piece("fiber_hub", RED, 0, [0, 4, 0]),
        piece("fiber_hub", RED, 0, [60, 4, 0]),
    ];
    let mut bricks = vec![
        piece("plate_2x8", BLUE, 1, [0, 0, 0]),
        piece("key_sensor", RED, 0, [30, 4, 0]),
        piece("slope_2x2", YELLOW, 2, [0, 8, 0]),
        piece("plate_1x1", colour::GLASS, 8, [90, 0, 0]),
    ];
    bricks[1].state = Key::SPACE.code();
    bricks.extend(hubs);
    let ends = hubs.map(|h| cable::exits_of(reg, &h, CableKind::Fiber).unwrap());
    let cable = Cable::new(ends[0][3], ends[1][2], CableKind::Fiber, colour::LIME);
    let mut plan = Plan::of(reg, "Small thing", false, &bricks, &[cable]);
    plan.bricks.sort_by_key(order);
    plan
}

use crate::cable;

fn order(b: &WireBrick) -> (i64, i64, i64, u16, u8) {
    (b.pos[1], b.pos[2], b.pos[0], b.shape, b.orient)
}

/// `body` as a file of version 1.
fn file(body: &[u8]) -> Vec<u8> {
    let packed = compress(body);
    let mut out = MAGIC.to_vec();
    out.extend(1u16.to_le_bytes());
    out.extend(crc32fast::hash(&packed).to_le_bytes());
    out.extend(packed);
    out
}

fn body(file: &[u8]) -> Vec<u8> {
    decompress_upto(&file[HEAD..], MAX_BODY).unwrap()
}

#[test]
fn a_plan_comes_back_from_its_file_as_it_was() {
    let reg = ShapeRegistry::builtin();
    let plan = small(&reg);
    assert_eq!(plan.cables.len(), 1);
    let (back, missing) = Plan::read(&plan.write(&reg), &reg).unwrap();
    assert_eq!(back, plan);
    assert!(missing.is_empty(), "{missing:?}");
    for (name, bricks, cables, _) in ready::vehicles(&reg, I64Vec3::ZERO) {
        let mut plan = Plan::of(&reg, name, true, &bricks, &cables);
        plan.bricks.sort_by_key(order);
        let (back, missing) = Plan::read(&plan.write(&reg), &reg).unwrap();
        assert_eq!(back, plan, "{name}");
        assert!(missing.is_empty(), "{name}: {missing:?}");
    }
}

/// A file as version 1 wrote it, kept as it was: whatever the form is by
/// now, it reads for good. (Never write it anew: add another beside it.)
#[test]
fn a_stored_file_of_version_1_still_reads() {
    let reg = ShapeRegistry::builtin();
    let kept = include_bytes!("tests/version-1.sbplan");
    let (back, missing) = Plan::read(kept, &reg).unwrap();
    assert_eq!(back, small(&reg));
    assert!(missing.is_empty(), "{missing:?}");
}

/// Writes a file for the test above to `$SUPERBRICK_PLAN_OUT`, for the day
/// there's another version.
#[test]
#[ignore = "only to make a file to keep"]
fn write_a_file_to_keep() {
    let reg = ShapeRegistry::builtin();
    let to = std::env::var("SUPERBRICK_PLAN_OUT").expect("where to");
    std::fs::write(to, small(&reg).write(&reg)).unwrap();
}

/// What's not known is left out, or grey, and told of; the rest is there.
#[test]
fn what_is_not_known_is_told_of_and_the_rest_comes_in() {
    let reg = ShapeRegistry::builtin();
    let plan = small(&reg);
    let swap = |body: &[u8], from: &str, to: &str| {
        assert_eq!(from.len(), to.len());
        let at = (body.windows(from.len())).position(|w| w == from.as_bytes());
        let at = at.unwrap_or_else(|| panic!("no {from}"));
        let mut body = body.to_vec();
        body[at..at + to.len()].copy_from_slice(to.as_bytes());
        body
    };
    let body = body(&plan.write(&reg));
    let strange = swap(&swap(&body, "slope_2x2", "sloop_2x2"), "blue", "bleu");
    let (back, missing) = Plan::read(&file(&strange), &reg).unwrap();
    assert_eq!(back.bricks.len(), plan.bricks.len() - 1);
    assert_eq!(missing.shapes, BTreeMap::from([("sloop_2x2".into(), 1)]));
    assert_eq!(missing.colours, BTreeMap::from([("bleu".into(), 1)]));
    assert_eq!((missing.pieces(), missing.say().len()), (1, 2));
    assert!(back.bricks.iter().any(|b| b.colour == INSTEAD.0));
    // A hub gone takes its cable with it.
    let strange = swap(&body, "fiber_hub", "fibre_hub");
    let (back, missing) = Plan::read(&file(&strange), &reg).unwrap();
    assert_eq!((back.cables.len(), missing.cables), (0, 1));
}

#[test]
fn a_renamed_colour_and_a_retired_shape_come_back_as_they_are_called_since() {
    let mut old = ShapeRegistry::builtin();
    let retired = crate::shape::BrickShape::cuboid("retired_sensor", 2, 1, 2);
    old.register(retired).unwrap();
    let up = Orientation::IDENTITY;
    let b = ready::piece(&old, "retired_sensor", RED, up, I64Vec3::ZERO);
    let written = Plan::of(&old, "old", false, &[b], &[]).write(&old);
    let reg = ShapeRegistry::builtin();
    let (back, missing) = Plan::read(&written, &reg).unwrap();
    assert!(missing.is_empty());
    assert_eq!(back.bricks[0].shape, reg.by_name("key_sensor").unwrap().0);
    assert_eq!(back.bricks[0].state, 7);
}

/// Bricks in one another, or that say they're nowhere, don't come in.
#[test]
fn bricks_in_one_another_are_left_out() {
    let reg = ShapeRegistry::builtin();
    let mut plan = small(&reg);
    let twice = plan.bricks[0];
    plan.bricks.push(twice);
    plan.bricks.push(WireBrick {
        pos: [3 * MAX_SIZE, 0, 0],
        ..twice
    });
    let (back, missing) = Plan::read(&plan.write(&reg), &reg).unwrap();
    assert_eq!(back.bricks.len(), plan.bricks.len() - 2);
    assert_eq!(missing.misplaced, 2);
}

/// Whatever's wrong with a file, it's refused, and nothing's made room for
/// that isn't in it.
#[test]
fn damaged_and_made_up_files_are_refused() {
    let reg = ShapeRegistry::builtin();
    let good = small(&reg).write(&reg);
    let read = |data: &[u8]| Plan::read(data, &reg).map(|_| ());
    assert_eq!(read(b""), Err(PlanError::NotOne));
    assert_eq!(read(b"PK\x03\x04 something else"), Err(PlanError::NotOne));
    assert_eq!(read(&vec![0; MAX_FILE + 1]), Err(PlanError::NotOne));
    for cut in 0..good.len() {
        assert!(read(&good[..cut]).is_err(), "cut at {cut}");
    }
    let mut newer = good.clone();
    newer[6] = 2;
    assert_eq!(read(&newer), Err(PlanError::Newer));
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(read(&bad), Err(PlanError::Damaged));

    // With a good checksum over nonsense: any byte of it changed.
    let body = body(&good);
    for i in 0..body.len() {
        for v in [0, 0x7f, 0x80, 0xff] {
            let mut b = body.clone();
            b[i] = v;
            let _ = read(&file(&b));
        }
    }
    // Lengths of things that aren't there.
    let huge = [0xff, 0xff, 0xff, 0xff, 0x0f];
    let mut b = vec![0, 0];
    b.extend(huge);
    assert_eq!(read(&file(&b)), Err(PlanError::Damaged));
    let mut b = vec![0, 0, 0, 0];
    b.extend(huge);
    assert_eq!(read(&file(&b)), Err(PlanError::TooBig));
    // More than there may be once it's unpacked.
    let bomb = file(&vec![0; MAX_BODY + 1]);
    assert!(bomb.len() < 10_000);
    assert_eq!(read(&bomb), Err(PlanError::Damaged));
    // Nothing at all.
    assert_eq!(read(&file(&[0; 7])), Err(PlanError::Empty));
}

#[test]
fn one_that_is_too_far_across_is_refused() {
    let reg = ShapeRegistry::builtin();
    let mut plan = small(&reg);
    plan.bricks[0].pos = [MAX_SIZE + 10, 0, 0];
    assert_eq!(Plan::read(&plan.write(&reg), &reg), Err(PlanError::TooBig));
}

/// Plans have colours by their names, so no two may share one.
#[test]
fn every_colour_has_a_name_of_its_own() {
    let names: HashSet<_> = colour::COLOURS.iter().map(|c| c.name).collect();
    assert_eq!(names.len(), colour::COLOURS.len());
}
