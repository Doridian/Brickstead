//! Plans as files (`.sbplan`). They're given from hand to hand, so one may
//! come from a stranger, and from another version of the game: shapes and
//! colours are by name, what there's too much of is refused before there's
//! room made for it, and what isn't known is left out and told of.
//!
//! ```text
//! file    := "SBPLAN" | format u16 | crc32 u32 of the rest | zstd of body
//! body    := name | flags u8 | shapes: names | colours: names
//!            | count varint | y | z | x | shape | colour | orient u8
//!            | states | cables
//! name    := len varint, bytes (UTF-8)
//! names   := count varint, then as many names
//! y, z, x := per brick, in order of (y, z, x): zigzag varint on from the last
//! shape, colour := per brick: which of the names, varint
//! states  := count varint, then per brick with a setting: how many bricks on
//!            from the last varint, its setting varint
//! cables  := count varint, then per cable: a as 3 zigzag varints, b - a as 3
//!            more, da u8, db u8, kind u8, colour varint
//! ```

use std::collections::BTreeMap;

use glam::I64Vec3;
use thiserror::Error;

use super::{MAX_BRICKS, MAX_CABLES, MAX_SIZE, Plan, clean_name};
use crate::cable::Cable;
use crate::colour;
use crate::compress::{compress, decompress_upto};
use crate::encode::{DecodeError, Reader, put_varint};
use crate::migrate::{self, Became};
use crate::protocol::WireBrick;
use crate::shape::{Colour, ShapeId, ShapeRegistry};
use crate::world::{Brick, World};

/// What a plan's file is called at the end.
pub const EXTENSION: &str = "sbplan";
/// Goes up when the form changes; those before it are still read.
pub const FORMAT_VERSION: u16 = 1;
/// No file is bigger, nor what's in it once it's unpacked.
pub const MAX_FILE: usize = 4 << 20;
const MAX_BODY: usize = 8 << 20;

/// More shapes or colours than there'll ever be.
const MAX_NAMES: usize = 4096;

const MAGIC: &[u8; 6] = b"SBPLAN";
/// Before the packed part: the magic, the format and the checksum.
const HEAD: usize = 12;
const LOOSE: u8 = 1;
/// What a colour that isn't known is drawn in instead.
const INSTEAD: Colour = colour::LIGHT_GREY;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("this isn't a plan")]
    NotOne,
    #[error("this plan is from a newer version of the game")]
    Newer,
    #[error("this plan is damaged")]
    Damaged,
    #[error("this plan is too big: {MAX_BRICKS} pieces and 640 studs are the most")]
    TooBig,
    #[error("there's nothing in this plan that this version of the game knows")]
    Empty,
}

impl From<DecodeError> for PlanError {
    fn from(_: DecodeError) -> Self {
        Self::Damaged
    }
}

/// What of a file didn't come in as it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Missing {
    /// Shapes there are none of: how many pieces were left out.
    pub shapes: BTreeMap<String, u32>,
    /// Colours there are none of: how many pieces have another.
    pub colours: BTreeMap<String, u32>,
    /// Pieces left out as they're in others, or nowhere.
    pub misplaced: u32,
    /// Cables left out, as an end is on nothing.
    pub cables: u32,
}

impl Missing {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Pieces left out altogether.
    pub fn pieces(&self) -> u32 {
        self.shapes.values().sum::<u32>() + self.misplaced
    }

    /// What to tell a player, a line for each thing; none if all's there.
    pub fn say(&self) -> Vec<String> {
        let list = |of: &BTreeMap<String, u32>| {
            let mut some: Vec<_> = (of.iter().take(3))
                .map(|(name, n)| format!("{n} x {}", name.replace('_', " ")))
                .collect();
            if of.len() > 3 {
                some.push(format!("{} more kinds", of.len() - 3));
            }
            some.join(", ")
        };
        let mut out = Vec::new();
        if !self.shapes.is_empty() {
            out.push(format!(
                "left out, not in this version: {}",
                list(&self.shapes)
            ));
        }
        if !self.colours.is_empty() {
            out.push(format!(
                "in grey for a colour not known: {}",
                list(&self.colours)
            ));
        }
        if self.misplaced > 0 {
            out.push(format!("left out, inside others: {}", self.misplaced));
        }
        if self.cables > 0 {
            out.push(format!("cables left out: {}", self.cables));
        }
        out
    }
}

fn put_name(out: &mut Vec<u8>, name: &str) {
    put_varint(out, name.len() as u64);
    out.extend_from_slice(name.as_bytes());
}

fn put_signed(out: &mut Vec<u8>, d: i64) {
    put_varint(out, ((d << 1) ^ (d >> 63)) as u64);
}

/// The number of `v` in `all`, put there if it isn't.
fn number(all: &mut Vec<u16>, v: u16) -> u64 {
    let k = all.iter().position(|&o| o == v).unwrap_or_else(|| {
        all.push(v);
        all.len() - 1
    });
    k as u64
}

