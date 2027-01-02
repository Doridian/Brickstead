//! What goes between the game and a mod: records, each its kind (u16), how
//! long the rest is (u32) and its fields, all little-endian and nothing
//! between them. Text and lists have their length (u32) first.
//!
//! Both sides read what a stranger may have written, so nothing here panics
//! or takes more memory than it was given bytes. Kinds that aren't known are
//! skipped. A record only gets new fields at its end, and keeps its number.

/// What's being read.
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// The next `n` bytes, if there are as many.
    fn some(&mut self, n: usize) -> Option<&'a [u8]> {
        let (some, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(some)
    }
}

/// What a record's made of.
pub trait Field: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(from: &mut Reader) -> Option<Self>;
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl Field for $t {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }
            fn take(from: &mut Reader) -> Option<Self> {
                let bytes = from.some(size_of::<Self>())?;
                Some(Self::from_le_bytes(bytes.try_into().ok()?))
            }
        }
    )*};
}
numbers!(u8, u16, u32, u64, i64, f32, f64);

impl Field for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn take(from: &mut Reader) -> Option<Self> {
        Some(u8::take(from)? != 0)
    }
}

impl Field for Vec<u8> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend(self);
    }
    fn take(from: &mut Reader) -> Option<Self> {
        let n = u32::take(from)?;
        Some(from.some(n as usize)?.to_vec())
    }
}

impl Field for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend(self.as_bytes());
    }
    fn take(from: &mut Reader) -> Option<Self> {
        Self::from_utf8(Vec::take(from)?).ok()
    }
}

impl<T: Field> Field for [T; 3] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|f| f.put(out));
    }
    fn take(from: &mut Reader) -> Option<Self> {
        Some([T::take(from)?, T::take(from)?, T::take(from)?])
    }
}

/// Fields one after another, without a kind or length.
macro_rules! plain {
    ($(#[$m:meta])* $name:ident { $($(#[$d:meta])* $f:ident: $t:ty),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $name { $($(#[$d])* pub $f: $t),* }

        impl $name {
            /// How many bytes it takes.
            pub const SIZE: usize = 0 $(+ size_of::<$t>())*;
        }

        impl Field for $name {
            fn put(&self, out: &mut Vec<u8>) {
                $(self.$f.put(out);)*
            }
            fn take(from: &mut Reader) -> Option<Self> {
                Some(Self { $($f: <$t>::take(from)?),* })
            }
        }
    };
}

plain! {
    /// A brick. Shapes and colours go by numbers that are the same as long as
    /// the server runs: save their names instead.
    Block {
        shape: u16,
        colour: u16,
        /// Which way it's turned, as the game counts: 0 is upright.
        orient: u8,
        /// Its setting, if its shape has one.
        state: u32,
        /// Its corner, in units: 10 to a stud, 4 to a plate.
        pos: [i64; 3],
    }
}

plain! {
    /// A player who's here.
    Person {
        /// Who it is: the same each time they come, but another in each mod
        /// and world.
        id: u64,
        /// Where their eyes are, in units.
        pos: [f64; 3],
        /// Which way they face, in radians.
        yaw: f32,
        alive: bool,
        /// They've a bag and can be hurt.
        survives: bool,
        /// They only look on.
        spectates: bool,
    }
}

/// So much of something: of a colour, or so many of a part, as `/give` has
/// them.
#[derive(Clone, Debug, PartialEq)]
pub struct Thing {
    pub what: String,
    pub count: u32,
}

impl Thing {
    pub fn new(what: &str, count: u32) -> Self {
        let what = what.into();
        Self { what, count }
    }
}

impl Field for Vec<Thing> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        for t in self {
            t.what.put(out);
            t.count.put(out);
        }
    }
    fn take(from: &mut Reader) -> Option<Self> {
        let n = u32::take(from)?;
        let mut all = Vec::new();
        // (As long as there are bytes: there may be far fewer than it says.)
        for _ in 0..n {
            let (what, count) = (String::take(from)?, u32::take(from)?);
            all.push(Thing { what, count });
        }
        Some(all)
    }
}

