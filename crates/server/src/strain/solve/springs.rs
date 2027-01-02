//! What holds a build's pieces, as equations: how hard each is pushed back
//! for how all of them have moved; and a good guess at the other way round,
//! which is what makes solving them quick.
//!
//! The guess takes the equations apart piece by piece (a Cholesky
//! factorisation). Taking one out joins those it was joined to with each
//! other. If all of that can be kept the guess is the answer, and it can for
//! arms, bridges, towers and walls. In what's thick and wide it comes to too
//! much: what's between pieces that share no stud is left out there, and it
//! takes some rounds. Such a build is stiff, so they're few.

use std::collections::BTreeSet;

use glam::DVec3;

use super::{Piece, ROUND, Stud};

/// A shift and a turn, or a force and a torque.
pub type Six = [f64; 6];
type Block = [Six; 6];

const NONE: Block = [[0.0; 6]; 6];

/// `a` times `v`, taken off `from`.
fn take(from: &mut Six, a: &Block, v: &Six) {
    for (f, row) in from.iter_mut().zip(a) {
        *f -= row.iter().zip(v).map(|(a, v)| a * v).sum::<f64>();
    }
}

/// The same with `a` turned over.
fn take_over(from: &mut Six, a: &Block, v: &Six) {
    for (row, v) in a.iter().zip(v) {
        for (f, a) in from.iter_mut().zip(row) {
            *f -= a * v;
        }
    }
}

/// `a` times `b`, taken off `from`.
fn take_all(from: &mut Block, a: &Block, b: &Block) {
    for (to, row) in from.iter_mut().zip(a) {
        // (Six at a time, which goes side by side.)
        for (a, of) in row.iter().zip(b) {
            for (t, b) in to.iter_mut().zip(of) {
                *t -= a * b;
            }
        }
    }
}

fn turned_over(a: &Block) -> Block {
    std::array::from_fn(|i| std::array::from_fn(|j| a[j][i]))
}

fn by(a: &Block, v: &Six) -> Six {
    a.map(|row| row.iter().zip(v).map(|(a, v)| a * v).sum())
}

/// What a stud at `a` from one piece's middle and at `b` from another's adds
/// to what they push each other with (or itself, for the same twice).
fn add(to: &mut Block, a: DVec3, b: DVec3, good: f64) {
    // (Pushed by `u` and turned by `t`, a stud at `r` moves by u + t × r,
    // which is pushed back with, and about, `r`.)
    let cross = |r: DVec3| [[0.0, r.z, -r.y], [-r.z, 0.0, r.x], [r.y, -r.x, 0.0]];
    let (ca, cb) = (cross(a), cross(b));
    for i in 0..3 {
        to[i][i] += good;
        to[3 + i][3 + i] += good * (a.dot(b) + ROUND * ROUND);
        for j in 0..3 {
            to[i][3 + j] += good * cb[i][j];
            to[3 + j][i] += good * ca[i][j];
            to[3 + i][3 + j] -= good * b[i] * a[j];
        }
    }
}

