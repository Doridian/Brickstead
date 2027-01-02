//! How long a message of each kind may be. What's on the wire is packed
//! tightly: a list of almost nothing takes as little as a bit for each thing
//! in it, and up to 200 times as much room once it's read. So one limit for
//! all won't do: what's let in of each kind is some ten times the longest
//! there's been, and never unpacks to more than `UNPACKED`.

use super::{ClientMsg, ServerMsg};

/// Most bytes that any message takes up once it's read.
pub const UNPACKED: usize = 192 << 20;

/// What goes over the network, with a limit to how long each kind may be.
pub trait Bounded: bitcode::Encode + bitcode::DecodeOwned {
    /// The kinds that may be longer than `OTHERS`: what number each has (its
    /// place in the enum, which is the first byte on the wire), and how many
    /// bytes it may have.
    const LONG: &'static [(u8, usize)];
    const OTHERS: usize;
    /// Those from a player that may take up much more room than on the wire.
    const GROWS: &'static [u8] = &[];

    /// Most bytes a message may have that starts with `kind`.
    fn most(kind: u8) -> usize {
        let long = Self::LONG.iter().find(|l| l.0 == kind);
        long.map_or(Self::OTHERS, |l| l.1)
    }
}

const KB: usize = 1 << 10;
const MB: usize = 1 << 20;

// (In the comments, how many bytes none had more than in all the server's tests
// and the measurements of towns, floods, falling buildings and 80 players.)
impl Bounded for ServerMsg {
    const LONG: &'static [(u8, usize)] = &[
        (0, 64 * KB),   // Welcome: 74
        (1, 256 * KB),  // Players: 2,649
        (3, 4 * MB),    // Section: 17,844
        (5, MB),        // Edits: 28,341
        (6, MB),        // Water: 16,295
        (8, 2 * MB),    // ConstructSpawn: 27,046
        (9, 64 * KB),   // Moored: 144
        (10, MB),       // ConstructsMove: 50,409
        (13, 64 * KB),  // Chat: 10,005
        (14, 64 * KB),  // Names: 170
        (20, MB),       // ConstructLit: 302
        (21, MB),       // Lit: 73,403
        (22, 256 * KB), // Waves: 1,299
        (23, 256 * KB), // Animals: 1,551
        (24, 256 * KB), // Bands: 1,779
        (28, 64 * KB),  // Bag: 38
        (40, 128 * KB), // People: 1,776
        (42, 64 * KB),  // Done: 165
        (43, 64 * KB),  // Here: 158
        (44, MB),       // Beams: 1,041
        (45, MB),       // Circuits: 39
        (46, MB),       // Far: 14,878
        (48, 128 * KB), // Packs: as many as there can be, 94,000
        (49, 20 * KB),  // Piece: `pack::PIECE`
        (52, 32 * KB),  // PackSounds: as many as there can be, 17,165
    ];
    const OTHERS: usize = 16 * KB;
}

impl Bounded for ClientMsg {
    const LONG: &'static [(u8, usize)] = &[
        (6, 40 * KB),  // Chat: `CHAT_MAX` of the longest characters
        (15, 16 * KB), // Keep
        (29, 64 * KB), // Work: `works::PART` bricks or cables
    ];
    const OTHERS: usize = 4 * KB;
    const GROWS: &'static [u8] = &[15, 29];
}

/// Most things said in one message of what there's no end to in a world:
/// lamps, beams, circuits, what moves, edits.
pub(super) const PART: usize = 4096;

/// The next part of each of some lists.
fn part<T>(list: &mut Vec<T>) -> Vec<T> {
    let rest = list.split_off(list.len().min(PART));
    std::mem::replace(list, rest)
}

/// Push `msg` to `out`, in several if it has very much to say.
pub(super) fn parted(msg: ServerMsg, out: &mut Vec<ServerMsg>) {
    match msg {
        ServerMsg::Lit {
            mut reset,
            mut lamps_on,
            mut lamps_off,
            mut pipes,
            mut spins,
            mut batteries,
            mut looks,
        } => loop {
            out.push(ServerMsg::Lit {
                reset,
                lamps_on: part(&mut lamps_on),
                lamps_off: part(&mut lamps_off),
                pipes: part(&mut pipes),
                spins: part(&mut spins),
                batteries: part(&mut batteries),
                looks: part(&mut looks),
            });
            // (Only the first: the others add to it.)
            reset = false;
            let places = lamps_on.len() + lamps_off.len();
            if places + pipes.len() + spins.len() + batteries.len() + looks.len() == 0 {
                break;
            }
        },
        ServerMsg::Circuits {
            mut dead,
            mut back,
            mut blown,
        } => loop {
            out.push(ServerMsg::Circuits {
                dead: part(&mut dead),
                back: part(&mut back),
                blown: part(&mut blown),
            });
            if dead.len() + back.len() + blown.len() == 0 {
                break;
            }
        },
        ServerMsg::Beams(mut all) if all.len() > PART => {
            while !all.is_empty() {
                out.push(ServerMsg::Beams(part(&mut all)));
            }
        }
        ServerMsg::ConstructsMove(mut all) if all.len() > PART => {
            while !all.is_empty() {
                out.push(ServerMsg::ConstructsMove(part(&mut all)));
            }
        }
        msg => out.push(msg),
    }
}

#[cfg(test)]
mod tests;
