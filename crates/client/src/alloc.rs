//! The browser's allocator. The standard one has a single lock, which many
//! threads making terrain spend most of their time waiting for. Here each
//! thread keeps free blocks of its own, by size, and only swaps whole
//! batches of them with the others. Large blocks still go to the standard
//! one. (Natively the system's does as much already.)

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

/// Sizes up to this are kept in classes.
const LARGEST: usize = 32 * 1024;
/// What all blocks are aligned to.
const ALIGN: usize = 16;
/// Multiples of 16 bytes up to 128, then four sizes to each doubling.
const CLASSES: usize = 8 + 4 * 8;
/// About how much memory makes a batch.
const BATCH_BYTES: usize = 32 * 1024;

/// A free block, linked to others through its own memory.
struct Block {
    next: *mut Block,
    /// Of a batch's first block, once shared: the next batch.
    next_batch: *mut Block,
}

fn class_of(size: usize) -> usize {
    if size <= 128 {
        return size.div_ceil(16).max(1) - 1;
    }
    // Sizes over 2^k up to 2^(k + 1), in quarters.
    let k = (size - 1).ilog2() as usize;
    let quarter = (size - 1 - (1 << k)) >> (k - 2);
    8 + (k - 7) * 4 + quarter
}

fn size_of_class(class: usize) -> usize {
    if class < 8 {
        return (class + 1) * 16;
    }
    let (k, quarter) = ((class - 8) / 4 + 7, (class - 8) % 4);
    (1 << k) + ((quarter + 1) << (k - 2))
}

/// Blocks to a batch.
fn batch(class: usize) -> usize {
    (BATCH_BYTES / size_of_class(class)).clamp(2, 256)
}

/// Batches of one class that no thread has.
struct Shared {
    locked: AtomicBool,
    first: Cell<*mut Block>,
}

// SAFETY: `first` is only touched with `locked` held.
unsafe impl Sync for Shared {}

impl Shared {
    fn with<R>(&self, f: impl FnOnce(&Cell<*mut Block>) -> R) -> R {
        // Held for a few instructions only, so there's no point sleeping
        // (which the page's thread can't).
        while self.locked.swap(true, Ordering::Acquire) {
            std::hint::spin_loop();
        }
        let r = f(&self.first);
        self.locked.store(false, Ordering::Release);
        r
    }
}

static SHARED: [Shared; CLASSES] = [const {
    Shared {
        locked: AtomicBool::new(false),
        first: Cell::new(null_mut()),
    }
}; CLASSES];

/// A thread's own free blocks of one class.
struct Own {
    free: Cell<*mut Block>,
    count: Cell<usize>,
    /// None, or a whole batch.
    spare: Cell<*mut Block>,
}

thread_local! {
    static OWN: [Own; CLASSES] = const {
        [const {
            Own {
                free: Cell::new(null_mut()),
                count: Cell::new(0),
                spare: Cell::new(null_mut()),
            }
        }; CLASSES]
    };
}

impl Own {
    fn take(&self, class: usize) -> *mut u8 {
        if self.free.get().is_null() {
            let mut first = self.spare.replace(null_mut());
            if first.is_null() {
                first = fetch(class);
            }
            if first.is_null() {
                return null_mut();
            }
            self.free.set(first);
            self.count.set(batch(class));
        }
        let block = self.free.get();
        // SAFETY: blocks in the list are free, and hold a `Block`.
        self.free.set(unsafe { (*block).next });
        self.count.set(self.count.get() - 1);
        block.cast()
    }

    /// `block` must be a block of this class, no longer used.
    unsafe fn give(&self, class: usize, block: *mut Block) {
        // SAFETY: it's ours now, and large enough.
        unsafe { (*block).next = self.free.get() };
        self.free.set(block);
        self.count.set(self.count.get() + 1);
        if self.count.get() < batch(class) {
            return;
        }
        let full = self.spare.replace(self.free.replace(null_mut()));
        self.count.set(0);
        if !full.is_null() {
            SHARED[class].with(|first| {
                // SAFETY: `full` is a batch of free blocks.
                unsafe { (*full).next_batch = first.get() };
                first.set(full);
            });
        }
    }
}

