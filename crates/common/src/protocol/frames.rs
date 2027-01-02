//! Messages as bytes for the network (`bitcode`), and as frames on a
//! stream.

use super::Bounded;

/// A message as bytes for the network.
pub fn to_wire<T: bitcode::Encode>(msg: &T) -> Vec<u8> {
    bitcode::encode(msg)
}

/// A message from network bytes. Peers are untrusted: errors are expected.
pub fn from_wire<'a, T: bitcode::Decode<'a>>(bytes: &'a [u8]) -> Result<T, bitcode::Error> {
    bitcode::decode(bytes)
}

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
    /// Put the frame of `msg` (as [`frame`] makes it) at the end of `out`. One
    /// that's longer than the other end takes is left out, as it would hang
    /// up: that's an error, with what to say of it.
    pub fn add<M: Bounded>(&mut self, msg: &M, out: &mut Vec<u8>) -> Result<(), String> {
        let body = self.0.encode(msg);
        let (len, kind) = (body.len(), body[0]);
        if len > M::most(kind) {
            self.0 = Default::default();
            return Err(format!(
                "a message of kind {kind} is too long to send: {len} bytes"
            ));
        }
        out.extend((len as u32).to_le_bytes());
        out.extend(body);
        if len > KEPT {
            self.0 = Default::default();
        }
        Ok(())
    }
}

/// The message at the start of `bytes`, of at most `max(kind)` bytes, and how
/// many it takes up; none while it's still arriving.
fn first<M: bitcode::DecodeOwned>(
    bytes: &[u8],
    max: impl Fn(u8) -> usize,
) -> Option<(Result<M, String>, usize)> {
    let (len, rest) = bytes.split_first_chunk::<4>()?;
    let len = u32::from_le_bytes(*len) as usize;
    // (One without any is no message, as decoding it will say.)
    if len > 0 && len > max(*rest.first()?) {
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
    let (msg, len) = first(buf, |_| max)?;
    buf.drain(..len);
    Some(msg)
}

/// Every complete message at the start of `buf`, removed from it; what's
/// left is the start of a frame still arriving. Stops at the first frame
/// that's too large or doesn't decode: the stream can't be trusted past it.
pub fn take_frames<M: Bounded>(buf: &mut Vec<u8>) -> Vec<Result<M, String>> {
    let mut out = Vec::new();
    take_frames_while(buf, || true, |msg| out.push(msg));
    out
}

/// The same one by one, each for `take`, as long as there's `room`.
pub fn take_frames_while<M: Bounded>(
    buf: &mut Vec<u8>,
    room: impl Fn() -> bool,
    mut take: impl FnMut(Result<M, String>),
) {
    let (mut at, mut bad) = (0, false);
    while !bad
        && room()
        && let Some((msg, len)) = first(&buf[at..], M::most)
    {
        at += len;
        bad = msg.is_err();
        take(msg);
    }
    buf.drain(..at);
}
