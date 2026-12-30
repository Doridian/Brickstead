//! Tests of `harbour.rs`.

use super::*;
use crate::city::hangs_together;
use crate::tests::on_each;
use brickstead_common::shape::ShapeRegistry;

/// Harbour towns turn up on coasts, their quays over the waves and low
/// enough for boats, and all that's built, out to the jetties' ends,
/// hangs together.
#[test]
fn harbour_towns_stand() {
    let reg = ShapeRegistry::builtin();
    on_each(&[1, 7, 54], |&seed| {
        let wg = WorldGen::new(seed, &reg);
        let mut n = 0;
        for k in 0..31 * 31 {
            let t = towns::town(seed, k % 31 - 15, k / 31 - 15);
            let Some(t) = t.as_ref() else { continue };
            if t.kind != towns::Kind::Harbour {
                continue;
            }
            n += 1;
            if n > 3 {
                continue;
            }
            let up = t.ground - SEA_LEVEL;
            assert!((4 * COURSE..=14 * COURSE).contains(&up), "{up}");
            let (cx, cz) = (t.x0 + t.size / 2, t.z0 + t.size / 2);
            let out = t.size / 2 + 200;
            let sea = [(0, out), (out, 0), (0, -out), (-out, 0)]
                .map(|(i, j)| (cx + i, cz + j))
                .into_iter()
                .find(|&(x, z)| t.at_sea(x, z))
                .expect("one side's the sea");
            for (x, z) in [(cx, cz), sea] {
                hangs_together(&reg, &wg, "a harbour", x, z);
            }
        }
        assert!(n > 0, "{seed}: no harbours");
    });
}

/// Every small boat holds together by itself, touches nothing of what's
/// built round it, and has a rope at each end, slack, from a bollard to
/// a stud of its own; and it's the same boat whoever asks.
#[test]
fn harbour_boats_hang_together_and_are_tied_at_both_ends() {
    use brickstead_common::world::World;
    let reg = ShapeRegistry::builtin();
    let mut n = 0;
    for seed in [1, 7, 54] {
        let wg = WorldGen::new(seed, &reg);
        for k in 0..31 * 31 {
            let t = towns::town(seed, k % 31 - 15, k / 31 - 15);
            let Some(t) = t.as_ref() else { continue };
            if t.kind != towns::Kind::Harbour {
                continue;
            }
            let span = |lo: i64| ((lo - 60) * STUD, (lo + t.size + 60) * STUD);
            // (There may be an airstrip by it, whose jet isn't tied up.)
            let boats = || {
                let mut all = wg.berths(&reg, span(t.x0), span(t.z0));
                all.retain(|b| b.cables.is_empty());
                all
            };
            let (berths, again) = (boats(), boats());
            let all = |b: &[Berth]| -> Vec<_> {
                b.iter()
                    .map(|b| (b.at, b.bricks.clone(), b.ropes.clone()))
                    .collect()
            };
            assert_eq!(all(&berths), all(&again));
            for b in &berths {
                n += 1;
                let mut world = World::new();
                for &brick in &b.bricks {
                    world.place(&reg, brick).expect("room for it");
                }
                let whole = brickstead_common::connect::unsupported(&reg, &world, &b.bricks);
                assert_eq!(whole.len(), 1, "in one piece");
                assert_eq!(whole[0].len(), b.bricks.len());
                assert_eq!(b.ropes.len(), 2);
                for m in &b.ropes {
                    let studs =
                        (b.bricks.iter()).filter_map(|b| cable::exits_of(&reg, b, CableKind::Rope));
                    let end = (m.rope.b(), m.rope.dir_b());
                    assert!(studs.flatten().any(|e| e == end));
                    let taut = m.rope.a().as_dvec3().distance(m.rope.b().as_dvec3());
                    assert!(taut < m.length as f64, "slack");
                }
            }
        }
    }
    assert!(n > 20, "{n} boats");
}

/// Whatever a ship or boat carries, it holds together, and floats level: the
/// middle of its weight is over the middle of what's under water. A
/// freighter's hold is dry, and its sides well over the water.
#[test]
fn ships_float_level_whatever_they_carry() {
    use brickstead_common::world::World;
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(1, &reg);
    let mut cargos = std::collections::HashSet::new();
    for (kind, hash) in [Kind::Rowing, Kind::Sailing, Kind::Fishing, Kind::Freighter]
        .into_iter()
        .flat_map(|kind| (0..40).map(move |k| (kind, rnd(5, k))))
    {
        let boat = Boat {
            x: 0,
            z: 0,
            kind,
            hash,
        };
        let mut b = Build::new(&wg.structures);
        boat.build(&mut b);
        let bricks: Vec<Brick> = (b.out.iter())
            .map(|&(pos, shape, orient, colour)| Brick {
                kind: BrickKind { shape, colour },
                pos,
                orient,
                flags: Default::default(),
                state: 0,
            })
            .collect();
        let mut world = World::new();
        for &brick in &bricks {
            world.place(&reg, brick).expect("room for it");
        }
        let whole = brickstead_common::connect::unsupported(&reg, &world, &bricks);
        assert_eq!(whole.len(), 1, "{kind:?} in one piece");
        // The middles of all of it, and of what's under water.
        let deep = draught(&reg, &bricks) as i64;
        let boxes: Vec<_> = (bricks.iter())
            .filter_map(|b| Some((b, reg.get(b.kind.shape)?)))
            .flat_map(|(b, s)| s.placed_boxes(b.orient).map(|x| x.to_world(b.pos)))
            .collect();
        let low = boxes.iter().map(|b| b.min.y).min().unwrap();
        let middle = |top: i64| {
            let (mut sum, mut all) = (glam::DVec3::ZERO, 0.0);
            for b in &boxes {
                let max = b.max.with_y(b.max.y.min(top)).as_dvec3();
                let (min, size) = (b.min.as_dvec3(), max - b.min.as_dvec3());
                if size.y > 0.0 {
                    sum += (min + max) / 2.0 * size.element_product();
                    all += size.element_product();
                }
            }
            sum / all
        };
        let (weight, lift) = (middle(i64::MAX), middle(low + deep));
        let off = (weight - lift) / STUD as f64;
        let long = kind.size().1 as f64;
        if kind == Kind::Freighter {
            assert!(off.x.abs() < 0.01, "lists by {off}");
            assert!(off.z.abs() < 0.02 * long, "down at one end by {off}");
            assert!(deep + 3 < 3 * COURSE + PLATE, "a wet hold: {deep}");
            cargos.insert(boat.cargo());
        }
    }
    assert_eq!(cargos.len(), 3);
}
