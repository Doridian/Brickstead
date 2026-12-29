//! What players do to animals with their hands, a net or a rod, as they tell
//! the server.

/// One animal: of a band (`band/`), or by itself.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Who {
    Member {
        band: u16,
        member: u8,
        /// When it was where they saw it (ticks, and parts of one), as they
        /// see it a moment late.
        when: f64,
    },
    One(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, bitcode::Encode, bitcode::Decode)]
pub enum Deed {
    /// Hold out food to it.
    Feed,
    /// Catch it in a net.
    Net,
    Hit,
    /// Hold on to it.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub enum Touch {
    Do(Deed, Who),
    /// Let go of what they hold on to.
    LetGo,
    /// Let what's caught, a piece in their bag, go in the water there.
    Free {
        piece: u16,
        at: [f64; 3],
    },
    /// Eat it.
    Eat(u16),
    /// Cast a line to there; or pull it in.
    Cast(Option<[f64; 3]>),
}

/// A line that's out, as whose it is sees it.
#[derive(Clone, Copy, Debug, PartialEq, bitcode::Encode, bitcode::Decode)]
pub struct Line {
    /// Where its float is.
    pub at: [f64; 3],
    /// Something has it: pull!
    pub bite: bool,
}
