//! Which studs of a build give way under its own weight: each piece a rigid
//! body, each stud a spring that gives a little, and all of it at rest (as
//! StableLego has it, arxiv.org/abs/2402.10711, but solved by conjugate
//! gradients rather than as a program of constraints). Forces share
//! themselves out as in the real thing: a beam held at both ends bears more
//! than one that juts out, and two layers more than one.

use glam::DVec3;

/// How far from its middle a stud holds (units).
const ROUND: f64 = 5.0;
/// Good enough: what's left over, as a part of all there is to bear.
const CLOSE: f64 = 1e-3;
/// Steps at most; what isn't worked out by then holds.
const MOST_STEPS: usize = 60_000;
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

/// A piece's own springs, turned round: what undoes a push on it alone.
struct Own([[f64; 6]; 6]);

impl Own {
    /// Of a piece that the studs at `arms` (from its middle) hold.
    fn of(arms: &[(DVec3, f64)]) -> Self {
        let mut m = [[0.0; 6]; 6];
        for &(r, good) in arms {
            // (Pushed by `u` and turned by `t`, a stud at `r` moves by
            // u + t × r, which is pushed back with, and about, `r`.)
            let cross = [[0.0, r.z, -r.y], [-r.z, 0.0, r.x], [r.y, -r.x, 0.0]];
            for i in 0..3 {
                m[i][i] += good;
                for j in 0..3 {
                    m[i][3 + j] += good * cross[i][j];
                    m[3 + j][i] += good * cross[i][j];
                    let same = if i == j {
                        r.length_squared() + ROUND * ROUND
                    } else {
                        0.0
                    };
                    m[3 + i][3 + j] += good * (same - r[i] * r[j]);
                }
            }
        }
        Self(inverse(m))
    }

    fn undo(&self, f: Six) -> Six {
        let f = [f[0].x, f[0].y, f[0].z, f[1].x, f[1].y, f[1].z];
        let of = |i: usize| (0..6).map(|j| self.0[i][j] * f[j]).sum::<f64>();
        [
            DVec3::new(of(0), of(1), of(2)),
            DVec3::new(of(3), of(4), of(5)),
        ]
    }
}

/// The inverse of `m`, which is symmetric and positive.
fn inverse(mut m: [[f64; 6]; 6]) -> [[f64; 6]; 6] {
    let mut out = [[0.0; 6]; 6];
    for (i, row) in out.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for i in 0..6 {
        let by = 1.0 / m[i][i].max(1e-12);
        for j in 0..6 {
            m[i][j] *= by;
            out[i][j] *= by;
        }
        let (row, own) = (m[i], out[i]);
        for k in (0..6).filter(|&k| k != i) {
            let f = m[k][i];
            for j in 0..6 {
                m[k][j] -= f * row[j];
                out[k][j] -= f * own[j];
            }
        }
    }
    out
}

/// How stud `s` is strained with the pieces moved by `x`.
fn strained(pieces: &[Piece], s: &Stud, x: &[Six]) -> Six {
    let moved = |i: usize| x[i][0] + x[i][1].cross(s.at - pieces[i].at);
    [
        (moved(s.b) - moved(s.a)) * s.good,
        (x[s.b][1] - x[s.a][1]) * (s.good * ROUND * ROUND),
    ]
}

