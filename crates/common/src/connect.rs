//! The connection graph (§6): which bricks hold which. Two bricks are
//! connected where a stud of one meets an anti-stud of the other at the
//! same point, facing opposite ways, or where one is clipped to the other's
//! side. The graph isn't stored: edges are
//! found from the spatial grid when needed.
//!
//! Natural (worldgen) bricks are anchors. Every other brick must reach one
//! through the graph, or it's unsupported.

use std::collections::VecDeque;

use glam::I64Vec3;

use crate::lattice::WorldBox;
use crate::orientation::Dir;
use crate::quick::{Map, Set};
use crate::section::Section;

use crate::shape::{ConnectorKind, ShapeRegistry};
use crate::world::{Brick, BrickKey, World};

/// A connector of a placed brick, in world units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldConnector {
    pub pos: I64Vec3,
    pub dir: Dir,
    pub kind: ConnectorKind,
}

impl WorldConnector {
    fn mates(&self, other: &WorldConnector) -> bool {
        self.pos == other.pos
            && self.dir.vec() == -other.dir.vec()
            && matches!(
                (self.kind, other.kind),
                (ConnectorKind::Stud, ConnectorKind::AntiStud)
                    | (ConnectorKind::AntiStud, ConnectorKind::Stud)
                    | (ConnectorKind::Axle, ConnectorKind::Axle)
            )
    }
}

/// `brick`'s connectors, in world units.
pub fn connectors(reg: &ShapeRegistry, brick: &Brick) -> Vec<WorldConnector> {
    let Some(shape) = reg.get(brick.kind.shape) else {
        return Vec::new();
    };
    let offset = shape.placement_offset(brick.orient);
    shape
        .connectors
        .iter()
        .map(|c| WorldConnector {
            pos: brick.pos + (brick.orient.apply(c.pos) + offset).as_i64vec3(),
            dir: brick.orient.apply_dir(c.dir),
            kind: c.kind,
        })
        .collect()
}

/// Whether `brick`, which has clips, holds on to `wall` with one: there's
/// something solid right before it. Plants and other such pieces are no hold.
fn clipped(reg: &ShapeRegistry, brick: &Brick, wall: &Brick) -> bool {
    let Some(shape) = reg.get(wall.kind.shape) else {
        return false;
    };
    if shape.is_soft() || shape.clips() {
        return false;
    }
    connectors(reg, brick).iter().any(|c| {
        // The unit cube past it.
        let at = c.pos + c.dir.vec().as_i64vec3().min(I64Vec3::ZERO) - wall.pos;
        let at = at.as_ivec3();
        shape
            .placed_solid(wall.orient)
            .any(|b| at.cmpge(b.min).all() && at.cmplt(b.max).all())
    })
}

/// The bricks in `world` that `brick` is connected to, by the first of its
/// connectors each is on. `brick` itself needn't be in the world (as when
/// checking a placement).
pub fn connected(reg: &ShapeRegistry, world: &World, brick: &Brick) -> Vec<Brick> {
    let mine = connectors(reg, brick);
    let ends = (mine.iter()).fold(None, |ends: Option<(I64Vec3, I64Vec3)>, c| {
        let (lo, hi) = ends.unwrap_or((c.pos, c.pos));
        Some((lo.min(c.pos), hi.max(c.pos)))
    });
    let (Some((lo, hi)), Some(own)) = (ends, reg.get(brick.kind.shape)) else {
        return Vec::new();
    };
    let clips = own.clips();
    // (Asked for once, round all of them. A query for each made a support
    // search through 4000 bricks take 57 ms and not 8, which is ticks.)
    let round = WorldBox {
        min: lo - I64Vec3::ONE,
        max: hi + I64Vec3::ONE,
    };
    // What's clipped to it is outside its sides. (Only looked for in sections
    // with any such: so wide a look finds all that's beside it, and takes
    // nearly twice as long.)
    let sides = own.placed_bounds(brick.orient).to_world(brick.pos);
    let wide = WorldBox {
        min: round.min.min(sides.min - I64Vec3::ONE),
        max: round.max.max(sides.max + I64Vec3::ONE),
    };
    let part = |s: &Section| if s.has_clips() { wide } else { round };
    let mut out: Vec<(usize, Brick)> = Vec::new();
    world.query_by(reg, wide, part, |_, other| {
        if other == *brick {
            return;
        }
        // (Most of what's near lies beside it: none of its connectors is
        // where any of theirs could be, no further than a unit out.)
        let Some(shape) = reg.get(other.kind.shape) else {
            return;
        };
        if clips || shape.clips() {
            if clips && clipped(reg, brick, &other) || !clips && clipped(reg, &other, brick) {
                out.push((usize::MAX, other));
            }
            return;
        }
        let reach = shape.placed_bounds(other.orient).to_world(other.pos);
        let near = |c: &WorldConnector| {
            c.pos.cmpge(reach.min - I64Vec3::ONE).all()
                && c.pos.cmple(reach.max + I64Vec3::ONE).all()
        };
        let Some(first) = mine.iter().position(near) else {
            return;
        };
        let theirs = connectors(reg, &other);
        let mut mine = mine.iter().enumerate().skip(first).filter(|(_, c)| near(c));
        if let Some((k, _)) = mine.find(|(_, c)| theirs.iter().any(|o| o.mates(c))) {
            out.push((k, other));
        }
    });
    out.sort_by_key(|&(k, _)| k);
    out.into_iter().map(|(_, b)| b).collect()
}

