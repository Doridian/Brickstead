use super::*;
use crate::realms::tests::wg;
use brickstead_common::layer::{DEEP_FROM, DEEP_TO, STOREYS};

/// Every chimney of a wide square, by its cell.
fn some(wg: &WorldGen) -> Vec<Arc<Chimney>> {
    let cells = (-7..7).flat_map(|z| (-7..7).map(move |x| (x, z)));
    cells.map(|(x, z)| chimney(wg, x, z)).collect()
}

/// Their tops are strewn over all the heights there are: most low, some half
/// way, a few by the ground, and some of those run into a cave.
#[test]
fn chimneys_end_at_all_heights() {
    let (_, wg) = wg();
    let all = some(&wg);
    let count =
        |f: &dyn Fn(&Chimney) -> bool| all.iter().filter(|c| f(c)).count() * 100 / all.len();
    let thick = (FLOOR - HELL_TOP) as f64;
    let up = |c: &Chimney| c.all[c.trunk - 1].b.y - HELL_TOP as f64;
    let (low, high) = (
        count(&|c| up(c) < 0.18 * thick),
        count(&|c| up(c) > 0.6 * thick),
    );
    let caves = count(&|c| c.end == End::Cave);
    println!("{low}% low, {high}% high, {caves}% into caves");
    assert!((40..65).contains(&low), "{low}% end low");
    assert!((12..32).contains(&high), "{high}% end high");
    assert!((2..16).contains(&caves), "{caves}% end in caves");
}

#[test]
fn no_two_chimneys_are_alike() {
    let (_, wg) = wg();
    let all = some(&wg);
    let tops: std::collections::HashSet<u64> = (all.iter())
        .map(|c| c.all[c.trunk - 1].b.y.to_bits())
        .collect();
    assert_eq!(tops.len(), all.len());
}

/// Where they go on to, none comes out under the sky, and none runs into
/// water or lava.
#[test]
fn chimneys_stay_under_the_ground() {
    let (_, wg) = wg();
    for c in some(&wg) {
        for s in &c.all {
            let top = s.a.y.max(s.b.y) + 100.0;
            assert!(top < TOP_OF_ALL + 100.0, "{s:?}");
            if top > FLOOR as f64 {
                let p = s.a.max(s.b);
                let ground = wg.surface_height(p.x as i64, p.z as i64);
                assert!((ground as f64) > top + 60.0, "{s:?} under {ground}");
                let round = |v: f64| (v as i64 - 300, v as i64 + 300);
                for o in crate::underground::caves_in(&wg, round(p.x), round(p.z)) {
                    assert!(!o.is_filled() || !s.hollow().meets(&o, i64::MAX), "{s:?}");
                }
            }
        }
    }
}

/// Whoever falls down one falls from ledge to ledge: nowhere far enough at
/// once to die of (docs/survival.md: harmless to 410 units, deadly past
/// 2700).
#[test]
fn chimneys_have_ledges() {
    let (_, wg) = wg();
    let (mut falls, mut worst) = (Vec::new(), 0.0f64);
    for c in some(&wg).iter().step_by(5) {
        let hollows: Vec<Hollow> = c.all.iter().map(Stretch::hollow).collect();
        let open = |p: DVec3| p.y > HELL_TOP as f64 && hollows.iter().any(|h| h.contains(p));
        for (k, s) in c.all.iter().enumerate().skip(4) {
            let h = hash2(5, k as i64, 0);
            let across = way(h, 1) * pick(h, 2, 0.0, 0.5) * s.ra.min(s.rb);
            let p = s.a.lerp(s.b, pick(h, 3, 0.2, 0.9)) + DVec3::new(across.x, 0.0, across.y);
            let mut q = p;
            while open(q) {
                q.y -= 10.0;
            }
            falls.push(p.y - q.y);
            worst = worst.max(p.y - q.y);
        }
    }
    falls.sort_by(f64::total_cmp);
    let of = |k: usize| falls[falls.len() * k / 100];
    println!(
        "falls: median {}, 90% {}, 99% {}, worst {worst}",
        of(50),
        of(90),
        of(99)
    );
    assert!(of(90) < 420.0 && worst < 1100.0);
}

/// All of a storey's sections that aren't said to show are rock without a
/// gap, but for a pocket shut in; and what's laid fits together, across
/// storeys, the ground and hell too.
#[test]
fn what_is_not_shown_is_solid() {
    let (reg, wg) = wg();
    let shaft = chimney(&wg, 0, 0).all[3].a;
    let at = SectionPos::containing(shaft.as_i64vec3()).0;
    let mut solid = 0;
    let mut open = 0;
    // By hell, half way and by the ground; and where one goes through.
    let stretches = some(&wg);
    let through = |y: i32| {
        (stretches.iter().flat_map(|c| &c.all))
            .map(|s| SectionPos::containing(s.a.as_i64vec3()).0)
            .find(|p| p.y == y)
            .expect("one that high")
    };
    let heights = [DEEP_FROM, (DEEP_FROM + DEEP_TO) / 2, DEEP_TO - 1];
    let places = (heights.iter().map(|&y| IVec3::new(at.x + 1, y, at.z + 1)))
        .chain(heights.iter().map(|&y| through(y)));
    for middle in places {
        let (at, first) = (middle - IVec3::new(1, 0, 1), middle.y - 1);
        let mut world = brickstead_common::world::World::new();
        for (dx, dy, dz) in (0..27).map(|k| (k % 3, k / 3 % 3, k / 9)) {
            let pos = SectionPos(IVec3::new(at.x + dx, first + dy, at.z + dz));
            for (_, b) in wg.generate(&reg, pos).iter() {
                let brick = brickstead_common::world::Brick {
                    kind: b.kind,
                    pos: pos.origin() + b.pos.get().as_i64vec3(),
                    orient: b.orient,
                    flags: b.flags,
                    state: b.state,
                };
                world.place(&reg, brick).expect("fits");
            }
        }
        // (The middle one has all its neighbours.)
        let pos = SectionPos(IVec3::new(at.x + 1, first + 1, at.z + 1));
        let layer = Layer::of(pos.0.y);
        if !layer.is_deep() {
            continue;
        }
        let shown = wg.deep_shown(layer, pos.0.x, pos.0.z) >> (pos.0.y - layer.span().0) & 1 != 0;
        let pocket = pocket(wg.seed, pos.origin());
        let mut volume = 0;
        let whole = brickstead_common::lattice::WorldBox {
            min: pos.origin(),
            max: pos.origin() + SIZE,
        };
        world.query(&reg, whole, |_, b| {
            for x in reg.get(b.kind.shape).unwrap().placed_boxes(b.orient) {
                let x = x.to_world(b.pos);
                let size = x.max.min(whole.max) - x.min.max(whole.min);
                volume += size.max(I64Vec3::ZERO).element_product();
            }
        });
        if shown {
            open += 1;
        } else {
            solid += 1;
            assert!(
                volume == SIZE * SIZE * SIZE || pocket.is_some(),
                "{pos:?}: {volume}"
            );
        }
    }
    println!("{solid} solid, {open} open");
    assert!(solid > 0 && open > 0);
}

