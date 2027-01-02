//! Which studs of a build give way under its own weight: each piece a rigid
//! body, each stud a spring that gives a little, and all of it at rest (as
//! StableLego has it, arxiv.org/abs/2402.10711, but solved by conjugate
//! gradients, from a good guess (`springs.rs`), rather than as a program of
//! constraints). Forces share
//! themselves out as in the real thing: a beam held at both ends bears more
//! than one that juts out, and two layers more than one.

use glam::DVec3;

mod springs;
use springs::{MOST_PAIRS, Springs};

/// How far from its middle a stud holds (units).
const ROUND: f64 = 5.0;
/// Good enough: what's left over, as a part of all there is to bear.
const CLOSE: f64 = 1e-3;
/// Steps at most; what isn't worked out by then holds.
const MOST_STEPS: usize = 5_000;
/// Of the studs that bear too much, those give way at once that bear at least
/// this much of what the worst does.
const WORST: f64 = 0.95;
/// How often some give way before the rest is left standing.
const MOST_ROUNDS: usize = 40;

pub struct Piece {
    /// Its middle, in units from anywhere.
    pub at: DVec3,
    /// What it weighs, in 2 × 4 bricks.
    pub weight: f64,
    /// It stands on its own: the land, or too far off to matter.
    pub fixed: bool,
}

/// A stud of piece `a` in piece `b`.
pub struct Stud {
    pub a: usize,
    pub b: usize,
    pub at: DVec3,
    /// From `a` into `b`.
    pub way: DVec3,
    /// How many studs it's as good as.
    pub good: f64,
}

/// A shift and a turn, or a force and a torque.
type Six = [DVec3; 2];

/// How stud `s` is strained with the pieces moved by `x`.
fn strained(pieces: &[Piece], s: &Stud, x: &[Six]) -> Six {
    let moved = |i: usize| x[i][0] + x[i][1].cross(s.at - pieces[i].at);
    [
        (moved(s.b) - moved(s.a)) * s.good,
        (x[s.b][1] - x[s.a][1]) * (s.good * ROUND * ROUND),
    ]
}

/// How far each piece gives, till its studs bear it; none if that can't be
/// worked out. It starts from `x`. How many rounds that took.
fn settle(
    pieces: &[Piece],
    studs: &[Stud],
    held: &[bool],
    x: &mut [Six],
    most_pairs: usize,
) -> Option<usize> {
    const NONE: [f64; 6] = [0.0; 6];
    let springs = Springs::new(pieces, studs, held, most_pairs);
    let n = springs.order.len();
    let dot = |a: &[springs::Six], b: &[springs::Six]| -> f64 {
        let each = a.as_flattened().iter().zip(b.as_flattened());
        each.map(|(a, b)| a * b).sum()
    };
    let down: Vec<springs::Six> = (springs.order.iter())
        .map(|&i| [0.0, -pieces[i].weight, 0.0, 0.0, 0.0, 0.0])
        .collect();
    let mut moved: Vec<springs::Six> = (springs.order.iter())
        .map(|&i| {
            let [u, t] = x[i].map(|v| v.to_array());
            [u[0], u[1], u[2], t[0], t[1], t[2]]
        })
        .collect();
    let (mut left, mut z, mut back) = (vec![NONE; n], vec![NONE; n], vec![NONE; n]);
    // (By what there'd be to do with nothing bent yet.)
    springs.guess(&down, &mut z);
    let enough = dot(&down, &z) * CLOSE * CLOSE;
    springs.left(&down, &moved, &mut left);
    springs.guess(&left, &mut z);
    let mut way = z.clone();
    let mut now = dot(&left, &z);
    let still = vec![NONE; n];
    let mut rounds = 0;
    while now > enough {
        // (What pushes back is what's left of nothing.)
        springs.left(&still, &way, &mut back);
        let by = -now / dot(&way, &back);
        if !by.is_finite() || rounds == MOST_STEPS {
            return None;
        }
        let add = |to: &mut [springs::Six], what: &[springs::Six]| {
            let each = to.as_flattened_mut().iter_mut().zip(what.as_flattened());
            each.for_each(|(t, w)| *t += w * by);
        };
        add(&mut moved, &way);
        add(&mut left, &back);
        springs.guess(&left, &mut z);
        let next = dot(&left, &z);
        let on = next / now;
        now = next;
        let each = way.as_flattened_mut().iter_mut().zip(z.as_flattened());
        each.for_each(|(w, z)| *w = z + *w * on);
        rounds += 1;
    }
    x.fill([DVec3::ZERO; 2]);
    for (&i, m) in springs.order.iter().zip(&moved) {
        x[i] = [DVec3::new(m[0], m[1], m[2]), DVec3::new(m[3], m[4], m[5])];
    }
    Some(rounds)
}

