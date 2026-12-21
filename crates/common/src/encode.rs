//! Section blob encoding, for saves and the network.
//!
//! ```text
//! blob    := format u16 | gen_version u16 | flags u8 | version varint
//!            | palette | count varint | keys | kinds | meta | state
//! palette := len varint, then per entry: name_len varint, name, colour varint
//! keys    := per brick, sorted: varint delta of the position's sort key
//! kinds   := per brick: palette index varint
//! meta    := per brick: orientation (5 bits) | flags << 5
//! state   := count varint, then per cable (§5.4): a's sort key varint,
//!            b - a as 3 zigzag varints, kind | da << 2 | db << 5 u8,
//!            colour varint
//!            | count varint, then per brick with a setting (format 2
//!            on), in order: how many bricks on from the last varint, its
//!            setting varint
//! water   := (format 3 on) count varint, then per wet column, in order:
//!            how many columns on from the last varint, span count
//!            varint, then per span: lo - last hi varint, hi - lo
//!            varint, kind u8 (`Span::kind`; steps of a sixteenth of a unit)
//! ```
//!
//! Before format 3 water was bricks of the water colour: they're turned
//! into the section's water as it's read (the parts inside it).
//!
//! Columns are stored separately (all keys, then all kinds, ...) because
//! like values next to each other compress much better. Shapes are stored
//! by name so blobs survive shape registry changes. The result is meant
//! to be passed through [`crate::compress`].

use std::collections::HashMap;

use glam::IVec3;
use thiserror::Error;

use crate::cable::{CableKind, LocalCable};
use crate::lattice::{LocalPos, SECTION_SIZE};
use crate::migrate::Became;
use crate::orientation::Orientation;
use crate::section::{BrickFlags, Section, SectionBrick};
use crate::shape::{BrickKind, Colour, ShapeRegistry};

pub const FORMAT_VERSION: u16 = 4;

/// Section metadata stored alongside its bricks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionMeta {
    /// Worldgen version that generated this section.
    pub gen_version: u16,
    /// Unchanged since generation.
    pub pristine: bool,
}

const FLAG_PRISTINE: u8 = 1;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("blob ended early")]
    Truncated,
    #[error("unsupported format version {0}")]
    Format(u16),
    #[error("unknown shape {0:?}")]
    UnknownShape(String),
    #[error("invalid data: {0}")]
    Invalid(&'static str),
}

/// Order bricks are written in. Linear order makes regular patterns
/// produce identical deltas, which compresses far better than Morton order
/// (see `order_comparison` test).
fn sort_key(p: IVec3) -> u32 {
    let s = SECTION_SIZE as u32;
    (p.y as u32 * s + p.z as u32) * s + p.x as u32
}

fn from_sort_key(k: u32) -> Option<IVec3> {
    let s = SECTION_SIZE as u32;
    let p = IVec3::new((k % s) as i32, (k / s / s) as i32, (k / s % s) as i32);
    (p.y < SECTION_SIZE).then_some(p)
}

pub fn encode(section: &Section, reg: &ShapeRegistry, meta: SectionMeta) -> Vec<u8> {
    encode_with(section, reg, meta, sort_key)
}

