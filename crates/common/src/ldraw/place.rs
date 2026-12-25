//! Putting a model's parts where ours go: through models in models, turned
//! by one of the 24 ways a piece can be, onto whole units, none in another.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{DMat3, DVec3, I64Vec3, IVec3};

use super::parts::{self, Known, Row};
use super::text::Models;
use super::{Error, MAX_DEPTH, MAX_VISITS, Report, colours};
use crate::craft::around;
use crate::lattice::{UNITS_PER_BRICK, UNITS_PER_PLATE, UNITS_PER_STUD, UnitBox};
use crate::orientation::Orientation;
use crate::plan::{MAX_BRICKS, MAX_SIZE};
use crate::protocol::WireBrick;
use crate::shape::{BrickKind, BrickShape, Colour, DOORS, ShapeId, ShapeRegistry};
use crate::world::{Brick, World};

/// How far from an axis a part's own may be and still be taken for it: some
/// 8 degrees. And how far from its right size.
const ASKEW: f64 = 0.14;
const STRETCHED: f64 = 0.1;
/// No model's as big as this, in their units.
const FAR: f64 = 1e5;

/// From their ways to ours, and back: y up, z the other way.
pub(super) fn flipped(v: DVec3) -> DVec3 {
    v * DVec3::new(1.0, -1.0, -1.0)
}

/// A turn that may be a mirroring too: where x, y and z go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Way([IVec3; 3]);

impl Way {
    /// The nearest one to `m`, if it's near enough.
    fn of(m: DMat3) -> Option<Self> {
        let axis = |v: DVec3| {
            let long = v.length();
            if !(long - 1.0).abs().le(&STRETCHED) {
                return None;
            }
            let to = v.round();
            let near = (v / long - to).abs().max_element() <= ASKEW;
            (near && to.abs().element_sum() == 1.0).then(|| to.as_ivec3())
        };
        let way = Self([axis(m.x_axis)?, axis(m.y_axis)?, axis(m.z_axis)?]);
        (way.0.iter().map(|v| v.abs()).sum::<IVec3>() == IVec3::ONE).then_some(way)
    }

    pub fn of_turn(o: Orientation) -> Self {
        Self([IVec3::X, IVec3::Y, IVec3::Z].map(|v| o.apply(v)))
    }

    pub fn apply(self, v: IVec3) -> IVec3 {
        self.0[0] * v.x + self.0[1] * v.y + self.0[2] * v.z
    }

    /// This after `first`.
    fn after(self, first: Self) -> Self {
        Self(first.0.map(|v| self.apply(v)))
    }

    /// As one of the 24, if it doesn't mirror.
    fn turn(self) -> Option<Orientation> {
        Orientation::all().find(|&o| Self::of_turn(o) == self)
    }
}

/// Mirrored in x.
const LEFT_FOR_RIGHT: Way = Way([IVec3::NEG_X, IVec3::Y, IVec3::Z]);

fn is_frame(known: Known) -> bool {
    matches!(known, Known::Piece(r) if r.shape == parts::DOOR_FRAME)
}

/// A part, wherever it is in the model.
struct Part {
    /// Its number, as it's told.
    name: String,
    known: Known,
    colour: Colour,
    way: Way,
    /// Its origin, in our units.
    at: DVec3,
}

/// Goes through a model and those in it.
struct Walk<'a> {
    models: &'a Models,
    report: Report,
    parts: Vec<Part>,
    visits: usize,
    /// The models we're in.
    within: Vec<usize>,
}

impl Walk<'_> {
    fn model(&mut self, i: usize, colour: u32, turn: DMat3, at: DVec3) -> Result<(), Error> {
        if self.within.contains(&i) {
            return Err(Error::Loop);
        }
        if self.within.len() >= MAX_DEPTH {
            return Err(Error::TooBig);
        }
        self.within.push(i);
        let models = self.models;
        for put in &models.all[i].puts {
            self.visits += 1;
            if self.visits > MAX_VISITS || self.parts.len() > MAX_BRICKS {
                return Err(Error::TooBig);
            }
            let to = turn * put.at + at;
            let way = turn * put.turn;
            let of = match colours::INHERITED.contains(&put.colour) {
                true => colour,
                false => put.colour,
            };
            match models.named(&put.what) {
                Some(k) if !models.all[k].is_part => self.model(k, of, way, to)?,
                _ => self.part(&put.what, of, way, to)?,
            }
        }
        self.within.pop();
        Ok(())
    }

    fn part(&mut self, what: &str, colour: u32, turn: DMat3, at: DVec3) -> Result<(), Error> {
        if at.abs().max_element() > FAR {
            return Err(Error::TooBig);
        }
        let file = what.rsplit('/').next().unwrap_or(what);
        let name: String = file.trim_end_matches(".dat").chars().take(40).collect();
        let Some(known) = parts::known(&name) else {
            self.leave(&name);
            return Ok(());
        };
        if matches!(known, Known::Within) {
            return Ok(());
        }
        let to = DMat3::from_diagonal(flipped(DVec3::ONE));
        let Some(mut way) = Way::of(to * turn * to) else {
            *self.report.askew.entry(name).or_default() += 1;
            return Ok(());
        };
        if is_frame(known) && way.turn().is_none() {
            // (A frame is the same mirrored; what's in it is worked out
            // from where its hinge is.)
            way = way.after(LEFT_FOR_RIGHT);
        }
        let main = colours::INHERITED.contains(&colour);
        let ours = self.models.colour_of(colour);
        if ours.is_none() && !main {
            *self.report.colours.entry(colour).or_default() += 1;
        }
        self.parts.push(Part {
            name,
            known,
            colour: ours.unwrap_or(colours::UNKNOWN),
            way,
            at: flipped(at) / 2.0,
        });
        Ok(())
    }

    fn leave(&mut self, name: &str) {
        *self.report.unknown.entry(name.to_owned()).or_default() += 1;
    }
}

