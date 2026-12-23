//! Sets of plate cells, by stud column.

use super::{PLATE, STUD};

/// Some of a column's cells: a bit each, from the bottom up. A section is
/// 160 plates high, and the courses it has some of a few more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bits([u64; 3]);

impl Bits {
    pub const MOST: i64 = 192;
    pub const NONE: Self = Self([0; 3]);

    /// The cells from `a` up to `b`, of those there can be.
    pub fn range(a: i64, b: i64) -> Self {
        let under = |n: i64, word: i64| match n - word * 64 {
            n if n <= 0 => 0,
            n if n >= 64 => u64::MAX,
            n => (1 << n) - 1,
        };
        let mut out = Self::NONE;
        for (k, word) in out.0.iter_mut().enumerate() {
            *word = under(b, k as i64) & !under(a, k as i64);
        }
        out
    }

    pub fn is_none(self) -> bool {
        self == Self::NONE
    }

    pub fn has(self, k: i64) -> bool {
        (0..Self::MOST).contains(&k) && self.0[k as usize / 64] >> (k % 64) & 1 != 0
    }

    /// The three cells of a course from `k` up.
    pub fn course(self, k: i64) -> u8 {
        let (word, bit) = (k as usize / 64, k % 64);
        let mut out = self.0[word] >> bit;
        if bit > 61 && word < 2 {
            out |= self.0[word + 1] << (64 - bit);
        }
        out as u8 & 0b111
    }

    fn each(self, o: Self, f: impl Fn(u64, u64) -> u64) -> Self {
        Self(std::array::from_fn(|k| f(self.0[k], o.0[k])))
    }

    pub fn and(self, o: Self) -> Self {
        self.each(o, |a, b| a & b)
    }

    pub fn or(self, o: Self) -> Self {
        self.each(o, |a, b| a | b)
    }

    pub fn without(self, o: Self) -> Self {
        self.each(o, |a, b| a & !b)
    }

    /// The same cells counted from `up` cells higher.
    fn from(self, up: i64) -> Self {
        let mut out = Self::NONE;
        for (from, to) in self.runs() {
            out = out.or(Self::range((from - up).max(0), to - up));
        }
        out
    }

    /// Its runs of cells next to each other, from the bottom up.
    pub fn runs(self) -> impl Iterator<Item = (i64, i64)> {
        // The first cell from `k` up that's one of them, or that isn't.
        let next = move |k: i64, set: bool| {
            let mut k = k;
            while k < Self::MOST {
                let word = self.0[k as usize / 64];
                let word = if set { word } else { !word } >> (k % 64);
                if word != 0 {
                    return k + word.trailing_zeros() as i64;
                }
                k = (k / 64 + 1) * 64;
            }
            Self::MOST
        };
        let mut at = 0;
        std::iter::from_fn(move || {
            let from = next(at, true);
            at = next(from, false);
            (from < Self::MOST).then_some((from, at))
        })
    }
}

/// Plate cells of a region, as a set.
pub(crate) struct Cells {
    /// The region's first stud column and plate, in cells.
    x0: i64,
    y0: i64,
    z0: i64,
    w: i64,
    d: i64,
    h: i64,
    columns: Vec<Bits>,
    any: bool,
}

impl Cells {
    /// None yet, of a region in units. (Not `used`, none ever.)
    pub fn new(x: (i64, i64), y: (i64, i64), z: (i64, i64), used: bool) -> Self {
        let (w, d) = ((x.1 - x.0) / STUD, (z.1 - z.0) / STUD);
        let h = (y.1 - y.0) / PLATE;
        assert!(h <= Bits::MOST, "a column's cells fit in its bits");
        Self {
            x0: x.0 / STUD,
            y0: y.0.div_euclid(PLATE),
            z0: z.0 / STUD,
            w,
            d,
            h,
            columns: vec![Bits::NONE; if used { (w * d) as usize } else { 0 }],
            any: false,
        }
    }

    fn index(&self, x: i64, z: i64) -> Option<usize> {
        let (i, j) = (x - self.x0, z - self.z0);
        let inside = (0..self.w).contains(&i) && (0..self.d).contains(&j);
        (inside && !self.columns.is_empty()).then(|| (j * self.w + i) as usize)
    }

    /// Add the cells `lo..hi` (y / PLATE) of the column (x / STUD, z / STUD).
    pub fn fill(&mut self, x: i64, z: i64, (lo, hi): (i64, i64)) {
        let (lo, hi) = ((lo - self.y0).max(0), (hi - self.y0).min(self.h));
        if let Some(at) = self.index(x, z)
            && lo < hi
        {
            self.columns[at] = self.columns[at].or(Bits::range(lo, hi));
            self.any = true;
        }
    }

    /// Add the cell (x / STUD, y / PLATE, z / STUD).
    pub fn set(&mut self, x: i64, y: i64, z: i64) {
        self.fill(x, z, (y, y + 1));
    }

    pub fn get(&self, x: i64, y: i64, z: i64) -> bool {
        self.column(x, z).has(y - self.y0)
    }

    /// Which of a column's cells the one at `y` (y / PLATE) is.
    pub fn level(&self, y: i64) -> i64 {
        y - self.y0
    }

    /// A column's cells, the region's lowest first.
    pub fn column(&self, x: i64, z: i64) -> Bits {
        if !self.any {
            return Bits::NONE;
        }
        self.index(x, z).map_or(Bits::NONE, |at| self.columns[at])
    }

    /// A column's cells from `y` (y / PLATE) up.
    pub fn column_from(&self, x: i64, z: i64, y: i64) -> Bits {
        let cells = self.column(x, z);
        match y - self.y0 {
            0 => cells,
            _ if cells.is_none() => cells,
            up => cells.from(up),
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_are_as_they_were_set() {
        let set = |k: i64| k % 7 < 3 || (60..140).contains(&k);
        let mut c = Cells::new((-20, 40), (-48, 640), (0, 50), true);
        for k in (0..172).filter(|&k| set(k)) {
            c.set(-1, k - 12, 3);
        }
        c.set(5, 0, 3);
        c.set(-1, 172 - 12, 3);
        for up in [0, 5, 61, 63, 64, 100, -9] {
            let from = c.column_from(-1, 3, up - 12);
            for k in 0..150 {
                let there = (0..172).contains(&(k + up)) && set(k + up);
                assert_eq!(from.has(k), there, "{up} {k}");
                assert_eq!(from.course(k) & 1 != 0, there);
                assert_eq!(from.course(k) & 4 != 0, from.has(k + 2));
            }
            let runs: Vec<_> = from.runs().collect();
            assert!(runs.windows(2).all(|w| w[0].1 < w[1].0));
            let cells = runs
                .iter()
                .fold(Bits::NONE, |b, r| b.or(Bits::range(r.0, r.1)));
            assert_eq!(cells, from);
        }
        assert!(c.get(-1, -12, 3) && !c.get(0, -12, 3) && !c.get(-1, 160, 3));
    }
}