fn encode_with(
    section: &Section,
    reg: &ShapeRegistry,
    meta: SectionMeta,
    key: impl Fn(IVec3) -> u32,
) -> Vec<u8> {
    let mut bricks: Vec<(u32, SectionBrick)> =
        section.iter().map(|(_, b)| (key(b.pos.get()), b)).collect();
    bricks.sort_unstable_by_key(|&(k, b)| (k, b.kind, b.orient));

    // Compact palette in first-use order.
    let mut palette: Vec<BrickKind> = Vec::new();
    let mut index: HashMap<BrickKind, u64> = HashMap::new();
    for (_, b) in &bricks {
        index.entry(b.kind).or_insert_with(|| {
            palette.push(b.kind);
            palette.len() as u64 - 1
        });
    }

    let mut out = Vec::with_capacity(16 + bricks.len() * 4);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&meta.gen_version.to_le_bytes());
    out.push(if meta.pristine { FLAG_PRISTINE } else { 0 });
    put_varint(&mut out, section.version());

    put_varint(&mut out, palette.len() as u64);
    for kind in &palette {
        let name = &reg
            .get(kind.shape)
            .expect("section holds unknown shape")
            .name;
        put_varint(&mut out, name.len() as u64);
        out.extend_from_slice(name.as_bytes());
        put_varint(&mut out, kind.colour.0 as u64);
    }

    put_varint(&mut out, bricks.len() as u64);
    let mut prev = 0u32;
    for &(k, _) in &bricks {
        put_varint(&mut out, (k - prev) as u64);
        prev = k;
    }
    for (_, b) in &bricks {
        put_varint(&mut out, index[&b.kind]);
    }
    for (_, b) in &bricks {
        debug_assert!(b.flags.0 < 8, "flags must fit in 3 bits");
        out.push(b.orient.index() | b.flags.0 << 5);
    }
    put_varint(&mut out, section.cables().len() as u64);
    for c in section.cables() {
        put_varint(&mut out, sort_key(c.a) as u64);
        for k in 0..3 {
            let d = c.to_b[k] as i64;
            put_varint(&mut out, ((d << 1) ^ (d >> 63)) as u64);
        }
        out.push(c.kind.index() | c.da << 2 | c.db << 5);
        put_varint(&mut out, c.colour.0 as u64);
    }
    let set: Vec<_> = bricks
        .iter()
        .enumerate()
        .filter(|(_, (_, b))| b.state != 0)
        .map(|(i, (_, b))| (i, b.state))
        .collect();
    put_varint(&mut out, set.len() as u64);
    let mut prev = 0;
    for (i, v) in set {
        put_varint(&mut out, (i - prev) as u64);
        put_varint(&mut out, v as u64);
        prev = i;
    }
    let water = section.water();
    put_varint(&mut out, water.columns().count() as u64);
    let mut prev = 0;
    for (x, z, spans) in water.columns() {
        let k = x + z * crate::water::COLS;
        put_varint(&mut out, (k - prev) as u64);
        prev = k;
        put_varint(&mut out, spans.len() as u64);
        let mut last = 0;
        for s in spans {
            put_varint(&mut out, (s.lo - last) as u64);
            put_varint(&mut out, (s.hi - s.lo) as u64);
            out.push(s.kind());
            last = s.hi;
        }
    }
    out
}

