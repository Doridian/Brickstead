use std::collections::VecDeque;

use brickstead_common::connect::joints;
use brickstead_common::power::flipped;
use brickstead_common::section::BrickFlags;
use brickstead_common::shape::{DOORS, ShapeRegistry};
use brickstead_common::world::{Brick, World};

use super::works::READY;
use super::*;
use crate::tests::on_each;

/// The first castles there are, up to `n` of each size.
fn castles(n: usize) -> Vec<(u64, Town)> {
    let mut found: [Vec<(u64, Town)>; 4] = Default::default();
    for seed in 1..400 {
        for (tx, tz) in (-9..9).flat_map(|z| (-9..9).map(move |x| (x, z))) {
            let t = town(seed, tx, tz);
            let Some(t) = t.as_ref().as_ref().filter(|t| t.kind == Kind::Castle) else {
                continue;
            };
            let k = SIZES
                .iter()
                .position(|&s| s * STUD == t.size)
                .expect("a size");
            if found[k].len() < n {
                found[k].push((seed, t.clone()));
            }
        }
        if found.iter().all(|f| f.len() == n) {
            break;
        }
    }
    let all: Vec<_> = found.into_iter().flatten().collect();
    assert_eq!(all.len(), 4 * n, "some of each size");
    all
}

/// What's in the way over each stud, in plates from four courses under the
/// ground on.
struct Solid {
    w: i64,
    cells: Vec<[u128; 3]>,
}

const UNDER: i64 = 16;
/// How high somebody is, and what they step up, in plates.
const TALL: i64 = 14;
const STEP: i64 = 3;

impl Solid {
    fn of(reg: &ShapeRegistry, c: &Castle, b: &Works) -> Self {
        let mut s = Self {
            w: c.w,
            cells: vec![[0; 3]; (c.w * c.w) as usize],
        };
        for x in 0..c.w {
            for z in 0..c.w {
                let up = match (&c.moat, &c.raised) {
                    (Some(m), _) if m.has(x, z) => -12,
                    (_, Some((m, up))) if m.has(x, z) => up * 3,
                    _ => 0,
                };
                s.fill((x, z), (-UNDER, up));
            }
        }
        for &(p, shape, o, _) in &b.b.out {
            let shape = reg.get(shape).unwrap();
            if shape.is_soft() || shape.name == TORCH || shape.name == TORCH_ON_WALL {
                continue;
            }
            for (k, b) in shape.placed_boxes(o).enumerate() {
                // (Doors can be opened: only what's round them stays.)
                if DOORS.contains(&&*shape.name) && k >= 4 {
                    continue;
                }
                let (lo, hi) = (p + b.min.as_i64vec3(), p + b.max.as_i64vec3());
                // (Nor is a door's frame in the way of somebody narrower.)
                if DOORS.contains(&&*shape.name) && hi.y - lo.y > COURSE {
                    continue;
                }
                let up = |v: i64, by: i64| (v + by - 1).div_euclid(by);
                for z in lo.z.div_euclid(STUD)..up(hi.z, STUD) {
                    for x in lo.x.div_euclid(STUD)..up(hi.x, STUD) {
                        s.fill((x, z), (lo.y.div_euclid(PLATE), up(hi.y, PLATE)));
                    }
                }
            }
        }
        s
    }

    fn fill(&mut self, (x, z): (i64, i64), (lo, hi): (i64, i64)) {
        if (0..self.w).contains(&x) && (0..self.w).contains(&z) {
            for y in lo + UNDER..hi + UNDER {
                self.cells[(z * self.w + x) as usize][(y / 128) as usize] |= 1 << (y % 128);
            }
        }
    }

    fn has(&self, (x, z): (i64, i64), y: i64) -> bool {
        let y = y + UNDER;
        y < 0 || self.cells[(z * self.w + x) as usize][(y / 128) as usize] >> (y % 128) & 1 == 1
    }

    fn free(&self, at: (i64, i64), (lo, hi): (i64, i64)) -> bool {
        (lo..hi).all(|y| !self.has(at, y))
    }

