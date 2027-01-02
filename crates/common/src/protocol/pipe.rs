//! The two ends of a connection as the game sees them: messages go over
//! channels as they are. Over the network each end is pumped to a stream.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, MutexGuard, Weak};
use std::task::{Context, Poll, Waker};

use super::{ClientMsg, ServerMsg, Weigh};
use crate::threads::Mutex;

/// What's been sent and not been taken yet.
#[derive(Default)]
struct Waiting {
    messages: AtomicUsize,
    land: AtomicUsize,
    room: AtomicUsize,
}

/// Most messages, and bytes of memory (about), that may wait to be taken.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    pub messages: usize,
    pub room: usize,
}

impl Most {
    /// Of a server's, for the game. One that plays takes all there is every
    /// frame; one that's loading, or that nobody looks at, has room for hours
    /// of what's usual, and a minute more before the server hangs up.
    pub const FOR_GAME: Self = Self {
        messages: 200_000,
        room: 256 << 20,
    };
}

/// One end of a connection.
pub struct Endpoint<Send, Recv> {
    tx: Tx<Send>,
    rx: Rx<Recv>,
}

/// The sending half of an [`Endpoint`], which knows how many messages the
/// other end has yet to take: whoever's sent more than they can keep up with
/// can be waited for.
pub struct Tx<T> {
    tx: Sender<T>,
    /// (After `tx`, as it rings when it's dropped: whoever's waiting then
    /// finds that nobody's there.)
    bell: Bell,
    waiting: Arc<Waiting>,
    /// What the other end has for as long as it's there.
    there: Weak<()>,
}

/// The task that waits for messages, if one does ([`Rx::poll_recv`]).
#[derive(Default)]
struct Sleeper {
    /// Whether there may be one. (Nobody waits for the lock without: a
    /// browser's main thread mustn't.)
    there: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl Sleeper {
    fn waker(&self) -> MutexGuard<'_, Option<Waker>> {
        // (There's nothing in it that could be half done.)
        self.waker.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn sleeps(&self, waker: &Waker) {
        *self.waker() = Some(waker.clone());
        self.there.store(true, Ordering::Relaxed);
        // (Either it sees what was sent, or who sent it sees that it waits.)
        fence(Ordering::SeqCst);
    }
}

/// Wakes them.
struct Bell(Arc<Sleeper>);

impl Bell {
    fn ring(&self) {
        fence(Ordering::SeqCst);
        if self.0.there.load(Ordering::Relaxed) && self.0.there.swap(false, Ordering::AcqRel) {
            let waker = self.0.waker().take();
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.ring();
    }
}

/// The receiving half.
pub struct Rx<T> {
    rx: Receiver<T>,
    sleeper: Arc<Sleeper>,
    waiting: Arc<Waiting>,
    _here: Arc<()>,
}

fn pipe<T: Weigh>() -> (Tx<T>, Rx<T>) {
    let (tx, rx) = channel();
    let waiting = Arc::new(Waiting::default());
    let here = Arc::new(());
    let there = Arc::downgrade(&here);
    let sleeper = Arc::new(Sleeper::default());
    let bell = Bell(sleeper.clone());
    let rx = Rx {
        rx,
        sleeper,
        waiting: waiting.clone(),
        _here: here,
    };
    let tx = Tx {
        tx,
        bell,
        waiting,
        there,
    };
    (tx, rx)
}

impl<T> Clone for Tx<T> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
            bell: Bell(self.bell.0.clone()),
            waiting: self.waiting.clone(),
            there: self.there.clone(),
        }
    }
}

impl<T: Weigh> Tx<T> {
    pub fn send(&self, msg: T) -> Result<(), Disconnected> {
        self.send_all([msg])
    }

    /// Send all of `msgs`, and wake the other end once for them.
    pub fn send_all(&self, msgs: impl IntoIterator<Item = T>) -> Result<(), Disconnected> {
        for msg in msgs {
            self.waiting.messages.fetch_add(1, Ordering::Relaxed);
            self.waiting.land.fetch_add(msg.land(), Ordering::Relaxed);
            self.waiting.room.fetch_add(msg.room(), Ordering::Relaxed);
            self.tx.send(msg).map_err(|_| Disconnected)?;
        }
        self.bell.ring();
        Ok(())
    }

