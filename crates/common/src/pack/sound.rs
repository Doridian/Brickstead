//! Sounds as they're sent: one channel, 24 000 moments a second, 4 bits each
//! (IMA ADPCM). What comes out is four times what went in, whatever that is:
//! nothing a stranger sends can make more of itself.

/// Moments in a second.
pub const RATE: u32 = 24_000;
/// Longest, in moments.
pub const LONGEST: usize = 3 * RATE as usize;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// How far it's got, which both ends work out alike.
#[derive(Default)]
struct State {
    now: i32,
    step: usize,
}

impl State {
    fn take(&mut self, code: u8) -> i16 {
        let step = STEPS[self.step];
        let much = (2 * (code & 7) as i32 + 1) * step / 8;
        self.now += if code & 8 != 0 { -much } else { much };
        self.now = self.now.clamp(i16::MIN as i32, i16::MAX as i32);
        let by = [-1, -1, -1, -1, 2, 4, 6, 8][(code & 7) as usize];
        self.step = (self.step as i32 + by).clamp(0, 88) as usize;
        self.now as i16
    }

    fn give(&mut self, sample: i16) -> u8 {
        let off = sample as i32 - self.now;
        let much = (off.abs() * 4 / STEPS[self.step]).min(7) as u8;
        let code = if off < 0 { 8 | much } else { much };
        self.take(code);
        code
    }
}

/// `samples` as a file. (Of an odd number the last is left out.)
pub fn pack(samples: &[i16]) -> Vec<u8> {
    let mut s = State::default();
    let (pairs, _) = samples.as_chunks::<2>();
    (pairs.iter())
        .map(|p| s.give(p[0]) | s.give(p[1]) << 4)
        .collect()
}

/// What's in such a file; none if that's too long, or nothing.
pub fn unpack(file: &[u8]) -> Option<Vec<i16>> {
    if file.is_empty() || file.len() > LONGEST / 2 {
        return None;
    }
    let mut s = State::default();
    Some(
        (file.iter())
            .flat_map(|b| [s.take(b & 15), s.take(b >> 4)])
            .collect(),
    )
}
