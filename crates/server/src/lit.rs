//! Telling players what's lit and turns (`ServerMsg::Lit`): each what's round
//! them. What changes further off is kept in mind, and how it is by then told
//! when they come there: a town's blinking lights change ten times a second,
//! whoever's near.

use brickstead_common::lattice::SectionPos;
use brickstead_common::protocol::ServerMsg;
use brickstead_common::quick::{Map, Set};
use glam::{DVec3, I64Vec3, IVec2, Vec3Swizzles};

use crate::grid::{Changes, Grid};
use crate::{FORGET_RADIUS, Server};

/// How many columns off: further than anyone has bricks, and a lamp there
/// shines on those.
const ROUND: i32 = FORGET_RADIUS + 2;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Lamp,
    Pipe,
    Spin,
    Battery,
    Look,
}

/// What changed where somebody wasn't told of it, by column. They were told of
/// all there is as they joined, so it's forgotten once nobody's here.
#[derive(Default)]
pub(crate) struct Untold(Map<IVec2, Set<(I64Vec3, Kind)>>);

fn column(p: I64Vec3) -> IVec2 {
    SectionPos::containing(p).0.xz()
}

fn near(a: IVec2, b: IVec2) -> bool {
    (a - b).abs().max_element() <= ROUND
}

/// A message being put together.
#[derive(Clone, Default)]
struct News {
    lamps: (Vec<[i64; 3]>, Vec<[i64; 3]>),
    pipes: Vec<([i64; 3], i8)>,
    spins: Vec<([i64; 3], f32)>,
    batteries: Vec<([i64; 3], u8)>,
    looks: Vec<([i64; 3], u32)>,
    any: bool,
}

impl News {
    /// How `kind` of `p` is now.
    fn add(&mut self, grid: &Grid, p: I64Vec3, kind: Kind) {
        let at = p.to_array();
        self.any = true;
        match kind {
            Kind::Lamp if grid.lit_lamps().contains(&p) => self.lamps.0.push(at),
            Kind::Lamp => self.lamps.1.push(at),
            Kind::Pipe => {
                let level = grid.lit_pipes().get(&p).copied();
                self.pipes.push((at, level.unwrap_or(0)));
            }
            Kind::Spin => {
                let speed = grid.spinning().get(&p).copied();
                self.spins.push((at, speed.unwrap_or(0.0)));
            }
            Kind::Battery => {
                let level = grid.levels().get(&p).copied();
                self.batteries.push((at, level.unwrap_or(0)));
            }
            Kind::Look => {
                let look = grid.looks().get(&p).copied();
                self.looks.push((at, look.unwrap_or_default().0));
            }
        }
    }

    fn message(self) -> ServerMsg {
        ServerMsg::Lit {
            reset: false,
            lamps_on: self.lamps.0,
            lamps_off: self.lamps.1,
            pipes: self.pipes,
            spins: self.spins,
            batteries: self.batteries,
            looks: self.looks,
        }
    }
}

impl Server {
    /// Tell everyone of these `changes` near them, and of what they've come
    /// near that changed before.
    pub(crate) fn tell_lit(&mut self, changes: &Changes) {
        let lamps = changes.lamps.0.iter().chain(&changes.lamps.1);
        let all = (lamps.map(|&p| (p, Kind::Lamp)))
            .chain(changes.pipes.iter().map(|c| (c.0, Kind::Pipe)))
            .chain(changes.spins.iter().map(|c| (c.0, Kind::Spin)))
            .chain(changes.batteries.iter().map(|c| (c.0, Kind::Battery)))
            .chain(changes.looks.iter().map(|c| (c.0, Kind::Look)));
        let mut by_column: Map<IVec2, Vec<(I64Vec3, Kind)>> = Map::default();
        for (p, kind) in all {
            by_column.entry(column(p)).or_default().push((p, kind));
        }
        if self.clients.is_empty() {
            self.untold.0.clear();
            return;
        }
        // (For those who have all of it near them, as in a town they do.)
        let mut whole = None;
        let mut far: Set<IVec2> = Set::default();
        for c in &mut self.clients {
            if c.player.is_none() || c.gone {
                continue;
            }
            let at = c.pos.map(|p: DVec3| column(p.floor().as_i64vec3()));
            let was = std::mem::replace(&mut c.lit_round, at);
            let has = |col: IVec2| at.is_none_or(|at| near(col, at));
            let mut news = News::default();
            if at != was
                && let Some(was) = was
            {
                let new = |col: &IVec2| has(*col) && !near(*col, was);
                for (_, of) in self.untold.0.iter().filter(|(col, _)| new(col)) {
                    of.iter().for_each(|&(p, k)| news.add(&self.grid, p, k));
                }
            }
            if !news.any && by_column.keys().all(|&col| has(col)) {
                if !changes.is_empty() {
                    let whole = whole.get_or_insert_with(|| {
                        let mut news = News::default();
                        let all = by_column.values().flatten();
                        all.for_each(|&(p, k)| news.add(&self.grid, p, k));
                        news.message()
                    });
                    c.send(whole.clone());
                }
                continue;
            }
            for (&col, of) in &by_column {
                if has(col) {
                    of.iter().for_each(|&(p, k)| news.add(&self.grid, p, k));
                } else {
                    far.insert(col);
                }
            }
            if news.any {
                c.send(news.message());
            }
        }
        for col in far {
            let of = by_column.remove(&col).unwrap_or_default();
            self.untold.0.entry(col).or_default().extend(of);
        }
    }
}