    /// Everywhere one can walk to from `from`, but for what's `barred`.
    fn walk(
        &self,
        from: &[(i64, i64)],
        barred: impl Fn(i64, i64) -> bool,
    ) -> std::collections::HashSet<(i64, i64, i64)> {
        let mut been: std::collections::HashSet<_> = from.iter().map(|&(x, z)| (x, z, 2)).collect();
        let mut next: VecDeque<_> = been.iter().copied().collect();
        while let Some((x, z, y)) = next.pop_front() {
            for (dx, dz) in mask::SIDES {
                let p = (x + dx, z + dz);
                let inside = (0..self.w).contains(&p.0) && (0..self.w).contains(&p.1);
                if !inside || barred(p.0, p.1) {
                    continue;
                }
                let to = (y - 9..=y + STEP).rev().find(|&to| {
                    self.has(p, to - 1)
                        && self.free(p, (to, to.max(y) + TALL))
                        && self.free((x, z), (y, to.max(y) + TALL))
                });
                if let Some(to) = to
                    && been.insert((p.0, p.1, to))
                {
                    next.push_back((p.0, p.1, to));
                }
            }
        }
        been
    }
}

/// Whether it's a house one can go into, with walls and a roof.
fn is_building(what: lots::What) -> bool {
    what <= lots::What::House && !matches!(what, lots::What::Stairs(_))
}