pub fn decode(data: &[u8], reg: &ShapeRegistry) -> Result<(Section, SectionMeta), DecodeError> {
    let mut r = Reader(data);
    let format = u16::from_le_bytes(r.bytes(2)?.try_into().unwrap());
    // Format 1 had no brick settings, 2 no water of its own, 3 no other
    // fluids.
    if !(1..=FORMAT_VERSION).contains(&format) {
        return Err(DecodeError::Format(format));
    }
    let gen_version = u16::from_le_bytes(r.bytes(2)?.try_into().unwrap());
    let flags = r.bytes(1)?[0];
    let version = r.varint()?;

    let palette_len = r.len(data.len())?;
    let mut palette = Vec::with_capacity(palette_len);
    for _ in 0..palette_len {
        let name_len = r.len(data.len())?;
        let name = std::str::from_utf8(r.bytes(name_len)?)
            .map_err(|_| DecodeError::Invalid("shape name is not UTF-8"))?;
        let colour = u16::try_from(r.varint()?).map_err(|_| DecodeError::Invalid("colour"))?;
        // What's since been retired comes back as what took its place.
        palette.push(
            crate::migrate::brick(reg, name, Colour(colour))
                .ok_or_else(|| DecodeError::UnknownShape(name.to_owned()))?,
        );
    }

    let count = r.len(data.len())?;
    let mut keys = Vec::with_capacity(count);
    let mut k = 0u64;
    for _ in 0..count {
        k = k.saturating_add(r.varint()?);
        let key = u32::try_from(k).map_err(|_| DecodeError::Invalid("position"))?;
        keys.push(from_sort_key(key).ok_or(DecodeError::Invalid("position"))?);
    }
    let mut kinds = Vec::with_capacity(count);
    for _ in 0..count {
        let i = r.varint()? as usize;
        kinds.push(
            *palette
                .get(i)
                .ok_or(DecodeError::Invalid("palette index"))?,
        );
    }
    let meta_bytes = r.bytes(count)?;
    let cable_count = r.len(data.len())?;
    let mut cables = Vec::with_capacity(cable_count);
    for _ in 0..cable_count {
        let key = u32::try_from(r.varint()?).map_err(|_| DecodeError::Invalid("cable"))?;
        let a = from_sort_key(key).ok_or(DecodeError::Invalid("cable"))?;
        let mut to_b = IVec3::ZERO;
        for k in 0..3 {
            let z = r.varint()?;
            let d = (z >> 1) as i64 ^ -((z & 1) as i64);
            to_b[k] = i32::try_from(d).map_err(|_| DecodeError::Invalid("cable"))?;
        }
        let byte = r.bytes(1)?[0];
        let kind = CableKind::from_index(byte & 3).ok_or(DecodeError::Invalid("cable kind"))?;
        let (da, db) = (byte >> 2 & 7, byte >> 5);
        if da >= 6 || db >= 6 {
            return Err(DecodeError::Invalid("cable direction"));
        }
        let colour = u16::try_from(r.varint()?).map_err(|_| DecodeError::Invalid("colour"))?;
        cables.push(LocalCable {
            a,
            to_b,
            da,
            db,
            kind,
            colour: Colour(colour),
        });
    }
    let mut states: Vec<u32> = kinds
        .iter()
        .map(|k| match k {
            Became::Brick { state, .. } => *state,
            _ => 0,
        })
        .collect();
    if format >= 2 {
        let mut i = 0usize;
        for _ in 0..r.len(data.len())? {
            i = i.saturating_add(r.varint()? as usize);
            let v = u32::try_from(r.varint()?).map_err(|_| DecodeError::Invalid("setting"))?;
            *states.get_mut(i).ok_or(DecodeError::Invalid("setting"))? = v;
        }
    }
    let mut water = crate::water::Water::default();
    if format >= 3 {
        use crate::water::{COLS, HEIGHT, Span};
        let mut k = 0usize;
        let bad = || DecodeError::Invalid("water");
        for n in 0..r.len(COLS * COLS)? {
            k = k.saturating_add(r.varint()? as usize);
            if k >= COLS * COLS || (n > 0 && k == 0) {
                return Err(bad());
            }
            let mut spans = Vec::new();
            let mut last = 0u64;
            for _ in 0..r.len(HEIGHT as usize)? {
                let lo = last.saturating_add(r.varint()?);
                let hi = lo.saturating_add(r.varint()?);
                if hi > HEIGHT as u64 {
                    return Err(bad());
                }
                // (Format 3 only had water: the same bytes.)
                let kind = r.bytes(1)?[0];
                spans.push(Span::of_kind(lo as u16, hi as u16, kind).ok_or_else(bad)?);
                last = hi;
            }
            water.set(k % COLS, k / COLS, spans);
        }
    }
    if !r.0.is_empty() {
        return Err(DecodeError::Invalid("trailing data"));
    }

    let mut section = Section::new();
    for (((pos, became), &m), state) in keys.into_iter().zip(kinds).zip(meta_bytes).zip(states) {
        let orient = Orientation::new(m & 0x1f).ok_or(DecodeError::Invalid("orientation"))?;
        let kind = match became {
            Became::Brick { shape, colour, .. } => BrickKind { shape, colour },
            Became::Gone => continue,
            Became::Fluid { shape, fluid } => {
                let Some(sh) = reg.get(shape) else { continue };
                for b in sh.placed_boxes(orient) {
                    let b = b.translate(pos);
                    let q = crate::water::Q as i32;
                    let (lo, hi) = (b.min.y.max(0) * q, b.max.y.min(SECTION_SIZE) * q);
                    let stud = crate::lattice::UNITS_PER_STUD;
                    for z in (b.min.z.max(0) / stud)..(b.max.z.min(SECTION_SIZE) / stud) {
                        for x in (b.min.x.max(0) / stud)..(b.max.x.min(SECTION_SIZE) / stud) {
                            if hi > lo {
                                let (x, z) = (x as usize, z as usize);
                                let mut spans = water.column(x, z).to_vec();
                                spans.push(crate::water::Span {
                                    lo: lo as u16,
                                    hi: hi as u16,
                                    natural: true,
                                    fluid,
                                });
                                water.set(x, z, spans);
                            }
                        }
                    }
                }
                continue;
            }
        };
        section.insert(
            reg,
            SectionBrick {
                kind,
                pos: LocalPos::new(pos),
                orient,
                flags: BrickFlags(m >> 5),
                state,
            },
        );
    }
    for c in cables {
        section.add_cable(c);
    }
    section.put_water(water);

    section.set_version(version);
    Ok((
        section,
        SectionMeta {
            gen_version,
            pristine: flags & FLAG_PRISTINE != 0,
        },
    ))
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.0.len() < n {
            return Err(DecodeError::Truncated);
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn varint(&mut self) -> Result<u64, DecodeError> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.bytes(1)?[0];
            v |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(DecodeError::Invalid("varint too long"))
    }

    /// A length that cannot exceed the blob size, so corrupt data cannot
    /// trigger huge allocations.
    fn len(&mut self, limit: usize) -> Result<usize, DecodeError> {
        let n = self.varint()?;
        usize::try_from(n)
            .ok()
            .filter(|&n| n <= limit)
            .ok_or(DecodeError::Invalid("length"))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use glam::I64Vec3;

    use super::*;
    use crate::compress::{compress, decompress};
    use crate::lattice::SectionPos;
    use crate::world::{Brick, World};

    /// Fill section (0,0,0) with running-bond 2x4 bricks up to a height
    /// field, with colour chosen by `colour(x, y, z)`.
    pub(crate) fn terrain(
        reg: &ShapeRegistry,
        height: impl Fn(i32, i32) -> i32,
        colour: impl Fn(i32, i32, i32) -> u16,
    ) -> Section {
        let shape = reg.by_name("brick_2x4").unwrap();
        let mut w = World::new();
        for course in 0..SECTION_SIZE / 12 {
            let y = course * 12;
            let z0 = if course % 2 == 0 { 0 } else { 20 };
            for x in (0..SECTION_SIZE).step_by(20) {
                for z in (z0..SECTION_SIZE).step_by(40) {
                    if y + 12 > height(x, z) {
                        continue;
                    }
                    let brick = Brick {
                        kind: BrickKind {
                            shape,
                            colour: Colour(colour(x, y, z)),
                        },
                        pos: I64Vec3::new(x as i64, y as i64, z as i64),
                        orient: Orientation::IDENTITY,
                        flags: BrickFlags::NATURAL,
                        state: 0,
                    };
                    w.place(reg, brick).expect("pattern does not overlap");
                }
            }
        }
        w.remove_section(SectionPos::default())
            .map(std::sync::Arc::unwrap_or_clone)
            .unwrap_or_default()
    }

    fn hilly(x: i32, z: i32) -> i32 {
        let (x, z) = (x as f32, z as f32);
        (320.0 + 120.0 * (x / 97.0).sin() * (z / 131.0).cos() + 40.0 * (x / 23.0 + z / 37.0).sin())
            as i32
    }

    fn layered(_x: i32, y: i32, _z: i32) -> u16 {
        (y / 120) as u16
    }

    /// Pseudo-random colour out of 8 (a splitmix64 finaliser), as a worst case.
    fn hash_colour(x: i32, y: i32, z: i32) -> u16 {
        let mut h = (x as u64) << 40 ^ (y as u64) << 20 ^ z as u64;
        h = (h ^ h >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
        h = (h ^ h >> 27).wrapping_mul(0x94d049bb133111eb);
        ((h ^ h >> 31) % 8) as u16
    }

    fn sensor(reg: &ShapeRegistry, name: &str, x: i32, state: u32) -> SectionBrick {
        SectionBrick {
            kind: BrickKind {
                shape: reg.by_name(name).unwrap(),
                colour: Colour(1),
            },
            pos: LocalPos::new(IVec3::new(x, 0, 0)),
            orient: Orientation::default(),
            flags: BrickFlags::default(),
            state,
        }
    }

    #[test]
    fn settings_round_trip() {
        use crate::power::Key;
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        s.insert(&reg, sensor(&reg, "key_sensor", 0, Key::SPACE.code()));
        s.insert(&reg, sensor(&reg, "key_sensor", 40, 0));
        s.insert(&reg, sensor(&reg, "key_sensor", 80, Key::LEFT.code()));
        let blob = encode(&s, &reg, SectionMeta::default());
        let (back, _) = decode(&blob, &reg).unwrap();
        let mut got: Vec<(i32, u32)> = back.iter().map(|(_, b)| (b.pos.get().x, b.state)).collect();
        got.sort();
        assert_eq!(
            got,
            vec![(0, Key::SPACE.code()), (40, 0), (80, Key::LEFT.code())]
        );
    }

    /// A section saved in format 1, with a key sensor for each key: it
    /// comes back with the one key sensor, set to that key.
    #[test]
    fn retired_key_sensors_come_back_set() {
        use crate::power::Key;
        // The registry as it was, with key_shift.
        let mut old = ShapeRegistry::builtin();
        old.register(crate::shape::BrickShape::cuboid("key_shift", 2, 1, 2))
            .unwrap();
        let mut s = Section::new();
        s.insert(&old, sensor(&old, "key_shift", 0, 0));
        s.insert(&old, sensor(&old, "plate_2x2", 40, 0));
        let mut blob = encode(&s, &old, SectionMeta::default());
        // As format 1 wrote it: no settings (or water) at the end.
        blob[..2].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(blob.pop(), Some(0));
        assert_eq!(blob.pop(), Some(0));

        let reg = ShapeRegistry::builtin();
        let (back, _) = decode(&blob, &reg).unwrap();
        let mut got: Vec<(String, u32)> = back
            .iter()
            .map(|(_, b)| (reg.get(b.kind.shape).unwrap().name.clone(), b.state))
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                ("key_sensor".into(), Key::SHIFT.code()),
                ("plate_2x2".into(), 0)
            ]
        );
        // And saved again, in this format.
        let (again, _) = decode(&encode(&back, &reg, SectionMeta::default()), &reg).unwrap();
        assert_eq!(
            again
                .iter()
                .filter(|(_, b)| b.state == Key::SHIFT.code())
                .count(),
            1
        );
    }

    /// Format 2 had water as bricks of its colour, and no water at the end:
    /// they come back as natural water, and the other bricks as they were.
    #[test]
    fn water_bricks_come_back_as_water() {
        use crate::water::{Fluid, Q};
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        for (x, colour) in [(0, Fluid::Water.colour()), (40, crate::colour::RED)] {
            let mut b = sensor(&reg, "plate_2x2", x, 0);
            b.kind.colour = colour;
            s.insert(&reg, b);
        }
        let mut blob = encode(&s, &reg, SectionMeta::default());
        blob[..2].copy_from_slice(&2u16.to_le_bytes());
        assert_eq!(blob.pop(), Some(0), "no water");
        let (back, _) = decode(&blob, &reg).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back.iter().next().unwrap().1.pos.get().x, 40);
        let wet: Vec<_> = back.water().columns().collect();
        assert_eq!(wet.len(), 4, "a 2x2's studs");
        for (_, _, spans) in wet {
            let sp = spans[0];
            assert_eq!((sp.lo, sp.hi), (0, 4 * Q as u16));
            assert!(sp.natural && sp.fluid == Fluid::Water);
        }
    }

    /// Format 3 had water of its own, written as now.
    #[test]
    fn format_3_water_is_read() {
        use crate::water::{Fluid, Span};
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        let span = |lo, hi, natural| Span {
            lo,
            hi,
            natural,
            fluid: Fluid::Water,
        };
        let mut water = crate::water::Water::default();
        water.set(3, 5, vec![span(10, 200, true), span(300, 301, false)]);
        s.put_water(water);
        let mut blob = encode(&s, &reg, SectionMeta::default());
        blob[..2].copy_from_slice(&3u16.to_le_bytes());
        let (back, _) = decode(&blob, &reg).unwrap();
        assert_eq!(back.water().column(3, 5), s.water().column(3, 5));
        assert_eq!(back.water().columns().count(), 1);
    }

    #[test]
    fn cables_round_trip() {
        use crate::cable::{CableKind, LocalCable};
        let reg = ShapeRegistry::builtin();
        let mut s = Section::new();
        let c = LocalCable {
            a: IVec3::new(15, 6, 600),
            to_b: IVec3::new(-300, -40, 25),
            da: 5,
            db: 2,
            kind: CableKind::Fiber,
            colour: Colour(9),
        };
        s.add_cable(c);
        let blob = encode(&s, &reg, SectionMeta::default());
        let (back, _) = decode(&blob, &reg).unwrap();
        assert_eq!(back.cables(), &[c]);
        assert_eq!(back.version(), s.version());
    }

    #[test]
    fn round_trip() {
        let reg = ShapeRegistry::builtin();
        let section = terrain(&reg, hilly, hash_colour);
        let meta = SectionMeta {
            gen_version: 7,
            pristine: true,
        };
        let blob = encode(&section, &reg, meta);
        let (decoded, decoded_meta) = decode(&decompress(&compress(&blob)).unwrap(), &reg).unwrap();
        assert_eq!(decoded_meta, meta);
        assert_eq!(decoded.version(), section.version());
        let mut a: Vec<_> = section.iter().map(|(_, b)| b).collect();
        let mut b: Vec<_> = decoded.iter().map(|(_, b)| b).collect();
        let key = |b: &SectionBrick| (sort_key(b.pos.get()), b.kind, b.orient);
        a.sort_by_key(key);
        b.sort_by_key(key);
        assert_eq!(a.len(), b.len());
        if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) {
            panic!("first difference at {i}: {:?} vs {:?}", a[i], b[i]);
        }
        assert_eq!(encode(&decoded, &reg, meta), blob, "encoding is canonical");
    }

    #[test]
    fn rejects_garbage() {
        let reg = ShapeRegistry::builtin();
        let blob = encode(
            &terrain(&reg, |_, _| 24, layered),
            &reg,
            SectionMeta::default(),
        );
        for cut in [0, 3, 10, blob.len() - 1] {
            assert!(decode(&blob[..cut], &reg).is_err(), "cut at {cut}");
        }
        let mut bad = blob.clone();
        bad[0] = 99;
        assert_eq!(decode(&bad, &reg).unwrap_err(), DecodeError::Format(99));
    }

    #[test]
    fn empty_section() {
        let reg = ShapeRegistry::builtin();
        let blob = encode(&Section::new(), &reg, SectionMeta::default());
        assert!(blob.len() <= 11);
        assert!(decode(&blob, &reg).unwrap().0.is_empty());
    }

    fn morton(p: IVec3) -> u32 {
        fn spread(v: u32) -> u32 {
            let mut x = v & 0x3ff;
            x = (x | x << 16) & 0x030000ff;
            x = (x | x << 8) & 0x0300f00f;
            x = (x | x << 4) & 0x030c30c3;
            (x | x << 2) & 0x09249249
        }
        spread(p.x as u32) | spread(p.y as u32) << 1 | spread(p.z as u32) << 2
    }

    /// Prints blob sizes for both orders; run with `--nocapture`.
    #[test]
    fn order_comparison() {
        let reg = ShapeRegistry::builtin();
        let meta = SectionMeta::default();
        for (name, section) in [
            (
                "solid, one colour",
                terrain(&reg, |_, _| SECTION_SIZE, |_, _, _| 0),
            ),
            ("hilly, layered", terrain(&reg, hilly, layered)),
            ("hilly, noisy colour", terrain(&reg, hilly, hash_colour)),
        ] {
            let linear = compress(&encode_with(&section, &reg, meta, sort_key)).len();
            let morton = compress(&encode_with(&section, &reg, meta, morton)).len();
            println!(
                "{name}: {} bricks, linear {linear} B, morton {morton} B, max bucket {}",
                section.len(),
                section.max_bucket_len()
            );
            assert!(linear <= morton, "{name}: linear order should win");
        }
    }
}