/// Which of `bricks` (by their number, the lower first) are joined, and how
/// many studs hold them together. An axle holds as well as [`AXLE`] studs.
pub fn joints(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<(usize, usize, u32)> {
    // Every connector, and with each the last before it in the same place.
    let mut all: Vec<(usize, WorldConnector, Option<u32>)> = Vec::new();
    let mut last: Map<I64Vec3, u32> = Map::default();
    // (One for each pair of connectors, those of the same bricks mostly one
    // after the other: added up as they come, and the rest at the end.)
    let mut held: Vec<(usize, usize, u32)> = Vec::new();
    for (i, b) in bricks.iter().enumerate() {
        for c in connectors(reg, b) {
            let before = last.insert(c.pos, all.len() as u32);
            let mut next = before;
            while let Some((k, o, on)) = next.map(|n| all[n as usize]) {
                next = on;
                if k == i || !o.mates(&c) {
                    continue;
                }
                let studs = if c.kind == ConnectorKind::Axle {
                    AXLE
                } else {
                    1
                };
                match held.last_mut() {
                    Some(h) if (h.0, h.1) == (k, i) => h.2 += studs,
                    _ => held.push((k, i, studs)),
                }
            }
            all.push((i, c, before));
        }
    }
    // (Few have clips, so each looks at everything.)
    for (i, b) in bricks.iter().enumerate() {
        if !reg.get(b.kind.shape).is_some_and(|s| s.clips()) {
            continue;
        }
        let near = |o: &Brick| {
            let far = (o.pos - b.pos).abs();
            far.max_element() <= 2 * crate::lattice::MAX_BRICK_EXTENT as i64
        };
        let walls = bricks.iter().enumerate();
        let walls = walls.filter(|(k, o)| *k != i && near(o) && clipped(reg, b, o));
        held.extend(walls.map(|(k, _)| (k.min(i), k.max(i), 1)));
    }
    held.sort_unstable();
    held.dedup_by(|b, a| {
        let same = (a.0, a.1) == (b.0, b.1);
        if same {
            a.2 += b.2;
        }
        same
    });
    held
}

/// A place where brick `a` holds brick `b`, by their numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stud {
    pub a: usize,
    pub b: usize,
    pub at: I64Vec3,
    /// From `a` into `b`.
    pub way: Dir,
    /// How many studs it's as good as.
    pub good: u32,
}

/// Each stud by which two of `bricks` hold each other: [`joints`], with where
/// they are.
pub fn studs(reg: &ShapeRegistry, bricks: &[Brick]) -> Vec<Stud> {
    let mut at: Map<I64Vec3, Vec<(usize, WorldConnector)>> = Map::default();
    let mut out = Vec::new();
    for (b, brick) in bricks.iter().enumerate() {
        for c in connectors(reg, brick) {
            let there = at.entry(c.pos).or_default();
            out.extend(
                there
                    .iter()
                    .filter(|(_, o)| o.mates(&c))
                    .map(|&(a, o)| Stud {
                        a,
                        b,
                        at: c.pos,
                        way: o.dir,
                        good: if c.kind == ConnectorKind::Axle {
                            AXLE
                        } else {
                            1
                        },
                    }),
            );
            there.push((b, c));
        }
    }
    // (As in `joints`: few have clips.)
    let clips = |b: &Brick| reg.get(b.kind.shape).is_some_and(|s| s.clips());
    for (a, brick) in bricks.iter().enumerate().filter(|(_, b)| clips(b)) {
        let Some(c) = connectors(reg, brick).first().copied() else {
            continue;
        };
        let near = |o: &Brick| {
            (o.pos - brick.pos).abs().max_element() <= 2 * crate::lattice::MAX_BRICK_EXTENT as i64
        };
        let walls = bricks.iter().enumerate();
        let walls = walls.filter(|(b, o)| *b != a && near(o) && clipped(reg, brick, o));
        out.extend(walls.map(|(b, _)| Stud {
            a,
            b,
            at: c.pos,
            way: c.dir,
            good: 1,
        }));
    }
    out
}

