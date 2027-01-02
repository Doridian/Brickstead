//! Which parts touch: where each is, by blocks of space, and a look at the
//! others there. (Asking a map of every cell there is for each cell round a
//! part took some 5 µs of a tick for each, and 30 bytes a cell.)

use brickstead_common::power::Part;
use brickstead_common::quick::Many;
use glam::I64Vec3;

use super::PartId;

/// How many cells a block is along each side.
const BLOCK: i64 = 16;

/// A box of cells that part `id` fills, or one that a cable ends in.
#[derive(Clone, Copy)]
struct Filled {
    id: PartId,
    lo: I64Vec3,
    hi: I64Vec3,
    ends: bool,
}

impl Filled {
    /// Whether a face of one is against a face of the other, or they're in
    /// each other.
    fn touches(&self, other: &Self) -> bool {
        let both = self.hi.min(other.hi) - self.lo.max(other.lo);
        both.cmpge(I64Vec3::ZERO).all() && both.cmpeq(I64Vec3::ZERO).bitmask().count_ones() < 2
    }

    /// The blocks that what touches it may be in.
    fn blocks(&self, grown: i64) -> impl Iterator<Item = I64Vec3> + use<> {
        let lo = (self.lo - grown).div_euclid(I64Vec3::splat(BLOCK));
        let hi = (self.hi - 1 + grown).div_euclid(I64Vec3::splat(BLOCK));
        (lo.z..=hi.z).flat_map(move |z| {
            (lo.y..=hi.y).flat_map(move |y| (lo.x..=hi.x).map(move |x| I64Vec3::new(x, y, z)))
        })
    }
}

/// What part `id` fills. A cable (§5.4) fills nothing, but counts as if it
/// did the cells its ends are in: a fibre ends just outside what it's plugged
/// into, a wire just inside.
fn filled(id: PartId, part: &Part) -> impl Iterator<Item = Filled> + use<> {
    let ends = part.link.is_some();
    let own = (!ends).then_some((part.lo, part.hi));
    let cells = part.link.into_iter().flatten().map(|e| (e, e + 1));
    (own.into_iter().chain(cells)).map(move |(lo, hi)| Filled { id, lo, hi, ends })
}

/// Every part, in each block that it or a cell beside it is in.
#[derive(Default)]
pub(super) struct Touch(Many<I64Vec3, Vec<Filled>>);

impl Touch {
    pub fn insert(&mut self, id: PartId, part: &Part) {
        for f in filled(id, part) {
            for at in f.blocks(1) {
                match self.0.get_mut(&at) {
                    Some(all) => all.push(f),
                    None => drop(self.0.insert(at, vec![f])),
                }
            }
        }
    }

    pub fn remove(&mut self, id: PartId, part: &Part) {
        for at in filled(id, part).flat_map(|f| f.blocks(1)) {
            let Some(all) = self.0.get_mut(&at) else {
                continue;
            };
            all.retain(|f| f.id != id);
            if all.is_empty() {
                self.0.remove(&at);
            }
        }
    }

    /// The others that `part`, which is `id`, touches, or that a cable links
    /// it to, in order: a little more than any network joins, never less.
    pub fn of(&self, id: PartId, part: &Part) -> Vec<PartId> {
        let mut out = Vec::new();
        for own in filled(id, part) {
            for at in own.blocks(0) {
                let all = self.0.get(&at).into_iter().flatten();
                out.extend((all.filter(|f| f.id != id && f.touches(&own))).map(|f| f.id));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The part that fills cell `c`.
    pub fn at(&self, c: I64Vec3) -> Option<PartId> {
        let all = self.0.get(&c.div_euclid(I64Vec3::splat(BLOCK)))?;
        let fills = |f: &&Filled| !f.ends && f.lo.cmple(c).all() && f.hi.cmpgt(c).all();
        all.iter().rfind(fills).map(|f| f.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use brickstead_common::power::Role;

    /// Boxes strewn about, and cables among them, as the cells they fill say.
    #[test]
    fn what_touches_is_what_has_a_cell_beside_one_of_its_own() {
        let mut seed = 7u64;
        let mut some = |n: i64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as i64 % n
        };
        let mut all: Vec<Part> = Vec::new();
        let mut touch = Touch::default();
        for k in 0..400 {
            let lo = I64Vec3::new(some(50), some(20), some(50)) - 25;
            let mut p = Part {
                pos: lo,
                lo,
                hi: lo + I64Vec3::new(1 + some(9), 1 + some(3), 1 + some(9)),
                role: Role::Wire,
                link: None,
            };
            if k % 8 == 0 {
                p.link = Some([lo, lo + I64Vec3::new(some(30), some(4), some(30))]);
                p.hi = lo;
            }
            // (Bricks aren't in each other.)
            let inside =
                |q: &Part| q.link.is_none() && p.lo.cmplt(q.hi).all() && q.lo.cmplt(p.hi).all();
            if p.link.is_some() || !all.iter().any(inside) {
                touch.insert(all.len() as PartId, &p);
                all.push(p);
            }
        }
        // Some go again.
        let stays = |id: usize| id % 5 != 0;
        for (id, p) in all.iter().enumerate().filter(|(id, _)| !stays(*id)) {
            touch.remove(id as PartId, p);
        }
        let cells = |p: &Part| -> Vec<I64Vec3> {
            filled(0, p)
                .flat_map(|f| {
                    let size = f.hi - f.lo;
                    (0..size.element_product()).map(move |i| {
                        f.lo + I64Vec3::new(i % size.x, i / size.x % size.y, i / size.x / size.y)
                    })
                })
                .collect()
        };
        let filled: Vec<Vec<I64Vec3>> = all.iter().map(cells).collect();
        let mut pairs = 0;
        for (id, p) in all.iter().enumerate().filter(|(id, _)| stays(*id)) {
            let beside = |(j, other): (usize, &Vec<I64Vec3>)| {
                let near = |a: &I64Vec3, b: &I64Vec3| (*a - *b).abs().element_sum() <= 1;
                (j != id && stays(j) && other.iter().any(|a| filled[id].iter().any(|b| near(a, b))))
                    .then_some(j as PartId)
            };
            let want: Vec<PartId> = filled.iter().enumerate().filter_map(beside).collect();
            assert_eq!(touch.of(id as PartId, p), want, "{p:?}");
            pairs += want.len();
            if p.link.is_none() {
                assert_eq!(touch.at(p.hi - 1), Some(id as PartId));
            }
        }
        assert!(pairs > 100, "{pairs}");
    }
}