/// A batch of free blocks: one that's shared, else a new one. Null when
/// memory has run out.
fn fetch(class: usize) -> *mut Block {
    let shared = SHARED[class].with(|first| {
        let batch = first.get();
        if !batch.is_null() {
            // SAFETY: a shared batch's first block links to the next one.
            first.set(unsafe { (*batch).next_batch });
        }
        batch
    });
    if !shared.is_null() {
        return shared;
    }
    let (size, n) = (size_of_class(class), batch(class));
    let layout = Layout::from_size_align(size * n, ALIGN).expect("a small power of two");
    // SAFETY: the layout isn't empty.
    let start = unsafe { System.alloc(layout) };
    if start.is_null() {
        return null_mut();
    }
    let mut next = null_mut();
    for i in (0..n).rev() {
        // SAFETY: within what was allocated, and aligned as sizes are
        // multiples of 16.
        unsafe {
            let block = start.add(i * size).cast::<Block>();
            (*block).next = next;
            next = block;
        }
    }
    next
}

pub struct PerThread;

fn is_small(layout: Layout) -> bool {
    layout.size() <= LARGEST && layout.align() <= ALIGN
}

// SAFETY: blocks are as large and aligned as asked for (`class_of` rounds
// up), and nobody else's until given back. What's small when allocated is
// when freed too, as the layout's the same.
unsafe impl GlobalAlloc for PerThread {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_small(layout) {
            let class = class_of(layout.size());
            return OWN.with(|own| own[class].take(class));
        }
        // SAFETY: as our caller promises.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if is_small(layout) {
            let class = class_of(layout.size());
            // SAFETY: it came from `alloc` with the same layout.
            return OWN.with(|own| unsafe { own[class].give(class, ptr.cast()) });
        }
        // SAFETY: as our caller promises.
        unsafe { System.dealloc(ptr, layout) }
    }

    // `alloc_zeroed` and `realloc` are left as they come, clearing and
    // copying after `alloc`: the standard one would do so with its lock
    // held.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_fit_what_they_are_for() {
        assert_eq!(size_of_class(CLASSES - 1), LARGEST);
        assert_eq!(class_of(LARGEST), CLASSES - 1);
        for size in 0..=LARGEST {
            let class = class_of(size);
            assert!(size_of_class(class) >= size, "{size}");
            assert!(class == 0 || size_of_class(class - 1) < size, "{size}");
            assert_eq!(size_of_class(class) % ALIGN, 0);
        }
    }

    /// Blocks handed between threads, all written over: none is ever two
    /// owners' at once.
    #[test]
    fn blocks_have_one_owner_across_threads() {
        type Given = (usize, usize, u8);
        let (tx, rx): (Vec<_>, Vec<_>) =
            (0..4).map(|_| std::sync::mpsc::channel::<Given>()).unzip();
        std::thread::scope(|s| {
            for (t, rx) in rx.into_iter().enumerate() {
                let to = tx[(t + 1) % 4].clone();
                s.spawn(move || {
                    let layout = |n| Layout::from_size_align(n, 8).unwrap();
                    let free = |(at, size, mark): Given| unsafe {
                        let p = at as *mut u8;
                        let bytes = std::slice::from_raw_parts(p, size);
                        assert!(bytes.iter().all(|&b| b == mark), "someone wrote over it");
                        PerThread.dealloc(p, layout(size));
                    };
                    let mut kept: Vec<Given> = Vec::new();
                    let mut r = t * 7919 + 1;
                    for i in 0..60_000usize {
                        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695);
                        let size = 1 + (r >> 33) % if i % 50 == 0 { 40_000 } else { 600 };
                        let mark = (r >> 20) as u8;
                        let p = unsafe { PerThread.alloc(layout(size)) };
                        assert!(!p.is_null() && (p as usize).is_multiple_of(8));
                        unsafe { p.write_bytes(mark, size) };
                        let given = (p as usize, size, mark);
                        match i % 3 {
                            0 => to.send(given).unwrap(),
                            _ => kept.push(given),
                        }
                        if kept.len() > 500 {
                            free(kept.swap_remove((r >> 40) % 500));
                        }
                        while let Ok(g) = rx.try_recv() {
                            free(g);
                        }
                    }
                    drop(to);
                    kept.into_iter().for_each(&free);
                    while let Ok(g) = rx.recv_timeout(std::time::Duration::from_millis(300)) {
                        free(g);
                    }
                });
            }
            drop(tx);
        });
    }
}