/// Which way `shape` can be mirrored and be itself still: along x or z.
fn mirror(shape: &BrickShape) -> Option<IVec3> {
    [IVec3::X, IVec3::Z].into_iter().find(|&axis| {
        let middle = shape.bounds.min + shape.bounds.max;
        let over = |p: IVec3| p + axis * (middle - 2 * p);
        let boxes = |b: &UnitBox, turned: bool| match turned {
            false => (b.min.to_array(), b.max.to_array()),
            true => {
                let (a, b) = (over(b.min), over(b.max));
                (a.min(b).to_array(), a.max(b).to_array())
            }
        };
        let all = |turned: bool| -> HashSet<_> {
            (shape.boxes.iter().chain(&shape.solid))
                .map(|b| boxes(b, turned))
                .collect()
        };
        let connectors = |turned: bool| -> HashSet<_> {
            let one = |c: &crate::shape::Connector| {
                let v = c.dir.vec();
                let v = if turned { v * (1 - 2 * axis) } else { v };
                let p = if turned { over(c.pos) } else { c.pos };
                (p.to_array(), v.to_array())
            };
            shape.connectors.iter().map(one).collect()
        };
        all(false) == all(true) && connectors(false) == connectors(true)
    })
}

/// The piece that's `shape`'s mirror image, left for right.
fn twin(name: &str) -> Option<String> {
    let (a, b) = ("_left", "_right");
    (name.strip_suffix(a).map(|n| format!("{n}{b}")))
        .or_else(|| name.strip_suffix(b).map(|n| format!("{n}{a}")))
}

/// Some pieces of ours for one part: each at so far from where the part is.
struct Pieces(Vec<(ShapeId, Orientation, DVec3)>);

/// Which way each shape can be mirrored, as far as that's been asked.
type Mirrors = HashMap<ShapeId, Option<IVec3>>;

/// `row`'s piece, or `shape` in its place, the way the part is.
fn piece(
    reg: &ShapeRegistry,
    row: &Row,
    shape: &str,
    part: &Part,
    mirrors: &mut Mirrors,
) -> Option<Pieces> {
    let mut origin = row.origin(reg.get(reg.by_name(row.shape)?)?);
    let mut id = reg.by_name(shape)?;
    let mut shape = reg.get(id)?;
    let mut way = part.way.after(Way::of_turn(Orientation::yaw(row.turn)));
    if way.turn().is_none() {
        // Mirrored: the piece that is its image, or the same one if that's
        // itself, turned as that needs.
        let own = *mirrors.entry(id).or_insert_with(|| mirror(shape));
        let axis = own.or_else(|| {
            id = reg.by_name(&twin(&shape.name)?)?;
            shape = reg.get(id)?;
            Some(IVec3::X)
        })?;
        let middle = shape.bounds.min + shape.bounds.max;
        origin += axis * (middle - 2 * origin);
        let over = [IVec3::X, IVec3::Y, IVec3::Z].map(|v| v * (1 - 2 * axis));
        way = way.after(Way(over));
    }
    let o = way.turn()?;
    let off = -(o.apply(origin) + shape.placement_offset(o));
    Some(Pieces(vec![(id, o, off.as_dvec3())]))
}

/// Sizes of plain pieces, big ones first.
const PLATES: [(i32, i32); 20] = [
    (16, 16),
    (8, 16),
    (6, 12),
    (8, 8),
    (6, 10),
    (4, 12),
    (6, 8),
    (4, 10),
    (6, 6),
    (4, 8),
    (4, 6),
    (2, 12),
    (2, 10),
    (4, 4),
    (2, 8),
    (2, 6),
    (1, 6),
    (2, 4),
    (2, 2),
    (1, 1),
];
const BRICKS: [(i32, i32); 13] = [
    (1, 16),
    (1, 12),
    (2, 10),
    (1, 10),
    (2, 8),
    (1, 8),
    (2, 6),
    (2, 4),
    (1, 6),
    (2, 3),
    (2, 2),
    (1, 3),
    (1, 1),
];