/// How many studs an axle in its hole holds as well as.
const AXLE: u32 = 8;

/// Whether `brick` would connect to anything already in `world`.
pub fn connects(reg: &ShapeRegistry, world: &World, brick: &Brick) -> bool {
    !connected(reg, world, brick).is_empty()
}

/// Whether `brick` can be placed in `world`: it overlaps no brick and
/// connects to one. (Water isn't bricks: it's taken out of the way, and
/// holds nothing up.)
///
/// Grass and other soft plants in its way don't stop it: they're taken out
/// too ([`gives_way`]), unless it's one itself.
pub fn placeable(reg: &ShapeRegistry, world: &World, brick: &Brick) -> bool {
    let way = world.overlapping(reg, brick);
    gives_way(reg, brick, &way) && {
        let mut held = connected(reg, world, brick);
        held.retain(|b| !way.contains(b));
        !held.is_empty()
    }
}

/// Whether `brick` can go where all of `way` is now: that's nothing, or
/// only plants that it's built over.
pub fn gives_way(reg: &ShapeRegistry, brick: &Brick, way: &[Brick]) -> bool {
    let soft = |b: &Brick| reg.get(b.kind.shape).is_some_and(|s| s.is_soft());
    way.is_empty() || !soft(brick) && way.iter().all(soft)
}

/// Bricks a support search visits before giving up and assuming the
/// component is held (which keeps a huge build from stalling the server).
pub const SEARCH_LIMIT: usize = 4096;

/// Every brick that lost its support when the bricks in `removed` left
/// `world` (they must already be gone): whole components, grouped, that
/// can no longer reach a natural brick. `neighbours` are the bricks the
/// removed ones were connected to.
pub fn unsupported(reg: &ShapeRegistry, world: &World, neighbours: &[Brick]) -> Vec<Vec<Brick>> {
    unsupported_with(|b| connected(reg, world, b), neighbours)
}

/// [`unsupported`] with the graph's edges given by `connected`, for callers
/// that load parts of the world as the search reaches them.
pub fn unsupported_with(
    mut connected: impl FnMut(&Brick) -> Vec<Brick>,
    neighbours: &[Brick],
) -> Vec<Vec<Brick>> {
    let mut search = Search::new(neighbours.to_vec());
    let mut falling = Vec::new();
    while let Found::Falls(bricks) = search.go_on(&mut { usize::MAX }, &mut connected) {
        falling.push(bricks);
    }
    falling
}

/// A support search that can be stopped and gone on with, as long as nothing
/// it has come to changes.
pub struct Search {
    /// Where it's still to start from, the next last.
    starts: Vec<Brick>,
    held: Set<BrickKey>,
    falling: Set<BrickKey>,
    /// What hangs together with where it started last, as far as it's got.
    visited: Vec<Brick>,
    keys: Set<BrickKey>,
    queue: VecDeque<Brick>,
}

/// What a [`Search`] came to.
pub enum Found {
    /// All these hang together, and on nothing.
    Falls(Vec<Brick>),
    /// It's to go on another time.
    More,
    /// There's no more to find.
    Done,
}

impl Search {
    pub fn new(mut neighbours: Vec<Brick>) -> Self {
        neighbours.reverse();
        Self {
            starts: neighbours,
            held: Set::default(),
            falling: Set::default(),
            visited: Vec::new(),
            keys: Set::default(),
            queue: VecDeque::new(),
        }
    }

