//! Messages as bytes for the network (`bitcode`), and as frames on a
//! stream.

/// A message as bytes for the network.
pub fn to_wire<T: bitcode::Encode>(msg: &T) -> Vec<u8> {
    bitcode::encode(msg)
}

/// A message from network bytes. Peers are untrusted: errors are expected.
pub fn from_wire<'a, T: bitcode::Decode<'a>>(bytes: &'a [u8]) -> Result<T, bitcode::Error> {
    bitcode::decode(bytes)
}

/// Largest network frame accepted, in bytes.
pub const MAX_FRAME: usize = 16 << 20;

/// A message as sent on a stream: its `bitcode` length (u32 little-endian),
/// then the bytes.
pub fn frame<M: bitcode::Encode>(msg: &M) -> Vec<u8> {
    let body = to_wire(msg);
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

/// Makes frames of one message after another, in the same memory: for small
/// ones getting that anew is most of the work.
#[derive(Default)]
pub struct Framer(bitcode::Buffer);

/// The memory for a message bigger than this (bytes) isn't kept.
const KEPT: usize = 1 << 16;

impl Framer {
    /// Put the frame of `msg` (as [`frame`] makes it) at the end of `out`.
    pub fn add<M: bitcode::Encode>(&mut self, msg: &M, out: &mut Vec<u8>) {
        let body = self.0.encode(msg);
        let len = body.len();
        out.extend((len as u32).to_le_bytes());
        out.extend(body);
        if len > KEPT {
            self.0 = Default::default();
        }
    }
}

/// The message at the start of `bytes`, of at most `max` bytes, and how many
/// it takes up; none while it's still arriving.
fn first<M: bitcode::DecodeOwned>(bytes: &[u8], max: usize) -> Option<(Result<M, String>, usize)> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;
    let len = u32::from_le_bytes(*len) as usize;
    if len > max {
        return Some((Err(format!("frame of {len} bytes")), 0));
    }
    let msg = from_wire(rest.get(..len)?).map_err(|e| e.to_string());
    Some((msg, 4 + len))
}

/// The message at the start of `buf`, of at most `max` bytes, removed from
/// it; none while it's still arriving.
pub fn take_frame<M: bitcode::DecodeOwned>(
    buf: &mut Vec<u8>,
    max: usize,
) -> Option<Result<M, String>> {
    let (msg, len) = first(buf, max)?;
    buf.drain(..len);
    Some(msg)
}

/// Every complete message at the start of `buf`, removed from it; what's
/// left is the start of a frame still arriving. Stops at the first frame
/// that's too large or doesn't decode: the stream can't be trusted past it.
pub fn take_frames<M: bitcode::DecodeOwned>(buf: &mut Vec<u8>) -> Vec<Result<M, String>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some((msg, len)) = first(&buf[at..], MAX_FRAME) {
        at += len;
        let bad = msg.is_err();
        out.push(msg);
        if bad {
            break;
        }
    }
    buf.drain(..at);
    out
}