/// How far each piece gives, till its studs bear it; none if that can't be
/// worked out. It starts from `x`.
fn settle(pieces: &[Piece], studs: &[Stud], held: &[bool], x: &mut [Six]) -> Option<()> {
    const NONE: Six = [DVec3::ZERO; 2];
    let n = pieces.len();
    let mut arms: Vec<Vec<(DVec3, f64)>> = vec![Vec::new(); n];
    for s in studs {
        arms[s.a].push((s.at - pieces[s.a].at, s.good));
        arms[s.b].push((s.at - pieces[s.b].at, s.good));
    }
    let free: Vec<bool> = (0..n).map(|i| held[i] && !pieces[i].fixed).collect();
    let own: Vec<Own> = arms.iter().map(|a| Own::of(a)).collect();
    // What the springs push back with, for the pieces moved by `x`.
    let push = |x: &[Six], out: &mut [Six]| {
        out.fill(NONE);
        for s in studs {
            let [f, t] = strained(pieces, s, x);
            for (i, sign) in [(s.a, -1.0), (s.b, 1.0)] {
                out[i][0] += f * sign;
                out[i][1] += ((s.at - pieces[i].at).cross(f) + t) * sign;
            }
        }
        (0..n).filter(|&i| !free[i]).for_each(|i| out[i] = NONE);
    };
    let dot = |a: &[Six], b: &[Six]| -> f64 {
        (a.iter().zip(b))
            .map(|(a, b)| a[0].dot(b[0]) + a[1].dot(b[1]))
            .sum()
    };
    let mut back = vec![NONE; n];
    (0..n).filter(|&i| !free[i]).for_each(|i| x[i] = NONE);
    push(x, &mut back);
    let mut left: Vec<Six> = (0..n)
        .map(|i| match free[i] {
            true => [-DVec3::Y * pieces[i].weight - back[i][0], -back[i][1]],
            false => NONE,
        })
        .collect();
    let undo = |left: &[Six]| -> Vec<Six> {
        let own = own.iter().zip(left).zip(&free);
        own.map(|((o, f), free)| if *free { o.undo(*f) } else { NONE })
            .collect()
    };
    let mut z = undo(&left);
    let mut way = z.clone();
    let mut now = dot(&left, &z);
    // (By what there'd be to do with nothing bent yet.)
    let all: Vec<Six> = (0..n)
        .map(|i| {
            [
                -DVec3::Y * pieces[i].weight * f64::from(free[i]),
                DVec3::ZERO,
            ]
        })
        .collect();
    let enough = dot(&all, &undo(&all)) * CLOSE * CLOSE;
    for _ in 0..MOST_STEPS {
        if now <= enough {
            return Some(());
        }
        push(&way, &mut back);
        let by = now / dot(&way, &back);
        if !by.is_finite() {
            return None;
        }
        for i in 0..n {
            for k in 0..2 {
                x[i][k] += way[i][k] * by;
                left[i][k] -= back[i][k] * by;
            }
        }
        z = undo(&left);
        let next = dot(&left, &z);
        let on = next / now;
        now = next;
        for (w, z) in way.iter_mut().zip(&z) {
            *w = [z[0] + w[0] * on, z[1] + w[1] * on];
        }
    }
    None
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
        if settle(pieces, &studs, &held(pieces, &studs), &mut x).is_none() {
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

    /// 2 × 4 bricks along x, each a row of (x in studs, layer), on those
    /// under them; the first of them stand.
    fn built(of: &[(i32, i32)], fixed: usize) -> (Vec<Piece>, Vec<Stud>) {
        let pieces = (of.iter().enumerate()).map(|(i, &(x, y))| Piece {
            at: DVec3::new(x as f64 * 10.0 + 20.0, y as f64 * 12.0 + 6.0, 10.0),
            weight: 1.0,
            fixed: i < fixed,
        });
        let mut studs = Vec::new();
        for (a, &(x, y)) in of.iter().enumerate() {
            for (b, _) in of.iter().enumerate().filter(|(_, o)| o.1 == y + 1) {
                let (lo, hi) = (x.max(of[b].0), (x + 4).min(of[b].0 + 4));
                studs.extend((lo..hi).flat_map(|k| {
                    [5.0, 15.0].map(|z| Stud {
                        a,
                        b,
                        at: DVec3::new(k as f64 * 10.0 + 5.0, (y + 1) as f64 * 12.0, z),
                        way: DVec3::Y,
                        good: 1.0,
                    })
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
        let wall = |wide: i32, high: i32| -> Vec<(i32, i32)> {
            (0..high)
                .flat_map(|y| (0..wide).map(move |x| (x * 4 + y % 2 * 2, y)))
                .collect()
        };
        for (name, of, fixed) in [
            ("a wall of 64 × 64", wall(64, 64), 64),
            ("one on a single brick", wall(64, 64), 1),
            ("an arm of 1000", arm(1000), 1),
            (
                "a tower of 4000",
                (0..4000).map(|y| (y % 2, y)).collect(),
                1,
            ),
        ] {
            let (pieces, studs) = built(&of, fixed);
            let n = studs.len();
            let all = held(&pieces, &studs);
            let mut x = vec![[DVec3::ZERO; 2]; pieces.len()];
            let t = std::time::Instant::now();
            let done = settle(&pieces, &studs, &all, &mut x).is_some();
            let once = t.elapsed();
            let t = std::time::Instant::now();
            let gone: usize = breaks(&pieces, studs, 100.0).iter().map(Vec::len).sum();
            println!(
                "{name}: {n} studs, once {once:?} (done: {done}), all {:?}, {gone} fall",
                t.elapsed()
            );
        }
    }
}
