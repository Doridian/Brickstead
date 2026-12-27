//! The number a world is made from: typed in, or picked at random, and kept
//! in a file in the world's folder.

use crate::auth;

/// The file in a world's folder that says its seed (`seed=54`), and the name
/// and mode of singleplayer ones.
pub const FILE: &str = "world.txt";

/// Those picked or made from words are below this: short enough to read and
/// type again.
const MOST: u64 = 1_000_000_000;

/// A seed nobody chose.
pub fn random() -> u64 {
    u64::from_le_bytes(auth::random()) % MOST
}

/// A seed typed in: a whole number as it is, other text hashed, nothing a
/// random one.
pub fn typed(text: &str) -> u64 {
    let t = text.trim();
    if t.is_empty() {
        return random();
    }
    if let Ok(n) = t.parse::<u64>() {
        return n;
    }
    // FNV-1a: the same text always makes the same world.
    t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01b3)
    }) % MOST
}

/// The seed a world's [`FILE`] says, if it does.
pub fn kept(file: &str) -> Option<u64> {
    file.lines()
        .filter_map(|l| l.strip_prefix("seed=")?.trim().parse().ok())
        .next_back()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_from_numbers_words_or_nothing() {
        assert_eq!(typed(" 42 "), 42);
        assert_eq!(typed("castle"), typed("castle"));
        assert_ne!(typed("castle"), typed("castles"));
        assert!(typed("") < MOST);
        assert_ne!((typed(""), typed("")), (typed(""), typed("")));
    }

    #[test]
    fn a_worlds_file_says_its_seed() {
        assert_eq!(kept("name=Home\nseed=54\nmode=survival\n"), Some(54));
        assert_eq!(kept("name=seed=3\n"), None);
        assert_eq!(kept("seed=lots\n"), None);
    }
}
