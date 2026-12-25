//! Building much at once (docs/building.md §1): a row, a wall, a plan. A
//! client says what's to be done, and the server does it a bit at a time.

use super::WireBrick;
use crate::cable::Cable;

/// Most bricks said in one [`Work::More`], and cables in one
/// [`Work::Cables`].
pub const PART: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Task {
    /// Put these there. Those that don't fit are left out.
    Lay,
    /// The same, and in creative take away first what's in their way.
    Clear,
    /// Take these down.
    Take,
    /// Have what's there with the same shape, place and orientation be of
    /// these colours instead.
    Paint,
    /// Have these be there instead of the one piece each that fills the same
    /// box now.
    Swap,
    /// Set these down as one loose thing: all of it, or none.
    Loose,
}

impl Task {
    /// Whether it puts something there, that can have cables and be a plan.
    pub fn lays(self) -> bool {
        matches!(self, Self::Lay | Self::Clear | Self::Loose)
    }
}

#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Work {
    /// Job `job` (the client numbers them) is to be this, with so many
    /// bricks, that come in as many `More` as it takes. It starts once
    /// they're all there.
    Begin {
        job: u32,
        task: Task,
        bricks: u32,
    },
    More {
        job: u32,
        bricks: Vec<WireBrick>,
    },
    /// Cables to string once the bricks are laid, in as many of these as it
    /// takes ([`PART`]): said before the last `More`.
    Cables {
        job: u32,
        cables: Vec<Cable>,
    },
    /// This piece, which they've just put there by itself, is part of it: it
    /// goes when the job's undone. Said before the last `More`.
    With {
        job: u32,
        brick: WireBrick,
    },
    /// It's a plan that's set down, whole: a goal's reached by that. Said
    /// before the last `More`.
    Plan {
        job: u32,
    },
    /// Leave it as far as it is.
    Stop {
        job: u32,
    },
    /// Undo what it did, as far as that's still there; or do it again.
    Undo {
        job: u32,
    },
    Redo {
        job: u32,
    },
}

/// How a job is getting on: said when that changes, a few times a second at
/// most.
#[derive(Clone, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Progress {
    pub job: u32,
    pub done: u32,
    /// What had no room, or nothing to hold it.
    pub left_out: u32,
    pub of: u32,
    pub state: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Stage {
    Going,
    /// It goes on once that's seen to.
    Waits(Want),
    Finished,
    /// By whoever began it, or since they may not: with no more to come.
    Stopped,
}

/// What a job in survival waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Want {
    /// More material of this colour, and so much of it for all that's left.
    Stuff { colour: u16, more: u32 },
    /// A piece that's only found, by its shape.
    Piece(u16),
    /// The builder's to come nearer.
    Nearer,
    /// A better trowel (`survival/trowel.rs`): it's more than theirs does.
    Tool,
    /// Room in the bag for what's taken down.
    Room,
    /// Somebody, or something loose, to get out of its way.
    Way,
}
