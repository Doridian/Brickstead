//! Sending what a tick has to say to players elsewhere. Each has a thread of
//! their own that's woken for what comes (`net.rs`), and waking 40 of them
//! took 2 to 3 ms of every tick on a busy machine: it's left to one more
//! thread, woken once.

use std::sync::mpsc::{Sender, channel};

use brickstead_common::protocol::{ServerMsg, Tx, condensed};
use brickstead_common::threads;

/// To whom, and what, in order.
pub(crate) type Letter = (Tx<ServerMsg>, Vec<ServerMsg>);

/// The way to that thread. It ends once nobody has it any more, with
/// everything sent.
#[derive(Clone)]
pub(crate) struct Post(Sender<Vec<Letter>>);

impl Post {
    pub fn new() -> Self {
        let (post, letters) = channel::<Vec<Letter>>();
        threads::spawn("post".into(), move || {
            for (to, msgs) in letters.into_iter().flatten() {
                for msg in condensed(msgs) {
                    // (That somebody's gone, the tick notices when it
                    // listens to them.)
                    if to.send(msg).is_err() {
                        break;
                    }
                }
            }
        });
        Self(post)
    }

    pub fn send(&self, letters: Vec<Letter>) {
        // (The thread only ends when this does.)
        let _ = self.0.send(letters);
    }
}
