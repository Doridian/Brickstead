//! Shapes on the ground: which stud cells of an area are part of something.

/// A set of stud cells within the `w` × `d` from (x, z) on.
#[derive(Clone, Debug)]
pub struct Mask {
    pub x: i64,
    pub z: i64,
    pub w: i64,
    pub d: i64,
    cells: Vec<bool>,
}

/// The ways a wall can face: low z, high z, low x, high x.
pub const SIDES: [(i64, i64); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

/// What a tower, or a whole wall, looks like from above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Square,
    Round,
    Octagon,
}

impl Mask {
    pub fn of((x, z): (i64, i64), (w, d): (i64, i64), f: impl Fn(i64, i64) -> bool) -> Self {
        let cells = (0..w * d).map(|k| f(x + k % w, z + k / w)).collect();
        Self { x, z, w, d, cells }
    }

    /// `form` as big as fits in `w` × `d`.
    pub fn form(form: Form, (x, z): (i64, i64), (w, d): (i64, i64)) -> Self {
        Self::of((x, z), (w, d), |i, j| {
            // From the middle, in half studs.
            let (a, b) = ((2 * (i - x) + 1 - w).abs(), (2 * (j - z) + 1 - d).abs());
            match form {
                Form::Square => true,
                Form::Round => a * a * d * d + b * b * w * w <= w * w * d * d,
                // (A corner a little under a third of a side long is off.)
                Form::Octagon => 10 * (w - a + d - b) >= 6 * w.min(d),
            }
        })
    }

    fn at(&self, x: i64, z: i64) -> Option<usize> {
        let (i, j) = (x - self.x, z - self.z);
        ((0..self.w).contains(&i) && (0..self.d).contains(&j)).then(|| (j * self.w + i) as usize)
    }

    pub fn has(&self, x: i64, z: i64) -> bool {
        self.at(x, z).is_some_and(|k| self.cells[k])
    }

    pub fn set(&mut self, x: i64, z: i64, on: bool) {
        if let Some(k) = self.at(x, z) {
            self.cells[k] = on;
        }
    }

    /// Set those of `w` × `d` from (x, z) on.
    pub fn rect(&mut self, (x, z): (i64, i64), (w, d): (i64, i64), on: bool) {
        for j in z..z + d {
            for i in x..x + w {
                self.set(i, j, on);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (i64, i64)> + '_ {
        (0..self.cells.len() as i64)
            .filter(|&k| self.cells[k as usize])
            .map(|k| (self.x + k % self.w, self.z + k / self.w))
    }

    /// The corner and the size of the box it's in.
    pub fn bounds(&self) -> ((i64, i64), (i64, i64)) {
        let (mut lo, mut hi) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
        for (x, z) in self.iter() {
            lo = (lo.0.min(x), lo.1.min(z));
            hi = (hi.0.max(x + 1), hi.1.max(z + 1));
        }
        (lo, (hi.0 - lo.0, hi.1 - lo.1))
    }

    fn map(&self, f: impl Fn(i64, i64) -> bool) -> Self {
        Self::of((self.x, self.z), (self.w, self.d), f)
    }

    /// Without the outermost `n` studs.
    pub fn shrunk(&self, n: i64) -> Self {
        (0..n).fold(self.clone(), |m, _| {
            m.map(|x, z| m.has(x, z) && SIDES.iter().all(|&(i, j)| m.has(x + i, z + j)))
        })
    }

    /// `n` studs further out all round, as far as its area goes.
    pub fn grown(&self, n: i64) -> Self {
        (0..n).fold(self.clone(), |m, k| {
            m.map(|x, z| {
                m.has(x, z)
                    || SIDES.iter().any(|&(i, j)| m.has(x + i, z + j))
                    // (By the corners too every other time: that's rounder.)
                    || k % 2 == 1
                        && [(1, 1), (1, -1), (-1, 1), (-1, -1)]
                            .iter()
                            .any(|&(i, j)| m.has(x + i, z + j))
            })
        })
    }

    pub fn without(&self, other: &Self) -> Self {
        self.map(|x, z| self.has(x, z) && !other.has(x, z))
    }

    /// Add what's in `other`.
    pub fn add(&mut self, other: &Self) {
        for (x, z) in other.iter() {
            self.set(x, z, true);
        }
    }

    /// Its outermost `n` studs.
    pub fn ring(&self, n: i64) -> Self {
        self.without(&self.shrunk(n))
    }
}