/// The inverse of `m`, if it's what springs can be: symmetric, and pushing
/// back whichever way it's pushed.
fn inverse(mut m: Block) -> Option<Block> {
    let whole: Six = std::array::from_fn(|i| m[i][i]);
    let mut out = NONE;
    for (i, row) in out.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    for i in 0..6 {
        if m[i][i] <= whole[i] * 1e-10 {
            return None;
        }
        let by = 1.0 / m[i][i];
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
    Some(out)
}

/// Pairs of pieces to see to, at most, while taking a build apart whole: some
/// 0.2 µs each.
pub const MOST_PAIRS: usize = 8_000_000;

/// The pieces that can move, by their place in `order`.
pub struct Springs {
    /// Which pieces they are, in the order they're taken out.
    pub order: Vec<usize>,
    own: Vec<Block>,
    /// What each has to do with those before it: those of piece `i` are from
    /// `starts[i]` to `starts[i + 1]`.
    starts: Vec<usize>,
    before: Vec<(usize, Block)>,
    /// What undoes a push on each, those before it giving way too.
    undone: Vec<Block>,
    /// What each has to do with those after it once those before it are out.
    after: Vec<Vec<(usize, Block)>>,
}

impl Springs {
    /// Of `pieces` joined by `studs`, those that are `held` by something
    /// fixed, seeing to `most` pairs of pieces (see [`MOST_PAIRS`]).
    pub fn new(pieces: &[Piece], studs: &[Stud], held: &[bool], most: usize) -> Self {
        let (order, after) = order(pieces, studs, held, most);
        let mut place = vec![usize::MAX; pieces.len()];
        for (k, &i) in order.iter().enumerate() {
            place[i] = k;
        }
        let mut own = vec![NONE; order.len()];
        let mut joints: Vec<(usize, usize, &Stud)> = Vec::new();
        for s in studs {
            let arm = |i: usize| s.at - pieces[i].at;
            for i in [s.a, s.b].into_iter().filter(|&i| place[i] != usize::MAX) {
                add(&mut own[place[i]], arm(i), arm(i), s.good);
            }
            let (a, b) = (place[s.a], place[s.b]);
            if a != usize::MAX && b != usize::MAX && a != b {
                joints.push((a.max(b), a.min(b), s));
            }
        }
        joints.sort_by_key(|j| (j.0, j.1));
        let (mut starts, mut before) = (vec![0], Vec::new());
        for all in joints.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let (late, early, _) = all[0];
            starts.resize(late + 1, before.len());
            let mut block = NONE;
            for (_, _, s) in all {
                let arm = |k: usize| s.at - pieces[order[k]].at;
                add(&mut block, arm(late), arm(early), -s.good);
            }
            before.push((early, block));
        }
        starts.resize(order.len() + 1, before.len());
        let mut new = Self {
            order,
            own,
            starts,
            before,
            undone: Vec::new(),
            after,
        };
        new.take_apart();
        new
    }

    /// Take out one after the other, leaving with those after it what it had
    /// to do with them, as far as there's a place for that.
    fn take_apart(&mut self) {
        let place = |of: &[(usize, Block)], late| of.binary_search_by_key(&late, |a| a.0);
        for k in 0..self.own.len() {
            for (early, block) in &self.before[self.starts[k]..self.starts[k + 1]] {
                let of = &mut self.after[*early];
                let at = place(of, k).expect("they share a stud");
                of[at].1 = *block;
            }
        }
        let mut left = self.own.clone();
        for k in 0..left.len() {
            // (Where things were left out there may be nothing left of it:
            // it's taken by itself then, which is a worse guess but still
            // one.)
            let undone = inverse(left[k]).or_else(|| inverse(self.own[k]));
            let undone = undone.unwrap_or(NONE);
            self.undone.push(undone);
            let after = std::mem::take(&mut self.after[k]);
            for (n, (early, a)) in after.iter().enumerate() {
                // (Row by row, as `undone` is symmetric.)
                let through = turned_over(&a.map(|row| by(&undone, &row)));
                take_all(&mut left[*early], a, &through);
                for (late, b) in &after[n + 1..] {
                    if let Ok(at) = place(&self.after[*early], *late) {
                        take_all(&mut self.after[*early][at].1, b, &through);
                    }
                }
            }
            self.after[k] = after;
        }
    }

    fn before(&self, k: usize) -> &[(usize, Block)] {
        &self.before[self.starts[k]..self.starts[k + 1]]
    }

    /// What's left of `force` once the pieces have moved by `x`.
    pub fn left(&self, force: &[Six], x: &[Six], out: &mut [Six]) {
        out.copy_from_slice(force);
        for k in 0..x.len() {
            let mut at = out[k];
            take(&mut at, &self.own[k], &x[k]);
            for (early, block) in self.before(k) {
                take(&mut at, block, &x[*early]);
                take_over(&mut out[*early], block, &x[k]);
            }
            out[k] = at;
        }
    }

    /// About how far the pieces move till `force` is borne.
    pub fn guess(&self, force: &[Six], out: &mut [Six]) {
        out.copy_from_slice(force);
        for (k, after) in self.after.iter().enumerate() {
            let moved = by(&self.undone[k], &out[k]);
            for (late, block) in after {
                take(&mut out[*late], block, &moved);
            }
            out[k] = moved;
        }
        for (k, after) in self.after.iter().enumerate().rev() {
            let mut pushed = [0.0; 6];
            for (late, block) in after {
                take_over(&mut pushed, block, &out[*late]);
            }
            let more = by(&self.undone[k], &pushed);
            out[k].iter_mut().zip(more).for_each(|(o, m)| *o += m);
        }
    }
}

/// For each piece those after it that it has to do with, by place.
type After = Vec<Vec<(usize, Block)>>;