    /// Go on till something's found to fall, or till `left` bricks have been
    /// asked what they're connected to.
    pub fn go_on(
        &mut self,
        left: &mut usize,
        mut connected: impl FnMut(&Brick) -> Vec<Brick>,
    ) -> Found {
        loop {
            if self.queue.is_empty() {
                let Some(start) = self.starts.pop() else {
                    return Found::Done;
                };
                let k = start.key();
                if self.held.contains(&k) || self.falling.contains(&k) {
                    continue;
                }
                self.visited = vec![start];
                self.keys = Set::from_iter([k]);
                self.queue.push_back(start);
            }
            let mut anchored = false;
            while let Some(&b) = self.queue.front() {
                if b.flags.anchors()
                    || self.held.contains(&b.key())
                    || self.visited.len() > SEARCH_LIMIT
                {
                    anchored = true;
                    break;
                }
                if *left == 0 {
                    return Found::More;
                }
                *left -= 1;
                self.queue.pop_front();
                for n in connected(&b) {
                    if self.keys.insert(n.key()) {
                        self.visited.push(n);
                        self.queue.push_back(n);
                    }
                }
            }
            self.queue.clear();
            let keys = std::mem::take(&mut self.keys);
            if anchored {
                self.held.extend(keys);
            } else {
                self.falling.extend(keys);
                return Found::Falls(std::mem::take(&mut self.visited));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::section::BrickFlags;
    use crate::shape::{BrickKind, Colour};

    fn brick(reg: &ShapeRegistry, name: &str, pos: [i64; 3], natural: bool) -> Brick {
        Brick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(2),
            },
            pos: I64Vec3::from_array(pos),
            orient: Default::default(),
            flags: if natural {
                BrickFlags::NATURAL
            } else {
                BrickFlags::default()
            },
            state: 0,
        }
    }

    #[test]
    fn stacked_bricks_connect_and_side_by_side_ones_dont() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let base = brick(&reg, "brick_2x4", [0, 0, 0], true);
        world.place(&reg, base).unwrap();
        // On top, overlapping by one stud row.
        let top = brick(&reg, "brick_2x2", [0, 12, 30], false);
        assert_eq!(connected(&reg, &world, &top), vec![base]);
        // Beside it, touching but not engaged.
        let beside = brick(&reg, "brick_2x2", [20, 0, 0], false);
        assert!(!connects(&reg, &world, &beside));
        // Underneath, from below: its studs meet the base's anti-studs.
        let under = brick(&reg, "plate_2x2", [0, -4, 0], false);
        assert_eq!(connected(&reg, &world, &under), vec![base]);
        // Floating just above, not touching.
        let above = brick(&reg, "brick_2x2", [0, 16, 0], false);
        assert!(!connects(&reg, &world, &above));
    }

    #[test]
    fn joints_are_as_many_studs_as_are_shared() {
        let reg = ShapeRegistry::builtin();
        let base = brick(&reg, "brick_2x4", [0, 0, 0], false);
        let row = brick(&reg, "brick_2x2", [0, 12, 30], false);
        let full = brick(&reg, "plate_2x4", [0, -4, 0], false);
        let apart = brick(&reg, "brick_2x2", [100, 0, 0], false);
        assert_eq!(
            joints(&reg, &[base, row, full, apart]),
            vec![(0, 1, 2), (0, 2, 8)]
        );
    }