fn signed(r: &mut Reader) -> Result<i64, PlanError> {
    let z = r.varint()?;
    Ok((z >> 1) as i64 ^ -((z & 1) as i64))
}

/// A length, no more than there are bytes left (each thing takes one at
/// least), so that nothing's made room for that isn't there.
fn count(r: &mut Reader) -> Result<usize, PlanError> {
    let left = r.0.len();
    Ok(r.len(left)?)
}

fn name(r: &mut Reader) -> Result<String, PlanError> {
    let len = count(r)?;
    let bytes = r.bytes(len)?;
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

fn names(r: &mut Reader) -> Result<Vec<String>, PlanError> {
    let n = count(r)?;
    if n > MAX_NAMES {
        return Err(PlanError::Damaged);
    }
    (0..n).map(|_| name(r)).collect()
}

/// `n` numbers less than `under`.
fn numbers(r: &mut Reader, n: usize, under: usize) -> Result<Vec<usize>, PlanError> {
    let one = |r: &mut Reader| match r.varint()? {
        v if v < under as u64 => Ok(v as usize),
        _ => Err(PlanError::Damaged),
    };
    (0..n).map(|_| one(r)).collect()
}

/// `n` places along an axis, each said from the one before.
fn along(r: &mut Reader, n: usize) -> Result<Vec<i64>, PlanError> {
    let mut at = 0i64;
    let mut next = |r: &mut Reader| {
        at = at.wrapping_add(signed(r)?);
        Ok(at)
    };
    (0..n).map(|_| next(r)).collect()
}

impl Plan {
    /// It as a file has it.
    pub fn write(&self, reg: &ShapeRegistry) -> Vec<u8> {
        let mut bricks: Vec<&WireBrick> = (self.bricks.iter())
            .filter(|b| b.brick(reg).is_some())
            .collect();
        bricks.sort_by_key(|b| (b.pos[1], b.pos[2], b.pos[0], b.shape, b.orient));
        let (mut shapes, mut colours) = (Vec::new(), Vec::new());
        let of_shape: Vec<_> = bricks
            .iter()
            .map(|b| number(&mut shapes, b.shape))
            .collect();
        let of_colour: Vec<_> = (bricks.iter())
            .map(|b| number(&mut colours, b.colour))
            .collect();
        let cables: Vec<_> = (self.cables.iter())
            .filter(|c| c.valid())
            .map(|c| (c, number(&mut colours, c.colour)))
            .collect();

        let mut out = Vec::with_capacity(64 + bricks.len() * 8);
        put_name(&mut out, &self.name);
        out.push(if self.loose { LOOSE } else { 0 });
        put_varint(&mut out, shapes.len() as u64);
        for &s in &shapes {
            put_name(&mut out, reg.get(ShapeId(s)).map_or("", |s| &s.name));
        }
        put_varint(&mut out, colours.len() as u64);
        for &c in &colours {
            put_name(&mut out, colour::get(Colour(c)).map_or("", |c| c.name));
        }
        put_varint(&mut out, bricks.len() as u64);
        for axis in [1, 2, 0] {
            let mut last = 0;
            for b in &bricks {
                put_signed(&mut out, b.pos[axis] - last);
                last = b.pos[axis];
            }
        }
        for k in of_shape.into_iter().chain(of_colour) {
            put_varint(&mut out, k);
        }
        out.extend(bricks.iter().map(|b| b.orient));
        let set: Vec<_> = (bricks.iter().enumerate())
            .filter(|(_, b)| b.state != 0)
            .collect();
        put_varint(&mut out, set.len() as u64);
        let mut last = 0;
        for (i, b) in set {
            put_varint(&mut out, (i - last) as u64);
            put_varint(&mut out, b.state as u64);
            last = i;
        }
        put_varint(&mut out, cables.len() as u64);
        for (c, colour) in cables {
            c.a.iter().for_each(|v| put_signed(&mut out, *v));
            for k in 0..3 {
                put_signed(&mut out, c.b[k] - c.a[k]);
            }
            out.extend([c.da, c.db, c.kind]);
            put_varint(&mut out, colour);
        }

        let packed = compress(&out);
        let mut file = Vec::with_capacity(HEAD + packed.len());
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        file.extend_from_slice(&crc32fast::hash(&packed).to_le_bytes());
        file.extend(packed);
        file
    }

    /// Whether `data` says it's a plan's file.
    pub fn is_file(data: &[u8]) -> bool {
        data.starts_with(MAGIC)
    }

    /// The plan in a file, and what of it is missing here.
    pub fn read(data: &[u8], reg: &ShapeRegistry) -> Result<(Self, Missing), PlanError> {
        if data.len() < HEAD || !Self::is_file(data) {
            return Err(PlanError::NotOne);
        }
        if data.len() > MAX_FILE {
            return Err(PlanError::TooBig);
        }
        let (head, packed) = data.split_at(HEAD);
        match u16::from_le_bytes([head[6], head[7]]) {
            0 => return Err(PlanError::NotOne),
            FORMAT_VERSION => {}
            _ => return Err(PlanError::Newer),
        }
        if crc32fast::hash(packed).to_le_bytes() != head[8..] {
            return Err(PlanError::Damaged);
        }
        let body = decompress_upto(packed, MAX_BODY).map_err(|_| PlanError::Damaged)?;
        Self::read_body(&mut Reader(&body), reg)
    }

    fn read_body(r: &mut Reader, reg: &ShapeRegistry) -> Result<(Self, Missing), PlanError> {
        let called = name(r)?;
        let loose = r.bytes(1)?[0] & LOOSE != 0;
        let (shapes, colours) = (names(r)?, names(r)?);
        let n = r.varint()?;
        if n > MAX_BRICKS as u64 {
            return Err(PlanError::TooBig);
        }
        let n = n as usize;
        let (y, z, x) = (along(r, n)?, along(r, n)?, along(r, n)?);
        let of_shape = numbers(r, n, shapes.len())?;
        let of_colour = numbers(r, n, colours.len())?;
        let orients = r.bytes(n)?;
        let mut states = vec![0; n];
        let mut i = 0usize;
        for _ in 0..count(r)? {
            i = i.saturating_add(r.varint()? as usize);
            let state = u32::try_from(r.varint()?).map_err(|_| PlanError::Damaged)?;
            *states.get_mut(i).ok_or(PlanError::Damaged)? = state;
        }

        let mut missing = Missing::default();
        let known: Vec<_> = colours.iter().map(|c| migrate::colour(c)).collect();
        let mut bricks = Vec::with_capacity(n);
        for i in 0..n {
            let colour = known[of_colour[i]].unwrap_or(INSTEAD);
            let (shape, colour, usual) = match migrate::brick(reg, &shapes[of_shape[i]], colour) {
                Some(Became::Brick {
                    shape,
                    colour,
                    state,
                }) => (shape, colour, state),
                Some(Became::Gone) | None => {
                    let of = missing.shapes.entry(shapes[of_shape[i]].clone());
                    *of.or_default() += 1;
                    continue;
                }
            };
            let wire = WireBrick {
                shape: shape.0,
                colour: colour.0,
                pos: [x[i], y[i], z[i]],
                orient: orients[i],
                state: if states[i] == 0 { usual } else { states[i] },
            };
            // (Of its own colours, it needn't be known.)
            let own = reg.get(shape).is_some_and(|s| s.paint.is_some());
            if known[of_colour[i]].is_none() && !own {
                let of = missing.colours.entry(colours[of_colour[i]].clone());
                *of.or_default() += 1;
            }
            match wire.brick(reg) {
                Some(b) if within(b.pos) => bricks.push(b),
                _ => missing.misplaced += 1,
            }
        }

        let mut cables = Vec::new();
        for _ in 0..count(r)? {
            let mut six = [0; 6];
            for v in &mut six {
                *v = signed(r)?;
            }
            let a = I64Vec3::new(six[0], six[1], six[2]);
            let to = I64Vec3::new(six[3], six[4], six[5]);
            let byte = r.bytes(3)?;
            let colour = numbers(r, 1, colours.len())?[0];
            let cable = Cable {
                a: a.to_array(),
                b: a.wrapping_add(to).to_array(),
                da: byte[0],
                db: byte[1],
                kind: byte[2],
                colour: known[colour].unwrap_or(INSTEAD).0,
            };
            let there = within(cable.a()) && within(cable.b());
            if there && cable.valid() && cables.len() < MAX_CABLES {
                cables.push(cable);
            } else {
                missing.cables += 1;
            }
        }
        if !r.0.is_empty() {
            return Err(PlanError::Damaged);
        }
        let plan = tidied(reg, (&called, loose), bricks, cables, &mut missing);
        if plan.bricks.is_empty() {
            return Err(PlanError::Empty);
        }
        if plan.size(reg).max_element() > MAX_SIZE {
            return Err(PlanError::TooBig);
        }
        Ok((plan, missing))
    }
}

/// Whether something of a plan's can be there, before the lowest corner's
/// put at the origin.
fn within(p: I64Vec3) -> bool {
    p.cmpge(I64Vec3::splat(-2 * MAX_SIZE)).all() && p.cmple(I64Vec3::splat(2 * MAX_SIZE)).all()
}

/// A plan of these, less the bricks that are in others and the cables that
/// aren't between two.
fn tidied(
    reg: &ShapeRegistry,
    (name, loose): (&str, bool),
    mut bricks: Vec<Brick>,
    mut cables: Vec<Cable>,
    missing: &mut Missing,
) -> Plan {
    let mut world = World::new();
    bricks.retain(|&b| {
        let fits = world.place(reg, b).is_ok();
        missing.misplaced += !fits as u32;
        fits
    });
    let exits = crate::craft::exits(reg, &bricks);
    cables.retain(|c| {
        let tied = exits.contains(&c.a()) && exits.contains(&c.b());
        missing.cables += !tied as u32;
        tied
    });
    Plan::of(reg, &clean_name(name), loose, &bricks, &cables)
}

#[cfg(test)]
mod tests;