/// The pieces that are `held` but not fixed themselves, in the order to take
/// them out in, and what there's to be a place for.
fn order(pieces: &[Piece], studs: &[Stud], held: &[bool], most: usize) -> (Vec<usize>, After) {
    let order = by_reach(pieces, studs, held);
    let mut place = vec![usize::MAX; pieces.len()];
    for (k, &i) in order.iter().enumerate() {
        place[i] = k;
    }
    let mut beside = vec![Vec::new(); order.len()];
    for s in studs {
        let (a, b) = (place[s.a], place[s.b]);
        if a != usize::MAX && b != usize::MAX && a != b {
            beside[a].push(b);
            beside[b].push(a);
        }
    }
    for of in &mut beside {
        of.sort_unstable();
        of.dedup();
    }
    let with_places = |of: Vec<usize>| of.into_iter().map(|k| (k, NONE)).collect();
    let Some((first, after)) = whole(&beside, most) else {
        for (k, of) in beside.iter_mut().enumerate() {
            of.retain(|&other| other > k);
        }
        return (order, beside.into_iter().map(with_places).collect());
    };
    let order = first.iter().map(|&k| order[k]).collect();
    (order, after.into_iter().map(with_places).collect())
}

/// An order to take all out in with few to join up each time, and whom each
/// is joined to by then, by place; none if that's too many.
fn whole(beside: &[Vec<usize>], most: usize) -> Option<(Vec<usize>, Vec<Vec<usize>>)> {
    let n = beside.len();
    // (Whom each is joined to, a bit for each: two lots are put together in
    // no time.)
    let words = n.div_ceil(64);
    let mut joined = vec![0u64; n * words];
    for (k, of) in beside.iter().enumerate() {
        of.iter()
            .for_each(|i| joined[k * words + i / 64] |= 1 << (i % 64));
    }
    let bits = |row: &[u64]| -> Vec<usize> {
        let of = |(w, &word): (usize, &u64)| {
            let mut word = word;
            std::iter::from_fn(move || {
                let bit = (word != 0).then(|| word.trailing_zeros() as usize)?;
                word &= word - 1;
                Some(64 * w + bit)
            })
        };
        row.iter().enumerate().flat_map(of).collect()
    };
    let mut many: Vec<usize> = beside.iter().map(Vec::len).collect();
    let mut next: BTreeSet<(usize, usize)> = (0..n).map(|k| (many[k], k)).collect();
    let (mut order, mut place) = (Vec::with_capacity(n), vec![0; n]);
    let mut after = Vec::with_capacity(n);
    let mut pairs = 0;
    while let Some((with, k)) = next.pop_first() {
        pairs += with * (with + 1) / 2;
        if pairs > most {
            return None;
        }
        place[k] = order.len();
        order.push(k);
        let row = joined[k * words..][..words].to_vec();
        let of = bits(&row);
        for &i in &of {
            next.remove(&(many[i], i));
            let own = &mut joined[i * words..][..words];
            own.iter_mut().zip(&row).for_each(|(o, r)| *o |= r);
            own[i / 64] &= !(1 << (i % 64));
            own[k / 64] &= !(1 << (k % 64));
            many[i] = own.iter().map(|w| w.count_ones() as usize).sum();
            next.insert((many[i], i));
        }
        after.push(of);
    }
    for of in &mut after {
        of.iter_mut().for_each(|i| *i = place[*i]);
        of.sort_unstable();
    }
    Some((order, after))
}

/// The pieces that are `held` but not fixed themselves, by how many others
/// are between them and something fixed, most first.
fn by_reach(pieces: &[Piece], studs: &[Stud], held: &[bool]) -> Vec<usize> {
    let mut beside = vec![Vec::new(); pieces.len()];
    for s in studs {
        beside[s.a].push(s.b);
        beside[s.b].push(s.a);
    }
    let mut seen: Vec<bool> = pieces.iter().map(|p| p.fixed).collect();
    let mut all: Vec<usize> = (0..pieces.len()).filter(|&i| seen[i]).collect();
    let fixed = all.len();
    let mut next = 0;
    while let Some(&i) = all.get(next) {
        next += 1;
        for &k in &beside[i] {
            if held[k] && !std::mem::replace(&mut seen[k], true) {
                all.push(k);
            }
        }
    }
    all.drain(..fixed);
    all.reverse();
    all
}