/// A box of so many studs along x, plates and studs along z, of plain
/// pieces: bricks as high as they go, then plates.
fn plain(reg: &ShapeRegistry, [w, high, d]: [i32; 3], part: &Part) -> Option<Pieces> {
    let mut out = Vec::new();
    let mut y = 0;
    while y < high {
        let (kind, sizes, h) = match high - y {
            3.. => ("brick", &BRICKS[..], UNITS_PER_BRICK),
            _ => ("plate", &PLATES[..], UNITS_PER_PLATE),
        };
        let mut full = vec![false; (w * d) as usize];
        for k in 0..w * d {
            let (x, z) = (k % w, k / w);
            if full[k as usize] {
                continue;
            }
            // The biggest there's room for, along or across.
            let both = sizes.iter().flat_map(|&(a, b)| [(b, a), (a, b)]);
            let free = |&(a, b): &(i32, i32)| {
                x + a <= w
                    && z + b <= d
                    && (0..a * b).all(|i| !full[((z + i / a) * w + x + i % a) as usize])
            };
            let (a, b) = both.into_iter().find(free)?;
            for i in 0..a * b {
                full[((z + i / a) * w + x + i % a) as usize] = true;
            }
            let id = reg.by_name(&format!("{kind}_{}x{}", a.min(b), a.max(b)))?;
            // Its box in the part's, whose origin is over the middle.
            let s = UNITS_PER_STUD;
            let low = IVec3::new(x * s - w * s / 2, y * UNITS_PER_PLATE, z * s - d * s / 2)
                - IVec3::Y * high * UNITS_PER_PLATE;
            let size = IVec3::new(a * s, h, b * s);
            let (p, q) = (part.way.apply(low), part.way.apply(low + size));
            // (A box is the same mirrored.)
            let across = Orientation::yaw(u8::from(a > b));
            let mut way = part.way;
            if way.turn().is_none() {
                way = way.after(LEFT_FOR_RIGHT);
            }
            out.push((id, across.then(way.turn()?), p.min(q).as_dvec3()));
        }
        y += h / UNITS_PER_PLATE;
    }
    Some(Pieces(out))
}