/// The doors among `bricks` that something's in the way of: the server opens
/// none that would swing into anything.
fn stuck(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<String> {
    let mut world = World::new();
    for b in bricks {
        // (What overlaps is said elsewhere.)
        let _ = world.place(reg, *b);
    }
    let name = |b: &Brick| &reg.get(b.kind.shape).unwrap().name;
    let mut out = Vec::new();
    for door in bricks.iter().filter(|b| *name(b) == DOORS[0]) {
        let open = flipped(reg, door).expect("a door opens");
        let mut way = world.overlapping(reg, &open);
        way.retain(|b| b != door);
        if let Some(b) = way.first() {
            let at = (door.pos / STUD).to_array();
            out.push(format!("a door at {at:?} can't open for {}", name(b)));
        }
    }
    out
}

/// What's wrong with a castle, if anything.
fn wrong(reg: &ShapeRegistry, seed: u64, t: &Town) -> Vec<String> {
    let wg = WorldGen::new(seed, reg);
    let c = planned(seed, t);
    let b = c.build_apart(&wg.structures);
    let mut bad = Vec::new();
    let mut say = |what: String| bad.push(what);
    // (Under a tower's eaves there may be a bit less of a house's roof.)
    let refused = b
        .refused
        .iter()
        .filter(|r| r.0 != READY || r.1.1 < 12 * COURSE);
    for (name, at) in refused.take(6) {
        say(format!(
            "no room for {name} at {at:?} ({} in all)",
            b.refused.len()
        ));
    }
    // Everything holds on to the ground.
    let bricks: Vec<Brick> = (b.b.out.iter())
        .map(|&(pos, shape, orient, colour)| Brick {
            kind: brickstead_common::shape::BrickKind { shape, colour },
            pos,
            orient,
            flags: BrickFlags::default(),
            state: 0,
        })
        .collect();
    bad.extend(stuck(reg, &bricks));
    let mut say = |what: String| bad.push(what);
    let mut joined = vec![Vec::new(); bricks.len()];
    for (i, k, _) in joints(reg, &bricks) {
        joined[i].push(k);
        joined[k].push(i);
    }
    let grounded = |p: I64Vec3| {
        let up = c
            .raised
            .as_ref()
            .filter(|r| r.0.has(p.x / STUD, p.z / STUD));
        p.y == up.map_or(0, |r| r.1 * COURSE)
    };
    let mut held: Vec<bool> = bricks.iter().map(|b| grounded(b.pos)).collect();
    let mut next: Vec<usize> = (0..held.len()).filter(|&k| held[k]).collect();
    while let Some(k) = next.pop() {
        for &n in &joined[k] {
            if !std::mem::replace(&mut held[n], true) {
                next.push(n);
            }
        }
    }
    let loose: Vec<_> = (bricks.iter().zip(&held))
        .filter(|b| !b.1)
        .map(|b| b.0)
        .collect();
    for b in loose.iter().take(5) {
        let name = &reg.get(b.kind.shape).unwrap().name;
        let at = (b.pos.x / STUD, b.pos.y, b.pos.z / STUD);
        say(format!("loose: {name} at {at:?} ({} in all)", loose.len()));
    }
    if c.ruin {
        return bad;
    }
    // One can walk to everywhere from outside, and only through the gates.
    let solid = Solid::of(reg, &c, &b);
    // (A bridge may go right up to its edge.)
    let bridged = |x: i64| {
        c.bridges
            .iter()
            .any(|&(((a, z), (w, _)), _)| z == 0 && x >= a && x < a + w)
    };
    let edge = (0..c.w).filter(|&x| c.paths.has(x, 0) || bridged(x));
    let edge: Vec<_> = edge.map(|x| (x, 0)).collect();
    if edge.is_empty() {
        say("no road to the front".into());
    }
    let been = solid.walk(&edge, |_, _| false);
    let on = |x: i64, z: i64, y: i64| (0..4).any(|k| been.contains(&(x, z, y * 3 + k)));
    for (k, t) in c.towers.iter().enumerate() {
        let what = if t.keep { "keep" } else { "tower" };
        if t.openings.is_empty() {
            say(format!("{what} {k} at {:?} has no doors", t.at));
            continue;
        }
        if t.keep && t.stairs.is_none() {
            say("the keep has no stairs".into());
        }
        let up = if t.stairs.is_some() { t.lifts.len() } else { 1 };
        for f in 0..up {
            let y = t.floor_at(f);
            if !t.inside().iter().any(|(x, z)| on(x, z, y)) {
                say(format!(
                    "no way to floor {f} of {what} {k} at {:?} {:?}",
                    t.at, t.stairs
                ));
            }
        }
        if t.stairs.is_some() && t.roof == tower::Roof::Open {
            let y = t.floor_at(t.lifts.len());
            if !t.inside().iter().any(|(x, z)| on(x, z, y)) {
                say(format!("no way out on top of {what} {k} at {:?}", t.at));
            }
        }
    }
    for l in &c.lots {
        let ((x, z), (w, d)) = l.rect();
        let inside = if is_building(l.what) { 2 } else { 0 };
        let mut all = (x + inside..x + w - inside)
            .flat_map(|x| (z + inside..z + d - inside).map(move |z| (x, z)));
        let doored = l.what.door((l.at.w, l.at.d)).is_some();
        if doored && !all.any(|(x, z)| on(x, z, l.level) || on(x, z, l.level + 1)) {
            say(format!(
                "no way into {:?} at {:?} turned {}",
                l.what,
                (x, z),
                l.at.turn
            ));
        }
    }
    for (k, w) in c.curtains.iter().enumerate() {
        let walk = c.curtains[k].walk();
        let mut top = walk.clone();
        for t in &c.towers {
            top = top.without(&t.mask());
        }
        let (all, got) = (
            top.iter().count(),
            top.iter().filter(|&(x, z)| on(x, z, w.top)).count(),
        );
        if got * 100 < all * 85 {
            let stairs = c
                .lots
                .iter()
                .filter(|l| matches!(l.what, lots::What::Stairs(_)));
            let climbing = c.towers.iter().filter(|t| !t.keep && t.stairs.is_some());
            say(format!(
                "only {got} of {all} studs of wall {k} can be walked on ({} stairs, {} of {} towers)",
                stairs.count(),
                climbing.count(),
                c.towers.len() - 1,
            ));
        }
    }
    let gates = |x: i64, z: i64| {
        c.gates.iter().any(|g| {
            let ((a, b), (w, d)) = g.block();
            g.base == 0 && (a..a + w).contains(&x) && (b..b + d).contains(&z)
        })
    };
    let ward = c.curtains[0].ward();
    if let Some(p) = solid.walk(&edge, gates).iter().find(|p| ward.has(p.0, p.1)) {
        say(format!("a way in that's no gate, at {p:?}"));
    }
    bad
}

/// Everything in a castle has its own place and is held up, every door,
/// floor and tower can be walked to from the road, and nobody gets in but
/// through the gates.
#[test]
fn castles_stand_and_can_be_walked_through() {
    let reg = ShapeRegistry::builtin();
    // (CASTLES=60 looks at ten times as many.)
    let all = castles(std::env::var("CASTLES").map_or(6, |n| n.parse().unwrap()));
    let found = on_each(&all, |(seed, t)| wrong(&reg, *seed, t));
    let mut bad = 0;
    for ((seed, t), what) in all.iter().zip(&found) {
        if !what.is_empty() {
            let c = planned(*seed, t);
            eprintln!(
                "castle of {} studs, seed {seed} at ({}, {}), {:?} {}:\n  {}",
                c.w,
                t.x0,
                t.z0,
                c.towers[0].form,
                if c.ruin { "ruined" } else { "" },
                what.join("\n  ")
            );
            bad += 1;
        }
    }
    assert_eq!(bad, 0, "of {}", all.len());
}

/// Every road that comes up to a castle goes on, paved or over a bridge, to a
/// gate and through it, also where it doesn't come up right at the gate.
#[test]
fn roads_lead_on_through_the_gates() {
    let (mut met, mut aside) = (0, 0);
    for (seed, t) in castles(10) {
        let c = planned(seed, &t);
        let covers = |&((x, z), (w, d)): &((i64, i64), (i64, i64)), p: (i64, i64)| {
            (x..x + w).contains(&p.0) && (z..z + d).contains(&p.1)
        };
        let way = |p: (i64, i64)| {
            c.paths.has(p.0, p.1)
                || c.bridges.iter().any(|b| covers(&b.0, p))
                || c.gates.iter().any(|g| covers(&g.block(), p))
        };
        let ward = c.curtains[0].ward();
        for (side, at) in crate::roads::arrivals(seed, &t) {
            let (a, last) = (at / STUD, |v: i64| (v + t.size) / STUD - 1);
            let (x, z) = match side {
                0 => (a, t.z0 / STUD),
                1 => (a, last(t.z0)),
                2 => (t.x0 / STUD, a),
                _ => (last(t.x0), a),
            };
            let from = c.frame.find(x, z);
            let (mut been, mut next) = (std::collections::HashSet::new(), vec![from]);
            while let Some(p) = next.pop() {
                if way(p) && been.insert(p) {
                    next.extend(mask::SIDES.map(|(i, j)| (p.0 + i, p.1 + j)));
                }
            }
            assert!(
                been.iter().any(|&(x, z)| ward.has(x, z)),
                "castle of {} at ({}, {}), seed {seed}: the road at side {side}, {at}, ends",
                c.w,
                t.x0,
                t.z0
            );
            met += 1;
            let middle = if side < 2 { t.x0 } else { t.z0 } + t.size / 2;
            aside += ((at - middle).abs() > 3 * STUD) as i32;
        }
    }
    assert!(met > 30 && aside > 0, "{met} roads, {aside} not at a gate");
}

/// Not a test: where there are castles, to go and look at (their middle).
#[test]
#[ignore]
fn where_castles_are() {
    let seed = std::env::var("BRICKSTEAD_SEED").map_or(1, |s| s.parse().unwrap());
    let reg = ShapeRegistry::builtin();
    let wg = WorldGen::new(seed, &reg);
    for (tx, tz) in (-14..14).flat_map(|z| (-14..14).map(move |x| (x, z))) {
        let t = town(seed, tx, tz);
        let Some(t) = t.as_ref().as_ref().filter(|t| t.kind == Kind::Castle) else {
            continue;
        };
        let roads = crate::roads::arrivals(seed, t);
        let start = std::time::Instant::now();
        let c = Castle::plan(seed, t, &roads);
        let planned = start.elapsed();
        let bricks = c.build(&wg.structures).b.out.len();
        let built = start.elapsed() - planned;
        let moat = c.moat.as_ref().map_or("", |_| ", with a moat");
        eprintln!(
            "{} studs at {},{},{}, front {}{}{moat}, {bricks} bricks in {planned:.1?} and {built:.1?}",
            c.w,
            t.x0 + t.size / 2,
            t.ground,
            t.z0 + t.size / 2,
            c.frame.turn,
            if c.ruin { ", ruined" } else { "" },
        );
        if std::env::var("CASTLE").is_ok_and(|x| x == (t.x0 + t.size / 2).to_string()) {
            tell(&c);
        }
    }
}

/// Where what's in a castle is, in the world.
fn tell(c: &Castle) {
    let at = |((x, z), (w, d)): ((i64, i64), (i64, i64)), y: i64| {
        let (p, q) = (c.frame.place(x, z), c.frame.place(x + w - 1, z + d - 1));
        let y = c.ground + y * COURSE;
        ((p.0 + q.0 + 1) * STUD / 2, y, (p.1 + q.1 + 1) * STUD / 2)
    };
    for t in &c.towers {
        let what = if t.keep { "keep" } else { "tower" };
        let floors: Vec<_> = (0..=t.lifts.len())
            .map(|f| at((t.at, t.size), t.floor_at(f)))
            .collect();
        eprintln!("  {what} {:?} {:?} {:?} {floors:?}", t.size, t.form, t.roof);
    }
    for l in &c.lots {
        eprintln!(
            "  {:?} {:?}, front {}",
            l.what,
            at(l.rect(), l.level),
            (l.at.turn + c.frame.turn) % 4
        );
    }
}