/// A list of things that go by what they begin with.
pub trait Record: Sized {
    fn put(&self, out: &mut Vec<u8>);
    /// The one of this kind, or `Ok(None)` if there's none.
    fn take(kind: u16, from: &mut Reader) -> Result<Option<Self>, Wrong>;
}

/// It can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong;

/// Read all of `bytes`, at most `most` records.
pub fn read_all<T: Record>(bytes: &[u8], most: usize) -> Result<Vec<T>, Wrong> {
    let mut from = Reader::new(bytes);
    let mut out = Vec::new();
    let mut seen = 0;
    while !from.0.is_empty() {
        seen += 1;
        if seen > most {
            return Err(Wrong);
        }
        let kind = u16::take(&mut from).ok_or(Wrong)?;
        let n = u32::take(&mut from).ok_or(Wrong)?;
        let body = from.some(n as usize).ok_or(Wrong)?;
        out.extend(T::take(kind, &mut Reader::new(body))?);
    }
    Ok(out)
}

macro_rules! records {
    ($(#[$m:meta])* $name:ident {
        $($(#[$d:meta])* $k:literal $v:ident { $($(#[$fd:meta])* $f:ident: $t:ty),* $(,)? })*
    }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $name { $($(#[$d])* $v { $($(#[$fd])* $f: $t),* }),* }

        impl Record for $name {
            fn put(&self, out: &mut Vec<u8>) {
                let at = match self {
                    $(Self::$v { $($f),* } => {
                        ($k as u16).put(out);
                        let at = out.len();
                        0u32.put(out);
                        $($f.put(out);)*
                        at
                    })*
                };
                let n = (out.len() - at - 4) as u32;
                out[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }

            fn take(kind: u16, _from: &mut Reader) -> Result<Option<Self>, Wrong> {
                Ok(Some(match kind {
                    $($k => Self::$v { $($f: <$t>::take(_from).ok_or(Wrong)?),* },)*
                    _ => return Ok(None),
                }))
            }
        }
    };
}

records! {
    /// What the game tells a mod.
    Event {
        /// It begins, or begins again after something went wrong. Who's here
        /// already is asked for with `World::people`.
        1 Started {
            /// The version of the pack that last saved something, or nothing.
            saved_by: String,
        }
        /// Another tick, of which there are 30 a second: only for those who
        /// asked for it (`Wish::Ticks`).
        2 Tick { now: u64 }
        /// The time's up that `Wish::Wake` set.
        3 Timer { id: u32 }
        4 Joined { player: u64, name: String }
        5 Left { player: u64 }
        /// A player placed a brick.
        6 Placed { player: u64, block: Block }
        /// A player took a brick away.
        7 Broken { player: u64, block: Block }
        /// A player used a switch, button or door, which is as it says now.
        8 Used { player: u64, block: Block }
        /// A player wrote `/PACK words`. They're as typed: check them. `op` is
        /// who may run the server.
        9 Command { player: u64, op: bool, words: String }
        /// The server stops, or the mod's taken away or changed: save what has
        /// to be kept. Nothing comes after.
        10 Stopping {}
        /// What was wished for with this `tag` wasn't done.
        11 Refused { tag: u32, why: String }
        /// The `Wish::Trade` with this `tag` was done.
        12 Traded { tag: u32 }
    }
}

records! {
    /// What a mod wants done, once its call is over. If the call goes wrong
    /// none of it is.
    Wish {
        /// To hear `Event::Tick`, or not.
        1 Ticks { on: bool }
        /// To hear `Event::Timer` with `id` after so many ticks.
        2 Wake { id: u32, after: u32 }
        /// Put a brick there. Needs the right `build`, as `Take` does.
        3 Place { tag: u32, block: Block }
        /// Take the brick away that has this shape, turn and place.
        4 Take { tag: u32, block: Block }
        /// Put things in a player's bag: of a colour, or a part, as `/give`
        /// has them. If there isn't room for all, none are. Needs `items`.
        5 Give { tag: u32, player: u64, what: String, count: u32 }
        /// Take things out of a player's bag. If there aren't so many, none
        /// are. Needs `items`.
        6 Collect { tag: u32, player: u64, what: String, count: u32 }
        /// Put a player there (their eyes). Needs `move`.
        7 Move { player: u64, to: [f64; 3] }
        /// A line in everybody's chat. Needs `chat`.
        8 Say { line: String }
        /// A line in one player's chat. Needs no right if it's an answer to
        /// their command, else `chat`.
        9 Tell { player: u64, line: String }
        /// Play one of the pack's sounds somewhere. Needs `show`.
        10 Sound { name: String, at: [f64; 3] }
        /// Have a bolt of one of the pack's things fly, which does no harm.
        /// Needs `show`.
        11 Bolt { thing: String, from: [f64; 3], dir: [f64; 3] }
        /// Keep `value` with the world, in place of what `key` had. An empty
        /// one takes it away.
        12 Save { key: String, value: Vec<u8> }
        /// Take all of `take` out of a player's bag and put all of `give` in,
        /// or do neither. What's saved as `key` goes with it: it's only kept
        /// if the trade's done, and the world never has one without the other.
        /// (With no `key` nothing is.) Either `Event::Traded` or
        /// `Event::Refused` comes of it. Needs `items`.
        13 Trade {
            tag: u32,
            player: u64,
            take: Vec<Thing>,
            give: Vec<Thing>,
            key: String,
            value: Vec<u8>,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: Block = Block {
        shape: 7,
        colour: 300,
        orient: 23,
        state: 70_000,
        pos: [-1, i64::MAX, 2],
    };

    fn wishes() -> Vec<Wish> {
        vec![
            Wish::Ticks { on: true },
            Wish::Place {
                tag: 5,
                block: BLOCK,
            },
            Wish::Move {
                player: u64::MAX,
                to: [0.5, -1.0, 1e9],
            },
            Wish::Say {
                line: "zwölf".into(),
            },
            Wish::Save {
                key: "a".into(),
                value: vec![0, 255],
            },
            Wish::Trade {
                tag: 9,
                player: 1,
                take: vec![Thing::new("red", 5), Thing::new("coin", u32::MAX)],
                give: Vec::new(),
                key: String::new(),
                value: vec![1],
            },
        ]
    }

    fn written<T: Record>(all: &[T]) -> Vec<u8> {
        let mut out = Vec::new();
        all.iter().for_each(|w| w.put(&mut out));
        out
    }

    #[test]
    fn what_is_written_is_read() {
        let bytes = written(&wishes());
        assert_eq!(read_all::<Wish>(&bytes, 6), Ok(wishes()));
        assert_eq!(read_all::<Wish>(&bytes, 5), Err(Wrong));
        let said = [Event::Stopping {}, Event::Tick { now: 9 }];
        assert_eq!(read_all::<Event>(&written(&said), 9), Ok(said.to_vec()));
        let mut one = Vec::new();
        BLOCK.put(&mut one);
        assert_eq!(one.len(), Block::SIZE);
    }

    #[test]
    fn later_kinds_and_fields_are_passed_over() {
        let mut bytes = vec![99, 99, 2, 0, 0, 0, 1, 2];
        // (Ticks with a field more.)
        bytes.extend([1, 0, 3, 0, 0, 0, 1, 8, 8]);
        assert_eq!(
            read_all::<Wish>(&bytes, 9),
            Ok(vec![Wish::Ticks { on: true }])
        );
    }

    /// Any bytes at all: real ones cut short, with some changed, and nonsense.
    #[test]
    fn no_bytes_upset_the_reader() {
        let good = written(&wishes());
        for n in 0..good.len() {
            let _ = read_all::<Wish>(&good[..n], 99);
        }
        let mut seed = 1u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 33) as usize
        };
        for _ in 0..200_000 {
            let mut bytes = good.clone();
            for _ in 0..1 + next() % 6 {
                let k = next() % bytes.len();
                bytes[k] = next() as u8;
            }
            let _ = read_all::<Wish>(&bytes, 99);
            let _ = read_all::<Event>(&bytes, 99);
        }
        // (A length of 4 GB takes no memory.)
        assert_eq!(
            read_all::<Wish>(&[8, 0, 4, 0, 0, 0, 255, 255, 255, 255], 9),
            Err(Wrong)
        );
    }
}