/// Hardly any of it is sent to anybody.
#[test]
fn hardly_any_of_it_shows() {
    let (_, wg) = wg();
    let mut by_storey = [0; STOREYS];
    const COUNT: i32 = 400;
    for k in 0..COUNT {
        let (x, z) = (k * 7 % 83 - 40, k * 11 % 89 - 44);
        for (s, n) in by_storey.iter_mut().enumerate() {
            *n += wg.deep_shown(Layer::Deep(s as u8), x, z).count_ones();
        }
    }
    let share = by_storey.map(|n| n as f64 * 100.0 / (4 * COUNT) as f64);
    println!("% shown, from hell up: {share:.1?}");
    assert!(share.iter().sum::<f64>() / (STOREYS as f64) < 12.0);
}

/// How long somebody digs, along a level tunnel in the upper deep, before the
/// first sign of one: some hours, at 4200 units an hour (docs/survival.md).
/// And how many going down from the ground to hell by a stair meet one.
#[test]
fn a_digger_meets_one_now_and_then() {
    const AN_HOUR: f64 = 4200.0;
    const STEP: f64 = 80.0;
    let (_, wg) = wg();
    let near = |p: DVec3| {
        let reach = I64Vec3::splat(500);
        let at = p.as_i64vec3();
        (chimney::stretches(&wg, at - reach, at + reach).iter())
            .map(|s| s.off(p))
            .fold(f64::MAX, f64::min)
    };
    for y in [-5000.0, -8000.0, -12_000.0] {
        // To where it's warm, and to where the rock's red.
        let (mut warm, mut red) = (Vec::new(), Vec::new());
        for k in 0..90u64 {
            let d = way(k, 1);
            let from = DVec3::new(pick(k, 2, -4e4, 4e4), y, pick(k, 3, -4e4, 4e4));
            let mut tunnel = (0..500)
                .map(|i| i as f64 * STEP)
                .map(|along| {
                    (
                        along / AN_HOUR,
                        near(from + DVec3::new(d.x, 0.0, d.y) * along),
                    )
                })
                // (Whoever starts in the warm hasn't found it.)
                .skip_while(|s| s.1 < warmth(y));
            let mut until = |off: f64| tunnel.find(|s| s.1 < off).map_or(f64::MAX, |s| s.0);
            warm.push(until(warmth(y)));
            red.push(if warm[k as usize] == f64::MAX {
                f64::MAX
            } else {
                until(0.55 * warmth(y))
            });
        }
        warm.sort_by(f64::total_cmp);
        red.sort_by(f64::total_cmp);
        let half = warm.len() / 2;
        println!(
            "at {y}: half see warmth in {:.1} h, red rock in {:.1} h %",
            warm[half], red[half]
        );
        assert!((1.5..3.5).contains(&warm[half]), "{} h", warm[half]);
    }
    let (mut warm, mut into) = (0, 0);
    for k in 0..100u64 {
        let d = way(k, 1) * 0.7;
        let mut p = DVec3::new(pick(k, 2, -2e4, 2e4), FLOOR as f64, pick(k, 3, -2e4, 2e4));
        let mut least = f64::MAX;
        let mut warmed = false;
        while p.y > HELL_TOP as f64 {
            let off = near(p);
            least = least.min(off);
            warmed |= off < warmth(p.y);
            p += DVec3::new(d.x, -0.7, d.y) * STEP;
        }
        warm += warmed as i32;
        into += (least < 12.0) as i32;
    }
    println!("of stairs down to hell, {warm}% pass one's warmth, {into}% run into one");
    assert!(warm > 50 && into > 10);
}

/// Pockets are shut in: nothing of one comes near its section's sides.
#[test]
fn pockets_keep_to_their_sections() {
    let mut found = 0;
    for k in 0..2000 {
        let origin = I64Vec3::new(k * SIZE, -20_480, -k * SIZE);
        let Some(p) = pocket(7, origin) else { continue };
        found += 1;
        let h = p.at.hollow();
        let (lo, hi) = (origin.as_dvec3(), (origin + SIZE).as_dvec3());
        assert!(
            h.lo.cmpgt(lo + 90.0).all() && h.hi.cmplt(hi - 90.0).all(),
            "{p:?}"
        );
    }
    assert!((400..640).contains(&found), "{found}");
}
