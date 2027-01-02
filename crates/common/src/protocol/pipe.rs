//! The two ends of a connection as the game sees them: messages go over
//! channels as they are. Over the network each end is pumped to a stream.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::task::{Context, Poll, Waker};

use super::{ClientMsg, ServerMsg};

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
    waiting: Arc<AtomicUsize>,
    /// What the other end has for as long as it's there.
    there: Weak<()>,
}

/// Wakes the task that waits for messages, if one does ([`Rx::poll_recv`]).
struct Bell(Arc<Mutex<Option<Waker>>>);

impl Bell {
    fn ring(&self) {
        let sleeper = sleeper(&self.0).take();
        if let Some(sleeper) = sleeper {
            sleeper.wake();
        }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.ring();
    }
}

fn sleeper(of: &Mutex<Option<Waker>>) -> MutexGuard<'_, Option<Waker>> {
    // (There's nothing in it that could be half done.)
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// The receiving half.
pub struct Rx<T> {
    rx: Receiver<T>,
    sleeper: Arc<Mutex<Option<Waker>>>,
    waiting: Arc<AtomicUsize>,
    _here: Arc<()>,
}

fn pipe<T>() -> (Tx<T>, Rx<T>) {
    let (tx, rx) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let here = Arc::new(());
    let there = Arc::downgrade(&here);
    let sleeper = Arc::new(Mutex::new(None));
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

impl<T> Tx<T> {
    pub fn send(&self, msg: T) -> Result<(), Disconnected> {
        self.send_all([msg])
    }

    /// Send all of `msgs`, and wake the other end once for them.
    pub fn send_all(&self, msgs: impl IntoIterator<Item = T>) -> Result<(), Disconnected> {
        for msg in msgs {
            self.waiting.fetch_add(1, Ordering::Relaxed);
            self.tx.send(msg).map_err(|_| Disconnected)?;
        }
        self.bell.ring();
        Ok(())
    }

    /// How many messages haven't been taken yet.
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::Relaxed)
    }

    /// Whether the other end is still there, to find out without sending
    /// anything.
    pub fn is_heard(&self) -> bool {
        self.there.strong_count() > 0
    }
}

impl<T> Rx<T> {
    /// The next message, for a task: if there's none yet it's woken when one
    /// comes, or nobody's left to send any.
    pub fn poll_recv(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, Disconnected>> {
        if let Some(msg) = self.try_recv().transpose() {
            return Poll::Ready(msg);
        }
        *sleeper(&self.sleeper) = Some(cx.waker().clone());
        // (One may have come just before that.)
        match self.try_recv().transpose() {
            Some(msg) => Poll::Ready(msg),
            None => Poll::Pending,
        }
    }

    /// Wait for the next message.
    pub fn recv(&self) -> Result<T, Disconnected> {
        let msg = self.rx.recv().map_err(|_| Disconnected)?;
        self.waiting.fetch_sub(1, Ordering::Relaxed);
        Ok(msg)
    }

    /// The next message, if one is waiting.
    pub fn try_recv(&self) -> Result<Option<T>, Disconnected> {
        match self.rx.try_recv() {
            Ok(m) => {
                self.waiting.fetch_sub(1, Ordering::Relaxed);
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

impl<S, R> Endpoint<S, R> {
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
