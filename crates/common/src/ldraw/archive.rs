//! A file out of a zip, which is what BrickLink Studio's `.io` files are:
//! only as much of the format as finds and unpacks that. It comes from
//! anywhere, so nothing it says of itself is believed.

use super::{Error, MAX_TEXT};

/// What a zip starts with, if there's a file in it.
pub(super) const MAGIC: &[u8] = b"PK\x03\x04";
/// How its list of files ends, and how each file in the list starts.
const END: &[u8] = b"PK\x05\x06";
const ENTRY: &[u8] = b"PK\x01\x02";

/// Looks numbers up in what may be too short for them.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn some(&self, at: usize, n: usize) -> Option<&'a [u8]> {
        self.0.get(at..at.checked_add(n)?)
    }

    fn short(&self, at: usize) -> Option<usize> {
        let b = self.some(at, 2)?;
        Some(u16::from_le_bytes([b[0], b[1]]) as usize)
    }

    fn long(&self, at: usize) -> Option<usize> {
        let b = self.some(at, 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    }
}

/// What's in the first of `names` that the zip `data` has.
pub(super) fn unpack(data: &[u8], names: &[&str]) -> Result<Vec<u8>, Error> {
    let zip = Bytes(data);
    let entries = entries(&zip).ok_or(Error::Broken)?;
    let found = (names.iter()).find_map(|n| entries.iter().find(|e| e.name == n.as_bytes()));
    let e = found.ok_or(Error::NoModel)?;
    if e.flags & 1 != 0 {
        return Err(Error::Locked);
    }
    let packed = contents(&zip, e).ok_or(Error::Broken)?;
    match e.method {
        0 if packed.len() <= MAX_TEXT => Ok(packed.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, MAX_TEXT).map_err(|err| {
            match err.status {
                miniz_oxide::inflate::TINFLStatus::HasMoreOutput => Error::TooBig,
                _ => Error::Broken,
            }
        }),
        0 => Err(Error::TooBig),
        // (Another way of locking it.)
        99 => Err(Error::Locked),
        _ => Err(Error::Broken),
    }
}

struct Entry<'a> {
    name: &'a [u8],
    flags: usize,
    method: usize,
    packed: usize,
    at: usize,
}

fn entries<'a>(zip: &Bytes<'a>) -> Option<Vec<Entry<'a>>> {
    // The end's last, but for a comment of up to 64 kB.
    let data = zip.0;
    let from = data.len().saturating_sub(22 + 0xffff);
    let end = from + data[from..].windows(4).rposition(|w| w == END)?;
    let (n, mut at) = (zip.short(end + 10)?, zip.long(end + 16)?);
    let mut out = Vec::new();
    for _ in 0..n {
        if zip.some(at, 4)? != ENTRY {
            return None;
        }
        let long = zip.short(at + 28)?;
        out.push(Entry {
            name: zip.some(at + 46, long)?,
            flags: zip.short(at + 8)?,
            method: zip.short(at + 10)?,
            packed: zip.long(at + 20)?,
            at: zip.long(at + 42)?,
        });
        at += 46 + long + zip.short(at + 30)? + zip.short(at + 32)?;
    }
    Some(out)
}

/// The bytes of `e`, as they're packed.
fn contents<'a>(zip: &Bytes<'a>, e: &Entry) -> Option<&'a [u8]> {
    if zip.some(e.at, 4)? != MAGIC {
        return None;
    }
    let head = 30 + zip.short(e.at + 26)? + zip.short(e.at + 28)?;
    zip.some(e.at + head, e.packed)
}

/// A zip of these files, for tests.
#[cfg(test)]
pub(super) fn pack(files: &[(&str, &[u8])], flags: u16, squeeze: bool) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let at = out.len() as u32;
        let packed = if squeeze {
            miniz_oxide::deflate::compress_to_vec(data, 6)
        } else {
            data.to_vec()
        };
        let mut head = Vec::new();
        for n in [flags, if squeeze { 8 } else { 0 }, 0, 0] {
            head.extend(n.to_le_bytes());
        }
        for n in [0, packed.len() as u32, data.len() as u32] {
            head.extend(n.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        out.extend(MAGIC.iter().chain(&[20, 0]).chain(&head));
        out.extend(name.as_bytes().iter().chain(&packed));
        list.extend(ENTRY.iter().chain(&[20, 0, 20, 0]).chain(&head));
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (at, n) = (out.len() as u32, files.len() as u16);
    out.extend(&list);
    out.extend(END.iter().chain(&[0; 4]));
    out.extend(n.to_le_bytes().iter().chain(&n.to_le_bytes()));
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes().iter().chain(&[0, 0]));
    out
}