/// Which pieces hang on something fixed by `studs`.
fn held(pieces: &[Piece], studs: &[Stud]) -> Vec<bool> {
    let mut beside = vec![Vec::new(); pieces.len()];
    for s in studs {
        beside[s.a].push(s.b);
        beside[s.b].push(s.a);
    }
    let mut held: Vec<bool> = pieces.iter().map(|p| p.fixed).collect();
    let mut todo: Vec<usize> = (0..pieces.len()).filter(|&i| held[i]).collect();
    while let Some(i) = todo.pop() {
        for &k in &beside[i] {
            if !std::mem::replace(&mut held[k], true) {
                todo.push(k);
            }
        }
    }
    held
}

/// The pieces that break off, those that stay together as one each, when a
/// stud holds as much as `grip` 2 × 4 bricks weigh.
pub fn breaks(pieces: &[Piece], mut studs: Vec<Stud>, grip: f64) -> Vec<Vec<usize>> {
    let was = held(pieces, &studs);
    let mut x = vec![[DVec3::ZERO; 2]; pieces.len()];
    // (What's broken off still hangs together by these.)
    let mut off: Vec<Stud> = Vec::new();
    for _ in 0..MOST_ROUNDS {
        if settle(pieces, &studs, &held(pieces, &studs), &mut x, MOST_PAIRS).is_none() {
            break;
        }
        // How hard it's pulled at, on the side where that's hardest.
        let pulled = |s: &Stud| {
            let [f, t] = strained(pieces, s, &x);
            let over = t - s.way * t.dot(s.way);
            (f.dot(s.way).max(0.0) + over.length() / ROUND) / s.good
        };
        let pulls: Vec<f64> = studs.iter().map(pulled).collect();
        let worst = pulls.iter().copied().fold(0.0, f64::max);
        if worst <= grip {
            break;
        }
        let mut pull = pulls.iter();
        let least = grip.max(worst * WORST);
        studs.retain(|_| *pull.next().expect("one each") < least);
        let holds = held(pieces, &studs);
        off.extend(studs.extract_if(.., |s| !holds[s.a]));
    }
    let holds = held(pieces, &studs);
    let mut beside = vec![Vec::new(); pieces.len()];
    for s in &off {
        beside[s.a].push(s.b);
        beside[s.b].push(s.a);
    }
    let mut seen: Vec<bool> = (0..pieces.len()).map(|i| holds[i] || !was[i]).collect();
    let mut parts = Vec::new();
    for i in 0..pieces.len() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let (mut part, mut next) = (vec![i], 0);
        while let Some(&at) = part.get(next) {
            next += 1;
            for &k in &beside[at] {
                if !std::mem::replace(&mut seen[k], true) {
                    part.push(k);
                }
            }
        }
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2 × 4 bricks along x, each at (x in studs, layer), on those under them;
    /// the first of them stand.
    fn built(of: &[(i32, i32)], fixed: usize) -> (Vec<Piece>, Vec<Stud>) {
        let of: Vec<_> = of.iter().map(|&(x, y)| (x, y, 0)).collect();
        built_deep(&of, fixed)
    }

    /// The same, each at (x, layer, z).
    fn built_deep(of: &[(i32, i32, i32)], fixed: usize) -> (Vec<Piece>, Vec<Stud>) {
        let pieces = (of.iter().enumerate()).map(|(i, &(x, y, z))| Piece {
            at: DVec3::new(
                x as f64 * 10.0 + 20.0,
                y as f64 * 12.0 + 6.0,
                z as f64 * 10.0 + 10.0,
            ),
            weight: 1.0,
            fixed: i < fixed,
        });
        let under = |&(x, y, z): &(i32, i32, i32)| {
            (0..4).flat_map(move |i| (0..2).map(move |k| (x + i, y, z + k)))
        };
        let all = of.iter().enumerate();
        let there: std::collections::HashMap<_, _> =
            (all.flat_map(|(i, b)| under(b).map(move |at| (at, i)))).collect();
        let mut studs = Vec::new();
        for (a, brick) in of.iter().enumerate() {
            for (x, y, z) in under(brick) {
                studs.extend(there.get(&(x, y + 1, z)).map(|&b| Stud {
                    a,
                    b,
                    at: DVec3::new(x as f64, (y + 1) as f64 * 1.2, z as f64) * 10.0
                        + DVec3::new(5.0, 0.0, 5.0),
                    way: DVec3::Y,
                    good: 1.0,
                }));
            }
        }
        (pieces.collect(), studs)
    }

    fn falls(of: &[(i32, i32)], fixed: usize, grip: f64) -> usize {
        let (pieces, studs) = built(of, fixed);
        breaks(&pieces, studs, grip).iter().map(Vec::len).sum()
    }

    /// Two layers of bricks, one after the other, each half on the next.
    fn arm(long: i32) -> Vec<(i32, i32)> {
        (0..long).map(|i| (i * 2, i % 2)).collect()
    }

    /// Sticking out of a wall, `deep` bricks wide.
    fn slab(long: i32, high: i32, deep: i32) -> Vec<(i32, i32, i32)> {
        let at = move |x, y, z| (x * 4 + y % 2 * 2, y, z * 2 + y % 2);
        (0..long)
            .flat_map(|x| (0..high).flat_map(move |y| (0..deep).map(move |z| at(x, y, z))))
            .collect()
    }

    #[test]
    fn whats_too_much_to_take_apart_whole_comes_to_the_same_in_rounds() {
        let (pieces, studs) = built_deep(&slab(8, 4, 5), 20);
        let all = held(&pieces, &studs);
        let moved = |most_pairs| {
            let mut x = vec![[DVec3::ZERO; 2]; pieces.len()];
            let rounds = settle(&pieces, &studs, &all, &mut x, most_pairs);
            (rounds.expect("it holds still"), x)
        };
        let ((once, whole), (rounds, bit_by_bit)) = (moved(MOST_PAIRS), moved(0));
        assert!(once <= 1 && rounds > 5, "{once} and {rounds}");
        let end = pieces.len() - 1;
        let (a, b) = (whole[end][0], bit_by_bit[end][0]);
        assert!(a.y < 0.0 && a.distance(b) < 0.01 * a.length(), "{a} {b}");
        // And what's pulled there is what hangs on it.
        let mut pull = DVec3::ZERO;
        for s in &studs {
            let [f, _] = strained(&pieces, s, &whole);
            pull += f * f64::from(u8::from(s.b == end)) - f * f64::from(u8::from(s.a == end));
        }
        assert!((pull.y + 1.0).abs() < 1e-6, "{pull}");
    }

    #[test]
    fn a_long_arm_falls_however_thick_it_is() {
        // (Once this took so many rounds that it was left standing.)
        let (pieces, studs) = built_deep(&slab(500, 4, 1), 4);
        let gone: usize = breaks(&pieces, studs, 100.0).iter().map(Vec::len).sum();
        assert!(gone > 1900, "{gone} fall");
    }

    #[test]
    fn a_tower_stands_however_high() {
        let tower: Vec<_> = (0..300).map(|y| (y % 2, y)).collect();
        assert_eq!(falls(&tower, 1, 20.0), 0);
    }

    #[test]
    fn an_arm_that_juts_out_too_far_breaks_by_its_foot() {
        // The bricks past a joint weigh as many, half as far out on average:
        // four studs bear 20 grips a unit out.
        assert_eq!(falls(&arm(8), 1, 50.0), 0);
        let (pieces, studs) = built(&arm(20), 1);
        let parts = breaks(&pieces, studs, 50.0);
        let gone: usize = parts.iter().map(Vec::len).sum();
        assert!((15..20).contains(&gone), "{gone} fall");
        assert_eq!(parts.len(), 1, "in one piece");
    }

    #[test]
    fn a_bridge_spans_more_than_an_arm_does() {
        let long = (1..).find(|&n| falls(&arm(n), 1, 50.0) > 0).unwrap();
        // (The last stands too.)
        let mut bridge = arm(2 * long);
        let end = bridge.pop().unwrap();
        bridge.insert(0, end);
        assert_eq!(falls(&bridge, 2, 50.0), 0, "{long}");
    }

    #[test]
    fn what_hung_on_nothing_before_isnt_its_to_say() {
        assert_eq!(falls(&[(0, 0), (100, 5), (102, 6)], 1, 50.0), 0);
    }

    /// How long thousands of bricks take, and by how much the longest arms
    /// hold: `cargo test --release -p brickstead-server -- --ignored
    /// --nocapture what_strain_costs`.
    #[test]
    #[ignore]
    fn what_strain_costs() {
        for grip in [50.0, 100.0, 200.0] {
            let n = (1..).find(|&n| falls(&arm(n), 1, grip) > 0).unwrap();
            println!("grip {grip}: an arm holds {} studs out", n * 2);
        }
        let wall = |wide: i32, high: i32| -> Vec<(i32, i32, i32)> {
            (0..high)
                .flat_map(|y| (0..wide).map(move |x| (x * 4 + y % 2 * 2, y, 0)))
                .collect()
        };
        let arm = arm(1000).into_iter().map(|(x, y)| (x, y, 0)).collect();
        let tower = (0..4000).map(|y| (y % 2, y, 0)).collect();
        for (name, of, fixed) in [
            ("a wall of 64 × 64", wall(64, 64), 64),
            ("one on a single brick", wall(64, 64), 1),
            ("an arm of 1000", arm, 1),
            ("one 4 bricks high", slab(1000, 4, 1), 4),
            ("one 10 bricks high", slab(400, 10, 1), 10),
            ("one 4 high and 10 wide", slab(100, 4, 10), 40),
            ("one 8 high and 10 wide", slab(50, 8, 10), 80),
            ("a balcony 2 high and 64 wide", slab(32, 2, 64), 128),
            ("a block of 16 × 16 × 16", slab(16, 16, 16), 256),
            ("a tower of 4000", tower, 1),
        ] {
            let (pieces, studs) = built_deep(&of, fixed);
            let n = studs.len();
            let all = held(&pieces, &studs);
            let mut x = vec![[DVec3::ZERO; 2]; pieces.len()];
            let t = std::time::Instant::now();
            let done = settle(&pieces, &studs, &all, &mut x, MOST_PAIRS);
            let once = t.elapsed();
            let t = std::time::Instant::now();
            let gone: usize = breaks(&pieces, studs, 100.0).iter().map(Vec::len).sum();
            println!(
                "{name}: {n} studs, once {once:?} ({done:?} rounds), all {:?}, {gone} fall",
                t.elapsed()
            );
        }
    }
}
