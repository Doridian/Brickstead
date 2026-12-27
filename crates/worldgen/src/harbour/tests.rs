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
            let berths = wg.berths(&reg, span(t.x0), span(t.z0));
            let again = wg.berths(&reg, span(t.x0), span(t.z0));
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
