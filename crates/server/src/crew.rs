//! A crew of threads that a tick's own work can be shared out among: it's
//! handed round and waited for, unlike what `ahead.rs` does in its own time.
//! What's to be worked on is given away and comes back, so nothing's
//! borrowed across threads.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};

use superbrick_common::threads;

/// Most threads in it, whatever the computer has: ticks are too short for
/// more to get up and be of use.
const MOST: usize = 16;

type Turn = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    turns: VecDeque<Turn>,
    stopped: bool,
}

#[derive(Default)]
pub struct Crew {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    /// How many threads there are, once they've been needed.
    hands: Option<usize>,
}

/// Things to do something to, each once, by whoever's free.
struct Batch<T, R, F> {
    todo: Vec<Mutex<Option<T>>>,
    done: Vec<Mutex<Option<R>>>,
    next: AtomicUsize,
    work: F,
}

impl<T, R, F: Fn(T) -> R> Batch<T, R, F> {
    fn help(&self) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(todo) = self.todo.get(i) else {
                return;
            };
            let item = todo.lock().expect("not poisoned").take();
            let done = item.map(&self.work);
            *self.done[i].lock().expect("not poisoned") = done;
        }
    }
}

impl Crew {
    /// `work` done to each of `items`, by everyone, and what came of each in
    /// the same order. Put the longest first. (Everything `work` has hold of
    /// is let go of by the time this returns.)
    pub fn map<T, R, F>(&mut self, items: Vec<T>, work: F) -> Vec<R>
    where
        T: Send + 'static,
        R: Send + 'static,
        F: Fn(T) -> R + Send + Sync + 'static,
    {
        let hands = if items.len() > 1 { self.hands() } else { 0 };
        if hands == 0 {
            return items.into_iter().map(work).collect();
        }
        let helpers = hands.min(items.len() - 1);
        let batch = Arc::new(Batch {
            done: items.iter().map(|_| Mutex::new(None)).collect(),
            todo: items.into_iter().map(|i| Mutex::new(Some(i))).collect(),
            next: AtomicUsize::new(0),
            work,
        });
        let (over, wait) = channel();
        {
            let mut queue = self.queue.0.lock().expect("not poisoned");
            for _ in 0..helpers {
                let (batch, over): (_, Sender<()>) = (batch.clone(), over.clone());
                queue.turns.push_back(Box::new(move || {
                    batch.help();
                    drop(batch);
                    let _ = over.send(());
                }));
            }
        }
        drop(over);
        self.queue.1.notify_all();
        batch.help();
        // Nothing's left to start on: those not up yet needn't.
        let late = {
            let mut queue = self.queue.0.lock().expect("not poisoned");
            std::mem::take(&mut queue.turns).len()
        };
        for _ in late..helpers {
            wait.recv().expect("a thread of the crew panicked");
        }
        let batch = Arc::into_inner(batch).expect("everyone's done with it");
        (batch.done.into_iter())
            .map(|r| r.into_inner().expect("not poisoned").expect("done"))
            .collect()
    }

    /// How many threads there are to help; they're started the first time.
    /// (None in the browser, whose page may not wait for them.)
    fn hands(&mut self) -> usize {
        *self.hands.get_or_insert_with(|| {
            if cfg!(target_arch = "wasm32") {
                return 0;
            }
            // In singleplayer the game has work for the others.
            let n = (threads::count() / 2).saturating_sub(1).min(MOST);
            for i in 0..n {
                let queue = self.queue.clone();
                threads::spawn(format!("crew-{i}"), move || {
                    while let Some(turn) = next(&queue) {
                        turn();
                    }
                });
            }
            n
        })
    }
}

fn next((queue, wake): &(Mutex<Queue>, Condvar)) -> Option<Turn> {
    let mut queue = queue.lock().expect("not poisoned");
    loop {
        if queue.stopped {
            return None;
        }
        if let Some(turn) = queue.turns.pop_front() {
            return Some(turn);
        }
        queue = wake.wait(queue).expect("not poisoned");
    }
}

impl Drop for Crew {
    fn drop(&mut self) {
        if let Ok(mut queue) = self.queue.0.lock() {
            queue.stopped = true;
        }
        self.queue.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_done_once_and_comes_back_in_order() {
        let mut crew = Crew::default();
        for n in [0, 1, 2, 100, 1000] {
            let shared = Arc::new(3);
            let with = shared.clone();
            let out = crew.map((0..n).collect(), move |i: usize| i * *with);
            assert_eq!(out, (0..n).map(|i| i * 3).collect::<Vec<_>>());
            assert_eq!(Arc::strong_count(&shared), 1, "let go of");
        }
    }
}