    /// A tower is found to hang on nothing just the same a few bricks at a
    /// time, and what stands beside it to be held.
    #[test]
    fn a_search_that_is_stopped_goes_on_where_it_was() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let ground = brick(&reg, "brick_4x8", [0, 0, 0], true);
        world.place(&reg, ground).unwrap();
        let tower = |x: i64, from: i64| (from..40).map(move |k| [x, 12 + 12 * k, 0]);
        // (One hangs in the air.)
        let (hangs, stands): (Vec<_>, Vec<_>) = (tower(0, 1).collect(), tower(20, 0).collect());
        for &at in hangs.iter().chain(&stands) {
            world
                .place(&reg, brick(&reg, "brick_2x2", at, false))
                .unwrap();
        }
        let from = [stands[30], hangs[5], stands[3], hangs[20]];
        let from = from.map(|at| brick(&reg, "brick_2x2", at, false));
        let whole = unsupported(&reg, &world, &from);
        assert_eq!(whole.len(), 1);
        assert_eq!(whole[0].len(), 39);
        let mut search = Search::new(from.to_vec());
        let (mut found, mut stops) = (Vec::new(), 0);
        loop {
            match search.go_on(&mut 7, |b| connected(&reg, &world, b)) {
                Found::Falls(bricks) => found.push(bricks),
                Found::More => stops += 1,
                Found::Done => break,
            }
        }
        assert_eq!(found, whole);
        assert!(stops >= 9, "{stops}");
    }

    #[test]
    fn removing_a_support_frees_whats_above_only() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let ground = brick(&reg, "brick_4x8", [0, 0, 0], true);
        let pillar = brick(&reg, "brick_1x1", [0, 12, 0], false);
        let a = brick(&reg, "brick_2x2", [0, 24, 0], false);
        let b = brick(&reg, "brick_2x2", [0, 36, 0], false);
        // A second, separately anchored tower.
        let other = brick(&reg, "brick_1x1", [10, 12, 30], false);
        for x in [ground, pillar, a, b, other] {
            world.place(&reg, x).unwrap();
        }
        let neighbours = connected(&reg, &world, &pillar);
        let r = world.find(&reg, pillar.key()).unwrap();
        world.remove(&reg, r);
        let falling = unsupported(&reg, &world, &neighbours);
        assert_eq!(falling.len(), 1);
        let mut keys: Vec<_> = falling[0].iter().map(|b| b.pos.y).collect();
        keys.sort();
        assert_eq!(keys, vec![24, 36]);

        // Bricks still held through another path stay.
        let mut world = World::new();
        let left = brick(&reg, "brick_1x1", [0, 12, 0], false);
        let right = brick(&reg, "brick_1x1", [30, 12, 0], false);
        let bridge = brick(&reg, "brick_1x4", [0, 24, 0], false);
        for x in [ground, left, right] {
            world.place(&reg, x).unwrap();
        }
        let bridge = Brick {
            orient: crate::orientation::Orientation::yaw(1),
            ..bridge
        };
        world.place(&reg, bridge).unwrap();
        let neighbours = connected(&reg, &world, &left);
        assert_eq!(neighbours.len(), 2, "ground and bridge");
        let r = world.find(&reg, left.key()).unwrap();
        world.remove(&reg, r);
        assert!(unsupported(&reg, &world, &neighbours).is_empty());
    }

    #[test]
    fn a_torch_on_a_wall_holds_on_to_it_and_to_nothing_else() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let wall = brick(&reg, "brick_2x4", [0, 0, 0], false);
        let over = brick(&reg, "brick_2x4", [0, 12, 0], false);
        for b in [wall, over] {
            world.place(&reg, b).unwrap();
        }
        // Its back's at its low z, and the wall ends at 40.
        let torch = brick(&reg, "torch_on_wall", [0, 4, 40], false);
        assert!(placeable(&reg, &world, &torch));
        world.place(&reg, torch).unwrap();
        assert_eq!(connected(&reg, &world, &torch), vec![wall]);
        assert!(connected(&reg, &world, &wall).contains(&torch));
        assert!(!connected(&reg, &world, &over).contains(&torch));
        assert_eq!(joints(&reg, &[wall, torch]), vec![(0, 1, 1)]);
        assert_eq!(joints(&reg, &[torch, wall]), vec![(0, 1, 1)]);
        // A stud further off there's nothing to hold on to, nor on another
        // torch, nor a flower.
        assert!(!connects(
            &reg,
            &world,
            &brick(&reg, "torch_on_wall", [0, 4, 50], false)
        ));
        let mut world = World::new();
        world
            .place(&reg, brick(&reg, "flower", [0, 0, 0], true))
            .unwrap();
        assert!(!connects(
            &reg,
            &world,
            &brick(&reg, "torch_on_wall", [0, 0, 10], false)
        ));
        // One for the floor stands on a stud like anything else.
        let floor = brick(&reg, "plate_2x2", [40, 0, 0], true);
        world.place(&reg, floor).unwrap();
        assert!(placeable(
            &reg,
            &world,
            &brick(&reg, "torch", [40, 4, 0], false)
        ));
    }

    /// What clips add to a look round (it has to look past its sides).
    /// cargo test --release -p brickstead-common what_a_look_round_costs -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement"]
    fn what_a_look_round_costs() {
        let reg = ShapeRegistry::builtin();
        let mut world = World::new();
        let mut all = Vec::new();
        for y in 0..20 {
            for x in 0..16 {
                for z in 0..8 {
                    let shift = 10 * (y % 2);
                    let b = brick(&reg, "brick_2x4", [20 * x + shift, 12 * y, 40 * z], false);
                    world.place(&reg, b).unwrap();
                    all.push(b);
                }
            }
        }
        let (mut each, mut n) = (f64::MAX, 0);
        for _ in 0..200 {
            let start = std::time::Instant::now();
            n = all
                .iter()
                .map(|b| connected(&reg, &world, b).len())
                .sum::<usize>();
            each = each.min(start.elapsed().as_secs_f64() * 1e6 / all.len() as f64);
        }
        println!("{each:.2} us each, {n}");
    }
}