/// Which of ours a frame with its leaf is, how it's turned in it, and its
/// colour: by where the frame is among the parts.
type Hung = HashMap<usize, (&'static str, u8, Colour)>;

/// Put each door's leaf in the frame that's round its hinge: then they're one
/// piece here, in the leaf's colour. And those leaves that are in none.
fn doors(parts: &[Part]) -> (Hung, Vec<usize>) {
    let mut frames: HashMap<IVec3, Vec<usize>> = HashMap::new();
    // By where they are, in boxes as big as one's wide.
    let cell = |p: DVec3| (p / 40.0).floor().as_ivec3();
    for (i, p) in parts.iter().enumerate().filter(|(_, p)| is_frame(p.known)) {
        frames.entry(cell(p.at)).or_default().push(i);
    }
    let (mut hung, mut left) = (HashMap::new(), Vec::new());
    for (i, leaf) in parts.iter().enumerate() {
        if !matches!(leaf.known, Known::Leaf) {
            continue;
        }
        let near = (0..27).map(|k| cell(leaf.at) + IVec3::new(k % 3, k / 3 % 3, k / 9) - 1);
        let found = near
            .filter_map(|c| frames.get(&c))
            .flatten()
            .find_map(|&k| {
                let f = &parts[k];
                if hung.contains_key(&k) || leaf.way.0[1] != f.way.0[1] {
                    return None;
                }
                // The hinge as the frame has it.
                let from = leaf.at - f.at;
                let along = |v: IVec3| from.dot(v.as_dvec3());
                let [x, y, z] = f.way.0.map(along);
                if y.abs() > 3.0 || z.abs() > 6.0 || (x.abs() - 16.0).abs() > 4.0 {
                    return None;
                }
                // Ours has it at -x, and opens to the front.
                let turn = if x < 0.0 { 0 } else { 2 };
                let front = if x < 0.0 { f.way.0[2] } else { -f.way.0[2] };
                let shape = DOORS[usize::from(leaf.way.0[0] == front)];
                Some((k, (shape, turn, leaf.colour)))
            });
        match found {
            Some((k, door)) => drop(hung.insert(k, door)),
            None => left.push(i),
        }
    }
    (hung, left)
}

/// What's most often after the point in `all`: a model may be anywhere
/// between units, all of it.
fn between(all: impl Iterator<Item = f64>) -> f64 {
    const STEPS: f64 = 16.0;
    let mut most: BTreeMap<i64, (u32, f64)> = BTreeMap::new();
    for v in all {
        let part = v - v.floor();
        let e = most.entry((part * STEPS).round() as i64 % STEPS as i64);
        let e = e.or_insert((0, part));
        e.0 += 1;
    }
    most.into_values().max_by_key(|e| e.0).map_or(0.0, |e| e.1)
}

/// How far a piece may go to be out of others, nearest first.
fn nudges() -> Vec<I64Vec3> {
    let mut all: Vec<I64Vec3> = (0..27)
        .map(|k| I64Vec3::new(k % 3, k / 3 % 3, k / 9) - 1)
        .collect();
    all.sort_by_key(|d| d.length_squared());
    all
}

pub(super) fn place(
    models: &Models,
    reg: &ShapeRegistry,
) -> Result<(Vec<WireBrick>, Report), Error> {
    let mut walk = Walk {
        models,
        report: Report::default(),
        parts: Vec::new(),
        visits: 0,
        within: Vec::new(),
    };
    walk.model(0, colours::INHERITED[0], DMat3::IDENTITY, DVec3::ZERO)?;
    let (hung, mut lost) = doors(&walk.parts);
    if !(walk.parts.iter()).any(|p| matches!(p.known, Known::Piece(r) if r.shape == parts::AXLE)) {
        let wheels = walk.parts.iter().enumerate();
        lost.extend(wheels.filter_map(|(i, p)| matches!(p.known, Known::Wheel).then_some(i)));
    }
    for i in lost {
        let name = walk.parts[i].name.clone();
        walk.leave(&name);
    }
    let Walk {
        parts, mut report, ..
    } = walk;

    let mut made: Vec<(usize, Pieces, Colour)> = Vec::new();
    let (mut n, mut mirrors) = (0, Mirrors::new());
    for (i, part) in parts.iter().enumerate() {
        let (pieces, colour) = match part.known {
            Known::Leaf | Known::Within | Known::Wheel => continue,
            Known::Plain(size) => (plain(reg, size, part), part.colour),
            Known::Piece(row) => match hung.get(&i) {
                Some(&(shape, turn, colour)) => {
                    let row = Row { turn, ..*row };
                    (piece(reg, &row, shape, part, &mut mirrors), colour)
                }
                None => {
                    let piece = piece(reg, row, row.shape, part, &mut mirrors);
                    (piece, part.colour)
                }
            },
        };
        let Some(pieces) = pieces else {
            *report.askew.entry(part.name.clone()).or_default() += 1;
            continue;
        };
        n += pieces.0.len();
        if n > MAX_BRICKS {
            return Err(Error::TooBig);
        }
        made.push((i, pieces, colour));
    }
    // The same way off whole units for all of them.
    let every = || (made.iter()).flat_map(|(i, p, _)| p.0.iter().map(|q| parts[*i].at + q.2));
    let off = DVec3::from_array([0, 1, 2].map(|k| between(every().map(|p| p[k]))));
    let low = every().fold(DVec3::INFINITY, DVec3::min);
    let high = every().fold(DVec3::NEG_INFINITY, DVec3::max);
    if (high - low).max_element() > MAX_SIZE as f64 {
        return Err(Error::TooBig);
    }

    let mut world = World::new();
    let mut bricks: Vec<Brick> = Vec::with_capacity(n);
    let nudges = nudges();
    for (i, pieces, colour) in &made {
        let part = &parts[*i];
        let there = |by: I64Vec3| -> Vec<Brick> {
            (pieces.0.iter())
                .map(|&(shape, orient, p)| Brick {
                    kind: BrickKind {
                        shape,
                        colour: *colour,
                    },
                    pos: (part.at + p - off - low.floor()).round().as_i64vec3() + by,
                    orient,
                    flags: Default::default(),
                    state: 0,
                })
                .collect()
        };
        let free = |b: &Brick| world.overlapping(reg, b).is_empty();
        let fit = nudges
            .iter()
            .map(|&by| there(by))
            .find(|b| b.iter().all(free));
        let Some(fit) = fit else {
            *report.inside.entry(part.name.clone()).or_default() += 1;
            continue;
        };
        for b in fit {
            // (They don't overlap each other.)
            if world.place(reg, b).is_ok() {
                bricks.push(b);
            }
        }
        match part.known {
            Known::Plain(_) => *report.plain.entry(part.name.clone()).or_default() += 1,
            _ => report.came += 1,
        }
    }
    let round = around(reg, &bricks).ok_or(Error::Empty)?;
    if (round.max - round.min).max_element() > MAX_SIZE {
        return Err(Error::TooBig);
    }
    for b in &mut bricks {
        b.pos -= round.min;
    }
    Ok((bricks.iter().map(WireBrick::new).collect(), report))
}