    /// How many messages haven't been taken yet.
    pub fn waiting(&self) -> usize {
        self.waiting.messages.load(Ordering::Relaxed)
    }

    /// And how many bytes of land there are in those.
    pub fn land_waiting(&self) -> usize {
        self.waiting.land.load(Ordering::Relaxed)
    }

    /// Whether as much waits as the other end should have to keep: then no more
    /// is read for it, and whoever sends it has to wait.
    pub fn is_full(&self, most: Most) -> bool {
        self.waiting() >= most.messages || self.waiting.room.load(Ordering::Relaxed) >= most.room
    }

    /// Whether the other end is still there, to find out without sending
    /// anything.
    pub fn is_heard(&self) -> bool {
        self.there.strong_count() > 0
    }
}

impl<T: Weigh> Rx<T> {
    /// The next message, for a task: if there's none yet it's woken when one
    /// comes, or nobody's left to send any.
    pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, Disconnected>> {
        if let Some(msg) = self.try_recv().transpose() {
            return Poll::Ready(msg);
        }
        self.sleeper.sleeps(cx.waker());
        // (One may have come just before that.)
        match self.try_recv().transpose() {
            Some(msg) => Poll::Ready(msg),
            None => Poll::Pending,
        }
    }

    /// Wait for the next message.
    pub fn recv(&self) -> Result<T, Disconnected> {
        let msg = self.rx.recv().map_err(|_| Disconnected)?;
        self.took(&msg);
        Ok(msg)
    }

    fn took(&self, msg: &T) {
        self.waiting.messages.fetch_sub(1, Ordering::Relaxed);
        self.waiting.land.fetch_sub(msg.land(), Ordering::Relaxed);
        self.waiting.room.fetch_sub(msg.room(), Ordering::Relaxed);
    }

    /// The next message, if one is waiting.
    pub fn try_recv(&self) -> Result<Option<T>, Disconnected> {
        match self.rx.try_recv() {
            Ok(m) => {
                self.took(&m);
                Ok(Some(m))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Disconnected),
        }
    }
}

/// The connection is gone.
#[derive(Debug, PartialEq, Eq)]
pub struct Disconnected;

impl std::fmt::Display for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the other side hung up")
    }
}

impl std::error::Error for Disconnected {}

impl<S: Weigh, R: Weigh> Endpoint<S, R> {
    pub fn send(&self, msg: S) -> Result<(), Disconnected> {
        self.tx.send(msg)
    }

    /// Another way to send, for another thread.
    pub fn sender(&self) -> Tx<S> {
        self.tx.clone()
    }

    /// How many messages sent the other end hasn't taken yet.
    pub fn unsent(&self) -> usize {
        self.tx.waiting()
    }

    /// How many bytes of land there are in those.
    pub fn land_unsent(&self) -> usize {
        self.tx.land_waiting()
    }

    /// Wait for the next message.
    pub fn recv(&self) -> Result<R, Disconnected> {
        self.rx.recv()
    }

    /// The sending and receiving halves, to use from different threads.
    pub fn into_parts(self) -> (Tx<S>, Rx<R>) {
        (self.tx, self.rx)
    }

    /// The next message, if one is waiting.
    pub fn try_recv(&self) -> Result<Option<R>, Disconnected> {
        self.rx.try_recv()
    }
}

pub type ClientEnd = Endpoint<ClientMsg, ServerMsg>;
pub type ServerEnd = Endpoint<ServerMsg, ClientMsg>;

/// A connected pair for a server running in the same process.
pub fn in_process() -> (ClientEnd, ServerEnd) {
    let (ctx, srx) = pipe();
    let (stx, crx) = pipe();
    (Endpoint { tx: ctx, rx: crx }, Endpoint { tx: stx, rx: srx })
}
